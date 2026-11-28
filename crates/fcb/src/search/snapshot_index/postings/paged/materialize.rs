#![forbid(unsafe_code)]

//! Verified FCBD input for the existing content-reuse refresh engine. The
//! original page owner and its trusted metadata remain unchanged. A candidate
//! forward index is published only after every pair and row count is checked.

use super::*;

impl<R: Read + Seek> PagedPostings<R> {
    /// Materialize complete original-byte segments for bounded worker-side
    /// refresh. This reads/verifies every posting page, not any source member.
    /// The returned index preserves source digests and encoding qualifications;
    /// legacy unqualified rows are never upgraded during this conversion.
    ///
    /// `max_page_bytes` admits the COMPLETE posting payload, including cached
    /// pages, before page I/O. It bounds verification work, not measured disk
    /// reads or manifest bytes; actual I/O remains in `io_stats()`. The allowance
    /// cannot exceed `MAX_PAGED_POSTINGS_BYTES`. Memory admission separately
    /// covers the retained rows and grams while this page owner is still live.
    ///
    /// Failure or cancellation publishes no partial segments and releases the
    /// candidate reservation. Verified cached pages may remain reusable. A page
    /// integrity/read failure or inconsistent row cardinality latches the index
    /// error, so another query cannot reuse evidence known to be malformed.
    pub fn materialize_segments(&mut self, max_page_bytes: u64, budget: &ResourceBudget,
        allocation: ResourceAllocationId, canceled: impl FnMut() -> bool)
        -> Result<SnapshotIndex, PagedPostingError> {
        let result = self.materialize_verified(max_page_bytes, budget, allocation, canceled);
        if let Err(error @ PagedPostingError::Index(SnapshotIndexError::Format)) = &result {
            self.failed = Some(*error);
        }
        result
    }

    fn materialize_verified(&mut self, max_page_bytes: u64, budget: &ResourceBudget,
        allocation: ResourceAllocationId, mut canceled: impl FnMut() -> bool)
        -> Result<SnapshotIndex, PagedPostingError> {
        if canceled() { return Err(SnapshotIndexError::Canceled.into()); }
        if let Some(error) = self.failed { return Err(error); }
        // Open already checked each page count and the canonical total. Use
        // checked arithmetic again at this independent work-admission boundary.
        let page_bytes = self.total.checked_mul(8).and_then(|n| u64::try_from(n).ok())
            .ok_or(SnapshotIndexError::Limits)?;
        if max_page_bytes > MAX_PAGED_POSTINGS_BYTES as u64 || page_bytes > max_page_bytes {
            return Err(SnapshotIndexError::Limits.into());
        }
        let lease = reserve_charge(self.owner, self.rows.len(), self.total, budget, allocation)?;
        let mut rows = reserve(self.rows.len())?;
        let mut grams = reserve(self.total)?;
        let mut start = 0usize;
        for old in &self.rows {
            if canceled() { return Err(SnapshotIndexError::Canceled.into()); }
            let end = start.checked_add(old.count).ok_or(SnapshotIndexError::Limits)?;
            if end > self.total { return Err(SnapshotIndexError::Format.into()); }
            // The candidate's count is the number actually written. The pinned
            // original row retains the expected count, avoiding another array.
            rows.push(Row { coverage: old.coverage, length: old.length, digest: old.digest,
                start, count: 0 });
            start = end;
        }
        if start != self.total { return Err(SnapshotIndexError::Format.into()); }
        while grams.len() < self.total {
            if canceled() { return Err(SnapshotIndexError::Canceled.into()); }
            grams.resize((grams.len() + 4096).min(self.total), 0);
        }
        for position in 0..self.total {
            // The existing page source verifies digest, sorting, row bounds,
            // fences and coverage before lending any pair. It also checks
            // cancellation on every access and retains its normal I/O counters.
            let mut loads = 1;
            let pair = self.pair(position, &mut loads, &mut canceled)?
                .ok_or(SnapshotIndexError::Format)?;
            let file = ordinal(pair);
            let row = rows.get_mut(file).ok_or(SnapshotIndexError::Format)?;
            if row.count >= self.rows[file].count { return Err(SnapshotIndexError::Format.into()); }
            let slot = row.start + row.count;
            let gram = (pair >> 32) as u32;
            if row.count != 0 && grams[slot - 1] >= gram { return Err(SnapshotIndexError::Format.into()); }
            grams[slot] = gram;
            row.count += 1;
        }
        if rows.iter().zip(&self.rows).any(|(row, old)| row.count != old.count) {
            return Err(SnapshotIndexError::Format.into());
        }
        if canceled() { return Err(SnapshotIndexError::Canceled.into()); }
        Ok(SnapshotIndex { owner: self.owner, archive: self.archive, rows, grams,
            stats: self.stats, _lease: lease })
    }
}
