#![forbid(unsafe_code)]

//! Bounded necessary conditions over the existing ORIGINAL-byte grams. Exact
//! text unions UTF-8 and validated UTF-16 spellings; lowercase uses at most
//! eight ASCII spellings per gram. Encoding/case qualification belongs to each
//! source row. Occurrence identity and original spelling stay with the verifier.

use std::ops::Range;
use super::Coverage;

pub(super) const MAX_PROBE_KEYS: usize = 24;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum MatchPolicy { Bytes, Utf8Text, ExactText, AsciiLowercase }
impl MatchPolicy {
    pub(super) fn text(needle: &[u8], case_sensitive: bool, has_utf16: bool) -> Self {
        if !case_sensitive { Self::AsciiLowercase }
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
        }
    }
}

pub(super) struct GramProbes {
    pub(super) keys: [u32; MAX_PROBE_KEYS],
    pub(super) groups: [Range<usize>; 3],
    pub(super) count: usize,
}
impl GramProbes {
    pub(super) fn new(needle: &[u8], policy: MatchPolicy) -> Self {
        let mut probes = Self { keys: [0; MAX_PROBE_KEYS], groups: [0..0, 0..0, 0..0], count: 0 };
        if needle.len() < 3 || (policy == MatchPolicy::AsciiLowercase && !needle.is_ascii()) { return probes; }
        // A bounded prefix is enough: every selected raw trigram is necessary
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
            if policy == MatchPolicy::AsciiLowercase {
                let lower = [bytes[0].to_ascii_lowercase(), bytes[1].to_ascii_lowercase(), bytes[2].to_ascii_lowercase()];
                let folded = gram(&lower);
                let bits = gram(&lower.map(|byte| if byte.is_ascii_lowercase() { 0x20 } else { 0 }));
                let mut variant = bits;
                loop {
                    probes.keys[probes.count] = folded ^ variant;
                    probes.count += 1;
                    if variant == 0 { break; }
                    variant = (variant - 1) & bits;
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
    pub(super) fn fallback_all(&self) -> bool { self.count == 0 }
    /// Sum is a conservative union-size estimate. Duplicate members make a
    /// driver less selective, never incomplete; their output is deduplicated.
    pub(super) fn rarest(&self, lists: &[Range<usize>; MAX_PROBE_KEYS]) -> Range<usize> {
        self.groups.iter().min_by_key(|group| (**group).clone().map(|i| lists[i].len()).sum::<usize>())
            .cloned().unwrap_or(0..0)
    }
}

fn gram(bytes: &[u8]) -> u32 { u32::from_be_bytes([0, bytes[0], bytes[1], bytes[2]]) }
