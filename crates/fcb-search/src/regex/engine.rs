use super::*;
use fcb_core::{ByteOffset, DecodedUtf8Offset};

/// Search an already decoded complete text domain. Leading U+FEFF is ordinary
/// text, not a byte-order header. Returned original ranges are UTF-8 offsets in
/// this supplied string; a source-window host must map them through its retained
/// decoder provenance before presenting them as original source coordinates.
pub fn scan_regex_text(text: &str, pattern: &RegexPattern, options: RegexOptions,
    mut canceled: impl FnMut() -> bool) -> Result<RegexResult, RegexError> {
    options.validate()?;
    if canceled() { return Ok(RegexResult::empty(RegexCoverage::Canceled, options)); }
    if text.len() > MAX_REGEX_SOURCE_BYTES {
        return Ok(RegexResult::empty(RegexCoverage::DecodedLimit, options));
    }
    if text.len() as u64 > options.max_bytes_scanned {
        return Ok(RegexResult::empty(RegexCoverage::ByteLimit, options));
    }
    scan_text(text, pattern, options, &mut canceled)
}

pub(super) fn scan_text(text: &str, pattern: &RegexPattern, options: RegexOptions,
    canceled: &mut impl FnMut() -> bool) -> Result<RegexResult, RegexError> {
    // Only a fully decoded, admitted domain reaches this point. In particular,
    // a malformed suffix or a byte cutoff can never become a negative proof.
    let mut spent = 0;
    match excluded(text, pattern, None, &mut spent, options.max_transitions, canceled) {
        Ok(false) => {}
        outcome => {
            let mut result = RegexResult::empty(outcome.err().unwrap_or(RegexCoverage::Complete), options);
            result.transitions = spent;
            result.scanned_bytes = text.len() as u64;
            return Ok(result);
        }
    }
    let remaining = RegexOptions { max_transitions: options.max_transitions - spent, ..options };
    let mut result = scan_window(text, pattern, remaining, WindowContext {
        at_start: true, at_end: true, previous: None, start_at: 0, starts_before: text.len(),
    }, canceled)?;
    result.transitions += spent;
    Ok(result)
}

/// A missing first trigram rules out a necessary literal. A hit requires
/// exact verification. Stream windows include all lookahead, while complete
/// captures can use the same proof even for unbounded-width expressions.
/// Replay is independent of remaining work. The worst-case comparison cost
/// must fit a quarter of the normal instruction count on this same input.
pub(super) fn excluded(text: &str, pattern: &RegexPattern, scalar_count: Option<usize>,
    spent: &mut u64, limit: u64, canceled: &mut impl FnMut() -> bool) -> Result<bool, RegexCoverage> {
    let probes = pattern.literal_probe_count();
    if probes == 0 || text.len() < 64 { return Ok(false); }
    let scalars = scalar_count.unwrap_or_else(|| text.chars().count());
    let bytes = text.as_bytes();
    let positions = bytes.len() - 2;
    // 1 MiB decoded input, 16 probes and 256 states at most.
    if scalars < 64 || positions * probes * 4 > (scalars + 1) * pattern.state_count() {
        return Ok(false);
    }
    let mut cutoff = None;
    let possible = pattern.literal_filter(|literal| {
        if cutoff.is_some() { return true; }
        let Some(prefix) = literal.as_bytes().get(..3) else { return true; };
        // Chunk the candidate starts, not the bytes. Keep two bytes of
        // lookahead so a literal split across a cancellation poll survives.
        let mut start = 0;
        while start < positions {
            if canceled() { cutoff = Some(RegexCoverage::Canceled); return true; }
            let count = (positions - start).min(1024).min((limit - *spent).min(1024) as usize);
            if count == 0 { cutoff = Some(RegexCoverage::WorkLimit); return true; }
            let chunk = &bytes[start..start + count + 2];
            if let Some(index) = chunk.windows(3).position(|part| part == prefix) {
                *spent += index as u64 + 1;
                return true;
            }
            *spent += count as u64;
            start += count;
        }
        false
    });
    if let Some(reason) = cutoff { return Err(reason); }
    if canceled() { return Err(RegexCoverage::Canceled); }
    Ok(possible == Some(false))
}

/// Only the streaming adapter constructs an incomplete domain. Its width proof
/// ensures every admitted start has all consuming and assertion lookahead.
pub(super) struct WindowContext {
    pub at_start: bool,
    pub at_end: bool,
    pub previous: Option<char>,
    pub start_at: usize,
    pub starts_before: usize,
}

pub(super) fn scan_window(text: &str, pattern: &RegexPattern, options: RegexOptions,
    context: WindowContext, canceled: &mut impl FnMut() -> bool) -> Result<RegexResult, RegexError> {
    let mut result = RegexResult::empty(RegexCoverage::Complete, options);
    result.scanned_bytes = text.len() as u64;
    let mut endpoints = Vec::new();
    reserve(&mut endpoints, text.len() + 1)?;
    endpoints.resize(text.len() + 1, 0u32);
    let mut current = Vec::new(); let mut next = Vec::new();
    reserve(&mut current, pattern.program.instructions.len())?;
    reserve(&mut next, pattern.program.instructions.len())?;
    current.resize(pattern.program.instructions.len(), 0u32);
    next.resize(pattern.program.instructions.len(), 0u32);
    let mut work = Work { used: 0, limit: options.max_transitions };
    let bytes = text.as_bytes();

    // Zero represents absence; an endpoint is stored as its byte offset + 1.
    // All same-position dependencies precede their users in pattern.order.
    // A Consume instruction consults only the following scalar's frontier.
    for (offset, scalar) in std::iter::once((text.len(), None))
        .chain(text.char_indices().rev().map(|(offset, ch)| (offset, Some(ch)))) {
        if canceled() {
            result.coverage = RegexCoverage::Canceled; result.transitions = work.used;
            return Ok(result);
        }
        for &state in &pattern.program.order {
            if !work.step() {
                result.coverage = RegexCoverage::WorkLimit; result.transitions = work.used;
                return Ok(result);
            }
            current[state] = match &pattern.program.instructions[state] {
                Instruction::Accept => (offset + 1) as u32,
                Instruction::Consume(predicate, target) => {
                    if let Some(ch) = scalar {
                        match accepts(predicate, ch, &mut work) {
                            Some(true) => next[*target],
                            Some(false) => 0,
                            None => {
                                result.coverage = RegexCoverage::WorkLimit; result.transitions = work.used;
                                return Ok(result);
                            }
                        }
                    } else { 0 }
                }
                Instruction::Split(left, right) => current[*left].max(current[*right]),
                Instruction::Assert(anchor, target) => {
                    let admitted = match anchor {
                        Anchor::Start => context.at_start && offset == 0,
                        Anchor::End => context.at_end && offset == text.len(),
                        Anchor::LineStart => if offset == 0 {
                            context.at_start || context.previous == Some('\n')
                        } else { bytes[offset - 1] == b'\n' },
                        Anchor::LineEnd => if offset == bytes.len() {
                            context.at_end
                        } else { bytes[offset] == b'\n' },
                        Anchor::WordBoundary(inverted) => {
                            // Offsets are scalar boundaries. A byte from a
                            // multibyte scalar is never an ASCII word byte, so
                            // both neighbours are classified in constant time.
                            let before = if offset == 0 {
                                context.previous.is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_')
                            } else { word_byte(bytes[offset - 1]) };
                            let after = offset < bytes.len() && word_byte(bytes[offset]);
                            (before != after) != *inverted
                        }
                    };
                    if admitted { current[*target] } else { 0 }
                }
            };
        }
        endpoints[offset] = current[pattern.program.start];
        std::mem::swap(&mut current, &mut next);
    }
    result.transitions = work.used;
    reserve(&mut result.matches, options.max_matches.min(text.len()))?;
    let mut through = context.start_at;
    for (start, _) in text.char_indices() {
        if start >= context.starts_before { break; }
        if canceled() {
            // No partial ordinal/count claim survives a canceled enumeration.
            return Ok(incomplete(result, RegexCoverage::Canceled));
        }
        if start < through || endpoints[start] == 0 { continue; }
        let end = endpoints[start] as usize - 1;
        if end <= start || end > text.len() || !text.is_char_boundary(end) {
            return Err(RegexError::InvalidRange);
        }
        through = end;
        result.matches_seen += 1; // Each nonempty hit consumes at least one byte.
        if result.matches_seen <= options.skip_matches || result.matches.len() == options.max_matches {
            continue;
        }
        let original_byte_range = ByteRange::new(ByteOffset::new(start as u64), ByteOffset::new(end as u64))
            .map_err(|_| RegexError::InvalidRange)?;
        let decoded_range = DecodedUtf8Range::new(DecodedUtf8Offset::new(start as u64), DecodedUtf8Offset::new(end as u64))
            .map_err(|_| RegexError::InvalidRange)?;
        result.matches.push(RegexMatch { occurrence_id: result.matches_seen, original_byte_range, decoded_range });
    }
    if canceled() { return Ok(incomplete(result, RegexCoverage::Canceled)); }
    Ok(result)
}

pub(super) fn incomplete(mut result: RegexResult, coverage: RegexCoverage) -> RegexResult {
    result.matches.clear(); result.matches_seen = 0; result.coverage = coverage; result
}

struct Work { used: u64, limit: u64 }
impl Work {
    fn step(&mut self) -> bool {
        if self.used == self.limit { return false; }
        self.used += 1; true
    }
}
fn accepts(predicate: &Predicate, ch: char, work: &mut Work) -> Option<bool> {
    Some(match predicate {
        Predicate::Literal(expected) => ch == *expected,
        Predicate::Dot(dot_all) => *dot_all || ch != '\n',
        Predicate::Class { negated, items } => {
            let mut matched = false;
            for item in items {
                if !work.step() { return None; }
                let present = match item {
                    ClassItem::Range(first, last) => *first <= ch && ch <= *last,
                    ClassItem::Digit(inverted) => ch.is_ascii_digit() != *inverted,
                    ClassItem::Word(inverted) => (ch.is_ascii_alphanumeric() || ch == '_') != *inverted,
                    ClassItem::Space(inverted) => matches!(ch, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c') != *inverted,
                };
                if present { matched = true; break; }
            }
            matched != *negated
        }
    })
}
fn word_byte(byte: u8) -> bool { byte.is_ascii_alphanumeric() || byte == b'_' }
