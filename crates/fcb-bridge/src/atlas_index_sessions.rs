#![forbid(unsafe_code)]

//! Dispatch only. Index preparation and queries share the registered atlas,
//! cancellation epoch, resource owner and captured-reader activation route.
use fcb_app::host::atlas_search::{AtlasIndexOptions, AtlasIndexedStructureOptions, AtlasResultWindow};
use super::*;

pub(crate) enum IndexCommand<'a> {
    Prepare { generation: u64, options: AtlasIndexOptions },
    PrepareBegin { generation: u64, options: AtlasIndexOptions },
    PrepareScoped { generation: u64, scope: &'a AtlasSearchScope, options: AtlasIndexOptions },
    PrepareBeginScoped { generation: u64, scope: &'a AtlasSearchScope, options: AtlasIndexOptions },
    PrepareStep { generation: u64 },
    PrepareProgress { generation: u64 },
    Info,
    Query { generation: u64, index_generation: u64, needle: &'a str, max_matches: usize, max_scan_bytes: u64 },
    Begin { generation: u64, index_generation: u64, needle: &'a str, max_matches: usize, max_scan_bytes: u64 },
    QueryScoped { generation: u64, index_generation: u64, needle: &'a str, scope: &'a AtlasSearchScope,
        max_matches: usize, max_scan_bytes: u64 },
    BeginScoped { generation: u64, index_generation: u64, needle: &'a str, scope: &'a AtlasSearchScope,
        max_matches: usize, max_scan_bytes: u64 },
    BeginExpression { generation: u64, index_generation: u64, expression: &'a str,
        scope: &'a AtlasSearchScope, max_matches: usize, max_scan_bytes: u64 },
    QueryCountedScoped { generation: u64, index_generation: u64, needle: &'a str,
        scope: &'a AtlasSearchScope, max_matches: usize, max_scan_bytes: u64 },
    BeginCounted { generation: u64, index_generation: u64, needle: &'a str,
        scope: &'a AtlasSearchScope, max_matches: usize, max_scan_bytes: u64 },
    BeginCountedExpression { generation: u64, index_generation: u64, expression: &'a str,
        scope: &'a AtlasSearchScope, max_matches: usize, max_scan_bytes: u64 },
    BeginWindow { generation: u64, index_generation: u64, text: &'a str,
        scope: &'a AtlasSearchScope, expression: bool, count_all_matches: bool,
        result_offset: u64, max_matches: usize, max_scan_bytes: u64 },
    BeginRegex { generation: u64, index_generation: u64, pattern: &'a str,
        scope: &'a AtlasSearchScope, result_offset: u64, max_matches: usize,
        max_scan_bytes: u64, max_transitions: u64 },
    BeginStructure { generation: u64, index_generation: u64, needle: &'a str,
        scope: &'a AtlasSearchScope, options: AtlasIndexedStructureOptions },
    BeginStructureWindow { generation: u64, index_generation: u64, needle: &'a str,
        scope: &'a AtlasSearchScope, options: AtlasIndexedStructureOptions, window: AtlasResultWindow },
    Clear { generation: u64 },
}
impl AtlasSessions {
    pub(crate) fn execute_index(&self, handle: u64, command: IndexCommand<'_>,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        let cell = self.get(handle)?;
        let epoch = cell.epoch.load(Ordering::Acquire);
        let mut state = lock(&cell.state)?;
        cell.validate(epoch)?;
        let session = state.as_mut().ok_or(AccessError::NotOpen)?;
        session.synchronize(epoch);
        let mut stop = || cell.validate(epoch).is_err() || canceled();
        let result = match command {
            IndexCommand::Prepare { generation, options } => session.search.prepare_index(&session.atlas, generation, options, &mut stop),
            IndexCommand::PrepareBegin { generation, options } => session.search.begin_index(&session.atlas, generation, options, &mut stop),
            IndexCommand::PrepareScoped { generation, scope, options } =>
                session.search.prepare_index_scoped(&session.atlas, generation, scope.clone(), options, &mut stop),
            IndexCommand::PrepareBeginScoped { generation, scope, options } =>
                session.search.begin_index_scoped(&session.atlas, generation, scope.clone(), options, &mut stop),
            IndexCommand::PrepareStep { generation } => session.search.step_index(&session.atlas, generation, &mut stop),
            IndexCommand::PrepareProgress { generation } => session.search.index_build_info(&session.atlas, generation, &mut stop),
            IndexCommand::Info => session.search.index_info(&session.atlas, &mut stop),
            IndexCommand::Query { generation, index_generation, needle, max_matches, max_scan_bytes } =>
                session.search.search_indexed(&session.atlas, generation, index_generation, needle, max_matches, max_scan_bytes, &mut stop),
            IndexCommand::Begin { generation, index_generation, needle, max_matches, max_scan_bytes } =>
                session.search.begin_indexed(&session.atlas, generation, index_generation, needle, max_matches, max_scan_bytes, &mut stop),
            IndexCommand::QueryScoped { generation, index_generation, needle, scope, max_matches, max_scan_bytes } =>
                session.search.search_indexed_scoped(&session.atlas, generation, index_generation, needle, scope.clone(), max_matches, max_scan_bytes, &mut stop),
            IndexCommand::BeginScoped { generation, index_generation, needle, scope, max_matches, max_scan_bytes } =>
                session.search.begin_indexed_scoped(&session.atlas, generation, index_generation, needle, scope.clone(), max_matches, max_scan_bytes, &mut stop),
            IndexCommand::BeginExpression { generation, index_generation, expression, scope, max_matches, max_scan_bytes } =>
                session.search.begin_indexed_expression_scoped(&session.atlas, generation, index_generation,
                    expression, scope.clone(), max_matches, max_scan_bytes, &mut stop),
            IndexCommand::QueryCountedScoped { generation, index_generation, needle, scope, max_matches, max_scan_bytes } =>
                session.search.search_indexed_counted_scoped(&session.atlas, generation, index_generation,
                    needle, scope.clone(), max_matches, max_scan_bytes, &mut stop),
            IndexCommand::BeginCounted { generation, index_generation, needle, scope, max_matches, max_scan_bytes } =>
                session.search.begin_indexed_counted_scoped(&session.atlas, generation, index_generation,
                    needle, scope.clone(), max_matches, max_scan_bytes, &mut stop),
            IndexCommand::BeginCountedExpression { generation, index_generation, expression, scope, max_matches, max_scan_bytes } =>
                session.search.begin_indexed_expression_counted_scoped(&session.atlas, generation, index_generation,
                    expression, scope.clone(), max_matches, max_scan_bytes, &mut stop),
            IndexCommand::BeginWindow { generation, index_generation, text, scope, expression,
                count_all_matches, result_offset, max_matches, max_scan_bytes } =>
                session.search.begin_indexed_window_scoped(&session.atlas, generation, index_generation,
                    text, scope.clone(), expression, count_all_matches, result_offset,
                    max_matches, max_scan_bytes, &mut stop),
            IndexCommand::BeginRegex { generation, index_generation, pattern, scope,
                result_offset, max_matches, max_scan_bytes, max_transitions } =>
                session.search.begin_indexed_regex_scoped(&session.atlas, generation, index_generation,
                    pattern, scope.clone(), result_offset, max_matches, max_scan_bytes,
                    max_transitions, &mut stop),
            IndexCommand::BeginStructure { generation, index_generation, needle, scope, options } =>
                session.search.begin_indexed_structure(&session.atlas, generation, index_generation,
                    needle, scope.clone(), options, &mut stop),
            IndexCommand::BeginStructureWindow { generation, index_generation, needle, scope, options, window } =>
                session.search.begin_indexed_structure_window(&session.atlas, generation, index_generation,
                    needle, scope.clone(), options, window, &mut stop),
            IndexCommand::Clear { generation } => session.search.clear_index(&session.atlas, generation, &mut stop),
        };
        // Epoch cancellation invalidates all paused atlas work. A terminal
        // acceptance cannot be rolled back merely because its reply was canceled.
        if let Err(error) = cell.validate(epoch) {
            session.cancel_work();
            return Err(error);
        }
        result.map_err(AccessError::from)
    }

    /// The same destination admission and atlas -> reader lock order as search
    /// activation. Index/file/revision identify SOURCE, not a reusable query row.
    pub(crate) fn open_index_reader(&self, handle: u64, readers: &ReaderSessions,
        reader_handle: u64, index_generation: u64, file: u64, revision: u64,
        mut canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
        let cell = self.get(handle)?;
        let epoch = cell.epoch.load(Ordering::Acquire);
        let mut state = lock(&cell.state)?;
        cell.validate(epoch)?;
        let session = state.as_mut().ok_or(AccessError::NotOpen)?;
        session.synchronize(epoch);
        let owner = ArenaOwnerId::new(handle).map_err(|_| AccessError::InvalidArgument)?;
        let file = fcb_core::FileId::new(owner, file).map_err(|_| AccessError::InvalidArgument)?;
        let revision = fcb_core::SourceRevision::new(owner, revision).map_err(|_| AccessError::InvalidArgument)?;
        let mut stop = || cell.validate(epoch).is_err() || canceled();
        let result = readers.initialize_prepared(reader_handle,
            |reader_owner, reader_stop| session.search.open_index_reader(&session.atlas,
                reader_owner, index_generation, file, revision, reader_stop).map_err(AccessError::from),
            &mut stop);
        if let Err(error) = cell.validate(epoch) {
            session.cancel_work();
            return Err(error);
        }
        result
    }
}

#[cfg(all(test, unix))]
#[path = "atlas_index_sessions_tests.rs"]
mod tests;
#[cfg(all(test, unix))]
#[path = "atlas_index_progressive_tests.rs"]
mod progressive_tests;
#[cfg(all(test, unix))]
#[path = "atlas_index_build_sessions_tests.rs"]
mod build_tests;
#[cfg(all(test, unix))]
#[path = "atlas_index_regex_sessions_tests.rs"]
mod regex_tests;
