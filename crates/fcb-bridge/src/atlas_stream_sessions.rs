#![forbid(unsafe_code)]

//! Streaming search dispatch over the existing atlas cell. The application
//! service owns matching, retained witnesses and query identities. No borrowed
//! job survives a call and no registry lock is held during source work.

use fcb_app::host::atlas_stream_search::AtlasStreamSearchOptions;
use super::*;

pub(crate) enum StreamCommand<'a> {
    Search { needle: &'a str, options: AtlasStreamSearchOptions },
    SearchScoped { needle: &'a str, options: AtlasStreamSearchOptions, scope: &'a AtlasSearchScope },
    Page { generation: u64, start: usize, count: usize },
    Hit { generation: u64, position: usize },
    Clear,
}

enum ProgressMode<'a> {
    Literal { needle: &'a str, count_all_matches: bool },
    Occurrences { needle: &'a str, count_all_matches: bool },
    Expression { expression: &'a str },
    RawBytes { needle: &'a [u8], count_all_matches: bool },
    Regex { pattern: &'a str, count_all_matches: bool, max_regex_work: u64 },
}

impl AtlasSessions {
    /// Synchronous progress holds this session's permit until the entered call
    /// drains. Other sessions and nonblocking cancellation/close remain usable.
    pub(crate) fn execute_stream_with_progress(&self, handle: u64, needle: &str,
        options: AtlasStreamSearchOptions, canceled: impl FnMut() -> bool,
        stopped: impl FnMut() -> bool, progress: impl FnMut(&HostResponse))
        -> Result<HostResponse, AccessError> {
        self.execute_stream_scoped_with_progress(handle, needle, options, &AtlasSearchScope::all(),
            canceled, stopped, progress)
    }

    pub(crate) fn execute_stream_scoped_with_progress(&self, handle: u64, needle: &str,
        options: AtlasStreamSearchOptions, scope: &AtlasSearchScope, canceled: impl FnMut() -> bool,
        stopped: impl FnMut() -> bool, progress: impl FnMut(&HostResponse))
        -> Result<HostResponse, AccessError> {
        self.execute_stream_progress_inner(handle, options, scope, canceled, stopped, progress,
            ProgressMode::Literal { needle, count_all_matches: false }, 0)
    }

    pub(crate) fn execute_stream_scoped_counted_with_progress(&self, handle: u64, needle: &str,
        options: AtlasStreamSearchOptions, scope: &AtlasSearchScope, canceled: impl FnMut() -> bool,
        stopped: impl FnMut() -> bool, progress: impl FnMut(&HostResponse))
        -> Result<HostResponse, AccessError> {
        self.execute_stream_progress_inner(handle, options, scope, canceled, stopped, progress,
            ProgressMode::Literal { needle, count_all_matches: true }, 0)
    }

    /// The scope carries the immutable case policy. The host chooses the shared
    /// exact/lowercase engine; this layer only preserves lifecycle and counting.
    pub(crate) fn execute_stream_scoped_matching_with_progress(&self, handle: u64, needle: &str,
        options: AtlasStreamSearchOptions, scope: &AtlasSearchScope, count_all_matches: bool,
        canceled: impl FnMut() -> bool, stopped: impl FnMut() -> bool,
        progress: impl FnMut(&HostResponse)) -> Result<HostResponse, AccessError> {
        self.execute_stream_progress_inner(handle, options, scope, canceled, stopped, progress,
            ProgressMode::Literal { needle, count_all_matches }, 0)
    }

    pub(crate) fn execute_stream_scoped_occurrences_with_progress(&self, handle: u64, needle: &str,
        options: AtlasStreamSearchOptions, scope: &AtlasSearchScope, count_all_matches: bool,
        canceled: impl FnMut() -> bool, stopped: impl FnMut() -> bool,
        progress: impl FnMut(&HostResponse)) -> Result<HostResponse, AccessError> {
        self.execute_stream_progress_inner(handle, options, scope, canceled, stopped, progress,
            ProgressMode::Occurrences { needle, count_all_matches }, 0)
    }

    pub(crate) fn execute_stream_scoped_page_with_progress(&self, handle: u64, needle: &str,
        options: AtlasStreamSearchOptions, scope: &AtlasSearchScope, start_after: u64,
        count_all_matches: bool, occurrences: bool, canceled: impl FnMut() -> bool,
        stopped: impl FnMut() -> bool, progress: impl FnMut(&HostResponse))
        -> Result<HostResponse, AccessError> {
        let mode = if occurrences { ProgressMode::Occurrences { needle, count_all_matches } }
            else { ProgressMode::Literal { needle, count_all_matches } };
        self.execute_stream_progress_inner(handle, options, scope, canceled, stopped, progress,
            mode, start_after)
    }

    /// Byte matching uses the same owned generation and progress lifetime as
    /// text, without interpreting the borrowed needle as a foreign string.
    pub(crate) fn execute_stream_scoped_raw_page_with_progress(&self, handle: u64, needle: &[u8],
        options: AtlasStreamSearchOptions, scope: &AtlasSearchScope, start_after: u64,
        count_all_matches: bool, canceled: impl FnMut() -> bool, stopped: impl FnMut() -> bool,
        progress: impl FnMut(&HostResponse)) -> Result<HostResponse, AccessError> {
        self.execute_stream_progress_inner(handle, options, scope, canceled, stopped, progress,
            ProgressMode::RawBytes { needle, count_all_matches }, start_after)
    }

    /// The host parses and evaluates every expression predicate over the same
    /// observed stream. No expression syntax is interpreted by this registry.
    pub(crate) fn execute_stream_scoped_expression_with_progress(&self, handle: u64, expression: &str,
        options: AtlasStreamSearchOptions, scope: &AtlasSearchScope,
        canceled: impl FnMut() -> bool, stopped: impl FnMut() -> bool,
        progress: impl FnMut(&HostResponse)) -> Result<HostResponse, AccessError> {
        self.execute_stream_scoped_expression_page_with_progress(handle, expression, options, scope, 0,
            canceled, stopped, progress)
    }

    /// Compile once, then share one matcher-work allowance across the frozen
    /// source membership. The host retains each match's original byte witness.
    pub(crate) fn execute_stream_scoped_regex_page_with_progress(&self, handle: u64, pattern: &str,
        options: AtlasStreamSearchOptions, scope: &AtlasSearchScope, start_after: u64,
        count_all_matches: bool, max_regex_work: u64, canceled: impl FnMut() -> bool,
        stopped: impl FnMut() -> bool, progress: impl FnMut(&HostResponse))
        -> Result<HostResponse, AccessError> {
        self.execute_stream_progress_inner(handle, options, scope, canceled, stopped, progress,
            ProgressMode::Regex { pattern, count_all_matches, max_regex_work }, start_after)
    }

    pub(crate) fn execute_stream_scoped_expression_page_with_progress(&self, handle: u64, expression: &str,
        options: AtlasStreamSearchOptions, scope: &AtlasSearchScope, start_after: u64,
        canceled: impl FnMut() -> bool, stopped: impl FnMut() -> bool,
        progress: impl FnMut(&HostResponse)) -> Result<HostResponse, AccessError> {
        self.execute_stream_progress_inner(handle, options, scope, canceled, stopped, progress,
            ProgressMode::Expression { expression }, start_after)
    }

    fn execute_stream_progress_inner(&self, handle: u64,
        options: AtlasStreamSearchOptions, scope: &AtlasSearchScope, mut canceled: impl FnMut() -> bool,
        stopped: impl FnMut() -> bool, mut progress: impl FnMut(&HostResponse), mode: ProgressMode<'_>,
        start_after: u64)
        -> Result<HostResponse, AccessError> {
        let cell = self.get(handle)?;
        let epoch = cell.epoch.load(Ordering::Acquire);
        let mut state = lock(&cell.state)?;
        cell.validate(epoch)?;
        let session = state.as_mut().ok_or(AccessError::NotOpen)?;
        session.synchronize(epoch);
        let result = {
            let mut guarded_canceled = || cell.validate(epoch).is_err() || canceled();
            let mut guarded_progress = |response: &HostResponse| {
                if cell.validate(epoch).is_ok() { progress(response); }
            };
            match mode {
                ProgressMode::Expression { expression } =>
                    session.stream.search_scoped_expression_page_with_progress(&session.atlas, expression, options, scope.clone(),
                        start_after, &mut guarded_canceled, stopped, &mut guarded_progress),
                ProgressMode::Occurrences { needle, count_all_matches } =>
                    session.stream.search_scoped_page_with_progress(&session.atlas, needle, options, scope.clone(),
                        start_after, count_all_matches, true, &mut guarded_canceled, stopped, &mut guarded_progress),
                ProgressMode::Literal { needle, count_all_matches } =>
                    session.stream.search_scoped_page_with_progress(&session.atlas, needle, options, scope.clone(),
                        start_after, count_all_matches, false, &mut guarded_canceled, stopped, &mut guarded_progress),
                ProgressMode::RawBytes { needle, count_all_matches } =>
                    session.stream.search_scoped_raw_page_with_progress(&session.atlas, needle, options, scope.clone(),
                        start_after, count_all_matches, &mut guarded_canceled, stopped, &mut guarded_progress),
                ProgressMode::Regex { pattern, count_all_matches, max_regex_work } =>
                    session.stream.search_scoped_regex_page_with_progress(&session.atlas, pattern, options, scope.clone(),
                        start_after, count_all_matches, max_regex_work, &mut guarded_canceled, stopped, &mut guarded_progress),
            }
        };
        if let Err(error) = cell.validate(epoch) {
            session.cancel_work();
            return Err(error);
        }
        if canceled() { return Err(AccessError::Canceled); }
        result.map_err(AccessError::from)
    }

    /// Borrow this accepted stream provider under both owners' cancellation
    /// epochs. The caller may import its leased excerpt, but never a pathname.
    pub(crate) fn with_retained_stream<T, E: From<AccessError>>(&self, handle: u64,
        work: impl FnOnce(&mut fcb_app::host::atlas_stream_search::RetainedAtlasStreamSearch,
            &AtlasSession, &mut dyn FnMut() -> bool) -> Result<T, E>,
        mut canceled: impl FnMut() -> bool) -> Result<T, E> {
        let cell = self.get(handle)?;
        let epoch = cell.epoch.load(Ordering::Acquire);
        let mut state = lock(&cell.state)?;
        cell.validate(epoch)?;
        if canceled() { return Err(AccessError::Canceled.into()); }
        let session = state.as_mut().ok_or(AccessError::NotOpen)?;
        session.synchronize(epoch);
        let result = work(&mut session.stream, &session.atlas,
            &mut || cell.validate(epoch).is_err() || canceled());
        if let Err(error) = cell.validate(epoch) {
            session.cancel_work();
            return Err(error.into());
        }
        if canceled() { return Err(AccessError::Canceled.into()); }
        result
    }

    pub(crate) fn execute_stream(&self, handle: u64, command: StreamCommand<'_>,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        let cell = self.get(handle)?;
        let epoch = cell.epoch.load(Ordering::Acquire);
        let mut state = lock(&cell.state)?;
        cell.validate(epoch)?;
        let session = state.as_mut().ok_or(AccessError::NotOpen)?;
        session.synchronize(epoch);
        let mut stop = || cell.validate(epoch).is_err() || canceled();
        let result = match command {
            StreamCommand::Search { needle, options } =>
                session.stream.search(&session.atlas, needle, options, &mut stop),
            StreamCommand::SearchScoped { needle, options, scope } =>
                session.stream.search_scoped(&session.atlas, needle, options, scope.clone(), &mut stop),
            StreamCommand::Page { generation, start, count } =>
                session.stream.page(&session.atlas, generation, start, count),
            StreamCommand::Hit { generation, position } =>
                session.stream.hit(&session.atlas, generation, position),
            StreamCommand::Clear => session.stream.clear(&session.atlas),
        };
        // A late cancel/close suppresses delivery. It cannot undo a completed
        // replacement; callers must reconcile or revoke old result actions
        // after an uncertain reply. The cell permit outlives the entered work.
        if let Err(error) = cell.validate(epoch) {
            session.cancel_work();
            return Err(error);
        }
        if canceled() { return Err(AccessError::Canceled); }
        result.map_err(AccessError::from)
    }
}

#[cfg(all(test, unix))]
#[path = "atlas_stream_sessions_tests.rs"]
mod tests;
