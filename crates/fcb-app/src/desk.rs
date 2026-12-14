#![forbid(unsafe_code)]

//! Explicit persistent stdio reading session. This is a real headless consumer
//! of host::desk, not a separate source/parser/navigation engine. Input frames
//! are bounded TAB-separated UTF-8 with an LF terminator; native paths can use
//! hex. Output is one complete versioned JSON object per request. No shell,
//! source writes, implicit source stdin, asynchronous runtime or GUI is started.
//! Checkpoints and source packs require an explicit destination and source-byte
//! disclosure cap. Terminal write effects survive response cancellation/failure.

mod repository;
use repository::RepositoryCommands;
mod document;
use document::DocumentCommands;
mod comparison;
use comparison::ComparisonCommands;
mod saved;
use saved::SavedCommands;
mod code;
use code::CodeCommands;
mod reading;
use reading::ReadingCommands;

use std::{ffi::OsString, io::{self, BufReader, Read, Write}, path::{Path, PathBuf}};
use fcb::{ByteLength, ByteOffset, ByteRange, FileId, SourceRevision};
use fcb::search::{LineNumber, ReadingTarget, ReadingWindowOptions};
use fcb::ui::reading_panes::desk::{MAX_ANNOTATION_BODY_BYTES, MAX_BOOKMARK_LABEL_BYTES};
use crate::{EXIT_OK, EXIT_ERROR, EXIT_PARTIAL, EXIT_CANCELED, owner, allocation};
use crate::host::{HostResponse, desk::{DeskSession, DeskSessionError, DeskLimits, DeskCommand, DeskError,
    DeskFindMode, DeskFindOptions}};
use crate::host::desk::persistence::{CheckpointIoError, CheckpointSaveEffect};
use crate::host::desk::export::DeskSourcePackLimits;
use crate::host::desk::comparison::DeskComparisonLimits;
use crate::output::Output;

const MAX_FRAME_BYTES: usize = 64 * 1024;
const MAX_REQUESTS: u64 = 65_536;
const MAX_FRAME_CALLS: usize = MAX_FRAME_BYTES * 2;
const HELP: &str = "fcb desk --stdio\n\
Retain up to 8 reading panes with exact captures, history, bookmarks and notes.\n\
Input: EXPECTED_REV<TAB>COMMAND<TAB>ARG...<LF>. Counters are unsigned decimal.\n\
Start at revision 0; use accepted_revision from each response for the next request.\n\
Mutations use the response request number as their new revision; reads/save do not.\n\
Every response is one fcb.desk-stdio/1 JSON object with result or error.\n\
Commands (arguments separated by literal TABs, not spaces):\n\
  state | quit | back | forward | escape | clear-history\n\
  open PATH | open-hex UNIX_PATH_BYTES_HEX\n\
  view PANE | read PANE OFFSET BYTES LINES | line PANE LINE\n\
  focus PANE | pin PANE | unpin PANE | duplicate PANE | close PANE\n\
  scroll PANE OFFSET | select PANE START END | copy PANE\n\
  arrange PANE X Y WIDTH HEIGHT (finite logical coordinates)\n\
  find PANE QUERY_GEN LIMIT SCAN_BYTES TEXT\n\
  find-text-hex PANE QUERY_GEN LIMIT SCAN_BYTES UTF8_TEXT_HEX\n\
  find-page PANE QUERY_GEN MODE CASE COUNT START_AFTER LIMIT SCAN_BYTES TEXT\n\
  find-page-text-hex PANE QUERY_GEN MODE CASE COUNT START_AFTER LIMIT SCAN_BYTES UTF8_TEXT_HEX\n\
  hit PANE QUERY_GEN ZERO_BASED_HIT | clear-query QUERY_GEN\n\
  find-captures QUERY_GEN MODE CASE COUNT START_AFTER LIMIT SCAN_BYTES TEXT\n\
  find-captures-text-hex QUERY_GEN MODE CASE COUNT START_AFTER LIMIT SCAN_BYTES UTF8_TEXT_HEX\n\
  find-captures-next ACCEPTED_QUERY_GEN NEW_QUERY_GEN\n\
  capture-hit QUERY_GEN ZERO_BASED_HIT | clear-capture-query ACCEPTED_QUERY_GEN\n\
  find-passages QUERY_GEN CASE START_AFTER LIMIT SCAN_BYTES TEXT\n\
  find-passages-text-hex QUERY_GEN CASE START_AFTER LIMIT SCAN_BYTES UTF8_TEXT_HEX\n\
  find-passages-bytes QUERY_GEN START_AFTER LIMIT SCAN_BYTES ORIGINAL_BYTES_HEX\n\
  find-passages-next ACCEPTED_QUERY_GEN NEW_QUERY_GEN\n\
  passage-hit QUERY_GEN ZERO_BASED_HIT | clear-passage-query ACCEPTED_QUERY_GEN\n\
  bookmark PANE LABEL | recall BOOKMARK | forget BOOKMARK\n\
  annotate PANE LABEL BODY | annotate-hex PANE LABEL_UTF8_HEX BODY_UTF8_HEX\n\
  edit-bookmark BOOKMARK LABEL BODY | edit-bookmark-hex BOOKMARK LABEL_UTF8_HEX BODY_UTF8_HEX\n\
  suggest-reattachment BOOKMARK UPDATE_SEQUENCE TARGET_PANE [MAX_WORK MAX_EDITS]\n\
  bookmark-copies BOOKMARK UPDATE_SEQUENCE TARGET_PANE START_BYTE [MAX_WORK]\n\
  reattach-range BOOKMARK UPDATE_SEQUENCE TARGET_PANE FILE_ID SOURCE_REVISION START END\n\
  observed-passage PASSAGE | forget-observed-passage PASSAGE UPDATE_SEQUENCE\n\
  edit-observed-passage PASSAGE UPDATE_SEQUENCE LABEL BODY\n\
  edit-observed-passage-hex PASSAGE UPDATE_SEQUENCE LABEL_UTF8_HEX BODY_UTF8_HEX\n\
  observed-passage-copies PASSAGE UPDATE_SEQUENCE TARGET_PANE START_BYTE [MAX_WORK]\n\
  reattach-observed-passage PASSAGE UPDATE_SEQUENCE TARGET_PANE FILE_ID SOURCE_REVISION START END\n\
  repo-open ROOT | repo-open-hex ROOT_PATH_HEX\n\
  repo-info TOKEN | repo-close TOKEN | repo-clear TOKEN QUERY_GEN\n\
  repo-find TOKEN QUERY_GEN LIMIT SCAN_BYTES TEXT\n\
  repo-find-text-hex TOKEN QUERY_GEN LIMIT SCAN_BYTES UTF8_TEXT_HEX\n\
  repo-page TOKEN QUERY_GEN OFFSET LIMIT | repo-hit TOKEN QUERY_GEN HIT_ID\n\
  save NEW_CHECKPOINT MAX_SOURCE_BYTES | save-hex NEW_PATH_HEX MAX_SOURCE_BYTES\n\
  export NEW_PACK MAX_SOURCE_BYTES [MAX_OUTPUT_BYTES MAX_OUTPUT_SCALARS]\n\
  export-hex NEW_PATH_HEX MAX_SOURCE_BYTES [MAX_OUTPUT_BYTES MAX_OUTPUT_SCALARS]\n\
  restore CHECKPOINT | restore-hex PATH_HEX\n\
Copy returns original bytes as hex; it does not write the clipboard.\n\
open reads one regular file (max 4 MiB), never a directory or implicit stdin.\n\
Later operations use retained bytes even after a live file changes.\n\
UTF-8/BOM UTF-16 windows and Find use the shared reader. find remains exact literal.\n\
find-page MODE: literal | expression | identifier. CASE: sensitive | unicode-lowercase.\n\
COUNT: bounded | count-all. Unicode lowercase is not full case folding/normalization.\n\
Identifiers honor CASE while matching complete textual tokens, including comments\n\
and strings; they do not establish compiler references. Expressions support phrases,\n\
required terms and exclusions within the same capture. They always scan to EOF\n\
before qualifying hits; partial expressions expose no tentative rows or count.\n\
Pane labels do not authorize path/type/lang filters; those expressions are refused.\n\
Pane-local Find does not enable Regex; use explicit repo-begin-regex for a repository.\n\
Needles/expressions are limited to 1024 UTF-8 bytes.\n\
START_AFTER skips matching occurrences; LIMIT retains 0..4096 rows. A zero LIMIT\n\
with count-all counts only; bounded mode instead tests for another occurrence.\n\
Each window needs a fresh QUERY_GEN and replays retained bytes from byte zero;\n\
SCAN_BYTES includes the skipped prefix. No page reopens a source path.\n\
Responses separate scan/count completeness, omitted rows and known later matches.\n\
has_more_matches=false proves the end only when search_complete=true. Omitted\n\
earlier or later rows yield partial exit status even when the count is complete.\n\
hit takes the accepted page's zero-based index and QUERY_GEN; occurrence_id is\n\
one-based across the capture. Advance START_AFTER by the accepted retained_hits.\n\
Failed/canceled replacements preserve old rows. Find preserves notes and selection.\n\
find-captures searches all distinct complete captures in the CURRENT OPEN panes,\n\
once per file/revision even when multiple panes show it. History-only captures\n\
and observed passages are outside that scope. MODE/CASE/COUNT match find-page;\n\
this scope also accepts MODE regex with CASE sensitive. Regex uses bounded\n\
first-party leftmost-longest nonoverlapping matching. Finite-width patterns\n\
search every admitted Desk capture through bounded windows; unbounded patterns\n\
require <=1 MiB original AND decoded bytes. All share <=67,108,864 aggregate\n\
transitions. Unsupported\n\
text and size/work limits stay explicit; no partial source matches are accepted.\n\
Stored Regex witnesses are <=16 KiB original AND decoded bytes; longer matches\n\
require a narrower pattern or count-only LIMIT 0 with COUNT count-all.\n\
SCAN_BYTES is shared by all captures. The accepted query freezes its sources,\n\
order and options; find-captures-next replays that SAME scope with a fresh\n\
generation and advances by actual retained rows. Newly opened panes do not\n\
join later pages. No source path is reopened. Query generations are separate\n\
from pane-local Find. A capture-hit activates the exact retained source/range\n\
and changes the model revision; query/next/clear do not. Count-only, exhausted,\n\
or no-progress pages cannot advance. Check has_more_matches and next_start_after.\n\
Activation needs a current pane showing the same capture; closing or replacing\n\
all its panes makes activation stale, while later pages retain the frozen scope.\n\
Clear requires the CURRENT ACCEPTED generation, preserving its attempt high-water.\n\
find-passages searches saved observed-passage selections, not whole files,\n\
neighboring context or note text. Text explicitly excludes original-byte passages;\n\
find-passages-bytes searches every selection's original bytes without decoding.\n\
Each saved passage is a separate member, including overlapping selections. All\n\
admitted matches are counted; LIMIT=0 requests counts only. SCAN_BYTES admits\n\
whole matcher inputs: decoded UTF-8 for text, original bytes for byte search.\n\
Later pages keep the accepted selections and query even after new passages join\n\
the Desk. passage-hit reads an exact saved hit without mutation or source I/O;\n\
edited/forgotten/restored passages cannot be opened through an old hit. Query\n\
generations and clear are independent of pane and open-source Find.\n\
Notes use the same exact anchors as bookmarks: 256-byte labels and 16 KiB UTF-8\n\
bodies. Empty bodies are allowed; hex accepts multiline text, tabs and NUL.\n\
Editing changes personal text only, preserving the capture and original range.\n\
Suggestion compares two retained captures and returns previews for review.\n\
Confirm using its after_source identity and half-open target_range. Confirmation\n\
checks the bookmark sequence, active target capture and exact selected bytes.\n\
Save includes ALL retained sources, labels and notes, unencrypted, up to the\n\
explicit source-byte disclosure cap. Existing files are NEVER overwritten.\n\
Export writes a JSON source pack with every saved note and only explicitly\n\
bookmarked selections or saved observed passages, never an entire open pane.\n\
Source and output limits can omit whole selections with reasons; all notes\n\
must fit before creating the destination. Byte/scalar output limits default\n\
to 16777216 each; provide both to override them (range 1..=16777216).\n\
MAX_SOURCE_BYTES counts repeated selections separately; 0 exports notes only.\n\
Packs include original-byte hex and exact readable text when decodable and\n\
budgeted. They are unredacted, unencrypted and are not recovery checkpoints.\n\
Export does not change the desk revision or reopen source files.\n\
Restore replaces the desk only after validation, without reopening source paths.\n\
Restored pane/bookmark/source IDs are fresh; read them from the returned state.\n\
Search results are not restored. No autosave: quitting releases unsaved changes.\n\
Repository tokens come from responses; every root replacement gets a new token.\n\
Repository query generations are separate from pane-local query generations.\n\
repo-open freezes up to 4096 catalog entries; repo-find explicitly reads sources\n\
(up to 1 MiB each). Coverage and truncation remain explicit in query responses.\n\
repo-hit uses retained bytes; repo-path-open explicitly captures current bytes.\n\
Both change the desk revision. Other repo commands do not. Detaching/replacing\n\
the root preserves already opened desk captures.\n\
Save includes activated desk captures, not all search hits or a live root grant.\n\
No quotes/escapes/shell expansion. Hex permits tabs, newlines and non-UTF-8 paths.\n\
Frames need LF; partial EOF, overlong frames and output failures stop the session.\n\
A save/export receipt reports filesystem effects even on failure. Inspect any created\n\
destination before retrying; keep earlier checkpoints. Transport is not rollback.\n\
Ordinary command errors preserve the session; responses expose accepted state.\n\
";

#[derive(Debug)]
enum Failure { Command(DeskSessionError), Checkpoint(CheckpointIoError), Repository(repository::DeskRepositoryError),
    Document(document::DeskDocumentError), Comparison(comparison::DeskComparisonError),
    Saved(saved::SavedDeskError), Trail(saved::SavedTrailError), Code(code::DeskCodeError), Reading(reading::DeskReadingError), Protocol(&'static str), Io, Canceled }
impl From<DeskSessionError> for Failure { fn from(e: DeskSessionError) -> Self { Self::Command(e) } }
impl From<DeskError> for Failure { fn from(e: DeskError) -> Self { Self::Command(e.into()) } }
impl From<CheckpointIoError> for Failure { fn from(e: CheckpointIoError) -> Self { Self::Checkpoint(e) } }
impl From<repository::DeskRepositoryError> for Failure { fn from(e: repository::DeskRepositoryError) -> Self { Self::Repository(e) } }
impl From<document::DeskDocumentError> for Failure { fn from(e: document::DeskDocumentError) -> Self { Self::Document(e) } }
impl From<comparison::DeskComparisonError> for Failure { fn from(e: comparison::DeskComparisonError) -> Self { Self::Comparison(e) } }
impl From<saved::SavedDeskError> for Failure { fn from(e: saved::SavedDeskError) -> Self { Self::Saved(e) } }
impl From<saved::SavedTrailError> for Failure { fn from(e: saved::SavedTrailError) -> Self { Self::Trail(e) } }
impl From<code::DeskCodeError> for Failure { fn from(e: code::DeskCodeError) -> Self { Self::Code(e) } }
impl From<reading::DeskReadingError> for Failure { fn from(e: reading::DeskReadingError) -> Self { Self::Reading(e) } }
impl Failure {
    fn code(&self) -> String {
        match self { Self::Command(e) => e.to_string(), Self::Checkpoint(e) => e.code(), Self::Repository(e) => e.to_string(),
            Self::Document(e) => e.to_string(), Self::Comparison(e) => e.to_string(),
            Self::Saved(e) => e.to_string(), Self::Trail(e) => e.to_string(), Self::Code(e) => e.to_string(), Self::Reading(e) => e.to_string(), Self::Protocol(code) => (*code).into(),
            Self::Io => "DESK_INPUT_IO".into(), Self::Canceled => "DESK_CANCELED".into() }
    }
    fn canceled(&self) -> bool {
        match self { Self::Canceled => true, Self::Command(e) => e.is_canceled(),
            Self::Checkpoint(e) => e.is_canceled(), Self::Repository(e) => e.is_canceled(),
            Self::Document(e) => e.is_canceled(), Self::Comparison(e) => e.is_canceled(),
            Self::Saved(e) => e.is_canceled(), Self::Trail(e) => e.is_canceled(), Self::Code(e) => e.is_canceled(), Self::Reading(e) => e.is_canceled(), _ => false }
    }
}

pub(crate) fn run(arguments: &[OsString], stdin: &mut impl Read, stdout: &mut impl Write,
    stderr: &mut impl Write, mut canceled: impl FnMut() -> bool) -> u8 {
    if arguments.is_empty() || (arguments.len() == 1 && (arguments[0] == "--help" || arguments[0] == "-h")) {
        return if stdout.write_all(HELP.as_bytes()).is_ok()
            && stdout.write_all(repository::WORK_HELP.as_bytes()).is_ok()
            && stdout.write_all(document::DOCUMENT_HELP.as_bytes()).is_ok()
            && stdout.write_all(comparison::COMPARISON_HELP.as_bytes()).is_ok()
            && stdout.write_all(saved::SAVED_HELP.as_bytes()).is_ok()
            && stdout.write_all(code::CODE_HELP.as_bytes()).is_ok()
            && stdout.write_all(reading::READING_HELP.as_bytes()).is_ok()
            && stdout.flush().is_ok() { EXIT_OK } else { EXIT_ERROR };
    }
    if arguments.len() != 1 || arguments[0] != "--stdio" {
        let _ = stderr.write_all(b"DESK_ARGUMENTS: use fcb desk --stdio or fcb desk --help\n"); return EXIT_ERROR;
    }
    let mut session = match DeskSession::new(owner(), DeskLimits::default()) {
        Ok(s) => s, Err(_) => { let _ = stderr.write_all(b"DESK_RESOURCE_DENIED\n"); return EXIT_ERROR; }
    };
    // One reusable encoding reservation and bounded framing/derived descriptors.
    // Each actual index, layout and capture uses the desk's shared budget.
    let budget = match crate::managed_budget(owner(), ByteLength::new(32 * 1024 * 1024)) {
        Ok(b) => b, Err(_) => return EXIT_ERROR,
    };
    let _frame_lease = match budget.try_reserve_managed(owner(), allocation(1),
        ByteLength::new((4 * MAX_FRAME_BYTES + std::mem::size_of::<DocumentCommands>()
            + std::mem::size_of::<ComparisonCommands>() + std::mem::size_of::<SavedCommands>()
            + std::mem::size_of::<CodeCommands>() + std::mem::size_of::<ReadingCommands>()) as u64)) {
        Ok(lease) => lease, Err(_) => return EXIT_ERROR,
    };
    let mut frame = Vec::new();
    if frame.try_reserve_exact(MAX_FRAME_BYTES).is_err() || frame.capacity() > MAX_FRAME_BYTES { return EXIT_ERROR; }
    let mut input = BufReader::with_capacity(4096, stdin);
    let mut output = match Output::new(owner(), crate::output::MAX_ENCODED_BYTES, &budget, allocation(2)) {
        Ok(out) => out, Err(_) => return EXIT_ERROR,
    };
    let mut repository = RepositoryCommands::new();
    let mut documents = DocumentCommands::new();
    let mut comparisons = ComparisonCommands::new();
    let mut saved = SavedCommands::new();
    let mut code = CodeCommands::new();
    let mut readers = ReadingCommands::new();
    let mut aggregate = EXIT_OK;
    for request in 1..=MAX_REQUESTS {
        repository.start_request();
        readers.start_request();
        let read = read_frame(&mut input, &mut frame, &mut canceled);
        if matches!(read, Ok(false)) { return repository.session_exit(readers.session_exit(aggregate)); }
        let fatal = read.is_err();
        let mut effect = CheckpointSaveEffect::None;
        let result = read.and_then(|_| {
            let text = std::str::from_utf8(&frame).map_err(|_| Failure::Protocol("DESK_FRAME_UTF8"))?;
            execute(&mut session, request, text, &mut canceled, &mut effect, &mut repository,
                &mut documents, &mut comparisons, &mut saved, &mut code, &mut readers)
        });
        // Reconcile after ANY accepted navigation, including one whose response
        // encoding failed. Obsolete derived state never outlives a pane here.
        documents.retain_current(&session);
        comparisons.retain_current(&session);
        code.retain_current(&session);
        readers.retain_current(&session);
        let (exit, quit) = match &result {
            Ok((reply, quit)) => (reply.exit_code(), *quit),
            Err(error) => (if error.canceled() { EXIT_CANCELED } else { EXIT_ERROR }, false),
        };
        let exit = if quit { repository.session_exit(readers.session_exit(exit)) } else { exit };
        if exit == EXIT_ERROR { aggregate = EXIT_ERROR; }
        else if exit == EXIT_PARTIAL && aggregate == EXIT_OK && !repository.is_progress_reply()
            && !readers.is_progress_reply() { aggregate = EXIT_PARTIAL; }
        output.clear();
        let encoded = (|| {
            output.literal("{\"schema\":\"fcb.desk-stdio/1\",\"request\":")?; output.integer(request)?;
            output.literal(",\"exit_code\":")?; output.integer(exit as u64)?;
            output.literal(",\"accepted_revision\":")?; output.integer(session.model().revision())?;
            output.literal(",\"last_attempt\":")?; output.integer(session.model().last_attempt())?;
            output.literal(",\"effect\":")?; output.quoted(effect.code())?;
            output.literal(",\"accepted_query_generation\":")?;
            match session.accepted_query() { Some(n) => output.integer(n)?, None => output.literal("null")? }
            output.literal(",\"accepted_capture_query_generation\":")?;
            match session.accepted_open_query() { Some(n) => output.integer(n)?, None => output.literal("null")? }
            output.literal(",\"accepted_passage_query_generation\":")?;
            match session.accepted_passage_query() { Some(n) => output.integer(n)?, None => output.literal("null")? }
            output.literal(",\"repository_token\":")?;
            match repository.token() { Some(n) => output.integer(n)?, None => output.literal("null")? }
            output.literal(",\"repository_query_generation\":")?;
            match repository.query() { Some(n) => output.integer(n)?, None => output.literal("null")? }
            repository.encode_work(&mut output)?;
            documents.encode_state(&mut output)?;
            comparisons.encode_state(&mut output)?;
            saved.encode_state(&mut output)?;
            code.encode_state(&mut output)?;
            readers.encode_state(&mut output)?;
            match &result {
                Ok((reply, _)) => { output.literal(",\"result\":")?; output.literal(reply.as_str().trim_end())?; }
                Err(error) => {
                    output.literal(",\"error\":{\"code\":")?; output.quoted(&error.code())?;
                    output.literal(",\"next_action\":\"Use the accepted revision; inspect any created destination before retrying.\"}")?;
                }
            }
            output.literal("}\n")
        })();
        // Once delivery starts, failure cannot be repaired by a second JSON
        // object. A save/export that created a file MUST retain its effect receipt
        // even when cancellation races delivery; transport is never rollback.
        let mut delivery_canceled = false;
        let mut stop = || {
            let stopped = effect == CheckpointSaveEffect::None && exit != EXIT_CANCELED && canceled();
            delivery_canceled |= stopped; stopped
        };
        if encoded.is_err() || output.deliver(stdout, 4096, &mut stop).is_err() || stdout.flush().is_err() {
            let _ = writeln!(stderr, "DESK_OUTPUT_INTERRUPTED: response incomplete; session stopped; effect={}", effect.code());
            return if delivery_canceled { EXIT_CANCELED } else { EXIT_ERROR };
        }
        if exit == EXIT_CANCELED { return EXIT_CANCELED; }
        if fatal { return EXIT_ERROR; }
        if quit { return repository.session_exit(readers.session_exit(aggregate)); }
    }
    let _ = stderr.write_all(b"DESK_REQUEST_LIMIT: session stopped\n"); EXIT_PARTIAL
}

fn read_frame(input: &mut impl Read, frame: &mut Vec<u8>, canceled: &mut impl FnMut() -> bool) -> Result<bool, Failure> {
    frame.clear();
    let mut byte = [0u8; 1];
    for _ in 0..MAX_FRAME_CALLS {
        if canceled() { return Err(Failure::Canceled); }
        match input.read(&mut byte) {
            Ok(0) if frame.is_empty() => return Ok(false),
            Ok(0) => return Err(Failure::Protocol("DESK_FRAME_INCOMPLETE")),
            Ok(1) if byte[0] == b'\n' => {
                if frame.last() == Some(&b'\r') { frame.pop(); }
                return Ok(true);
            }
            Ok(1) => {
                if frame.len() == MAX_FRAME_BYTES { return Err(Failure::Protocol("DESK_FRAME_LIMIT")); }
                frame.push(byte[0]);
            }
            Ok(_) => return Err(Failure::Io),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(Failure::Io),
        }
    }
    Err(Failure::Protocol("DESK_FRAME_CALL_LIMIT"))
}

fn number(text: &str) -> Result<u64, Failure> {
    if text.is_empty() || (text.len() > 1 && text.starts_with('0')) { return Err(Failure::Protocol("DESK_INVALID_NUMBER")); }
    text.bytes().try_fold(0u64, |n, b| {
        if !b.is_ascii_digit() { return Err(Failure::Protocol("DESK_INVALID_NUMBER")); }
        n.checked_mul(10).and_then(|n| n.checked_add((b - b'0') as u64)).ok_or(Failure::Protocol("DESK_INVALID_NUMBER"))
    })
}
fn count(text: &str) -> Result<usize, Failure> {
    usize::try_from(number(text)?).map_err(|_| Failure::Protocol("DESK_INVALID_NUMBER"))
}
fn coordinate(text: &str) -> Result<f32, Failure> {
    if text.len() > 64 { return Err(Failure::Protocol("DESK_INVALID_COORDINATE")); }
    text.parse::<f32>().ok().filter(|n| n.is_finite()).ok_or(Failure::Protocol("DESK_INVALID_COORDINATE"))
}
fn hex(text: &str, max: usize) -> Result<Vec<u8>, Failure> {
    if text.is_empty() || text.len() % 2 != 0 || text.len() / 2 > max { return Err(Failure::Protocol("DESK_INVALID_HEX")); }
    let mut bytes = Vec::new(); bytes.try_reserve_exact(text.len() / 2).map_err(|_| Failure::Protocol("DESK_FRAME_RESOURCE"))?;
    let nibble = |b| match b { b'0'..=b'9' => Ok(b - b'0'), b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10), _ => Err(Failure::Protocol("DESK_INVALID_HEX")) };
    for pair in text.as_bytes().chunks_exact(2) { bytes.push(nibble(pair[0])? * 16 + nibble(pair[1])?); }
    Ok(bytes)
}
fn raw_path(text: &str) -> Result<PathBuf, Failure> {
    #[cfg(unix)] { use std::os::unix::ffi::OsStringExt;
        Ok(PathBuf::from(OsString::from_vec(hex(text, 16_384)?))) }
    #[cfg(not(unix))] { let _ = text; Err(Failure::Protocol("DESK_NATIVE_PATH_UNSUPPORTED")) }
}
/// The stdio frame reservation covers the bounded decoded strings as well as
/// the hex input. Empty fields are deliberate empty text, including when hex
/// is selected; malformed UTF-8 is refused rather than replaced in a user note.
fn personal_text(text: &str, max: usize, encoded: bool, limit: DeskError) -> Result<String, Failure> {
    if encoded {
        if text.is_empty() { return Ok(String::new()); }
        if text.len() / 2 > max { return Err(limit.into()); }
        String::from_utf8(hex(text, max)?).map_err(|_| Failure::Protocol("DESK_INVALID_TEXT"))
    } else {
        if text.len() > max { return Err(limit.into()); }
        Ok(text.to_owned())
    }
}
fn execute(session: &mut DeskSession, attempt: u64, frame: &str,
    canceled: &mut impl FnMut() -> bool, effect: &mut CheckpointSaveEffect,
    repository: &mut RepositoryCommands, documents: &mut DocumentCommands,
    comparisons: &mut ComparisonCommands, saved: &mut SavedCommands,
    code: &mut CodeCommands, readers: &mut ReadingCommands) -> Result<(HostResponse, bool), Failure> {
    // Revision + command + at most eleven indexed-window arguments.
    // Keep framing fixed-size even for a hostile separator-heavy frame.
    let mut fields = [""; 13]; let mut used = 0;
    for field in frame.split('\t') {
        if used == fields.len() { return Err(Failure::Protocol("DESK_FIELD_LIMIT")); }
        fields[used] = field; used += 1;
    }
    if used < 2 { return Err(Failure::Protocol("DESK_FRAME_SYNTAX")); }
    let expected = number(fields[0])?;
    if expected != session.model().revision() { return Err(DeskError::StaleRevision.into()); }
    let args = &fields[2..used];
    let command = fields[1];
    // Widen only commands whose grammar actually needs the extra fields.
    // Legacy commands keep their established framing and rejection boundaries.
    let field_limit = match command {
        "repo-begin-indexed-matching-window" | "repo-begin-indexed-matching-window-text-hex"
        | "repo-begin-indexed-expression-window" | "repo-begin-indexed-expression-window-text-hex" => 13,
        "saved-structure-window" | "saved-structure-window-hex"
        | "repo-begin-structure" | "repo-begin-structure-text-hex"
        | "repo-begin-indexed-structure" | "repo-begin-indexed-structure-text-hex"
        | "repo-begin-matching" | "repo-begin-matching-text-hex"
        | "repo-begin-expression" | "repo-begin-expression-text-hex"
        | "repo-begin-indexed-matching" | "repo-begin-indexed-matching-text-hex"
        | "repo-begin-indexed-expression" | "repo-begin-indexed-expression-text-hex" => 12,
        "find-page" | "find-page-text-hex" | "saved-trail-context-write" => 11,
        "find-captures" | "find-captures-text-hex" => 10,
        _ => 10,
    };
    if used > field_limit { return Err(Failure::Protocol("DESK_FIELD_LIMIT")); }
    if command.starts_with("repo-") {
        return Ok((repository.execute(session, expected, attempt, command, args, &mut *canceled)?, false));
    }
    if command.starts_with("doc-") {
        return Ok((documents.execute(session, expected, attempt, command, args, &mut *canceled)?, false));
    }
    if command.starts_with("compare-") {
        return Ok((comparisons.execute(session, expected, attempt, command, args, &mut *canceled)?, false));
    }
    if command.starts_with("saved-") {
        let result = saved.execute(session, expected, attempt, command, args, &mut *canceled);
        *effect = saved.effect();
        return Ok((result?, false));
    }
    if command.starts_with("code-") {
        return Ok((code.execute(session, expected, attempt, command, args, &mut *canceled)?, false));
    }
    if command.starts_with("reader-") {
        return Ok((readers.execute(session, expected, attempt, command, args, &mut *canceled)?, false));
    }
    let change = match (command, args) {
        ("state" | "quit", []) => return Ok((session.state(&mut *canceled)?, command == "quit")),
        ("open", [path]) => { session.open_file(expected, attempt, Path::new(path), &mut *canceled)?; None }
        ("open-hex", [path]) => { session.open_file(expected, attempt, &raw_path(path)?, &mut *canceled)?; None }
        ("save" | "save-hex", [path, limit]) => {
            let path = if command == "save-hex" { raw_path(path)? } else { PathBuf::from(*path) };
            let outcome = session.save_checkpoint(expected, &path, number(limit)?, &mut *canceled);
            *effect = outcome.effect();
            return Ok((session.checkpoint_save_response(&outcome)?, false));
        }
        ("export" | "export-hex", [path, source_bytes] | [path, source_bytes, _, _]) => {
            let mut limits = DeskSourcePackLimits { source_bytes: number(source_bytes)?, ..Default::default() };
            if let [_, _, bytes, scalars] = args {
                limits.output_bytes = count(bytes)?;
                limits.output_scalars = count(scalars)?;
            }
            let path = if command == "export-hex" { raw_path(path)? } else { PathBuf::from(*path) };
            let outcome = session.export_source_pack(expected, &path, limits, &mut *canceled);
            // Record the filesystem effect before fallible response encoding.
            // Delivery failure or late cancellation cannot undo this export.
            *effect = outcome.effect();
            return Ok((session.source_pack_response(&outcome)?, false));
        }
        ("restore" | "restore-hex", [path]) => {
            let path = if command == "restore-hex" { raw_path(path)? } else { PathBuf::from(*path) };
            session.restore_checkpoint_file(expected, attempt, &path, &mut *canceled)?; None
        }
        ("view", [p]) => return Ok((session.window(expected, pane(session, p)?, None, ReadingWindowOptions::default(), &mut *canceled)?, false)),
        ("read", [p, offset, bytes, lines]) => return Ok((session.window(expected, pane(session, p)?,
            Some(ReadingTarget::Byte(ByteOffset::new(number(offset)?))),
            ReadingWindowOptions { max_bytes: count(bytes)?, max_lines: count(lines)? }, &mut *canceled)?, false)),
        ("line", [p, line]) => return Ok((session.window(expected, pane(session, p)?,
            Some(ReadingTarget::Line(LineNumber::new(number(line)?).map_err(|_| Failure::Protocol("DESK_INVALID_LINE"))?)),
            ReadingWindowOptions::default(), &mut *canceled)?, false)),
        ("copy", [p]) => return Ok((session.copy_selection(expected, pane(session, p)?, &mut *canceled)?, false)),
        ("observed-passage", [id]) => return Ok((session.observed_passage(expected, number(id)?, &mut *canceled)?, false)),
        ("edit-observed-passage" | "edit-observed-passage-hex", [id, sequence, label, body]) => {
            let encoded = command == "edit-observed-passage-hex";
            let label = personal_text(label, MAX_BOOKMARK_LABEL_BYTES, encoded, DeskError::InvalidLabel)?;
            let body = personal_text(body, MAX_ANNOTATION_BODY_BYTES, encoded, DeskError::InvalidBody)?;
            session.edit_observed_passage(expected, attempt, number(id)?, number(sequence)?, &label, &body, &mut *canceled)?;
            None
        }
        ("forget-observed-passage", [id, sequence]) => {
            session.forget_observed_passage(expected, attempt, number(id)?, number(sequence)?, &mut *canceled)?;
            None
        }
        ("observed-passage-copies", [id, sequence, target, start] | [id, sequence, target, start, _]) => {
            let work = if let Some(work) = args.get(4) { number(work)? } else { DeskComparisonLimits::default().max_work };
            let target = pane(session, target)?;
            return Ok((session.observed_passage_copies(expected, number(id)?, number(sequence)?,
                target, number(start)?, work, &mut *canceled)?, false));
        }
        ("reattach-observed-passage", [id, sequence, target, file, revision, start, end]) => {
            let owner = session.model().owner();
            let target = pane(session, target)?;
            let file = FileId::new(owner, number(file)?).map_err(|_| DeskError::InvalidLocation)?;
            let revision = SourceRevision::new(owner, number(revision)?).map_err(|_| DeskError::InvalidLocation)?;
            let selection = ByteRange::new(ByteOffset::new(number(start)?), ByteOffset::new(number(end)?))
                .map_err(|_| Failure::Protocol("DESK_INVALID_RANGE"))?;
            session.reattach_observed_passage_range(expected, attempt, number(id)?, number(sequence)?,
                target, file, revision, selection, &mut *canceled)?;
            None
        }
        ("find" | "find-text-hex", [p, generation, limit, bytes, text]) => {
            let decoded;
            let needle = if command == "find-text-hex" {
                decoded = String::from_utf8(hex(text, 1024)?).map_err(|_| Failure::Protocol("DESK_INVALID_TEXT"))?;
                decoded.as_str()
            } else { text };
            return Ok((session.search(expected, pane(session, p)?, number(generation)?, needle, count(limit)?, number(bytes)?, &mut *canceled)?, false));
        }
        ("find-page" | "find-page-text-hex", [p, generation, mode, case, counting, after, limit, bytes, text]) => {
            let mode = match *mode {
                "literal" => DeskFindMode::Literal,
                "expression" => DeskFindMode::Expression,
                "identifier" => DeskFindMode::Identifier,
                _ => return Err(Failure::Protocol("DESK_FIND_MODE")),
            };
            let case_sensitive = match *case {
                "sensitive" => true, "unicode-lowercase" => false,
                _ => return Err(Failure::Protocol("DESK_FIND_CASE")),
            };
            let count_all_matches = match *counting {
                "bounded" => false, "count-all" => true,
                _ => return Err(Failure::Protocol("DESK_FIND_COUNT")),
            };
            let decoded;
            let needle = if command == "find-page-text-hex" {
                decoded = String::from_utf8(hex(text, 1024)?).map_err(|_| Failure::Protocol("DESK_INVALID_TEXT"))?;
                decoded.as_str()
            } else { text };
            let options = DeskFindOptions { mode, case_sensitive, count_all_matches, start_after: number(after)? };
            return Ok((session.search_with_options(expected, pane(session, p)?, number(generation)?,
                needle, count(limit)?, number(bytes)?, options, &mut *canceled)?, false));
        }
        ("hit", [p, generation, index]) => { session.activate_hit(expected, attempt, pane(session, p)?, number(generation)?, count(index)?, &mut *canceled)?; None }
        ("clear-query", [generation]) => { session.clear_query(number(generation)?)?; None }
        ("find-captures" | "find-captures-text-hex", [generation, mode, case, counting, after, limit, bytes, text]) => {
            let mode = match *mode {
                "literal" => Some(DeskFindMode::Literal),
                "expression" => Some(DeskFindMode::Expression),
                "identifier" => Some(DeskFindMode::Identifier),
                "regex" => None,
                _ => return Err(Failure::Protocol("DESK_FIND_MODE")),
            };
            let case_sensitive = match *case {
                "sensitive" => true, "unicode-lowercase" => false,
                _ => return Err(Failure::Protocol("DESK_FIND_CASE")),
            };
            let count_all_matches = match *counting {
                "bounded" => false, "count-all" => true,
                _ => return Err(Failure::Protocol("DESK_FIND_COUNT")),
            };
            if mode.is_none() && !case_sensitive { return Err(Failure::Protocol("DESK_REGEX_CASE_UNSUPPORTED")); }
            let decoded;
            let needle = if command == "find-captures-text-hex" {
                decoded = String::from_utf8(hex(text, 1024)?).map_err(|_| Failure::Protocol("DESK_INVALID_TEXT"))?;
                decoded.as_str()
            } else { text };
            let response = if let Some(mode) = mode {
                let options = DeskFindOptions { mode, case_sensitive, count_all_matches, start_after: number(after)? };
                session.search_open_captures(expected, number(generation)?, needle,
                    count(limit)?, number(bytes)?, options, &mut *canceled)?
            } else {
                session.search_open_captures_regex(expected, number(generation)?, needle,
                    count(limit)?, number(bytes)?, count_all_matches, number(after)?, &mut *canceled)?
            };
            return Ok((response, false));
        }
        ("find-captures-next", [accepted, generation]) => return Ok((session.next_open_capture_matches(
            expected, number(accepted)?, number(generation)?, &mut *canceled)?, false)),
        ("capture-hit", [generation, index]) => {
            session.activate_open_capture_hit(expected, attempt, number(generation)?, count(index)?, &mut *canceled)?; None
        }
        ("clear-capture-query", [generation]) => return Ok((session.clear_open_capture_query(
            expected, number(generation)?, &mut *canceled)?, false)),
        ("find-passages" | "find-passages-text-hex", [generation, case, after, limit, bytes, text]) => {
            let case_sensitive = match *case {
                "sensitive" => true, "unicode-lowercase" => false,
                _ => return Err(Failure::Protocol("DESK_FIND_CASE")),
            };
            let decoded;
            let needle = if command == "find-passages-text-hex" {
                decoded = String::from_utf8(hex(text, 1024)?).map_err(|_| Failure::Protocol("DESK_INVALID_TEXT"))?;
                decoded.as_str()
            } else { text };
            return Ok((session.search_kept_passages(expected, number(generation)?, needle,
                count(limit)?, number(bytes)?, number(after)?, case_sensitive, &mut *canceled)?, false));
        }
        ("find-passages-bytes", [generation, after, limit, bytes, encoded]) => {
            let needle = hex(encoded, 1024)?;
            return Ok((session.search_kept_passages_bytes(expected, number(generation)?, &needle,
                count(limit)?, number(bytes)?, number(after)?, &mut *canceled)?, false));
        }
        ("find-passages-next", [accepted, generation]) => return Ok((session.next_kept_passage_matches(
            expected, number(accepted)?, number(generation)?, &mut *canceled)?, false)),
        ("passage-hit", [generation, index]) => return Ok((session.read_kept_passage_hit(
            expected, number(generation)?, count(index)?, &mut *canceled)?, false)),
        ("clear-passage-query", [generation]) => return Ok((session.clear_kept_passage_query(
            expected, number(generation)?, &mut *canceled)?, false)),
        ("focus", [p]) => Some(DeskCommand::Focus(pane(session, p)?)),
        ("pin" | "unpin", [p]) => Some(DeskCommand::Pin { pane: pane(session, p)?, pinned: command == "pin" }),
        ("duplicate", [p]) => Some(DeskCommand::Duplicate(pane(session, p)?)),
        ("close", [p]) => Some(DeskCommand::Close(pane(session, p)?)),
        ("scroll", [p, offset]) => Some(DeskCommand::Scroll { pane: pane(session, p)?, offset: number(offset)? }),
        ("select", [p, start, end]) => {
            let start = number(start)?; let end = number(end)?;
            let selected = ByteRange::new(ByteOffset::new(start), ByteOffset::new(end)).map_err(|_| Failure::Protocol("DESK_INVALID_RANGE"))?;
            Some(DeskCommand::Navigate { pane: pane(session, p)?, offset: start, selection: Some(selected) })
        }
        ("arrange", [p, x, y, width, height]) => Some(DeskCommand::Arrange { pane: pane(session, p)?,
            position: (coordinate(x)?, coordinate(y)?), size: (coordinate(width)?, coordinate(height)?) }),
        ("bookmark", [p, label]) => Some(DeskCommand::Bookmark { pane: pane(session, p)?, label: (*label).to_owned() }),
        ("annotate" | "annotate-hex", [p, label, body]) => Some(DeskCommand::Annotate {
            pane: pane(session, p)?,
            label: personal_text(label, MAX_BOOKMARK_LABEL_BYTES, command == "annotate-hex", DeskError::InvalidLabel)?,
            body: personal_text(body, MAX_ANNOTATION_BODY_BYTES, command == "annotate-hex", DeskError::InvalidBody)?,
        }),
        ("edit-bookmark" | "edit-bookmark-hex", [id, label, body]) => Some(DeskCommand::EditBookmark {
            bookmark: number(id)?,
            label: personal_text(label, MAX_BOOKMARK_LABEL_BYTES, command == "edit-bookmark-hex", DeskError::InvalidLabel)?,
            body: personal_text(body, MAX_ANNOTATION_BODY_BYTES, command == "edit-bookmark-hex", DeskError::InvalidBody)?,
        }),
        ("suggest-reattachment", [id, sequence, target] | [id, sequence, target, _, _]) => {
            let mut limits = DeskComparisonLimits {
                max_source_bytes: usize::try_from(session.model().limits().source_bytes)
                    .map_err(|_| Failure::Protocol("COMPARISON_LIMIT"))?,
                ..Default::default()
            };
            if let [_, _, _, work, edits] = args {
                limits.max_work = number(work)?;
                limits.max_edit_distance = count(edits)?;
            }
            let target = pane(session, target)?;
            return Ok((session.suggest_bookmark_reattachment(expected, number(id)?, number(sequence)?,
                target, limits, &mut *canceled)?, false));
        }
        ("bookmark-copies", [id, sequence, target, start] | [id, sequence, target, start, _]) => {
            let work = if let Some(work) = args.get(4) { number(work)? } else { DeskComparisonLimits::default().max_work };
            let target = pane(session, target)?;
            return Ok((session.bookmark_copies(expected, number(id)?, number(sequence)?, target,
                number(start)?, work, &mut *canceled)?, false));
        }
        ("reattach-range", [id, sequence, target, file, revision, start, end]) => {
            let owner = session.model().owner();
            let selection = ByteRange::new(ByteOffset::new(number(start)?), ByteOffset::new(number(end)?))
                .map_err(|_| Failure::Protocol("DESK_INVALID_RANGE"))?;
            Some(DeskCommand::ReattachBookmarkRange {
                bookmark: number(id)?, expected_update_sequence: number(sequence)?, pane: pane(session, target)?,
                file: FileId::new(owner, number(file)?).map_err(|_| DeskError::InvalidLocation)?,
                revision: SourceRevision::new(owner, number(revision)?).map_err(|_| DeskError::InvalidLocation)?,
                selection,
            })
        }
        ("recall", [id]) => Some(DeskCommand::RecallBookmark(number(id)?)),
        ("forget", [id]) => Some(DeskCommand::ForgetBookmark(number(id)?)),
        ("back", []) => Some(DeskCommand::Back), ("forward", []) => Some(DeskCommand::Forward),
        ("escape", []) => Some(DeskCommand::Escape), ("clear-history", []) => Some(DeskCommand::ClearHistory),
        _ => Err(Failure::Protocol("DESK_COMMAND_SYNTAX"))?,
    };
    if let Some(change) = change { session.apply(expected, attempt, change, &mut *canceled)?; }
    Ok((session.state(&mut *canceled)?, false))
}

fn pane(session: &DeskSession, text: &str) -> Result<crate::host::desk::DeskPaneId, Failure> {
    Ok(session.model().pane_id(number(text)?)?)
}
