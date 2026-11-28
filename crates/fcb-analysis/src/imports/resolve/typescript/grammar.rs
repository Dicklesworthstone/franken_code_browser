#![forbid(unsafe_code)]

//! Bounded JSONC structure over FrankenMarkdown lexical terminals. Unsupported
//! metadata never produces a partially usable configuration.

use super::{CapturedTypeScriptConfig, ImportError, Mapping, TextRange, Terminal,
    Tok, MAX_MAPPINGS, MAX_TARGETS, bare_specifier, relative_value, check, reserve};

const MAX_DEPTH: usize = 32;

struct Grammar<'a> { text: &'a str, tokens: &'a [Terminal], at: usize }
impl<'a> Grammar<'a> {
    fn word(&self) -> &'a str { self.tokens.get(self.at).map_or("", |token| token.text(self.text)) }
    fn take(&mut self, word: &str) -> bool {
        if self.word() == word { self.at += 1; true } else { false }
    }
    fn expect(&mut self, word: &str) -> Result<(), ImportError> {
        if self.take(word) { Ok(()) } else { Err(ImportError::InvalidEvidence) }
    }
    fn string(&mut self) -> Result<TextRange, ImportError> {
        let token = self.tokens.get(self.at).ok_or(ImportError::InvalidEvidence)?;
        if token.kind != Tok::Str { return Err(ImportError::InvalidEvidence); }
        self.at += 1;
        Ok(TextRange { start: token.start + 1, end: token.end - 1 })
    }
    fn separator(&mut self, end: &str) -> Result<bool, ImportError> {
        if self.take(end) { return Ok(false); }
        self.expect(",")?;
        if self.take(end) { Ok(false) } else { Ok(true) }
    }
    fn value(&mut self, depth: usize, canceled: &mut impl FnMut() -> bool) -> Result<(), ImportError> {
        check(canceled)?;
        if depth > MAX_DEPTH { return Err(ImportError::InvalidEvidence); }
        if self.tokens.get(self.at).is_some_and(|token| token.kind == Tok::Str) {
            self.at += 1; return Ok(());
        }
        if self.take("{") {
            if self.take("}") { return Ok(()); }
            loop {
                self.string()?; self.expect(":")?; self.value(depth + 1, canceled)?;
                if !self.separator("}")? { return Ok(()); }
            }
        }
        if self.take("[") {
            if self.take("]") { return Ok(()); }
            loop {
                self.value(depth + 1, canceled)?;
                if !self.separator("]")? { return Ok(()); }
            }
        }
        if matches!(self.word(), "true" | "false" | "null") { self.at += 1; return Ok(()); }
        let first = self.at;
        while self.at < self.tokens.len() && !matches!(self.word(), "," | "]" | "}") {
            if self.at > first && self.tokens[self.at - 1].end != self.tokens[self.at].start { break; }
            self.at += 1;
        }
        if first == self.at { return Err(ImportError::InvalidEvidence); }
        let scalar = &self.text[self.tokens[first].start..self.tokens[self.at - 1].end];
        if number(scalar.as_bytes()) { Ok(()) } else { Err(ImportError::InvalidEvidence) }
    }
    fn options(&mut self, config: &mut CapturedTypeScriptConfig, canceled: &mut impl FnMut() -> bool)
        -> Result<(), ImportError> {
        self.expect("{")?;
        if self.take("}") { return Ok(()); }
        loop {
            check(canceled)?;
            let key = self.string()?; self.expect(":")?;
            match key.text(self.text) {
                "baseUrl" => {
                    if config.base_url.is_some() { return Err(ImportError::InvalidEvidence); }
                    let value = self.string()?;
                    if !relative_value(value.text(self.text), false, true) { return Err(ImportError::InvalidEvidence); }
                    config.base_url = Some(value);
                }
                "paths" => {
                    if config.paths_present { return Err(ImportError::InvalidEvidence); }
                    config.paths_present = true; self.paths(config, canceled)?;
                }
                // These change effective filename mappings or configuration
                // inheritance. Do not guess around an unmodeled override.
                "moduleSuffixes" | "rootDirs" => return Err(ImportError::InvalidEvidence),
                _ => self.value(2, canceled)?,
            }
            if !self.separator("}")? { return Ok(()); }
        }
    }
    fn paths(&mut self, config: &mut CapturedTypeScriptConfig, canceled: &mut impl FnMut() -> bool)
        -> Result<(), ImportError> {
        self.expect("{")?;
        if self.take("}") { return Ok(()); }
        loop {
            check(canceled)?;
            if config.mappings.len() == MAX_MAPPINGS { return Err(ImportError::SourceLimit); }
            let pattern = self.string()?; let name = pattern.text(self.text);
            if !bare_specifier(name, true)
                || config.mappings.iter().any(|entry| entry.pattern.text(self.text) == name) {
                return Err(ImportError::InvalidEvidence);
            }
            self.expect(":")?; self.expect("[")?;
            let mut targets = reserve(MAX_TARGETS)?;
            if self.word() == "]" { return Err(ImportError::InvalidEvidence); }
            loop {
                check(canceled)?;
                if targets.len() == MAX_TARGETS { return Err(ImportError::SourceLimit); }
                let target = self.string()?; let value = target.text(self.text);
                if !relative_value(value, name.contains('*'), false) { return Err(ImportError::InvalidEvidence); }
                targets.push(target);
                if !self.separator("]")? { break; }
            }
            config.mappings.push(Mapping { pattern, targets });
            if !self.separator("}")? { return Ok(()); }
        }
    }
}

/// Strict JSON number grammar; it does not parse to a machine float or allocate.
fn number(bytes: &[u8]) -> bool {
    let mut at = usize::from(bytes.first() == Some(&b'-'));
    match bytes.get(at) {
        Some(b'0') => at += 1,
        Some(b'1'..=b'9') => {
            at += 1;
            while bytes.get(at).is_some_and(u8::is_ascii_digit) { at += 1; }
        }
        _ => return false,
    }
    if bytes.get(at) == Some(&b'.') {
        at += 1; let first = at;
        while bytes.get(at).is_some_and(u8::is_ascii_digit) { at += 1; }
        if at == first { return false; }
    }
    if matches!(bytes.get(at), Some(b'e' | b'E')) {
        at += 1;
        if matches!(bytes.get(at), Some(b'+' | b'-')) { at += 1; }
        let first = at;
        while bytes.get(at).is_some_and(u8::is_ascii_digit) { at += 1; }
        if at == first { return false; }
    }
    at == bytes.len()
}

pub(super) fn parse(text: &str, tokens: &[Terminal], config: &mut CapturedTypeScriptConfig,
    canceled: &mut impl FnMut() -> bool) -> Result<(), ImportError> {
    let mut grammar = Grammar { text, tokens, at: 0 };
    // Only an initial BOM is admitted. It remains in the retained source.
    grammar.take("\u{feff}");
    grammar.expect("{")?;
    let mut options_seen = false;
    if !grammar.take("}") {
        loop {
            check(canceled)?;
            let key = grammar.string()?; grammar.expect(":")?;
            match key.text(text) {
                "extends" => {
                    if config.extends.is_some() { return Err(ImportError::InvalidEvidence); }
                    let value = grammar.string()?;
                    let path = value.text(text);
                    if !(path.starts_with("./") || path.starts_with("../"))
                        || !relative_value(path, false, false)
                        || path.rsplit('/').next().is_none_or(|part| matches!(part, "" | "." | "..")) {
                        return Err(ImportError::InvalidEvidence);
                    }
                    config.extends = Some(value);
                    if config.base_path().is_none() { return Err(ImportError::InvalidEvidence); }
                }
                "compilerOptions" => {
                    if options_seen { return Err(ImportError::InvalidEvidence); }
                    options_seen = true; grammar.options(config, canceled)?;
                }
                _ => grammar.value(1, canceled)?,
            }
            if !grammar.separator("}")? { break; }
        }
    }
    if grammar.at != tokens.len() { return Err(ImportError::InvalidEvidence); }
    Ok(())
}
