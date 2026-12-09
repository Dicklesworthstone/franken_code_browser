#![forbid(unsafe_code)]

//! Strict bounded JSON structure over FrankenMarkdown lexical terminals.
//! Ignored metadata is validated but never executed. Unsupported selected
//! exports/imports remain a boundary instead of enabling a fallback target.

use super::{CapturedPackageManifest, Dependency, ImportError, Mapping, PackageLeaf, PackageTarget,
    TextRange, Terminal, Tok, PackageWorkspaceStatus, MAX_DEPENDENCIES, MAX_MAPPINGS,
    MAX_WORKSPACE_PATTERNS, check, package_name,
    private_specifier, relative_target, valid_components};
use super::workspace::workspace_pattern;

const MAX_DEPTH: usize = 32;

struct Grammar<'a> {
    text: &'a str, tokens: &'a [Terminal], at: usize,
    // Reuse one bounded ledger across open condition objects. Finishing a
    // child restores its parent's duplicate-key boundary.
    keys: [TextRange; MAX_MAPPINGS], key_count: usize,
}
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
    fn key(&mut self) -> Result<TextRange, ImportError> {
        let value = self.string()?;
        // Escaped keys could hide modeled fields or duplicate their spelling.
        // Decoding JSON names is outside this finite literal policy.
        if value.text(self.text).contains('\\') { return Err(ImportError::InvalidEvidence); }
        Ok(value)
    }
    fn separator(&mut self, end: &str) -> Result<bool, ImportError> {
        if self.take(end) { return Ok(false); }
        self.expect(",")?;
        if self.word() == end { return Err(ImportError::InvalidEvidence); }
        Ok(true)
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
                self.key()?; self.expect(":")?; self.value(depth + 1, canceled)?;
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
    fn target(&mut self, require_dot: bool, depth: usize, canceled: &mut impl FnMut() -> bool)
        -> Result<PackageTarget, ImportError> {
        check(canceled)?;
        if depth > MAX_DEPTH { return Err(ImportError::InvalidEvidence); }
        if self.take("null") { return Ok(PackageTarget::leaf(PackageLeaf::Blocked)); }
        if require_dot && self.take("{") {
            let mut target = PackageTarget::default();
            let first = self.key_count;
            if !self.take("}") {
                loop {
                    if self.key_count == self.keys.len() { return Err(ImportError::SourceLimit); }
                    let name = self.key()?;
                    let key = name.text(self.text);
                    if !condition_key(key) || self.keys[first..self.key_count].iter().any(|seen| seen.text(self.text) == key) {
                        return Err(ImportError::InvalidEvidence);
                    }
                    self.keys[self.key_count] = name;
                    self.key_count += 1;
                    self.expect(":")?;
                    let child = self.target(true, depth + 1, canceled)?;
                    target.append_condition(key, child);
                    if !self.separator("}")? { break; }
                }
            }
            self.key_count = first;
            return Ok(target);
        }
        if self.tokens.get(self.at).is_some_and(|token| token.kind == Tok::Str) {
            let value = self.string()?;
            return Ok(PackageTarget::leaf(if relative_target(value.text(self.text), require_dot) {
                PackageLeaf::Literal(value)
            } else if require_dot && value.text(self.text).strip_prefix("./").is_some_and(|body|
                body.contains('*') && valid_components(body, false, true)) {
                PackageLeaf::Template(value)
            } else { PackageLeaf::Unsupported }));
        }
        self.value(depth, canceled)?;
        Ok(PackageTarget::leaf(PackageLeaf::Unsupported))
    }
    fn dependencies(&mut self, manifest: &mut CapturedPackageManifest,
        canceled: &mut impl FnMut() -> bool) -> Result<(), ImportError> {
        self.expect("{")?;
        if self.take("}") { return Ok(()); }
        let first = manifest.dependencies.len();
        loop {
            check(canceled)?;
            if manifest.dependencies.len() == MAX_DEPENDENCIES { return Err(ImportError::SourceLimit); }
            let name = self.key()?;
            let value = name.text(self.text);
            if !package_name(value)
                || manifest.dependencies[first..].iter().any(|entry| entry.name.text(self.text) == value) {
                return Err(ImportError::InvalidEvidence);
            }
            self.expect(":")?;
            let target = self.string()?;
            manifest.dependencies.push(Dependency { name, target });
            if !self.separator("}")? { return Ok(()); }
        }
    }
    fn workspaces(&mut self, manifest: &mut CapturedPackageManifest,
        canceled: &mut impl FnMut() -> bool) -> Result<(), ImportError> {
        if !self.take("[") {
            self.value(1, canceled)?;
            manifest.workspace_status = PackageWorkspaceStatus::Unsupported;
            return Ok(());
        }
        manifest.workspace_status = PackageWorkspaceStatus::Supported;
        if self.take("]") { return Ok(()); }
        let mut count = 0;
        loop {
            check(canceled)?;
            if count == MAX_WORKSPACE_PATTERNS { return Err(ImportError::SourceLimit); }
            count += 1;
            if self.tokens.get(self.at).is_some_and(|token| token.kind == Tok::Str) {
                let pattern = self.string()?;
                if workspace_pattern(pattern.text(self.text)) { manifest.workspaces.push(pattern); }
                else { manifest.workspace_status = PackageWorkspaceStatus::Unsupported; }
            } else {
                self.value(2, canceled)?;
                manifest.workspace_status = PackageWorkspaceStatus::Unsupported;
            }
            if !self.separator("]")? { return Ok(()); }
        }
    }
    fn mappings(&mut self, manifest: &mut CapturedPackageManifest, private: bool,
        canceled: &mut impl FnMut() -> bool) -> Result<(), ImportError> {
        self.expect("{")?;
        if self.take("}") { return Ok(()); }
        let mut conditions = false;
        let mut subpaths = false;
        loop {
            check(canceled)?;
            let name = self.key()?;
            let key = name.text(self.text);
            self.expect(":")?;
            let entries = if private { &mut manifest.imports } else { &mut manifest.exports };
            if entries.len() == MAX_MAPPINGS { return Err(ImportError::SourceLimit); }
            if entries.iter().any(|entry| entry.name.text(self.text) == key) {
                return Err(ImportError::InvalidEvidence);
            }
            if private {
                if !private_specifier(key) && !private_pattern(key) {
                    return Err(ImportError::InvalidEvidence);
                }
            } else if key.starts_with('.') {
                subpaths = true;
                if key != "." && !export_key(key) { return Err(ImportError::InvalidEvidence); }
            } else {
                conditions = true;
            }
            let target = self.target(true, 2, canceled)?;
            entries.push(Mapping { name, target });
            if !self.separator("}")? { break; }
        }
        if !private {
            if conditions && subpaths { return Err(ImportError::InvalidEvidence); }
            if conditions {
                let mut root = PackageTarget::default();
                for entry in &manifest.exports {
                    let key = entry.name.text(self.text);
                    if !condition_key(key) { return Err(ImportError::InvalidEvidence); }
                    root.append_condition(key, entry.target);
                }
                manifest.export_root = Some(root);
                manifest.exports.clear();
            }
        }
        Ok(())
    }
}

// Integer property keys are reordered before ordinary keys by JavaScript.
// Refuse that input rather than treating its source order as condition order.
fn condition_key(value: &str) -> bool {
    let index = (value == "0" || !value.starts_with('0'))
        && value.bytes().all(|byte| byte.is_ascii_digit())
        && value.parse::<u32>().is_ok_and(|number| number < u32::MAX);
    !value.starts_with('.') && !index
}

fn export_key(value: &str) -> bool {
    let Some(path) = value.strip_prefix("./") else { return false; };
    !path.is_empty() && path.split('/').all(|part| !matches!(part, "" | "." | "..")
        && part.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b'*')))
}
fn private_pattern(value: &str) -> bool {
    let Some(value) = value.strip_prefix('#') else { return false; };
    !value.is_empty() && value.contains('*') && value.split('/').all(|part| !matches!(part, "" | "." | "..")
        && part.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b'*')))
}

/// Strict JSON number grammar; no conversion or numeric allocation is needed.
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

pub(super) fn parse(text: &str, tokens: &[Terminal], manifest: &mut CapturedPackageManifest,
    canceled: &mut impl FnMut() -> bool) -> Result<(), ImportError> {
    let mut grammar = Grammar { text, tokens, at: 0,
        keys: [TextRange { start: 0, end: 0 }; MAX_MAPPINGS], key_count: 0 };
    grammar.expect("{")?;
    let mut fields = 0u16;
    if !grammar.take("}") {
        loop {
            check(canceled)?;
            let key = grammar.key()?;
            grammar.expect(":")?;
            let field = match key.text(text) {
                "name" => 1, "dependencies" => 2, "devDependencies" => 4,
                "optionalDependencies" => 8, "exports" => 16, "imports" => 32,
                "main" => 64, "module" => 128, "types" => 256, "typings" => 512,
                "workspaces" => 1024,
                _ => 0,
            };
            if field != 0 && fields & field != 0 { return Err(ImportError::InvalidEvidence); }
            fields |= field;
            match field {
                1 => {
                    let name = grammar.string()?;
                    if !package_name(name.text(text)) { return Err(ImportError::InvalidEvidence); }
                    manifest.name = Some(name);
                }
                2 | 4 | 8 => grammar.dependencies(manifest, canceled)?,
                16 => {
                    manifest.exports_present = true;
                    if grammar.word() == "{" { grammar.mappings(manifest, false, canceled)?; }
                    else { manifest.export_root = Some(grammar.target(true, 1, canceled)?); }
                }
                32 => {
                    manifest.imports_present = true;
                    grammar.mappings(manifest, true, canceled)?;
                }
                64 | 128 | 256 | 512 => manifest.entries.push(grammar.target(false, 1, canceled)?),
                1024 => grammar.workspaces(manifest, canceled)?,
                _ => grammar.value(1, canceled)?,
            }
            if !grammar.separator("}")? { break; }
        }
    }
    if grammar.at != tokens.len() { return Err(ImportError::InvalidEvidence); }
    Ok(())
}
