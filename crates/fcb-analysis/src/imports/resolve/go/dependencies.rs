#![forbid(unsafe_code)]

//! Direct dependency declarations in one captured go.mod. All names and
//! versions borrow their spelling from the same captured document.

use crate::imports::{ImportError, Terminal, check, reserve};
use super::safe_path;

const LIMIT: usize = 256;

struct Replacement<'s> {
    module: &'s str,
    version: Option<&'s str>,
    local: Option<&'s str>,
}

pub(super) struct Dependencies<'s> {
    requires: Vec<(&'s str, &'s str)>,
    excludes: Vec<(&'s str, &'s str)>,
    replacements: Vec<Replacement<'s>>,
}

pub(super) enum Route<'s> { Main, External, Unresolved, Local { module: &'s str, directory: &'s str } }

fn matches_module(import: &str, module: &str) -> bool {
    import == module || import.strip_prefix(module).is_some_and(|s| s.starts_with('/'))
}

impl<'s> Dependencies<'s> {
    pub(super) fn parse(source: &'s str, tokens: &[Terminal], canceled: &mut impl FnMut() -> bool)
        -> Result<Self, ImportError> {
        // A declaration consumes at least four bytes. Capacities are covered
        // by the parser's per-source-byte managed reservation.
        let capacity = (source.len() / 4).min(LIMIT);
        let mut rules = Self { requires: reserve(capacity)?, excludes: reserve(capacity)?, replacements: reserve(capacity)? };
        let mut block = None;
        let mut at = 0;
        while at < tokens.len() {
            check(canceled)?;
            let start = at;
            at += 1;
            while at < tokens.len() && !source[tokens[at - 1].end..tokens[at].start].contains('\n') { at += 1; }
            let line = &tokens[start..at];
            let first = line[0].text(source);
            if first == ")" {
                if line.len() != 1 || block.is_none() { return Err(ImportError::InvalidEvidence); }
                block = None;
                continue;
            }
            if block.is_none() && line.len() == 2 && line[1].text(source) == "(" {
                block = Some(first);
                continue;
            }
            let (directive, args) = match block { Some(d) => (d, line), None => (first, &line[1..]) };
            if !matches!(directive, "require" | "replace" | "exclude") { continue; }
            let mut fields = [""; 5];
            let mut count = 0;
            let mut index = 0;
            while index < args.len() {
                let first = index;
                index += 1;
                while index < args.len() && args[index - 1].end == args[index].start { index += 1; }
                let raw = &source[args[first].start..args[index - 1].end];
                let field = raw.strip_prefix('"').and_then(|s| s.strip_suffix('"'))
                    .or_else(|| raw.strip_prefix('`').and_then(|s| s.strip_suffix('`'))).unwrap_or(raw);
                if field == "=>" && field != raw { return Err(ImportError::InvalidEvidence); }
                *fields.get_mut(count).ok_or(ImportError::InvalidEvidence)? = field;
                count += 1;
            }
            match (directive, &fields[..count]) {
                ("require" | "exclude", [name, version]) if safe_path(name) && valid_version(version) => {
                    let table = if directive == "require" { &mut rules.requires } else { &mut rules.excludes };
                    if table.len() == capacity { return Err(ImportError::SourceLimit); }
                    table.push((*name, *version));
                }
                ("replace", fields) => {
                    let (module, version, rhs) = match fields {
                        [name, "=>", rhs @ ..] => (*name, None, rhs),
                        [name, version, "=>", rhs @ ..] if valid_version(version) => (*name, Some(*version), rhs),
                        _ => return Err(ImportError::InvalidEvidence),
                    };
                    if !safe_path(module) { return Err(ImportError::InvalidEvidence); }
                    let local = match rhs {
                        [path] => Some(*path),
                        [name, version] if safe_path(name) && valid_version(version) => None,
                        _ => return Err(ImportError::InvalidEvidence),
                    };
                    if rules.replacements.len() == capacity { return Err(ImportError::SourceLimit); }
                    rules.replacements.push(Replacement { module, version, local });
                }
                _ => return Err(ImportError::InvalidEvidence),
            }
        }
        Ok(rules)
    }

    pub(super) fn route(&self, main: &str, import: &str) -> Route<'s> {
        let Some(&(name, version)) = self.requires.iter()
            .filter(|(name, _)| matches_module(import, name)).max_by_key(|(name, _)| name.len()) else {
            return if matches_module(import, main) { Route::Main } else { Route::External };
        };
        if matches_module(import, main) && main.len() >= name.len() { return Route::Main; }
        if self.requires.iter().filter(|(m, _)| *m == name).count() != 1
            || self.excludes.contains(&(name, version)) { return Route::Unresolved; }
        let mut selected: Option<&Replacement<'s>> = None;
        let mut duplicate = false;
        for rule in self.replacements.iter().filter(|r| r.module == name && r.version.is_none_or(|v| v == version)) {
            match selected {
                Some(other) if other.version == rule.version => duplicate = true,
                Some(other) if other.version.is_some() => {}
                _ => { selected = Some(rule); duplicate = false; }
            }
        }
        if duplicate { return Route::Unresolved; }
        match selected.and_then(|r| r.local) {
            Some(directory) => Route::Local { module: name, directory },
            None => Route::External,
        }
    }
}

fn valid_version(value: &str) -> bool {
    fn numeric(s: &str) -> bool {
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && (s == "0" || !s.starts_with('0'))
    }
    fn identifiers(s: &str, prerelease: bool) -> bool {
        s.split('.').all(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && (!prerelease || !id.bytes().all(|b| b.is_ascii_digit()) || numeric(id)))
    }
    let Some(body) = value.strip_prefix('v') else { return false; };
    let release = match body.split_once('+') {
        Some((release, build)) if identifiers(build, false) => release,
        Some(_) => return false,
        None => body,
    };
    let core = match release.split_once('-') {
        Some((core, pre)) if identifiers(pre, true) => core,
        Some(_) => return false,
        None => release,
    };
    let mut parts = core.split('.');
    (0..3).all(|_| parts.next().is_some_and(numeric)) && parts.next().is_none()
}
