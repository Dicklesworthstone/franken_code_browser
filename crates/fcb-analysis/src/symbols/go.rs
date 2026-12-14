#![forbid(unsafe_code)]

//! Go declaration navigation over the pinned FrankenMarkdown lexer.
//!
//! Upstream owns comments, raw/interpreted strings, runes and identifiers. This
//! adapter recognizes package-level functions/methods, type declarations and
//! const/var bindings, including grouped declarations. Explicit struct fields
//! and interface methods retain their named type as a lexical parent. Anonymous
//! nested types, interface type sets, function bodies and initializers remain
//! opaque. A written receiver base may qualify a method. No types or promoted members are resolved, and
//! candidates never claim compiler binding/completeness.
//! Delimiter traversal and declaration walking are iterative and bounded.

use super::source_map::SourceMap;
use super::output::SymbolOutput;
use franken_markdown::highlight::{Span, Tok, highlight_into};

use super::{MAX_RECURSIVE_SCOPES, SymbolCandidate, SymbolError, SymbolScopeName, mapped};
use crate::OutlineItemKind;

const UNPAIRED: usize = usize::MAX;

fn reserved<T>(capacity: usize) -> Result<Vec<T>, SymbolError> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(capacity)
        .map_err(|_| SymbolError::ResourceDenied)?;
    if values.capacity() > capacity {
        return Err(SymbolError::ResourceDenied);
    }
    Ok(values)
}

fn checkpoint(canceled: &mut impl FnMut() -> bool) -> Result<(), SymbolError> {
    if canceled() {
        Err(SymbolError::Canceled)
    } else {
        Ok(())
    }
}

struct Tokens<'text> {
    text: &'text str,
    spans: Vec<Span>,
    closes: Vec<usize>,
}

#[derive(Clone, Copy)]
struct End {
    /// Exclusive token limit, without an explicit semicolon.
    tokens: usize,
    /// Exclusive source-byte limit, including an explicit semicolon.
    byte: usize,
    next: usize,
}

impl<'text> Tokens<'text> {
    fn new(text: &'text str, canceled: &mut impl FnMut() -> bool) -> Result<Self, SymbolError> {
        let capacity = text.len().max(1);
        let mut spans = reserved(capacity)?;
        checkpoint(canceled)?;
        highlight_into("go", text, &mut spans);
        checkpoint(canceled)?;
        if spans.capacity() > capacity {
            return Err(SymbolError::ResourceDenied);
        }
        let mut previous = 0;
        for span in &spans {
            checkpoint(canceled)?;
            let Some(word) = text.get(span.start..span.end) else {
                return Err(SymbolError::InvalidEvidence);
            };
            if span.start != previous || span.start >= span.end {
                return Err(SymbolError::InvalidEvidence);
            }
            // Validate closure of upstream-classified opaque tokens. In
            // particular, a broken interpreted string stops at LF upstream;
            // its apparent following declarations must not become candidates.
            if span.kind == Tok::Comment && word.starts_with("/*") && !word.ends_with("*/") {
                return Err(SymbolError::UnsupportedLexicalContext);
            }
            if span.kind == Tok::Str {
                let quote = word.as_bytes()[0];
                if !matches!(quote, b'`' | b'\'' | b'"')
                    || word.len() < 2
                    || word.as_bytes().last() != Some(&quote)
                    || (quote != b'`'
                        && word.as_bytes()[..word.len() - 1]
                            .iter()
                            .rev()
                            .take_while(|&&byte| byte == b'\\')
                            .count()
                            % 2
                            != 0)
                {
                    return Err(SymbolError::UnsupportedLexicalContext);
                }
            }
            if span.kind == Tok::Plain
                && word.chars().all(char::is_whitespace)
                && !word
                    .bytes()
                    .all(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
            {
                return Err(SymbolError::UnsupportedLexicalContext);
            }
            previous = span.end;
        }
        if previous != text.len() {
            return Err(SymbolError::InvalidEvidence);
        }
        // Strings are opaque terminals, not removed text which could join two
        // unrelated pieces of syntax. Comments remain in the gaps for newline
        // (semicolon insertion) decisions, even after their tokens are removed.
        spans.retain(|span| {
            span.kind != Tok::Comment
                && !text[span.start..span.end].chars().all(char::is_whitespace)
        });
        let mut closes = reserved(spans.len())?;
        closes.resize(spans.len(), UNPAIRED);
        let mut stack = reserved(MAX_RECURSIVE_SCOPES)?;
        for (i, span) in spans.iter().enumerate() {
            checkpoint(canceled)?;
            if span.kind != Tok::Punct {
                continue;
            }
            let word = &text[span.start..span.end];
            match word {
                "(" | "[" | "{" => {
                    if stack.len() == MAX_RECURSIVE_SCOPES {
                        return Err(SymbolError::ComplexityLimit);
                    }
                    stack.push((i, word));
                }
                ")" | "]" | "}" => {
                    let (open, expected) = stack.pop().ok_or(SymbolError::InvalidEvidence)?;
                    if !matches!((expected, word), ("(", ")") | ("[", "]") | ("{", "}")) {
                        return Err(SymbolError::InvalidEvidence);
                    }
                    closes[open] = i;
                }
                _ => {}
            }
        }
        if !stack.is_empty() {
            return Err(SymbolError::InvalidEvidence);
        }
        Ok(Self {
            text,
            spans,
            closes,
        })
    }

    fn word(&self, i: usize) -> &'text str {
        self.spans
            .get(i)
            .map_or("", |span| &self.text[span.start..span.end])
    }

    fn after_group(&self, i: usize) -> usize {
        if self.closes[i] == UNPAIRED {
            i + 1
        } else {
            self.closes[i] + 1
        }
    }

    fn identifier(&self, i: usize) -> bool {
        let Some(span) = self.spans.get(i) else {
            return false;
        };
        if !matches!(span.kind, Tok::Plain | Tok::Type | Tok::Func) {
            return false;
        }
        let mut chars = self.word(i).chars();
        if !chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
            || !chars.all(|c| c.is_alphanumeric() || c == '_')
        {
            return false;
        }
        // Never offer a partial spelling when the pinned owner split an
        // unsupported identifier into adjacent terminals.
        !self.spans.get(i + 1).is_some_and(|next| {
            next.start == span.end
                && (!self.word(i + 1).is_ascii()
                    || self
                        .word(i + 1)
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_alphanumeric() || c == '_'))
        })
    }

    fn can_end_statement(&self, i: usize) -> bool {
        self.identifier(i)
            || matches!(self.spans[i].kind, Tok::Number | Tok::Str)
            || matches!(
                self.word(i),
                ")" | "]" | "}" | "break" | "continue" | "fallthrough" | "return"
            )
            || (i > 0
                && matches!(self.word(i), "+" | "-")
                && self.word(i - 1) == self.word(i)
                && self.spans[i - 1].end == self.spans[i].start)
    }

    fn boundary(&self, previous: usize, next: usize) -> bool {
        self.can_end_statement(previous)
            && self.text[self.spans[previous].end..self.spans[next].start].contains('\n')
    }

    fn group_end(&self, start: usize, end: usize) -> Option<usize> {
        self.closes
            .get(start)
            .copied()
            .filter(|&close| close != UNPAIRED && close < end)
            .map(|close| close + 1)
    }

    /// Recognize an outer type shape from the owner's terminals. Type arguments,
    /// array lengths, parameters and anonymous bodies stay opaque; this is not a
    /// type checker. Prefix traversal is iterative and cancellation-bounded.
    fn type_end(
        &self,
        mut start: usize,
        end: usize,
        canceled: &mut impl FnMut() -> bool,
    ) -> Result<Option<usize>, SymbolError> {
        while start < end {
            checkpoint(canceled)?;
            if self.identifier(start) {
                let mut next = start + 1;
                if next < end && self.word(next) == "." {
                    if next + 1 >= end || !self.identifier(next + 1) {
                        return Ok(None);
                    }
                    next += 2;
                }
                if next < end && self.word(next) == "[" {
                    let Some(after) = self.group_end(next, end) else {
                        return Ok(None);
                    };
                    if after == next + 2 {
                        return Ok(None);
                    }
                    next = after;
                }
                return Ok(Some(next));
            }
            match self.word(start) {
                "*" => start += 1,
                "[" => {
                    let Some(next) = self.group_end(start, end) else {
                        return Ok(None);
                    };
                    start = next;
                }
                "map" if self.word(start + 1) == "[" => {
                    let Some(next) = self.group_end(start + 1, end) else {
                        return Ok(None);
                    };
                    if next == start + 3 {
                        return Ok(None);
                    }
                    start = next;
                }
                "chan" => {
                    start += 1;
                    if start < end && self.word(start) == "<-" {
                        start += 1;
                    }
                }
                "<-" if start + 1 < end && self.word(start + 1) == "chan" => {
                    start += 2;
                }
                "struct" | "interface" if self.word(start + 1) == "{" => {
                    return Ok(self.group_end(start + 1, end));
                }
                "(" => {
                    return Ok(self.group_end(start, end).filter(|&next| next > start + 2));
                }
                "func" if self.word(start + 1) == "(" => {
                    let Some(next) = self.group_end(start + 1, end) else {
                        return Ok(None);
                    };
                    if next == end {
                        return Ok(Some(next));
                    }
                    // A parenthesized result list contains no member names.
                    if self.word(next) == "(" {
                        return Ok(self.group_end(next, end));
                    }
                    start = next;
                }
                _ => return Ok(None),
            }
        }
        Ok(None)
    }

    /// The name of an embedded field is the explicit terminal type name, not
    /// its package qualifier, pointer prefix or type arguments. No member set
    /// or imported type is resolved here.
    fn embedded_name(&self, start: usize, end: usize) -> Option<usize> {
        let mut name = start;
        if self.word(name) == "*" {
            name += 1;
        }
        if name >= end || !self.identifier(name) {
            return None;
        }
        let mut next = name + 1;
        if next < end && self.word(next) == "." {
            name = next + 1;
            if name >= end || !self.identifier(name) {
                return None;
            }
            next = name + 1;
        }
        if next < end && self.word(next) == "[" {
            let after = self.group_end(next, end)?;
            if after == next + 2 {
                return None;
            }
            next = after;
        }
        (next == end).then_some(name)
    }

    fn end(
        &self,
        start: usize,
        end: usize,
        canceled: &mut impl FnMut() -> bool,
    ) -> Result<End, SymbolError> {
        let mut i = start;
        while i < end {
            checkpoint(canceled)?;
            if self.word(i) == ";" {
                return Ok(End {
                    tokens: i,
                    byte: self.spans[i].end,
                    next: i + 1,
                });
            }
            let next = self.after_group(i);
            if next >= end || self.boundary(next - 1, next) {
                return Ok(End {
                    tokens: next,
                    byte: self.spans[next - 1].end,
                    next,
                });
            }
            i = next;
        }
        Err(SymbolError::InvalidEvidence)
    }

    fn declaration_keyword(&self, i: usize) -> bool {
        self.spans
            .get(i)
            .is_some_and(|span| span.kind == Tok::Keyword)
            && matches!(
                self.word(i),
                "package" | "import" | "func" | "type" | "var" | "const"
            )
    }

    /// Admit one receiver parameter with an optional name, pointer and declared
    /// type parameter names. A qualified type or another ambiguous expression
    /// leaves the ordinary method candidate usable by its bare name.
    fn receiver_type(&self, open: usize) -> Option<usize> {
        if self.word(open) != "(" { return None; }
        let close = self.closes[open];
        if close <= open + 1 || close - open > 256 { return None; }
        if (open + 1..close).any(|i| self.boundary(i, i + 1)) { return None; }
        let mut end = close;
        if self.word(end - 1) == "," { end -= 1; }
        let mut at = open + 1;
        if self.identifier(at) && (self.identifier(at + 1) || self.word(at + 1) == "*") {
            at += 1;
        }
        if self.word(at) == "*" { at += 1; }
        if at >= end || !self.identifier(at) || self.word(at) == "_" { return None; }
        let base = at;
        at += 1;
        if at == end { return Some(base); }
        if self.word(at) != "[" || self.closes[at] != end - 1 { return None; }
        at += 1;
        let args_end = end - 1;
        if at == args_end { return None; }
        while at < args_end {
            if !self.identifier(at) { return None; }
            at += 1;
            if at < args_end {
                if self.word(at) != "," { return None; }
                at += 1;
            }
        }
        Some(base)
    }

    fn function(
        &self,
        start: usize,
        end: usize,
        canceled: &mut impl FnMut() -> bool,
    ) -> Result<Option<(usize, OutlineItemKind, End)>, SymbolError> {
        let mut name = start + 1;
        let method = self.word(name) == "(";
        if method {
            if self.closes[name] == name + 1 {
                return Ok(None);
            }
            name = self.after_group(name);
        }
        if !self.identifier(name) || self.word(name) == "_" {
            return Ok(None);
        }
        let mut parameters = name + 1;
        if self.word(parameters) == "[" {
            parameters = self.after_group(parameters);
        }
        if parameters >= end || self.word(parameters) != "(" {
            return Ok(None);
        }
        let mut previous = self.closes[parameters];
        let mut i = previous + 1;
        while i < end {
            checkpoint(canceled)?;
            if self.word(i) == ";" {
                return Ok(Some((
                    name,
                    if method {
                        OutlineItemKind::Method
                    } else {
                        OutlineItemKind::Function
                    },
                    End {
                        tokens: i,
                        byte: self.spans[i].end,
                        next: i + 1,
                    },
                )));
            }
            if self.boundary(previous, i) {
                break;
            }
            // A malformed signature cannot borrow a later declaration's body.
            // An anonymous function result type (func (...)) is a valid type.
            if self.declaration_keyword(i) && !(self.word(i) == "func" && self.word(i + 1) == "(") {
                break;
            }
            if self.word(i) == "{" && !matches!(self.word(previous), "struct" | "interface") {
                let next = self.after_group(i);
                return Ok(Some((
                    name,
                    if method {
                        OutlineItemKind::Method
                    } else {
                        OutlineItemKind::Function
                    },
                    End {
                        tokens: next,
                        byte: self.spans[next - 1].end,
                        next,
                    },
                )));
            }
            // Anonymous result types, parameters, and generic arguments do not
            // introduce item-bearing scopes. The function body stays opaque.
            i = self.after_group(i);
            previous = i - 1;
        }
        Ok(Some((
            name,
            if method {
                OutlineItemKind::Method
            } else {
                OutlineItemKind::Function
            },
            End {
                tokens: i,
                byte: self.spans[previous].end,
                next: i,
            },
        )))
    }
}

struct Output<'map, 'source, 'query> {
    map: &'map SourceMap<'source>,
    line_starts: &'map [usize],
    output: &'map mut SymbolOutput<'query>,
}

impl Output<'_, '_, '_> {
    fn add(
        &mut self,
        tokens: &Tokens<'_>,
        name: usize,
        kind: OutlineItemKind,
        start: usize,
        end: usize,
        parent: Option<u64>,
        scope_name: Option<SymbolScopeName>,
        has_children: bool,
        canceled: &mut impl FnMut() -> bool,
    ) -> Result<Option<u64>, SymbolError> {
        if tokens.word(name) == "_" {
            return Ok(None);
        }
        if self.output.legacy_full() { return Ok(None); }
        let span = tokens.spans[name];
        let spelling = self.map.copy_name(tokens.word(name))?;
        let id = self.output.next_id()?;
        self.output.emit(SymbolCandidate {
            id,
            parent,
            depth: usize::from(parent.is_some()),
            name: spelling.into(),
            ancestry: None,
            kind,
            range: mapped(self.map, start as u64, end as u64)?,
            name_range: Some(mapped(self.map, span.start as u64, span.end as u64)?),
            scope_name,
            line: self.line_starts.partition_point(|&line| line <= start) as u64,
        }, has_children, canceled)?;
        Ok(Some(id))
    }

    fn field(
        &mut self,
        tokens: &Tokens<'_>,
        start: usize,
        end: End,
        parent: u64,
        canceled: &mut impl FnMut() -> bool,
    ) -> Result<(), SymbolError> {
        let mut type_limit = end.tokens;
        // Only interpreted/raw strings are field tags. Rune literals are not.
        if type_limit > start
            && tokens.spans[type_limit - 1].kind == Tok::Str
            && matches!(tokens.word(type_limit - 1).as_bytes().first(), Some(b'"' | b'`'))
        {
            type_limit -= 1;
        }
        if let Some(name) = tokens.embedded_name(start, type_limit) {
            self.add(tokens, name, OutlineItemKind::Property, tokens.spans[start].start,
                end.byte, Some(parent), None, false, canceled)?;
            return Ok(());
        }
        if start >= type_limit || !tokens.identifier(start) {
            return Ok(());
        }
        let mut after_names = start + 1;
        while after_names < type_limit && tokens.word(after_names) == "," {
            checkpoint(canceled)?;
            if after_names + 1 >= type_limit || !tokens.identifier(after_names + 1) {
                return Ok(());
            }
            after_names += 2;
        }
        if tokens.type_end(after_names, type_limit, canceled)? != Some(type_limit) {
            return Ok(());
        }
        let mut name = start;
        while name < after_names {
            checkpoint(canceled)?;
            self.add(tokens, name, OutlineItemKind::Property, tokens.spans[start].start,
                end.byte, Some(parent), None, false, canceled)?;
            name += 2;
        }
        Ok(())
    }

    fn members(
        &mut self,
        tokens: &Tokens<'_>,
        body: usize,
        interface: bool,
        parent: u64,
        canceled: &mut impl FnMut() -> bool,
    ) -> Result<(), SymbolError> {
        let close = tokens.closes[body];
        let mut start = body + 1;
        while start < close {
            checkpoint(canceled)?;
            if tokens.word(start) == ";" {
                start += 1;
                continue;
            }
            let end = tokens.end(start, close, canceled)?;
            if interface {
                // Explicit method names precede a parameter list. Embedded
                // interfaces, type sets and their nested methods stay opaque.
                if tokens.identifier(start) && tokens.word(start + 1) == "(" {
                    if let Some(after) = tokens.group_end(start + 1, end.tokens) {
                        let complete = after == end.tokens
                            || (tokens.word(after) == "("
                                && tokens.group_end(after, end.tokens) == Some(end.tokens))
                            || tokens.type_end(after, end.tokens, canceled)? == Some(end.tokens);
                        if complete {
                            self.add(tokens, start, OutlineItemKind::Method, tokens.spans[start].start,
                                end.byte, Some(parent), None, false, canceled)?;
                        }
                    }
                }
            } else {
                self.field(tokens, start, end, parent, canceled)?;
            }
            start = end.next;
        }
        Ok(())
    }

    fn spec(
        &mut self,
        tokens: &Tokens<'_>,
        keyword: &str,
        start: usize,
        end: End,
        evidence_start: usize,
        inherited_const: bool,
        canceled: &mut impl FnMut() -> bool,
    ) -> Result<bool, SymbolError> {
        if start >= end.tokens || !tokens.identifier(start) {
            return Ok(false);
        }
        if keyword == "type" {
            let mut body = start + 1;
            if body < end.tokens && tokens.word(body) == "[" {
                body = tokens.after_group(body);
            }
            if body >= end.tokens {
                return Ok(false);
            }
            let kind = match tokens.word(body) {
                "struct" if tokens.word(body + 1) == "{" => OutlineItemKind::Struct,
                "interface" if tokens.word(body + 1) == "{" => OutlineItemKind::Interface,
                "=" if body + 1 == end.tokens => return Ok(false),
                _ => OutlineItemKind::TypeAlias,
            };
            // Direct aliases also have an explicit local body; referenced
            // aliases and receiver target types require resolution and are not
            // followed. A suppressed/truncated parent cannot orphan children.
            if tokens.word(body) == "=" {
                body += 1;
            }
            let has_children = matches!(tokens.word(body), "struct" | "interface")
                && tokens.word(body + 1) == "{"
                && tokens.group_end(body + 1, end.tokens) == Some(end.tokens);
            let parent = self.add(tokens, start, kind, evidence_start, end.byte, None, None, has_children, canceled)?;
            if let Some(parent) = parent.filter(|_| has_children) {
                self.members(tokens, body + 1, tokens.word(body) == "interface", parent, canceled)?;
            }
            return Ok(false);
        }
        let mut after_names = start + 1;
        while after_names < end.tokens && tokens.word(after_names) == "," {
            checkpoint(canceled)?;
            if after_names + 1 >= end.tokens || !tokens.identifier(after_names + 1) {
                return Ok(false);
            }
            after_names += 2;
        }
        let mut has_value = false;
        let mut i = after_names;
        while i < end.tokens {
            checkpoint(canceled)?;
            if tokens.word(i) == "=" {
                has_value = i + 1 < end.tokens;
                break;
            }
            i = tokens.after_group(i);
        }
        if keyword == "const" && !has_value && !(inherited_const && after_names == end.tokens) {
            return Ok(false);
        }
        if keyword == "var"
            && (after_names == end.tokens || (tokens.word(after_names) == "=" && !has_value))
        {
            return Ok(false);
        }
        let mut name = start;
        while name < after_names {
            checkpoint(canceled)?;
            self.add(
                tokens,
                name,
                if keyword == "const" {
                    OutlineItemKind::Const
                } else {
                    OutlineItemKind::Variable
                },
                evidence_start,
                end.byte,
                None,
                None,
                false,
                canceled,
            )?;
            name += 2;
        }
        Ok(has_value || inherited_const)
    }
}

pub(super) fn extract(
    map: &SourceMap<'_>,
    line_starts: &[usize],
    output: &mut SymbolOutput<'_>,
    canceled: &mut impl FnMut() -> bool,
) -> Result<(), SymbolError> {
    let tokens = Tokens::new(map.decoded_text(), canceled)?;
    let mut output = Output {
        map,
        line_starts,
        output,
    };
    let mut i = 0;
    while i < tokens.spans.len() {
        checkpoint(canceled)?;
        if tokens.word(i) == ";" {
            i += 1;
            continue;
        }
        let keyword = tokens.word(i);
        if tokens.spans[i].kind == Tok::Keyword && keyword == "func" {
            if let Some((name, kind, end)) = tokens.function(i, tokens.spans.len(), canceled)? {
                if tokens.word(name) != "_" && !output.output.legacy_full() {
                    let scope_name = if let Some(base) = tokens.receiver_type(i + 1) {
                        let span = tokens.spans[base];
                        Some(SymbolScopeName::GoReceiver {
                            name: map.copy_name(tokens.word(base))?,
                            original_range: mapped(map, span.start as u64, span.end as u64)?,
                        })
                    } else { None };
                    output.add(&tokens, name, kind, tokens.spans[i].start, end.byte,
                        None, scope_name, false, canceled)?;
                }
                i = end.next;
                continue;
            }
        } else if tokens.spans[i].kind == Tok::Keyword
            && matches!(keyword, "type" | "const" | "var")
        {
            if tokens.word(i + 1) == "(" {
                let close = tokens.closes[i + 1];
                let mut spec = i + 2;
                let mut inherited_const = false;
                while spec < close {
                    checkpoint(canceled)?;
                    if tokens.word(spec) == ";" {
                        spec += 1;
                        continue;
                    }
                    let end = tokens.end(spec, close, canceled)?;
                    inherited_const = output.spec(
                        &tokens,
                        keyword,
                        spec,
                        end,
                        tokens.spans[spec].start,
                        inherited_const,
                        canceled,
                    )?;
                    spec = end.next;
                }
                i = close + 1;
                continue;
            }
            let end = tokens.end(i, tokens.spans.len(), canceled)?;
            output.spec(
                &tokens,
                keyword,
                i + 1,
                end,
                tokens.spans[i].start,
                false,
                canceled,
            )?;
            i = end.next;
            continue;
        }
        // Unknown top-level statements and their nested delimiters are opaque;
        // never start scanning declarations in the middle of an initializer.
        i = tokens.end(i, tokens.spans.len(), canceled)?.next;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::symbols::{CapturedSymbols, SymbolLanguage};
    use fcb_core::{
        ArenaOwnerId, ByteLength, FileId, QueryGeneration, ResourceAllocationId, ResourceBudget,
        SourceRevision,
    };
    use fcb_source::CaptureRequest;

    fn owner() -> ArenaOwnerId {
        ArenaOwnerId::new(873).unwrap()
    }
    fn budget() -> ResourceBudget {
        ResourceBudget::new(owner(), ByteLength::new(128 * 1024 * 1024)).unwrap()
    }
    fn build<'a>(
        source: &'a [u8],
        limit: usize,
        budget: &ResourceBudget,
        canceled: impl FnMut() -> bool,
    ) -> Result<CapturedSymbols<'a>, SymbolError> {
        CapturedSymbols::build(
            source,
            CaptureRequest::new(
                FileId::new(owner(), 1).unwrap(),
                SourceRevision::new(owner(), 1).unwrap(),
            )
            .unwrap(),
            QueryGeneration::new(owner(), 1).unwrap(),
            SymbolLanguage::Go,
            None,
            limit,
            budget,
            ResourceAllocationId::new(1).unwrap(),
            canceled,
        )
    }
    fn names(outline: &CapturedSymbols<'_>) -> Vec<String> {
        outline
            .candidates()
            .iter()
            .map(|item| item.name().to_owned())
            .collect()
    }

    #[test]
    fn go_comments_raw_strings_and_local_declarations_are_not_symbols() {
        let source = br#"package sample
/*
func Commented() {}
type Fake struct{}
*/
var Template = `
func StringDeclaration() {}
type NotReal struct{}
`
var callback = func() { type Local struct{}; var hidden = 1 }
func Real() { type Nested struct{}; const hidden = 1 }
"#;
        let budget = budget();
        let outline = build(source, 64, &budget, || false).unwrap();
        assert_eq!(names(&outline), ["Template", "callback", "Real"]);
        for item in outline.candidates() {
            assert_eq!(
                outline.name_bytes(item.id()).unwrap().unwrap(),
                item.name().as_bytes()
            );
            assert_eq!(item.evidence_level(), "heuristic-outline-candidate");
            assert_eq!(item.parent_id(), None);
        }
        // The old line-only rule produces the forbidden name: this fixture is
        // a negative control for the actual false-declaration failure.
        assert!(
            std::str::from_utf8(source)
                .unwrap()
                .lines()
                .any(|line| line.starts_with("func StringDeclaration"))
        );
        assert!(
            !names(&outline)
                .iter()
                .any(|name| name == "StringDeclaration")
        );
    }

    #[test]
    fn go_grouped_types_bindings_and_generic_names_have_exact_evidence() {
        let source = b"package sample\ntype (\n Box[T any] struct { Value T }\n Reader interface { Read() error }\n Alias = Box[int]\n Buffer [32]byte\n)\nconst (\n First = iota\n Second\n _\n Third, Fourth = 3, 4\n)\nvar (\n Left, Right int\n Value = Box[int]{Value: 1}\n)\nfunc Map[T any](items []T) []T { return items }\nfunc (b *Box[T]) Read() T { return b.Value }\n";
        let budget = budget();
        let outline = build(source, 64, &budget, || false).unwrap();
        assert_eq!(
            names(&outline),
            [
                "Box", "Value", "Reader", "Read", "Alias", "Buffer", "First", "Second", "Third",
                "Fourth", "Left", "Right", "Value", "Map", "Read"
            ]
        );
        assert_eq!(outline.candidates()[0].kind(), &OutlineItemKind::Struct);
        assert_eq!(outline.candidates()[1].kind(), &OutlineItemKind::Property);
        assert_eq!(outline.candidates()[1].parent_id(), Some(1));
        assert_eq!(outline.candidates()[2].kind(), &OutlineItemKind::Interface);
        assert_eq!(outline.candidates()[3].parent_id(), Some(3));
        assert_eq!(outline.candidates()[13].kind(), &OutlineItemKind::Function);
        assert_eq!(outline.candidates()[14].kind(), &OutlineItemKind::Method);
        for item in outline.candidates() {
            assert_eq!(
                outline.name_bytes(item.id()).unwrap().unwrap(),
                item.name().as_bytes()
            );
        }
        assert!(
            outline
                .source_bytes(14)
                .unwrap()
                .starts_with(b"func Map[T any]")
        );
        assert!(
            outline
                .source_bytes(15)
                .unwrap()
                .ends_with(b"return b.Value }")
        );
        assert_eq!(outline.candidates()[2].line(), 4);
    }

    #[test]
    fn go_return_types_multiline_signatures_and_semicolons_do_not_steal_bodies() {
        let source = b"package sample; func Make(\n value int,\n) struct { N int } { return struct { N int }{value} }; func Next() {}\nfunc Callback() func() struct{} { return nil }\nfunc Assembly() int\nfunc Last() {}\n";
        let budget = budget();
        let outline = build(source, 64, &budget, || false).unwrap();
        assert_eq!(
            names(&outline),
            ["Make", "Next", "Callback", "Assembly", "Last"]
        );
        assert!(outline.source_bytes(1).unwrap().ends_with(b"{value} }"));
        assert_eq!(outline.source_bytes(4).unwrap(), b"func Assembly() int");
        assert_eq!(outline.source_bytes(5).unwrap(), b"func Last() {}");
        let comment_newline = b"var first = 1 /*\n*/ var second = 2\n";
        drop(outline);
        assert_eq!(
            names(&build(comment_newline, 64, &budget, || false).unwrap()),
            ["first", "second"]
        );
    }

    #[test]
    fn go_utf16_names_and_ranges_map_back_to_original_units() {
        for little in [false, true] {
            let source = "// 😀\r\nfunc 读取[T any](value T) T { return value }\r\n";
            let mut bytes = if little {
                vec![0xff, 0xfe]
            } else {
                vec![0xfe, 0xff]
            };
            for unit in source.encode_utf16() {
                bytes.extend_from_slice(&if little {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                });
            }
            let budget = budget();
            let outline = build(&bytes, 64, &budget, || false).unwrap();
            assert_eq!(names(&outline), ["读取"]);
            assert_eq!(outline.candidates()[0].line(), 2);
            let expected: Vec<_> = "读取"
                .encode_utf16()
                .flat_map(|unit| {
                    if little {
                        unit.to_le_bytes()
                    } else {
                        unit.to_be_bytes()
                    }
                })
                .collect();
            assert_eq!(outline.name_bytes(1).unwrap().unwrap(), expected);
            let expected_start = 2 + source[..source.find("读取").unwrap()]
                .encode_utf16()
                .count()
                * 2;
            assert_eq!(
                outline.candidates()[0].name_range().unwrap().start().get(),
                expected_start as u64
            );
        }
    }

    #[test]
    fn go_limits_cancellation_and_bad_context_release_the_reserved_state() {
        let budget = budget();
        let source = b"func First() {}\nfunc Second() {}\n";
        let outline = build(source, 1, &budget, || false).unwrap();
        assert_eq!(names(&outline), ["First"]);
        assert!(outline.output_limited());
        drop(outline);
        assert_eq!(budget.accounting().reserved().get(), 0);
        let mut polls = 0;
        assert!(matches!(
            build(source, 64, &budget, || {
                polls += 1;
                polls == 10
            }),
            Err(SymbolError::Canceled)
        ));
        for source in [
            b"var x = `unclosed\nfunc Fake() {}".as_slice(),
            b"/* unclosed\nfunc Fake() {}",
            b"var x = \"broken\nfunc Fake() {}",
            b"var x = \"escaped\\\"",
            b"func Valid() {}\n\xc2\xa0func Fake() {}",
        ] {
            assert!(
                matches!(
                    build(source, 64, &budget, || false),
                    Err(SymbolError::UnsupportedLexicalContext)
                ),
                "{source:?}"
            );
        }
        for source in [
            b"func Bad(] {}".as_slice(),
            b"func Bad() {",
            b"type Box struct }",
        ] {
            assert!(matches!(
                build(source, 64, &budget, || false),
                Err(SymbolError::InvalidEvidence)
            ));
        }
        let nested = format!("var x = {}0{}", "(".repeat(129), ")".repeat(129));
        assert!(matches!(
            build(nested.as_bytes(), 64, &budget, || false),
            Err(SymbolError::ComplexityLimit)
        ));
        let sequential = "func Item() {}\n".repeat(129);
        assert_eq!(
            build(sequential.as_bytes(), 256, &budget, || false)
                .unwrap()
                .candidates()
                .len(),
            129
        );
        assert_eq!(budget.accounting().reserved().get(), 0);
    }

    #[test]
    fn go_declared_name_limit_counts_only_real_nonblank_candidates() {
        let source = b"const ( _ = iota; Real; )\nvar Left, Right = 1, 2\n";
        let budget = budget();
        let exact = build(source, 3, &budget, || false).unwrap();
        assert_eq!(names(&exact), ["Real", "Left", "Right"]);
        assert!(!exact.output_limited());
        drop(exact);
        let limited = build(source, 2, &budget, || false).unwrap();
        assert_eq!(names(&limited), ["Real", "Left"]);
        assert!(limited.output_limited());
    }
}
