#![forbid(unsafe_code)]

//! Bounded necessary conditions over the existing ORIGINAL-byte grams. Exact
//! text unions UTF-8 and validated UTF-16 spellings; lowercase uses at most
//! eight ASCII spellings plus four safe UTF-16 spellings per group. Encoding/case
//! qualification belongs to each source row. Occurrence identity and original
//! spelling stay with the verifier.

use std::ops::Range;
use super::Coverage;

pub(super) const MAX_GROUP_KEYS: usize = 12;
pub(super) const MAX_PROBE_KEYS: usize = 3 * MAX_GROUP_KEYS;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum MatchPolicy { Bytes, Utf8Text, ExactText, AsciiLowercase, AsciiLowercaseText }
impl MatchPolicy {
    pub(super) fn text(needle: &[u8], case_sensitive: bool, has_utf16: bool) -> Self {
        if !case_sensitive {
            if has_utf16 && utf16_lowercase_offsets(needle).is_some() { Self::AsciiLowercaseText }
            else { Self::AsciiLowercase }
        }
        else if has_utf16 && std::str::from_utf8(needle).ok()
            .is_some_and(|text| text.encode_utf16().nth(1).is_some()) { Self::ExactText }
        else { Self::Utf8Text }
    }
    pub(super) fn compatible(self, coverage: Coverage) -> bool {
        match self {
            Self::Bytes => coverage.indexed(),
            Self::Utf8Text => coverage.utf8(),
            Self::ExactText => coverage.utf8() || coverage.utf16(),
            Self::AsciiLowercase => coverage == Coverage::Ascii,
            Self::AsciiLowercaseText => coverage == Coverage::Ascii || coverage.utf16(),
        }
    }
    fn lowercase(self) -> bool { matches!(self, Self::AsciiLowercase | Self::AsciiLowercaseText) }
}

// The verifier uses Unicode lowercase, not ASCII-only comparison or casefold.
// Non-ASCII scalars can contribute ASCII i (İ) or k (K), including a partial
// lowercase expansion. A pair avoiding those letters has only ASCII source
// spellings. Test that property against the toolchain's complete scalar table.
fn lowercase_safe_ascii(byte: u8) -> bool {
    byte.is_ascii() && !matches!(byte.to_ascii_lowercase(), b'i' | b'k')
}
fn utf16_lowercase_offsets(needle: &[u8]) -> Option<[usize; 3]> {
    if needle.len() < 3 || !needle.is_ascii() { return None; }
    let safe = |pair: &[u8]| pair.iter().copied().all(lowercase_safe_ascii);
    let first = needle.windows(2).position(safe)?;
    let last = needle.windows(2).rposition(safe)?;
    let middle = first + (last - first) / 2;
    let middle = middle + needle[middle..].windows(2).position(safe)?;
    Some([first, middle, last])
}

pub(super) struct GramProbes {
    pub(super) keys: [u32; MAX_PROBE_KEYS],
    pub(super) groups: [Range<usize>; 3],
    pub(super) count: usize,
}
impl GramProbes {
    pub(super) fn new(needle: &[u8], policy: MatchPolicy) -> Self {
        let mut probes = Self { keys: [0; MAX_PROBE_KEYS], groups: [0..0, 0..0, 0..0], count: 0 };
        if needle.len() < 3 || (policy.lowercase() && !needle.is_ascii()) { return probes; }
        let lowercase_offsets = if policy == MatchPolicy::AsciiLowercaseText {
            let Some(offsets) = utf16_lowercase_offsets(needle) else { return probes; };
            Some(offsets)
        } else { None };
        // A bounded set is enough: every selected raw trigram is necessary
        // for a decoded match. Unaligned/cross-encoding collisions only admit
        // extra verification. No decoded source copy or query allocation.
        let mut little = [0u8; 8]; let mut big = [0u8; 8]; let mut utf16_len = 0;
        if policy == MatchPolicy::ExactText {
            let Ok(text) = std::str::from_utf8(needle) else { return probes; };
            for unit in text.encode_utf16().take(4) {
                little[utf16_len..utf16_len + 2].copy_from_slice(&unit.to_le_bytes());
                big[utf16_len..utf16_len + 2].copy_from_slice(&unit.to_be_bytes());
                utf16_len += 2;
            }
            // A single BMP scalar has only two encoded bytes and cannot borrow
            // a raw trigram certificate. Utf8Text keeps those UTF-16 rows in
            // fallback while preserving existing UTF-8 pruning for that scalar.
            if utf16_len < 3 { return probes; }
        }
        let last = needle.len() - 3;
        for (group, offset) in [0, last / 2, last].into_iter().enumerate() {
            let bytes = &needle[offset..offset + 3];
            let start = probes.count;
            if policy.lowercase() {
                probes.ascii_variants([bytes[0], bytes[1], bytes[2]]);
                if let Some(offsets) = lowercase_offsets {
                    let offset = offsets[group];
                    // LE begins at the first code unit; BE begins one byte
                    // later. Both contain the same low/zero/low necessary
                    // gram for this safe ASCII pair, even in mixed Unicode.
                    probes.ascii_variants([needle[offset], 0, needle[offset + 1]]);
                }
            } else {
                probes.keys[probes.count] = gram(bytes);
                probes.count += 1;
                if policy == MatchPolicy::ExactText {
                    // Start LE at a unit boundary and BE one byte later.
                    // ASCII pairs then share their selective low/zero/low
                    // spelling instead of reducing the union to one scalar.
                    let last = utf16_len - 4;
                    let offset = [0, (last / 4) * 2, last][group];
                    probes.keys[probes.count] = gram(&little[offset..offset + 3]);
                    probes.keys[probes.count + 1] = gram(&big[offset + 1..offset + 4]);
                    probes.count += 2;
                }
            }
            probes.groups[group] = start..probes.count;
        }
        probes
    }
    fn ascii_variants(&mut self, bytes: [u8; 3]) {
        let lower = bytes.map(|byte| byte.to_ascii_lowercase());
        let folded = gram(&lower);
        let bits = gram(&lower.map(|byte| if byte.is_ascii_lowercase() { 0x20 } else { 0 }));
        let mut variant = bits;
        loop {
            self.keys[self.count] = folded ^ variant;
            self.count += 1;
            if variant == 0 { break; }
            variant = (variant - 1) & bits;
        }
    }
    pub(super) fn fallback_all(&self) -> bool { self.count == 0 }
    /// Sum is a conservative union-size estimate. Duplicate members make a
    /// driver less selective, never incomplete; their output is deduplicated.
    pub(super) fn rarest(&self, lists: &[Range<usize>; MAX_PROBE_KEYS]) -> Range<usize> {
        self.groups.iter().min_by_key(|group| (**group).clone().map(|i| lists[i].len()).sum::<usize>())
            .cloned().unwrap_or(0..0)
    }
}

fn gram(bytes: &[u8]) -> u32 { u32::from_be_bytes([0, bytes[0], bytes[1], bytes[2]]) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_ascii_probe_bytes_have_no_non_ascii_unicode_lowercase_sources() {
        for value in 0x80..=0x10ffff {
            let Some(source) = char::from_u32(value) else { continue; };
            for lowered in source.to_lowercase().filter(|value| value.is_ascii()) {
                assert!(!lowercase_safe_ascii(lowered as u8),
                    "{source:?} lowercases to safe probe byte {lowered:?}");
            }
        }
    }
}
