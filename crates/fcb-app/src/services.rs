#![forbid(unsafe_code)]

//! Thin CLI consumers of the public facade. No second decoder or matcher.
//! All source payloads are explicit user-selected output, not diagnostic logs.

use fcb::{BrowserSession, ByteRange};
use fcb::search::{DetectedEncoding, ExtentConsistency, ExtentQuery, ExtentQueryOptions,
    ExtentQueryState, ExtentTextOptions, ResourceBudget};
use crate::{AppError, SCHEMA, EXIT_OK, EXIT_NO_MATCH, EXIT_PARTIAL, allocation, generation, owner};
use crate::args::{Arguments, Command, Encoding, Needle};
use crate::input::{self, Loaded};
use crate::output::Output;

const HELP: &str = "FrankenCodeBrowser — bounded headless source tools\n\n\
  fcb capabilities [--json]\n\
  fcb doctor [--json]                 Static capability report; no scans/repairs\n\
  fcb inspect FILE [--json]           Metadata only; no source payload read\n\
  fcb read FILE [--json]              Decode a bounded source window\n\
  fcb read FILE --line N --column N [--column-kind scalar|utf16|utf8] [--json]\n\
                                     Bounded logical position context; read-lines --help\n\
  fcb open FILE --json                Same headless reading operation\n\
  fcb search FILE --text TEXT [--ignore-case] [--count-all] [--json]\n\
  fcb search FILE --raw-hex HEX [--count-all] [--json]\n\
  fcb search FILE --regex PATTERN [--count-all] [--json]\n\
  fcb read --stdin [--json]           Bounded input; EOF required\n\
  fcb search --stdin --text TEXT [--ignore-case] [--count-all] [--json]\n\n\
Explicit workspace scope:\n\
  fcb inspect ROOT --workspace [--json]\n\
  fcb search ROOT --workspace --text TEXT [--ignore-case] [--json]\n\
  fcb search ROOT --workspace --query EXPRESSION [--ignore-case] [--json]\n\
  fcb search ROOT --workspace --path QUERY [--json]\n\
  fcb search ROOT --workspace --regex PATTERN [--count-all] [--json]\n\
  For workspace inspection or search, choose at most one project-relative target:\n\
    --directory DIR | --file FILE | --directory-hex HEX | --file-hex HEX\n\
  Discovery starts at the target and applies the policy inherited from ROOT.\n\
  The same target options apply to --whole-file JSON and --stream results.\n\
  --max-files N --max-file-bytes N --max-total-bytes N\n\
  --respect-ignores OR --include-excluded (explicit, incompatible scopes)\n\
Indexed-capture defaults: 4096 files, 1 MiB/file, 32 MiB captured source.\n\
--ignore-case uses existing Unicode lowercase text comparison for --text/--query;\n\
metadata path/type filters keep their own semantics. --max-scan-bytes separately\n\
bounds verification work; a zero --limit probes existence without emitting rows.\n\
Add --count-all to verify all admitted text/expression occurrences after rows fill;\n\
--count-all --limit 0 counts without storing hits. Capture/work limits still apply.\n\
match_count_complete certifies counts independently of truncated result rows.\n\
Default discovery uses static product exclusions, without rule-file reads.\n\
--respect-ignores separately authorizes bounded nested .gitignore/.fcbignore\n\
reads. Unknown/unsupported policies withhold affected source and report partial\n\
coverage. Configuration bytes/calls are counted separately from source payload.\n\
Path search and inspection read no source payload. Files refused by capture\n\
quotas stay unavailable, not false no-match results. No atomic-repository claim.\n\n\
Bounded regular expressions over retained text:\n\
  fcb search --stdin --regex 'fn[ \\t]+[A-Za-z_][A-Za-z_0-9]*' --json\n\
--regex is separate from literal --text and --query expressions. It supports\n\
case-sensitive literals, ., classes/ranges, (?:...) groups, alternation,\n\
*, +, ?, {m}, {m,n}, {m,}, and ASCII \\b/\\B word boundary assertions.\n\
^/$ anchor the supplied text domain; (?m) also admits LF line boundaries.\n\
(?s) lets dot match LF. Flags can be disabled or scoped: (?-s), (?m-s:...).\n\
\\A/\\z always anchor the complete domain; chunks never create boundaries.\n\
Matches are leftmost-longest and nonoverlapping; empty matches, backreferences,\n\
lookaround, other flags and unsupported syntax are refused before source I/O.\n\
Retained-window regex always counts the admitted input, including with --limit 0; --count-all\n\
is accepted for consistency. Source coverage and omitted rows stay separate.\n\
File/stdin uses the bounded decoded window; workspace uses complete captures\n\
without a substring prefilter. UTF-8/UTF-16 hits keep original byte ranges.\n\
Limits: 1024 pattern bytes, 256 states, 1 MiB original/decoded bytes per capture,\n\
67,108,864 transitions per invocation, 4096 retained hits. Incomplete scans\n\
never become complete no-match results. A partial window's ^/$ applies only\n\
to that retained window; it does not establish whole-file match coverage.\n\
--ignore-case is incompatible with regex. --whole-file selects the continuous\n\
finite-width route below. Progressive workspace regex has a separate bounded\n\
capture route and supports --stream.\n\n\
Continuous whole-file search, without retaining full source:\n\
  fcb search FILE --whole-file --text TEXT [--ignore-case] [--json]\n\
  fcb search ROOT --workspace --whole-file --text TEXT [--ignore-case] [--json]\n\
  fcb search FILE --whole-file --query EXPRESSION [--ignore-case] [--json]\n\
  fcb search ROOT --workspace --whole-file --query EXPRESSION [--ignore-case] [--json]\n\
  fcb search FILE --whole-file --identifier NAME [--json]\n\
  fcb search ROOT --workspace --whole-file --identifier NAME [--json]\n\
  fcb search FILE --whole-file --regex 'id[0-9]{2,8}' [--count-all] [--json]\n\
  fcb search ROOT --workspace --whole-file --regex PATTERN [--count-all] [--json]\n\
  Add --stream for progressive fcb.search-stream/1 NDJSON (exclusive with --json).\n\
  Each record is bounded to 8 MiB; all output to 256 MiB. EOF without a terminal\n\
  means interrupted output. Cancellation between records emits a canceled terminal;\n\
  a failed/partial write or flush stops scanning without appending recovery JSON.\n\
  Foreign writers may block inside one write/flush; no wall-clock timeout is claimed.\n\
  --skip-matches N skips preceding occurrences before --limit retained rows.\n\
  Skipping rescans from byte zero within the same I/O budget; each run is a new observation.\n\
  --count-all continues counting after --limit retained rows, within I/O limits.\n\
  Use --count-all --limit 0 for counts without retaining occurrence rows.\n\
  --raw-hex HEX also works; --max-scan-bytes N admits source I/O separately.\n\
Default scan allowance: 256 MiB GLOBAL, maximum 1 TiB; input buffer: 16 KiB.\n\
--regex uses the same syntax with a finite maximum match width. Patterns whose\n\
match width is unbounded are refused before opening the source; use an explicit upper\n\
bound such as {1,80}. At most 255 decoded scalars can belong to one match under\n\
the 256-state compiler limit. Lines, word boundaries and matches cross buffers;\n\
only observed EOF establishes end-of-input assertions. Exact per-hit UTF-8/UTF-16\n\
spelling and original bytes are retained. --max-regex-work N bounds transitions\n\
across the entire invocation (default 67108864); zero stops nonempty observations.\n\
Unlike retained-window regex, continuous regex stops after proving the result\n\
limit unless --count-all is supplied. Work/byte limits preserve confirmed prefix\n\
hits and report partial coverage. Add --progressive with --workspace and an\n\
explicit discovery policy to search beyond a frozen catalog's membership.\n\
--query reuses phrases, required terms, exclusions, path: and lang: filters.\n\
Example: --query 'anchor required -forbidden path:src lang:rust'. Whitespace\n\
means conjunction; AND remains literal text. Metadata filters run before reads.\n\
All content terms inspect the same continuous observation. Candidates are held\n\
until the complete input qualifies; partial files publish no expression hits.\n\
Expressions must scan/count the admitted file even without --count-all; --limit\n\
bounds retained rows, including zero. Inspect expression_qualified, coverage\n\
and truncation separately. This does not create an atomic filesystem snapshot.\n\
--ignore-case uses Unicode lowercase comparison and retains each occurrence's\n\
original spelling and bytes; it does not add full case folding or normalization.\n\
--identifier uses whole-token text, including comments and\n\
strings, not compiler references. --ignore-case selects Unicode lowercase token\n\
matching. Token boundaries cross buffers; a byte limit does not imply token end.\n\
ASCII letters/digits/_/$ and conservative non-ASCII runs form tokens; NAME must\n\
not start with an ASCII digit and has a 1024-byte UTF-8 limit.\n\
Only exact match witnesses and bounded same-scan context are retained. The scan has separate read-call and result\n\
limits, preserves cross-buffer hits, and reports incomplete files.\n\
match_count_complete reports exhaustive observed counts separately from truncated\n\
rows; omitted rows still exit 3 even when the admitted scan/count is complete.\n\
Whole-file mode starts at byte zero, requires named files, and does not accept\n\
window offsets, stdin, path queries or indexed-capture byte-limit switches.\n\n\
Progressive whole-project content search without a frozen catalog:\n\
  fcb search ROOT --workspace --whole-file --progressive\n\
      (--respect-ignores | --include-excluded) [--directory DIR | --directory-hex HEX | --file FILE | --file-hex HEX]\n\
      --text TEXT [--ignore-case] [--count-all] [--json | --stream]\n\
  DIR and FILE are relative to ROOT. Their ancestor ignore rules still apply.\n\
  --identifier NAME, --query EXPRESSION and finite-width --regex PATTERN also\n\
  use this shared native service. Regex adds --max-regex-work 0..1073741824,\n\
  default 67108864, shared across every file and bounded worker step.\n\
Discovery and reading interleave; total file/path counts have no catalog quota.\n\
Four 256-entry catalog pages are retained, independent of files visited. Paths,\n\
depth, pending directories, rule evaluation and source I/O remain bounded;\n\
reported omissions make coverage partial. Order is provisional discovery order.\n\
Choose exactly one discovery policy: --respect-ignores reads bounded repository\n\
rules; --include-excluded searches ignored/generated files without rule reads.\n\
Explicit --max-files and capture/window controls are rejected. Text searches\n\
accept --encoding auto|utf8|utf16le|utf16be, including BOM-less UTF-16. Query\n\
limit: 1024 bytes; --limit: 1..256, or 0 with --count-all;\n\
--max-scan-bytes: 1..4294967296 (default 256 MiB); read calls: 1048576.\n\
--skip-matches and --count-all retain exact witnesses independently of counts.\n\
Expressions scan/count admitted files to establish same-file predicates.\n\
JSON uses fcb.progressive-search/1; explicit --stream uses\n\
fcb.progressive-search-stream/1 start/progress/match/terminal records.\n\
JSON admission failure returns one error document; stream exhaustion retains\n\
delivered records and a partial terminal. Cancellation retains finalized hits.\n\
A new invocation/offset starts a new live walk, not an immutable continuation.\n\n\
Progressive project regex over bounded complete captures:\n\
  fcb search ROOT --workspace --progressive --regex PATTERN\n\
      (--respect-ignores | --include-excluded) [--directory DIR | --file FILE]\n\
      [--skip-matches N] [--limit 0..256] [--json | --stream]\n\
This route visits beyond the frozen catalog prefix without --whole-file. It\n\
captures at most 1 MiB original/decoded bytes per member, retains at most 32 MiB\n\
of matching sources, and counts every completely scanned admitted member.\n\
Oversized, malformed and limited members make coverage partial, never no-match.\n\
Regex work is separately bounded to 67108864 transitions/member and 268435456\n\
transitions/invocation. --max-scan-bytes admits 1..4294967296 bytes of source I/O.\n\
JSON/NDJSON use the same progressive schemas; strategy and capture_limits_applied\n\
identify bounded captures. Long matches retain exact ranges and clipped witnesses\n\
with witness_complete:false. --limit 0 counts without storing result rows.\n\
Adding --whole-file selects continuous finite-width Regex with independent\n\
source-I/O and matcher-work limits instead. --ignore-case and explicit\n\
capture/window limits remain rejected on both Regex routes.\n\n\
File-window options: --offset DECIMAL --bytes DECIMAL --limit DECIMAL\n\
                     --encoding auto|utf8|utf16le|utf16be\n\
--limit also bounds workspace result/listing rows; -- ends options.\n\
File defaults: offset 0, 65536 visible source bytes, 100 stored matches.\n\
Limits: 262144 visible bytes, 4096 stored matches, 8 MiB response.\n\
Far-offset text requires --encoding; --raw-hex searches original bytes.\n\
Window/stdin --ignore-case uses Unicode lowercase comparison for --text only.\n\
Window/stdin --count-all counts text or raw matches after retained rows fill.\n\
scope_match_count_complete certifies only the retained scope; match_count_complete\n\
also requires whole observed-file coverage. Omitted rows still exit 3. Neither\n\
option reads beyond --bytes or fills unobserved source gaps.\n\
Headless directory scans require --workspace. Indexed workspace mode does not\n\
accept stdin, window offsets, raw-byte queries or an encoding override.\n\
Frozen-catalog whole-file workspace mode accepts raw bytes and explicit encoding.\n\
IDs are response-local. Decoded offsets are window-local UTF-8, not file bytes.\n\
Human source output escapes terminal controls; JSON retains logical text.\n\
Exit: 0 complete, 1 complete no-match, 2 error, 3 partial/truncated, 130 canceled.\n\
Native macOS executable: fcb [PATH] or fcb open PATH launches a compatible app.\n\
Direct app builds include Contents/MacOS/fcb; FCB_APP_BUNDLE selects an app path.\n\
ROOT authorizes native discovery; reader options require read or open --json.\n\
Direct app: fcb open FILE [--root DIR] [--line N] opens FILE under DIR or its parent.\n\
Relative file and root paths use the invoking directory; DIR must contain FILE.\n\
Launch success means submitted, not project-ready. In-process services and other\n\
platforms remain headless; sandboxed apps require their native folder picker.\n\
All new CLI routes are implemented-unqualified; native product gates remain open.\n";

pub(crate) fn help(json: bool, out: &mut Output) -> Result<u8, AppError> {
    if json { begin(out, "help")?; out.literal(",\"text\":")?; out.quoted(HELP)?; out.literal("}\n")?; }
    else { out.literal(HELP)?; }
    Ok(EXIT_OK)
}

pub(crate) fn capabilities(args: &Arguments, out: &mut Output) -> Result<u8, AppError> {
    let diagnostic = args.command == Command::Doctor;
    let command = if diagnostic { "doctor" } else { "capabilities" };
    let implemented = "implemented-unqualified";
    let file_state = if input::NATIVE_FILE_SUPPORTED { implemented } else { "unavailable" };
    let launch_state = if cfg!(target_os = "macos") { implemented } else { "unavailable" };
    let rows = [
        ("bounded-stdin-reading", implemented, "Explicit input only; EOF required within byte cap."),
        ("named-file-range-reading", file_state, "One regular file; no full-file capture prerequisite."),
        ("file-inspection", file_state, "Metadata only; recursive catalog requires explicit --workspace."),
        ("exact-window-text-search", implemented, "Decoded UTF-8/UTF-16 literal search; optional Unicode lowercase comparison and scoped exhaustive counts."),
        ("exact-window-byte-search", implemented, "Overlapping original-byte matcher; optional scoped exhaustive counts, no case conversion."),
        ("lossless-json-output", implemented, "One bounded document; decimal-string integers and Unix path hex."),
        ("native-gui", "unavailable", "AppKit/Metal composition is not implemented in this binary."),
        ("native-app-launch", launch_state, "Binary-only handoff to a compatible installed app; no installation probe or in-process renderer. Native readiness is not established."),
        ("workspace-cli-search", file_state, "Explicit discovery, native paths, indexed captures or whole-file streaming; --respect-ignores separately admits bounded repository rules."),
        ("progressive-workspace-content-search", file_state, "Explicit --progressive with --respect-ignores or --include-excluded interleaves bounded discovery and whole-file search without an aggregate catalog cap; separate JSON/NDJSON schemas and truthful omissions."),
        ("persistent-cli-index", "unavailable", "No store is opened or implicitly created."),
        ("markdown-preview", "unavailable", "No integrated upstream document renderer in this lane."),
        ("regex-search", implemented, "Explicit --regex over retained UTF-8/UTF-16 windows or captured workspaces, plus finite-width --whole-file scans; case-sensitive NFA, original-byte witnesses, explicit invocation-wide work limits."),
        ("trail-export", "unavailable", "No source packs or destinations are written."),
    ];
    if args.json {
        begin(out, command)?;
        out.literal(",\"qualification\":\"pending-independent-RCH\",\"native_ready\":false,\"mode\":")?;
        out.quoted(if diagnostic { "static-capabilities-only" } else { "headless-source-tools" })?;
        out.literal(",\"source_scanned\":false,\"features\":[")?;
        for (index, (name, state, reason)) in rows.iter().enumerate() {
            if index != 0 { out.literal(",")?; }
            out.literal("{\"name\":")?; out.quoted(name)?;
            out.literal(",\"state\":")?; out.quoted(state)?;
            out.literal(",\"reason\":")?; out.quoted(reason)?; out.literal("}")?;
        }
        out.literal("],\"whole_file_search\":{\"state\":")?; out.quoted(file_state)?;
        out.literal(",\"stream_flag\":\"--stream\",\"stream_schema\":\"fcb.search-stream/1\",\"stream_identity_scope\":\"invocation-local\",\"stream_max_record_bytes\":\"8388608\",\"stream_max_output_bytes\":\"268435456\",\"stream_terminal_required\":true,\"ordinary_json_single_document\":true,\"flag\":\"--whole-file\",\"count_all_flag\":\"--count-all\",\"match_offset_flag\":\"--skip-matches\",\"match_offset_scope\":\"observed-matches-in-catalog-order\",\"result_window_reopens_source\":true,\"ignore_case_flag\":\"--ignore-case\",\"identifier_flag\":\"--identifier\",\"regex_flag\":\"--regex\",\"regex_requires_finite_width\":true,\"regex_work_flag\":\"--max-regex-work\",\"regex_default_max_work\":\"67108864\",\"regex_work_scope\":\"invocation\",\"regex_match_semantics\":\"leftmost-longest-nonoverlapping\",\"expression_flag\":\"--query\",\"expression_predicate_scope\":\"same-observed-stream\",\"expression_requires_complete_input\":true,\"expression_counts_full_observation\":true,\"identifier_semantics\":\"whole-token-text-candidate\",\"identifier_case_sensitive\":true,\"identifier_case_insensitive\":true,\"case_insensitive_semantics\":\"unicode-lowercase\",\"normalization\":\"exact\",\"input_buffer_bytes\":\"16384\",\"default_max_scan_bytes\":\"268435456\",\"maximum_max_scan_bytes\":\"1099511627776\",\"retention\":\"literal-witnesses-only\"}}\n")?;
    } else {
        out.literal("FrankenCodeBrowser: headless source tools; independent verification pending.\n")?;
        if diagnostic { out.literal("Static diagnostic only: no source scans, benchmarks, database opens, or repairs.\n")?; }
        for (name, state, reason) in rows { out.literal(name)?; out.literal(": ")?;
            out.literal(state)?; out.literal(" — ")?; out.literal(reason)?; out.literal("\n")?; }
        out.literal("whole-file-streaming: ")?; out.literal(file_state)?;
        out.literal(" — explicit --whole-file; text, --query expressions or whole-token --identifier; optional --ignore-case and --count-all, global I/O budget, 16 KiB input buffer, literal witnesses only; --stream explicitly selects progressive terminal-framed NDJSON.\n")?;
    }
    Ok(EXIT_OK)
}

pub(crate) fn inspect(args: &Arguments, out: &mut Output,
    canceled: &mut impl FnMut() -> bool) -> Result<u8, AppError> {
    let path = input::absolute(args.file.as_deref().ok_or(AppError::InvalidRange)?)?;
    let (_file, metadata) = input::open_regular(&path)?;
    if canceled() { return Err(AppError::Canceled); }
    if args.json {
        begin(out, "inspect")?; out.literal(",\"path\":")?; out.path(&path)?;
        out.literal(",\"selected_parent\":")?;
        if let Some(parent) = path.parent() { out.path(parent)?; } else { out.literal("null")?; }
        out.literal(",\"scope\":\"named-file-only\",\"regular_file\":true,\"observed_length\":")?;
        out.integer(metadata.len())?;
        out.literal(",\"payload_bytes_read\":\"0\",\"snapshot_guarantee\":\"metadata-observation-only\"}\n")?;
    } else {
        out.literal("Source ")?; out.path(&path)?;
        out.literal("\nObserved bytes: ")?; out.literal(&metadata.len().to_string())?;
        out.literal("\nRegular file; payload bytes read: 0. No directory scan or atomic snapshot claim.\n")?;
    }
    Ok(EXIT_OK)
}

pub(crate) fn source(args: &Arguments, loaded: &Loaded, out: &mut Output,
    budget: &ResourceBudget, canceled: &mut impl FnMut() -> bool) -> Result<u8, AppError> {
    let view = BrowserSession::new(owner()).open_extent(loaded.extent.clone())?;
    let options = ExtentQueryOptions { generation: generation(), max_matches: args.limit };
    if let Some(Needle::Raw(needle)) = args.needle.as_ref() {
        let mut query = ExtentQuery::raw_with_counting(&view, loaded.visible, needle, options,
            args.count_all, budget, allocation(21))?;
        return search_result(args, loaded, &mut query, 0, "original-bytes", out, canceled);
    }
    let (text, header, encoding) = decode_source(args, loaded, &view, budget, canceled)?;
    if let Some(Needle::Text(needle)) = args.needle.as_ref() {
        let matching = ExtentTextOptions { case_sensitive: !args.ignore_case, count_all_matches: args.count_all };
        let mut query = ExtentQuery::text_with_options(&text, needle, options, matching, budget, allocation(21))?;
        return search_result(args, loaded, &mut query, header, encoding_name(encoding), out, canceled);
    }
    let complete = whole_scope(loaded, text.range(), header);
    if args.json {
        begin(out, "read")?; describe_source(loaded, out)?;
        out.literal(",\"encoding\":")?; out.quoted(encoding_name(encoding))?;
        out.literal(",\"visible_range\":")?; out.range(text.range())?;
        out.literal(",\"whole_file_complete\":")?; out.boolean(complete)?;
        out.literal(",\"first_line\":")?;
        match text.first_line_number() { Some(line) => out.integer(line)?, None => out.literal("null")? }
        out.literal(",\"has_replacements\":")?; out.boolean(text.has_replacements())?;
        out.literal(",\"text\":")?; out.quoted(text.text())?;
        out.literal(",\"original_hex\":")?; out.hex(view.raw_selection(text.range())?)?;
        out.literal(",\"next_offset\":")?;
        match text.next_offset() { Some(offset) => out.integer(offset.get())?, None => out.literal("null")? }
        out.literal("}\n")?;
    } else {
        out.literal("[source bytes ")?; out.literal(&text.range().start().get().to_string())?;
        out.literal("..")?; out.literal(&text.range().end().get().to_string())?;
        out.literal(if complete { "; complete observed text; escaped controls]\n" }
            else { "; PARTIAL source window; escaped controls]\n" })?;
        out.human_text(text.text())?;
        if !text.text().ends_with('\n') { out.literal("\n")?; }
        if text.has_replacements() { out.literal("[malformed input displayed with replacements; original bytes preserved]\n")?; }
    }
    Ok(if complete { EXIT_OK } else { EXIT_PARTIAL })
}

/// All retained-window query modes share the same decoder and original-byte
/// boundaries. In particular, an explicit far-offset UTF-16 window does not
/// become UTF-8 merely because that window no longer contains its file's BOM.
pub(crate) fn decode_source(args: &Arguments, loaded: &Loaded,
    view: &fcb::search::ExtentView, budget: &ResourceBudget,
    canceled: &mut impl FnMut() -> bool)
    -> Result<(fcb::search::ExtentText, u64, DetectedEncoding), AppError> {
    let encoding = match args.encoding {
        Encoding::Auto => fcb::source::detect_encoding(loaded.extent.bytes()),
        Encoding::Utf8 => DetectedEncoding::Utf8 { has_bom: loaded.extent.range().start().get() == 0
            && loaded.extent.bytes().starts_with(&[0xef, 0xbb, 0xbf]) },
        Encoding::Utf16Le => DetectedEncoding::Utf16Le,
        Encoding::Utf16Be => DetectedEncoding::Utf16Be,
    };
    let header = if loaded.extent.range().start().get() == 0 {
        let bytes = loaded.extent.bytes();
        match encoding {
            DetectedEncoding::Utf8 { has_bom: true } if bytes.starts_with(&[0xef, 0xbb, 0xbf]) => 3,
            DetectedEncoding::Utf16Le if bytes.starts_with(&[0xff, 0xfe]) => 2,
            DetectedEncoding::Utf16Be if bytes.starts_with(&[0xfe, 0xff]) => 2,
            _ => 0,
        }
    } else { 0 };
    let text = view.decode(loaded.visible, encoding, generation(), budget, allocation(20), &mut *canceled)?;
    Ok((text, header, encoding))
}

fn search_result(args: &Arguments, loaded: &Loaded, query: &mut ExtentQuery<'_, '_>,
    header: u64, mode: &str, out: &mut Output, canceled: &mut impl FnMut() -> bool) -> Result<u8, AppError> {
    while query.state() == ExtentQueryState::Pending { query.step(64 * 1024, generation(), &mut *canceled)?; }
    let scope_complete = query.scope_complete();
    let whole = scope_complete && whole_scope(loaded, query.scope(), header);
    let truncated = query.results_truncated();
    let raw = matches!(args.needle.as_ref(), Some(Needle::Raw(_)));
    if args.json {
        begin(out, "search")?; describe_source(loaded, out)?;
        out.literal(",\"mode\":")?; out.quoted(mode)?;
        out.literal(",\"case_sensitive\":")?;
        if raw { out.literal("null")?; } else { out.boolean(!args.ignore_case)?; }
        out.literal(",\"normalization\":")?;
        if raw { out.literal("null")?; } else { out.quoted("exact")?; }
        out.literal(",\"case_insensitive_semantics\":")?;
        if args.ignore_case { out.quoted("unicode-lowercase")?; } else { out.literal("null")?; }
        out.literal(",\"count_all_matches\":")?; out.boolean(args.count_all)?;
        out.literal(",\"scope\":")?; out.range(query.scope())?;
        out.literal(",\"scope_complete\":")?; out.boolean(scope_complete)?;
        out.literal(",\"whole_file_complete\":")?; out.boolean(whole)?;
        out.literal(",\"scope_match_count_complete\":")?; out.boolean(scope_complete)?;
        out.literal(",\"match_count_complete\":")?; out.boolean(whole)?;
        out.literal(",\"truncated\":")?; out.boolean(truncated)?;
        out.literal(",\"matches_seen\":")?; out.integer(query.matches_seen())?;
        out.literal(",\"stored_hits\":")?; out.integer(query.hits().len() as u64)?;
        out.literal(",\"scanned_input_bytes\":")?; out.integer(query.scanned_input_bytes())?;
        out.literal(",\"input_domain\":")?;
        out.quoted(if raw { "original-bytes" } else { "window-utf8" })?;
        out.literal(",\"hits\":[")?;
        for (index, hit) in query.hits().iter().enumerate() {
            if canceled() { return Err(AppError::Canceled); }
            if index != 0 { out.literal(",")?; }
            out.literal("{\"occurrence_id\":")?; out.integer(hit.occurrence_id())?;
            out.literal(",\"original_range\":")?; out.range(hit.original_range())?;
            out.literal(",\"window_utf8_range\":")?;
            if let Some(range) = hit.window_text_range() {
                out.literal("{\"start\":")?; out.integer(range.start().get())?;
                out.literal(",\"end\":")?; out.integer(range.end().get())?; out.literal("}")?;
            } else { out.literal("null")?; }
            out.literal("}")?;
        }
        out.literal("]}\n")?;
    } else {
        out.literal(if whole && !truncated { "Complete observed-file search\n" }
            else { "PARTIAL search (unseen source or omitted result rows)\n" })?;
        if args.ignore_case { out.literal("Comparison: Unicode lowercase; original source byte ranges\n")?; }
        for hit in query.hits() {
            out.literal("bytes ")?; out.literal(&hit.original_range().start().get().to_string())?;
            out.literal("..")?; out.literal(&hit.original_range().end().get().to_string())?; out.literal("\n")?;
        }
        out.literal("Matches seen: ")?; out.literal(&query.matches_seen().to_string())?;
        out.literal(if !scope_complete { " (lookahead count, not an exhaustive total)\n" }
            else if whole { " (complete observed-file count)\n" }
            else { " (complete retained-window count; unsearched source remains)\n" })?;
        if truncated { out.literal("Result rows omitted by --limit; count completeness is reported separately.\n")?; }
    }
    Ok(if !whole || truncated { EXIT_PARTIAL } else if query.matches_seen() == 0 { EXIT_NO_MATCH } else { EXIT_OK })
}

pub(crate) fn whole_scope(loaded: &Loaded, scope: ByteRange, header: u64) -> bool {
    loaded.extent.request_filled() && scope.start().get() == header
        && scope.end().get() == loaded.extent.observed_length().get()
        && matches!(loaded.extent.consistency(), ExtentConsistency::HostSupplied | ExtentConsistency::UnchangedMetadata)
}
pub(crate) fn encoding_name(encoding: DetectedEncoding) -> &'static str {
    match encoding {
        DetectedEncoding::Utf8 { .. } => "utf8", DetectedEncoding::Utf16Le => "utf16le",
        DetectedEncoding::Utf16Be => "utf16be", _ => "unsupported",
    }
}
pub(crate) fn begin(out: &mut Output, command: &str) -> Result<(), AppError> {
    out.literal("{\"schema\":")?; out.quoted(SCHEMA)?;
    out.literal(",\"status\":\"ok\",\"command\":")?; out.quoted(command)?;
    Ok(())
}
pub(crate) fn describe_source(loaded: &Loaded, out: &mut Output) -> Result<(), AppError> {
    out.literal(",\"identity_scope\":\"response-local\",\"owner\":\"1\",\"file_id\":\"1\",\"observation\":\"1\",\"query_generation\":\"1\",\"path\":")?;
    if let Some(path) = &loaded.path { out.path(path)?; } else { out.literal("null")?; }
    out.literal(",\"selected_parent\":")?;
    if let Some(parent) = loaded.path.as_deref().and_then(|p| p.parent()) { out.path(parent)?; } else { out.literal("null")?; }
    out.literal(",\"source_kind\":")?; out.quoted(if loaded.path.is_some() { "named-file" } else { "stdin" })?;
    out.literal(",\"observed_length\":")?; out.integer(loaded.extent.observed_length().get())?;
    out.literal(",\"captured_range\":")?; out.range(loaded.extent.range())?;
    out.literal(",\"requested_visible_range\":")?; out.range(loaded.visible)?;
    out.literal(",\"payload_bytes_read\":")?; out.integer(loaded.extent.bytes().len() as u64)?;
    out.literal(",\"read_calls\":")?; out.integer(loaded.read_calls)?;
    out.literal(",\"consistency\":")?;
    out.quoted(match loaded.extent.consistency() {
        ExtentConsistency::HostSupplied => "host-supplied-sequence", ExtentConsistency::UnchangedMetadata => "unchanged-metadata-not-atomic",
        ExtentConsistency::ChangedDuringRead => "changed-during-read", ExtentConsistency::ShortRead => "short-read",
        ExtentConsistency::MetadataUnavailable => "metadata-unavailable",
    })?;
    Ok(())
}
