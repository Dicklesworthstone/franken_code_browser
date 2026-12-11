#![forbid(unsafe_code)]

//! One CLI framing path for two explicitly different native search services.
//! The services continue to own source capture, matching, budgets and coverage.

use super::{Arguments, Error, Needle, Output, discovery_policy, owner};
use crate::host::atlas_search::AtlasSearchScope;
use crate::host::atlas_stream_search::{AtlasStreamSearchOptions, MAX_ATLAS_STREAM_SEARCH_READ_CALLS};
use crate::host::catalog_session::{CatalogContentSearchError, CatalogContentSearchMode,
    CatalogContentSearchOptions, CatalogContentSearchSession, CatalogRegexSearchError,
    CatalogRegexSearchOptions, CatalogRegexSearchSession, CatalogSearchProgress};
use crate::AppError;

pub(super) enum Session {
    Content(CatalogContentSearchSession),
    Regex(CatalogRegexSearchSession),
}
impl Session {
    pub(super) fn open(args: &Arguments, canceled: &mut impl FnMut() -> bool) -> Result<Self, Error> {
        let mut scope = AtlasSearchScope::all().with_case_sensitive(!args.ignore_case);
        if let Some((kind, path)) = args.progressive_target_bytes() {
            scope = scope.with_raw_path(kind, path).map_err(CatalogContentSearchError::from)?;
        }
        let root = args.file.as_deref().ok_or(AppError::InvalidRange)?;
        if let Some(Needle::Regex(pattern)) = args.needle.as_ref() {
            if args.whole_file {
                let options = CatalogContentSearchOptions { mode: CatalogContentSearchMode::Regex,
                    count_all_matches: args.count_all, start_after: args.skip_matches, scope,
                    limits: AtlasStreamSearchOptions { max_matches: args.limit,
                        max_scan_bytes: args.max_scan_bytes, max_read_calls: MAX_ATLAS_STREAM_SEARCH_READ_CALLS } };
                return Ok(Self::Content(CatalogContentSearchSession::open_regex_with_encoding(owner(), root, 1,
                    pattern, options, discovery_policy(args), args.encoding, args.max_regex_work, canceled)?));
            }
            let options = CatalogRegexSearchOptions { scope, max_matches: args.limit,
                start_after: args.skip_matches, max_scan_bytes: args.max_scan_bytes,
                ..Default::default() };
            return Ok(Self::Regex(CatalogRegexSearchSession::open_with_policy(owner(), root, 1,
                pattern, options, discovery_policy(args), canceled)?));
        }
        let mut options = CatalogContentSearchOptions {
            mode: CatalogContentSearchMode::RawBytes, count_all_matches: args.count_all,
            start_after: args.skip_matches,
            limits: AtlasStreamSearchOptions { max_matches: args.limit, max_scan_bytes: args.max_scan_bytes,
                max_read_calls: MAX_ATLAS_STREAM_SEARCH_READ_CALLS }, scope };
        if let Some(Needle::Raw(bytes)) = args.needle.as_ref() {
            return Ok(Self::Content(CatalogContentSearchSession::open_raw_with_policy(owner(), root, 1,
                bytes, options, discovery_policy(args), canceled)?));
        }
        let (mode, query) = match args.needle.as_ref() {
            Some(Needle::Text(text)) => (CatalogContentSearchMode::Text, text.as_str()),
            Some(Needle::Identifier(text)) => (CatalogContentSearchMode::Occurrences, text.as_str()),
            Some(Needle::Query(query)) => (CatalogContentSearchMode::Expression, query.raw_query.as_str()),
            _ => return Err(CatalogContentSearchError::InvalidLimits.into()),
        };
        options.mode = mode;
        Ok(Self::Content(CatalogContentSearchSession::open_text_with_encoding(owner(), root, 1,
            query, options, discovery_policy(args), args.encoding, canceled)?))
    }
    pub(super) fn advance_cli_step(&mut self) -> Result<(), Error> {
        match self { Self::Content(session) => Ok(session.advance_cli_step()?),
            Self::Regex(session) => Ok(session.advance_cli_step()?) }
    }
    pub(super) fn stop_cli(&mut self) -> Result<(), Error> {
        match self { Self::Content(session) => Ok(session.stop_cli()?),
            Self::Regex(session) => Ok(session.stop_cli()?) }
    }
    pub(super) fn cli_progress(&self) -> CatalogSearchProgress {
        match self { Self::Content(session) => session.cli_progress(), Self::Regex(session) => session.cli_progress() }
    }
    pub(super) fn encode_cli_metadata(&self, out: &mut Output) -> Result<(), Error> {
        match self { Self::Content(session) => Ok(session.encode_cli_metadata(out)?),
            Self::Regex(session) => Ok(session.encode_cli_metadata(out)?) }
    }
    pub(super) fn encode_cli_match(&self, position: usize, out: &mut Output) -> Result<(), Error> {
        match self { Self::Content(session) => Ok(session.encode_cli_match(position, out)?),
            Self::Regex(session) => Ok(session.encode_cli_match(position, out)?) }
    }
    pub(super) fn encode_cli_human_matches(&self, out: &mut Output) -> Result<(), Error> {
        match self { Self::Content(session) => Ok(session.encode_cli_human_matches(out)?),
            Self::Regex(session) => Ok(session.encode_cli_human_matches(out)?) }
    }
}

impl From<CatalogRegexSearchError> for Error {
    fn from(error: CatalogRegexSearchError) -> Self { Self::Regex(error) }
}
