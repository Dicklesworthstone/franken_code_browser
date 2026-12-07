#![forbid(unsafe_code)]

//! Resumable repository search and reusable captured-source indexes for desks.
//! Each step uses the existing engine's one-file worker slice. It is NOT a
//! fixed-duration UI callback. Progress/page operations never advance work.
//! Generation + expected step protect retries from accidentally scanning again.
//! A canceled replacement preserves accepted results/indexes and imported panes.

use super::*;
use crate::host::atlas_search::{AtlasIndexOptions, AtlasIndexBuildProgress, AtlasSearchProgress,
    AtlasSearchScope, AtlasStructureOptions, AtlasIndexedStructureOptions};

/// Query and index preparation are distinct lifecycles. All new work uses the
/// engine's common strictly increasing generation sequence. A build may coexist
/// with a query on the old index; publication invalidates only an old-index
/// pending query, not accepted rows or captures already imported into a desk.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RepositoryWorkState {
    pub accepted_query: Option<u64>,
    pub pending_query: Option<u64>,
    pub accepted_index: Option<u64>,
    pub pending_index: Option<u64>,
}
impl RepositoryWorkState {
    pub const fn has_pending(self) -> bool { self.pending_query.is_some() || self.pending_index.is_some() }
}

impl DeskRepository {
    /// Inert identity inspection, including after a failed operation. This does
    /// not validate a root grant or establish coverage; operational APIs do both.
    pub fn work_state(&self) -> RepositoryWorkState {
        RepositoryWorkState { accepted_query: self.search.accepted_generation(),
            pending_query: self.search.pending_generation(), accepted_index: self.search.index_generation(),
            pending_index: self.search.pending_index_generation() }
    }
    pub fn query_progress(&self, generation: u64) -> Result<AtlasSearchProgress, DeskRepositoryError> {
        Ok(self.search.progress(&self.atlas, generation)?)
    }
    pub fn begin_query(&mut self, generation: u64, needle: &str, options: AtlasSearchOptions,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskRepositoryError> {
        Ok(self.search.begin(&self.atlas, generation, needle, options, canceled)?)
    }

    /// Admit literal decoded-text search within an immutable path/type/visible
    /// scope. The scope also carries the explicit text case policy. Admission
    /// reads no source; the existing step/page/hit operations retain exact bytes.
    pub fn begin_query_scoped(&mut self, generation: u64, needle: &str,
        scope: AtlasSearchScope, options: AtlasSearchOptions,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskRepositoryError> {
        Ok(self.search.begin_scoped(&self.atlas, generation, needle, scope, options, canceled)?)
    }

    /// Count all admitted literal occurrences after retained rows fill.
    /// max_matches may be zero for count-only work. Complete counting and row
    /// truncation are separate receipt fields; source/file limits still apply.
    pub fn begin_counted_query_scoped(&mut self, generation: u64, needle: &str,
        scope: AtlasSearchScope, options: AtlasSearchOptions,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskRepositoryError> {
        Ok(self.search.begin_counted_scoped(&self.atlas, generation, needle, scope, options, canceled)?)
    }

    /// Explicit case-sensitive Regex over the frozen repository scope. Every
    /// complete capture contributes its full count independently of retained
    /// rows; the shared engine owns syntax, UTF-8/UTF-16 mapping and work limits.
    pub fn begin_regex_scoped(&mut self, generation: u64, pattern: &str,
        scope: AtlasSearchScope, options: AtlasSearchOptions, max_transitions: u64,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskRepositoryError> {
        Ok(self.search.begin_regex_scoped(&self.atlas, generation, pattern,
            scope, options, max_transitions, canceled)?)
    }

    /// Obtain a later window from the initial counted live query's exact
    /// matching captures. Literal, expression and Regex semantics stay pinned;
    /// no source is reopened, even after files change or move. The displayed
    /// generation is retained until the caller accepts its replacement.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_live_query_window(&mut self, generation: u64, source_generation: u64,
        accepted_generation: u64, result_offset: u64, max_matches: usize,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskRepositoryError> {
        Ok(self.search.begin_live_result_window(&self.atlas, generation, source_generation,
            accepted_generation, result_offset, max_matches, canceled)?)
    }

    /// Explicit bounded expression syntax: phrases, required/excluded terms,
    /// and path/language filters. All content predicates use the same complete
    /// capture before a primary occurrence becomes a hit. Source-read bytes and
    /// predicate-scan bytes have independent allowances; literals stay literal.
    pub fn begin_expression_scoped(&mut self, generation: u64, expression: &str,
        scope: AtlasSearchScope, options: AtlasSearchOptions, max_scan_bytes: u64,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskRepositoryError> {
        Ok(self.search.begin_expression_scoped(&self.atlas, generation, expression,
            scope, options, max_scan_bytes, canceled)?)
    }

    /// Count primary occurrences after the expression's same-capture predicates
    /// succeed, including with zero retained rows. Predicates never multiply
    /// occurrence counts or turn budget-limited verification into absence.
    pub fn begin_expression_counted_scoped(&mut self, generation: u64, expression: &str,
        scope: AtlasSearchScope, options: AtlasSearchOptions, max_scan_bytes: u64,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskRepositoryError> {
        Ok(self.search.begin_expression_counted_scoped(&self.atlas, generation, expression,
            scope, options, max_scan_bytes, canceled)?)
    }
    /// Admit declaration-name, Markdown-heading or whole-token occurrence
    /// navigation through the same frozen catalog and retained-hit lifecycle.
    /// The scope is captured before any source/file quota; it never adds a root
    /// grant. Begin reads no source payload. step_query(), page() and open_hit()
    /// operate on these results exactly as they do on literal-text results.
    pub fn begin_structure(&mut self, generation: u64, needle: &str,
        scope: AtlasSearchScope, options: AtlasStructureOptions,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskRepositoryError> {
        Ok(self.search.begin_structure(&self.atlas, generation, needle, scope, options, canceled)?)
    }

    /// Run the shared extractors over the explicitly prepared capture set.
    /// Gram coverage never filters structural candidates. Source revisions and
    /// original byte ranges come from the captures, not the new query number;
    /// importing a hit keeps those bytes alive after index clear or detachment.
    pub fn begin_indexed_structure(&mut self, generation: u64, index_generation: u64,
        needle: &str, scope: AtlasSearchScope, options: AtlasIndexedStructureOptions,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskRepositoryError> {
        Ok(self.search.begin_indexed_structure(&self.atlas, generation, index_generation,
            needle, scope, options, canceled)?)
    }

    /// Advance one file only when the caller observed the current step count.
    /// A delayed duplicate fails without retiring/advancing the current query.
    /// An already terminal generation is inspectable even after another work
    /// generation has started, and terminal inspection performs no verification.
    pub fn step_query(&mut self, generation: u64, expected_step: u64,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskRepositoryError> {
        check(&mut canceled)?;
        let progress = self.query_progress(generation)?;
        if expected_step != progress.step_count { return Err(DeskRepositoryError::StaleStep); }
        if !progress.is_running() { return self.page(generation, 0, 64, canceled); }
        Ok(self.search.step(&self.atlas, generation, canceled)?)
    }
    /// Explicit user cancellation is not a failed search result or an empty
    /// replacement. Require the exact pending generation so stale Cancel events
    /// cannot discard a newer request. No fallible work follows cancellation.
    pub fn cancel_query(&mut self, generation: u64, mut canceled: impl FnMut() -> bool)
        -> Result<RepositoryWorkState, DeskRepositoryError> {
        self.atlas.validate_active()?; check(&mut canceled)?;
        if self.search.pending_generation() != Some(generation) { return Err(AtlasSearchError::StaleQuery.into()); }
        self.search.cancel_pending();
        Ok(self.work_state())
    }
    /// Explicitly prepare captured membership and trigram segments, not live
    /// refresh or a persisted index. Queries against it use the indexed capture
    /// generation even if the working tree later changes or disappears.
    pub fn begin_index(&mut self, generation: u64, options: AtlasIndexOptions,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskRepositoryError> {
        Ok(self.search.begin_index(&self.atlas, generation, options, canceled)?)
    }
    pub fn index_progress(&self, generation: u64) -> Result<AtlasIndexBuildProgress, DeskRepositoryError> {
        Ok(self.search.index_build_progress(&self.atlas, generation)?)
    }
    pub fn index_info(&mut self, generation: u64, canceled: impl FnMut() -> bool)
        -> Result<HostResponse, DeskRepositoryError> {
        Ok(self.search.index_build_info(&self.atlas, generation, canceled)?)
    }
    pub fn step_index(&mut self, generation: u64, expected_step: u64,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskRepositoryError> {
        check(&mut canceled)?;
        if self.index_progress(generation)?.steps != expected_step { return Err(DeskRepositoryError::StaleStep); }
        Ok(self.search.step_index(&self.atlas, generation, canceled)?)
    }
    pub fn cancel_index(&mut self, generation: u64, mut canceled: impl FnMut() -> bool)
        -> Result<RepositoryWorkState, DeskRepositoryError> {
        self.atlas.validate_active()?; check(&mut canceled)?;
        if self.search.pending_index_generation() != Some(generation) { return Err(AtlasSearchError::StaleIndex.into()); }
        self.search.cancel_index_build();
        Ok(self.work_state())
    }
    pub fn clear_index(&mut self, generation: u64, canceled: impl FnMut() -> bool)
        -> Result<HostResponse, DeskRepositoryError> {
        Ok(self.search.clear_index(&self.atlas, generation, canceled)?)
    }
    pub fn begin_indexed_query(&mut self, generation: u64, index_generation: u64, needle: &str,
        max_matches: usize, max_scan_bytes: u64, canceled: impl FnMut() -> bool)
        -> Result<HostResponse, DeskRepositoryError> {
        Ok(self.search.begin_indexed(&self.atlas, generation, index_generation, needle,
            max_matches, max_scan_bytes, canceled)?)
    }

    /// Search the selected members of an explicitly prepared capture set.
    /// Scope and case policy are frozen before verification; incompatible
    /// gram semantics use the shared engine's exact captured-source fallback.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_indexed_query_scoped(&mut self, generation: u64, index_generation: u64,
        needle: &str, scope: AtlasSearchScope, max_matches: usize, max_scan_bytes: u64,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskRepositoryError> {
        Ok(self.search.begin_indexed_scoped(&self.atlas, generation, index_generation,
            needle, scope, max_matches, max_scan_bytes, canceled)?)
    }

    /// Count beyond the retained-row allowance over the frozen captures, with
    /// no live-source I/O. Zero rows is valid; unavailable/pending membership
    /// and exhausted verification bytes keep count completeness explicit.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_indexed_query_counted_scoped(&mut self, generation: u64, index_generation: u64,
        needle: &str, scope: AtlasSearchScope, max_matches: usize, max_scan_bytes: u64,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskRepositoryError> {
        Ok(self.search.begin_indexed_counted_scoped(&self.atlas, generation, index_generation,
            needle, scope, max_matches, max_scan_bytes, canceled)?)
    }

    /// Retain a later occurrence window over the same explicitly prepared
    /// captures. result_offset skips matches, not stored page rows; skipped
    /// matches spend verification work but no hit/source-witness capacity.
    /// Expression predicates qualify each complete capture before its primary
    /// occurrences enter the offset or count. Literal text is never parsed.
    ///
    /// Each window needs a fresh query generation and the intended index,
    /// scope, case policy and query. The normal step/page/open_hit lifecycle
    /// applies, with no live-source reads. Page receipts separate result_offset,
    /// skipped_matches, next_match_offset and total/count completeness; a null
    /// next offset does not establish absence after a verification limit.
    /// Canceled or failed replacements preserve the accepted window, and an
    /// imported source survives later windows, index replacement or detachment.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_indexed_window_scoped(&mut self, generation: u64, index_generation: u64,
        text: &str, scope: AtlasSearchScope, expression: bool, count_all_matches: bool,
        result_offset: u64, max_matches: usize, max_scan_bytes: u64,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskRepositoryError> {
        Ok(self.search.begin_indexed_window_scoped(&self.atlas, generation, index_generation,
            text, scope, expression, count_all_matches, result_offset, max_matches,
            max_scan_bytes, canceled)?)
    }

    /// Evaluate the shared expression parser/verifier against the named index's
    /// captures. A hit's source revision comes from its capture, not this query
    /// generation; subsequent desk activation never reopens the live path.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_indexed_expression_scoped(&mut self, generation: u64, index_generation: u64,
        expression: &str, scope: AtlasSearchScope, max_matches: usize, max_scan_bytes: u64,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskRepositoryError> {
        Ok(self.search.begin_indexed_expression_scoped(&self.atlas, generation, index_generation,
            expression, scope, max_matches, max_scan_bytes, canceled)?)
    }

    /// Count verified primary occurrences across captured expression matches,
    /// retaining only max_matches rows (possibly none). Uses the same common
    /// generation lane and cancellation/publication rules as all desk queries.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_indexed_expression_counted_scoped(&mut self, generation: u64, index_generation: u64,
        expression: &str, scope: AtlasSearchScope, max_matches: usize, max_scan_bytes: u64,
        canceled: impl FnMut() -> bool) -> Result<HostResponse, DeskRepositoryError> {
        Ok(self.search.begin_indexed_expression_counted_scoped(&self.atlas, generation, index_generation,
            expression, scope, max_matches, max_scan_bytes, canceled)?)
    }
    pub fn search_indexed(&mut self, generation: u64, index_generation: u64, needle: &str,
        max_matches: usize, max_scan_bytes: u64, canceled: impl FnMut() -> bool)
        -> Result<HostResponse, DeskRepositoryError> {
        Ok(self.search.search_indexed(&self.atlas, generation, index_generation, needle,
            max_matches, max_scan_bytes, canceled)?)
    }
}

impl DeskSession {
    /// Bounded reconciliation response. The repository owner identifies these
    /// generations; the desk revision identifies panes. Neither one grants new
    /// source access. Cancellation receipts can call this with an uncanceled
    /// encoder after the typed cancellation was already accepted.
    pub fn repository_work_response(&mut self, repo: &DeskRepository, mut canceled: impl FnMut() -> bool)
        -> Result<HostResponse, DeskRepositoryError> {
        repo.atlas.validate_active()?; check(&mut canceled)?;
        let state = repo.work_state();
        let mut out = self.output("repo-work")?;
        out.literal(",\"repository_owner\":").map_err(DeskSessionError::from)?;
        out.integer(repo.owner().get()).map_err(DeskSessionError::from)?;
        for (key, value) in [("repository_query_generation", state.accepted_query),
            ("repository_pending_query_generation", state.pending_query),
            ("repository_index_generation", state.accepted_index),
            ("repository_pending_index_generation", state.pending_index)] {
            out.literal(",").map_err(DeskSessionError::from)?;
            out.quoted(key).map_err(DeskSessionError::from)?;
            out.literal(":").map_err(DeskSessionError::from)?;
            super::super::optional(&mut out, value).map_err(DeskSessionError::from)?;
        }
        out.literal(",\"work_pending\":").map_err(DeskSessionError::from)?;
        out.boolean(state.has_pending()).map_err(DeskSessionError::from)?;
        out.literal(",\"source_reopened\":false,\"index_persistence\":\"memory-only\"}\n")
            .map_err(DeskSessionError::from)?;
        Ok(self.finish(out, EXIT_OK, &mut canceled)?)
    }
}
