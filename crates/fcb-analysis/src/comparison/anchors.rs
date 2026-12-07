//! A bounded fallback after the shortest-edit search reaches its edit limit.
//! Sample old byte windows, then roll over the new side to locate candidates
//! even after a large insertion/deletion. A fingerprint only selects a probe.
//! Every Equal span is checked byte for byte; every gap remains Unresolved.

use super::{ComparisonError, Correspondence, CorrespondenceKind, Work, append};

pub(super) const WINDOW: usize = 32;
pub(super) const MAX_SAMPLES: usize = 256;
const BASE: u64 = 257;
const LEADING: u64 = BASE.wrapping_pow((WINDOW - 1) as u32);

fn slot(hash: u64, slots: usize) -> usize { ((hash ^ (hash >> 32)) as usize) & (slots - 1) }

fn fingerprint(bytes: &[u8], work: &mut Work, canceled: &mut impl FnMut() -> bool)
    -> Result<Option<u64>, ComparisonError> {
    let mut hash = 0u64;
    for &byte in bytes {
        if !work.spend(canceled)? { return Ok(None); }
        hash = hash.wrapping_mul(BASE).wrapping_add(u64::from(byte));
    }
    Ok(Some(hash))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn refine(a: &[u8], b: &[u8], start: usize, old_end: usize, new_end: usize,
    max_anchors: usize, trace: &mut [usize], spans: &mut Vec<Correspondence>, work: &mut Work,
    canceled: &mut impl FnMut() -> bool) -> Result<(), ComparisonError> {
    // Backtracking is over. Reuse its already admitted frontier cells, even
    // for a zero-edit search (one sample near the middle of the old range).
    let slots = (trace.len().min(MAX_SAMPLES) + 1).next_power_of_two() / 2;
    let samples = &mut trace[..slots];
    samples.fill(usize::MAX);
    let stride = (old_end - start).div_ceil(slots).max(WINDOW);
    let first = start + (stride - WINDOW) / 2;
    let mut old_cursor = start;
    let mut new_cursor = start;
    let mut pos = start;
    let mut anchors = 0;
    let mut rolling = None;
    // Keep earliest representatives. Repeated source and bucket collisions
    // can reduce detail, but cannot fabricate a correspondence.
    for pos in (first..=old_end - WINDOW).step_by(stride) {
        let Some(hash) = fingerprint(&a[pos..pos + WINDOW], work, canceled)? else { break; };
        let bucket = &mut samples[slot(hash, slots)];
        if *bucket == usize::MAX { *bucket = pos; }
    }
    'scan: while pos <= new_end - WINDOW && anchors < max_anchors {
        let hash = match rolling {
            Some(hash) => hash,
            None => {
                let Some(hash) = fingerprint(&b[pos..pos + WINDOW], work, canceled)? else { break; };
                hash
            }
        };
        let candidate = samples[slot(hash, slots)];
        if candidate != usize::MAX && candidate >= old_cursor {
            let mut equal = 0;
            while equal < WINDOW {
                if !work.spend(canceled)? { break 'scan; }
                if a[candidate + equal] != b[pos + equal] { break; }
                equal += 1;
            }
            if equal == WINDOW {
                let (mut left, mut right) = (candidate, pos);
                while left > old_cursor && right > new_cursor {
                    if !work.spend(canceled)? || a[left - 1] != b[right - 1] { break; }
                    left -= 1; right -= 1;
                }
                let (mut old_next, mut new_next) = (candidate + WINDOW, pos + WINDOW);
                while old_next < old_end && new_next < new_end {
                    if !work.spend(canceled)? || a[old_next] != b[new_next] { break; }
                    old_next += 1; new_next += 1;
                }
                append(spans, CorrespondenceKind::Unresolved, old_cursor, left, new_cursor, right);
                append(spans, CorrespondenceKind::Equal, left, old_next, right, new_next);
                old_cursor = old_next;
                new_cursor = new_next;
                pos = new_next;
                anchors += 1;
                rolling = None;
                continue;
            }
        }
        if pos + WINDOW == new_end || !work.spend(canceled)? { break; }
        rolling = Some(hash.wrapping_sub(u64::from(b[pos]).wrapping_mul(LEADING))
            .wrapping_mul(BASE).wrapping_add(u64::from(b[pos + WINDOW])));
        pos += 1;
    }
    append(spans, CorrespondenceKind::Unresolved, old_cursor, old_end, new_cursor, new_end);
    Ok(())
}
