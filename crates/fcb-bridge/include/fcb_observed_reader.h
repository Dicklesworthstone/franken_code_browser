#ifndef FCB_OBSERVED_READER_H
#define FCB_OBSERVED_READER_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Bounded observations of one explicitly opened regular file, including files
 * too large for a complete retained reader capture. These are synchronous
 * worker operations: never perform source I/O or final close on a redraw/input
 * callback. Opening is metadata-only. A byte-window request reads at most
 * 256 KiB plus 16 bytes of scalar/CRLF context and receives a fresh observation
 * identity. Line requests additionally scan a separately bounded prefix.
 * Separate windows are NOT a coherent whole-file snapshot.
 *
 * Four handles, including retiring in-flight handles, are admitted per loaded
 * library. Each retains at most eight observations. Retained/copy operations
 * use only those immutable bytes; eviction is an explicit unavailable error,
 * never permission to reread a live path under an old identity.
 *
 * Keep the selected file's or current root's native access grant alive through
 * close/drain. For project-relative open, root is absolute NUL-terminated UTF-8
 * (<=16384 bytes). relative_path_hex is bounded
 * lowercase hex (<=32768 chars) encoding exact native root-relative components,
 * including non-UTF8 names. Absolute paths, NUL, empty/dot/dotdot components and
 * observed symlinks are refused. Leaf no-follow/nonblocking open is enforced;
 * hostile ancestor replacement confinement is NOT claimed.
 *
 * An open descriptor continues to name its original file object after pathname
 * replacement. Explicitly open a NEW handle to follow the current pathname.
 * Source grants and filename labels do not establish old exact-anchor authority.
 *
 * Read operations return independently owned fcb.observed-reader/1 JSON
 * (<=8 MiB), released once by fcb_free_string from this library. A null result
 * means no response was delivered; it does not revoke previously retained
 * observations. Do not infer successful open or observation from non-null alone.
 */
typedef int32_t (*fcb_observed_reader_poll)(void *context);

/* No I/O. Zero means capacity/identity admission failed. */
uint64_t fcb_observed_reader_create(void);

/* poll/context, when supplied, remain valid through return. Poll executes only
 * on this calling worker, returns nonzero to cancel, and must not block, unwind,
 * mutate inputs or reenter the active reader. Input strings stay valid through
 * return. A loaded handle cannot be reopened. */
char *fcb_observed_reader_open(uint64_t handle, const char *root,
    const char *relative_path_hex, fcb_observed_reader_poll poll, void *context);

/* Metadata-only open of ONE explicitly selected file without a project grant.
 * absolute_path_hex is NUL-terminated lowercase hex (<=32768 chars) of the exact
 * absolute native path (<=16384 decoded bytes, <=256 components), including
 * non-UTF8 names. NUL, empty/dot/dotdot components and a final symlink or special
 * file are refused. The parent is neither inspected nor granted as a project.
 * Ancestor replacement confinement is not claimed. Keep this selected file's
 * native grant through close/drain. Inputs/poll obey the open contract above;
 * success has the same info schema, exact absolute path and zero payload I/O.
 * Either opener loads the handle once; callers cannot switch its source. */
char *fcb_observed_reader_open_file(uint64_t handle, const char *absolute_path_hex,
    fcb_observed_reader_poll poll, void *context);
char *fcb_observed_reader_info(uint64_t handle);

/* bytes is 4..262144; offset is an absolute original-byte position. Explicit
 * decoding: 1=UTF-8, 2=UTF-16LE, 3=UTF-16BE. This is bounded logical text, not
 * whole-paragraph shaping, global line numbering or a new whole-file digest. */
char *fcb_observed_reader_window(uint64_t handle, uint64_t offset,
    uint64_t bytes, uint64_t encoding, fcb_observed_reader_poll poll, void *context);

/* Observe the end of the same opened file at its current descriptor length.
 * Window byte limits and encoding values apply. Returns command "tail" with
 * a new observation ending at the observed EOF. On files larger than the
 * requested window, up to three bytes of its budget accommodate boundary
 * alignment. No prefix scan or pathname reopen is performed. A length change
 * during admission or changed read metadata prevents publication. */
char *fcb_observed_reader_tail(uint64_t handle, uint64_t bytes, uint64_t encoding,
    fcb_observed_reader_poll poll, void *context);

/* Locate physical lines by scanning from byte zero of the SAME opened file
 * object. Retain the selected bytes during that scan; never reread the located
 * range or reuse line checkpoints from an earlier observation. CR, LF and CRLF
 * terminate physical lines; a final terminator does not add a phantom line.
 * Explicit encoding values are the same as window. No whole-file capture or
 * per-line index is allocated.
 *
 * first_line is one-based; line_count is 1..4096. max_bytes is 4..262144 and
 * bounds retained selected source, with bounded decoder context in addition.
 * max_scan_bytes is 1..4294967296 (4 GiB); a separate read-call bound applies.
 * Success returns command "lines", a fresh retained observation and its
 * line_navigation provenance. Retained replay preserves that provenance
 * without source I/O. Metadata consistency is not an atomic snapshot promise.
 * Missing-at-EOF, scan/call/output limits, changed source and cancellation are
 * explicit errors that leave previously accepted observations intact. A limit
 * is never proof that the requested line does not exist.
 */
char *fcb_observed_reader_lines(uint64_t handle, uint64_t first_line,
    uint64_t line_count, uint64_t max_bytes, uint64_t max_scan_bytes,
    uint64_t encoding, fcb_observed_reader_poll poll, void *context);

/* Resolve a one-based physical line and typed one-based logical column by
 * scanning the SAME opened descriptor from byte zero. column_kind is
 * 1=Unicode scalar, 2=UTF-16 code unit, 3=decoded UTF-8 byte. Tabs count as one
 * unit; a leading BOM and CR/LF/CRLF terminators do not count as content.
 * A content-end caret is valid. Interior UTF-8 scalar bytes and UTF-16
 * surrogate splits are refused rather than rounded to another position.
 *
 * max_bytes is 4..262144 for bounded context around the resolved point; the
 * complete physical line need not fit. max_scan_bytes is 1..4294967296 and a
 * separate 1048576-read-call cap applies. Both the point and its context bytes
 * come from this same scan, with bounded scratch independent of line length.
 * No old line index or locate-then-reread route can combine different source.
 *
 * Success returns command "position" with a fresh retained observation and
 * position_navigation: line, column, column_kind, original_offset, the
 * page-local window_utf8_offset, scan/retention limits and actual read work.
 * Retained/copy/selection receipts preserve the original page's navigation
 * evidence even when copying only part of it. This is an observed logical
 * location, not whole-file immutability or native grapheme/shaping proof.
 * Missing-at-EOF, work limits, changed metadata and cancellation are distinct
 * errors; previously accepted observations stay available.
 */
char *fcb_observed_reader_position(uint64_t handle, uint64_t line, uint64_t column,
    uint64_t column_kind, uint64_t max_bytes, uint64_t max_scan_bytes,
    uint64_t encoding, fcb_observed_reader_poll poll, void *context);

/* No payload reread. Both commands require an exact retained observation ID.
 * Copy returns original bytes as hex, never silently truncated or decoded. */
char *fcb_observed_reader_retained(uint64_t handle, uint64_t observation);
char *fcb_observed_reader_copy(uint64_t handle, uint64_t observation,
    uint64_t start, uint64_t end);

/* Stream a FRESH original-byte range from the SAME admitted file object to an
 * explicitly chosen NEW absolute destination. start/end are zero-based u64
 * offsets; start<=end and end-start<=4294967296 (4 GiB). The source may be much
 * larger than that and the range may span any number of reader windows. Empty
 * ranges create empty files. No decoding, BOM removal, old-observation replay,
 * whole-file buffer, pathname reopen or overwrite occurs.
 *
 * destination is NUL-terminated UTF-8, at most 16384 native bytes; only that bound
 * plus its terminator is inspected. Keep the admitted source and selected write
 * grants through return. This synchronous worker operation reserves its 64 KiB
 * buffer and terminal response before creation and caps read/write calls at
 * 1048576 each. A native filesystem syscall itself may block despite cancellation.
 *
 * ALWAYS deliver the terminal receipt, including after cancellation or close.
 * Entered writers return fcb.observed-reader-export/1 JSON (<=256 KiB), with fresh
 * export_observation identity, original_range, before/after lengths, explicit
 * non-atomic consistency, source/read/write counters, actual bytes_written and
 * written_sha256 of only the prefix successfully written. The digest is null
 * iff no destination was created. complete means all requested bytes reached
 * the destination; it is independent of consistency and synchronization.
 * effect distinguishes none, created-incomplete, written and file/parent sync.
 * Cancellation, changed source or an I/O error may coexist with a complete file.
 * Partial files remain for inspection and are never deleted or automatically
 * retried. source_reopened, whole_file_immutable, overwritten and
 * power_loss_qualified are false. Matching metadata is not an atomic snapshot.
 *
 * Invalid handles/arguments or admission failures return the ordinary error
 * schema only BEFORE destination effects. A null or malformed reply is UNKNOWN
 * delivery, never proof of rollback or permission to replay. Existing retained
 * windows keep their original bytes and identities. Poll/context obey the
 * worker lifetime above; cancel/close may revoke work without discarding its
 * write receipt. Free every non-null receipt once with fcb_free_string.
 */
char *fcb_observed_reader_export_range_cancelable(uint64_t handle,
    uint64_t start, uint64_t end, const char *destination,
    fcb_observed_reader_poll poll, void *context);

/* Resolve one nonempty selection in the accepted observation's displayed
 * logical text. utf8_start/end are half-open UTF-8 byte offsets LOCAL to that
 * text, not native UTF-16 units or absolute source offsets. The native host
 * supplies whole grapheme boundaries and verifies the reply against the
 * currently displayed observation before permitting copy.
 *
 * Returns command "resolve-selection", selection_namespace "native-text",
 * window_original_range, window_utf8_range, exact absolute original_range,
 * decoded text, original_hex and contains_replacements. All observation and
 * extent digest fields are preserved; additional source I/O counters are zero.
 * At most 256 KiB of selected original bytes is admitted. Empty/reversed,
 * split-scalar, past-end and evicted-observation selections fail explicitly.
 * A malformed-byte replacement is disclosed; exact hex keeps those bytes.
 * No clipboard side effect, source reread or whole-file capture is implied.
 */
char *fcb_observed_reader_resolve_selection(uint64_t handle, uint64_t observation,
    uint64_t utf8_start, uint64_t utf8_end);

/* Exact case-sensitive decoded-text search from byte zero of the SAME opened
 * file object. Runs on a worker, polling cooperatively between bounded reads.
 * generation is nonzero and strictly increases on each valid query attempt.
 * needle is NUL-terminated UTF-8, 1..4096 bytes; encoding has the window values.
 * max_matches is 0..256; max_scan_bytes is 0..4294967296 (4 GiB). A separate
 * 1048576-call bound also applies. A zero hit limit probes for one actual match;
 * a byte/call/hit limit or unsupported decoding reports incomplete coverage.
 *
 * A fresh search_observation identifies the continuous observed sequence, NOT
 * an atomic snapshot. Before/after metadata, scanned bytes, matches seen and
 * retained hits are separate fields. One accepted query and its literal
 * witness are retained independently of the eight window observations. Failed
 * or canceled replacements preserve the previous accepted query under its
 * original generation. A null/late reply does not prove state was unchanged.
 */
char *fcb_observed_reader_find(uint64_t handle, uint64_t generation,
    const char *needle, uint64_t encoding, uint64_t max_matches,
    uint64_t max_scan_bytes, fcb_observed_reader_poll poll, void *context);

/* Opt-in complete counting under the same scan/read-call limits. Reaching
 * max_matches limits retained rows/witness bytes only; scanning continues.
 * count_all_matches=true and match_count_complete identify these receipts.
 * A complete count may have truncated=true with state=complete-observed-input.
 * Partial scans never claim an exhaustive count. Legacy find above preserves
 * its stop-at-first-overflow behavior.
 */
char *fcb_observed_reader_find_counted(uint64_t handle, uint64_t generation,
    const char *needle, uint64_t encoding, uint64_t max_matches,
    uint64_t max_scan_bytes, fcb_observed_reader_poll poll, void *context);

/* Explicit matching/count policy. Both flags are exactly 0 or 1. case_sensitive
 * zero uses the shared Unicode lowercase semantics, without canonical
 * normalization/full case folding. Existing find calls remain case-sensitive.
 * Limits, cancellation, generation consumption and observation honesty match
 * find above; max_matches=0 supports count-only scans when count_all_matches=1.
 *
 * find and search-hit echo mode=exact-decoded-text or unicode-lowercase-text,
 * plus case_sensitive. Lowercase find has null literal_original_hex/SHA because
 * no one literal proves every spelling; each hit row carries witness_sha256.
 * The selected search-hit supplies its exact original text/original_hex/SHA.
 * retained_witness_bytes is one shared witness for exact search or the sum of
 * retained original ranges for lowercase search, at most 12*needle UTF-8 bytes
 * per retained occurrence. Expansions retain whole contributing source scalars;
 * occurrence IDs are distinct even when original ranges overlap or coincide.
 * observe_hit verifies the selected bytes and spelling in a NEW observation.
 */
char *fcb_observed_reader_find_matching(uint64_t handle, uint64_t generation,
    const char *needle, uint64_t encoding, uint64_t case_sensitive,
    uint64_t count_all_matches, uint64_t max_matches, uint64_t max_scan_bytes,
    fcb_observed_reader_poll poll, void *context);

/* Additive search mode: 0=literal text, 1=whole-token occurrences, 2=bounded
 * content expression. mode and
 * boolean flags are checked; unknown values are never coerced. Text preserves
 * the matching/count semantics above. Occurrences supports exact case or Unicode
 * lowercase matching and a valid shared identifier of at most 1024 UTF-8 bytes. ASCII letters,
 * digits, '_' and '$' plus conservative non-ASCII runs define token boundaries;
 * names cannot begin with an ASCII digit. No Unicode normalization, compiler
 * binding or exclusion of comments/string literals is implied.
 *
 * Occurrence receipts carry mode/realized_mode="whole-token-occurrences",
 * requested_mode="occurrences", evidence_level="whole-token-text-candidate",
 * includes_comments_and_literals=true and compiler_resolved/semantic_complete
 * false. Count-only and bounded partial coverage remain separate from rows.
 * Read boundaries, byte limits and malformed input are not inferred EOF.
 *
 * Expression mode uses the shared bounded query syntax: quoted phrases,
 * conjunctions and exclusions, at most 1024 UTF-8 bytes / 64 tokens. Metadata
 * filters (path:/lang:/type:, including exclusions) are refused before payload
 * I/O with OBSERVED_READER_EXPRESSION_SCOPE_UNSUPPORTED. Parser errors retain
 * QUERY_* codes. Both exact and Unicode-lowercase text policies are supported.
 * All predicates must qualify on the SAME complete observed sequence before
 * any primary matches publish. Even count_all_matches=0 scans/counts the full
 * bounded input; max_matches limits only retained rows. Zero supports counting.
 *
 * Expression find/search-hit carry requested_mode="expression",
 * mode/realized_mode="decoded-text-expression", expression (the full raw query),
 * primary_needle, query_syntax="fcb-bounded-expression/1" and predicate_scope=
 * "same-observed-stream". expression_qualified is null on incomplete/unsupported
 * input, false on a completed sequence with no qualifying primary matches, or
 * true with a positive total (possibly zero retained rows after limits/skips).
 * Null/false never exposes primary candidates or tentative counts.
 * Find needle echoes the FULL raw expression; literal_text, literal witnesses
 * and hit ranges describe only the PRIMARY. Lowercase per-hit witnesses retain
 * exact original spelling/bytes as above. Completion remains observed metadata
 * consistency, never an atomic-snapshot claim.
 */
char *fcb_observed_reader_find_mode(uint64_t handle, uint64_t generation,
    const char *needle, uint64_t encoding, uint64_t mode, uint64_t case_sensitive,
    uint64_t count_all_matches, uint64_t max_matches, uint64_t max_scan_bytes,
    fcb_observed_reader_poll poll, void *context);

/* Retain a later result page by rescanning from byte zero and skipping the
 * first start_after matching occurrences. Modes/flags and all limits match
 * find_mode. Skipped occurrences spend the SAME byte/read-call budgets, so a
 * large offset cannot create unbounded work. Zero selects the first page;
 * offsets beyond observed matches return no rows and preserve honest coverage.
 *
 * Every call requires a fresh generation and creates a NEW search_observation
 * of the live opened file. Pages from separate calls are not one immutable
 * capture: source edits may change counts, order and positions. The host must
 * label this as a rescan and must not combine results under an old identity.
 * Failed/canceled attempts preserve the previously accepted query as above.
 *
 * All find/search-hit receipts add page_start_after, skipped_matches (the lesser
 * of the requested skip and matches_seen), and page_has_more_matches (a known
 * match AFTER the retained page). Existing entry points use page_start_after=0.
 * A false page_has_more_matches does not prove EOF on an incomplete scan.
 * matches_seen counts from byte zero; retained row index/hit_index is local to
 * this page, while occurrence_id remains the one-based whole-input ordinal.
 * truncated includes skipped rows; completion/count/retention remain separate.
 * observe_hit and retained history preserve page_start_after in find_hit.
 */
char *fcb_observed_reader_find_page(uint64_t handle, uint64_t generation,
    const char *needle, uint64_t encoding, uint64_t mode, uint64_t case_sensitive,
    uint64_t count_all_matches, uint64_t start_after, uint64_t max_matches,
    uint64_t max_scan_bytes, fcb_observed_reader_poll poll, void *context);

/* Continuous finite-width Regex with the same decoder, observation, paging and
 * cancellation rules as find_page. Existing numeric find modes are unchanged.
 * pattern is NUL-terminated UTF-8, at most 1024 bytes; the compiler admits at
 * most 256 states and a finite maximum width of at most 255 Unicode scalars.
 * Unbounded repetitions return REGEX_UNBOUNDED_MATCH before source I/O. The
 * complete-capture Regex APIs keep their existing syntax and size limits.
 * Matching is case-sensitive, leftmost-longest and nonoverlapping. count_all
 * is 0/1. max_transitions is 0..1073741824, separate from max_scan_bytes; a
 * work cutoff reports state="work-limit", incomplete counts and only already
 * finalized prefix hits. Read boundaries and I/O cutoffs are not EOF.
 *
 * Find/search-hit receipts use requested_mode="regex", mode/realized_mode=
 * "decoded-text-regex", regex_pattern, regex_syntax="fcb-bounded-regex/1",
 * match_semantics="leftmost-longest-nonoverlapping", anchor_scope=
 * "observed-stream", and decimal-string regex_transitions/max_regex_work.
 * needle is the pattern; literal_text/literal_original_hex/literal_sha256 are
 * null. Every row has its own witness_sha256; search_hit returns that exact
 * text and original_hex with no source I/O. Retention is
 * "match-witnesses-and-bounded-context". Escaped \0 can match embedded NULs;
 * the pattern itself remains a C string.
 *
 * Retained excerpts and history preserve original pattern provenance.
 * observe_hit verifies the old matched bytes/text against a NEW observation;
 * it does not re-run assertions or establish current longest-match selection.
 * find_hit uses anchor_scope="original-search-observation" and
 * regex_revalidated=false. Changed matched bytes refuse navigation without
 * replacing the prior accepted page. Pointer/callback lifetimes match find_page.
 */
char *fcb_observed_reader_find_regex_page(uint64_t handle, uint64_t generation,
    const char *pattern, uint64_t encoding, uint64_t count_all_matches,
    uint64_t start_after, uint64_t max_matches, uint64_t max_scan_bytes,
    uint64_t max_transitions, fcb_observed_reader_poll poll, void *context);

/* Exact original-byte Find. The needle is a byte pointer and length, not a
 * C string or hexadecimal text: embedded NUL, BOMs, malformed text and partial
 * Unicode units are all searchable. needle_bytes is 1..1024; null, empty and
 * oversized needles are refused before dereferencing. The admitted bytes must
 * remain readable and stable through return, including cancellation callbacks.
 *
 * encoding remains 1/2/3 for a later explicit decoded display; it never changes
 * byte matching. count_all_matches is exactly 0/1. start_after, max_matches,
 * max_scan_bytes, query generations, cancellation and live-rescan semantics
 * match find_page. Existing text entry points keep their modes and ABI.
 *
 * Reports use requested_mode/realized_mode="raw-bytes", exact case policy,
 * needle=null and canonical lowercase needle_hex. literal_text and the selected
 * search-hit text are null; original_range/original_hex are authoritative.
 * Empty result sets still retain the exact needle_hex. A raw search can complete
 * on malformed text because it does not require Unicode decoding.
 *
 * search_excerpt and observe_hit open raw hits as explicit original-byte pages:
 * text_kind="original-bytes", text=null, has_replacements=null,
 * text_unavailable_reason="raw-bytes", and find_hit.decoded_utf8_range=null.
 * visible_range/original_hex equal the exact byte_window; boundaries_adjusted
 * is false and first_physical_line is null. They must not be presented as a
 * decoded text selection. Captured excerpts require no extra source read even
 * when a byte-limited scan stopped inside a scalar. Fresh context still verifies
 * the retained original bytes before publishing a new observation.
 */
char *fcb_observed_reader_find_bytes_page(uint64_t handle, uint64_t generation,
    const uint8_t *needle, uint64_t needle_bytes, uint64_t encoding,
    uint64_t count_all_matches, uint64_t start_after, uint64_t max_matches,
    uint64_t max_scan_bytes, fcb_observed_reader_poll poll, void *context);

/* Zero-based hit_index must belong to the current accepted query generation.
 * Returns the retained literal text/bytes and original-byte range, plus bounded
 * context captured by the same search, with no source reread. Each result admits
 * up to 160 original bytes before/after the match. Context never extends scan
 * limits; requested/actual ranges and complete report a clipped suffix. The
 * context object includes original_hex and, when scalar boundaries permit,
 * text, text_original_range, match_decoded_range and text_has_replacements.
 * Unavailable text carries text_unavailable_reason; original bytes remain exact.
 * Find receipts declare literal-witnesses-and-bounded-context retention and
 * retained_context_bytes independently of witnesses and observation history.
 * A host may explicitly request a NEW window and verify the witness against
 * those bytes; it must never label that window as the old search observation.
 */
char *fcb_observed_reader_search_hit(uint64_t handle, uint64_t generation,
    uint64_t hit_index);

/* Open the accepted hit's captured excerpt in the eight-page reader history.
 * This performs no stat or source I/O. The returned search-excerpt page has a
 * fresh page identity, host-supplied-sequence consistency, zero observation and
 * additional I/O counters, and retained_search_context provenance naming the
 * original query/observation/occurrence plus requested/actual excerpt ranges.
 * find_hit.verification is retained-original-search-bytes; this does not verify
 * the current file. Selection/copy and retained-window replay work after query
 * replacement until the page is evicted. Incomplete scalar context is refused
 * without reading missing bytes or changing retained history. Info reports
 * retained_copied_bytes separately because page copies can exceed source I/O.
 * poll/context follow the same worker lifetime contract as observe_hit.
 */
char *fcb_observed_reader_search_excerpt(uint64_t handle, uint64_t generation,
    uint64_t hit_index, fcb_observed_reader_poll poll, void *context);

/* Activate an accepted search hit by zero-based index. Context is freshly read
 * from the opened descriptor and its original hit bytes must equal the retained
 * literal witness. Changed/unavailable bytes return an error; old observations
 * remain readable. Success returns a NEW observation plus verified find_hit
 * provenance and page-local decoded UTF-8 selection. It never reuses the old
 * search observation's identity. Context and window sizes are bounded by the
 * source service; window_bytes is 4..262144 and must contain the full hit plus
 * eight bytes of scalar/CRLF boundary slack for text queries. Occurrences
 * require 24 bytes of slack and always obtain adjacent scalar context even if
 * context_bytes=0. Both current token boundaries must also verify; a matching
 * old witness inside a now-longer identifier is refused. The retained find_hit
 * records its original mode and token_boundaries_verified, so history replay
 * remains qualified after another query replaces the active search.
 *
 * Expression activation verifies only the retained PRIMARY witness in the new
 * context, not the whole-file predicates. find_hit retains the original raw
 * expression, primary_needle and query_syntax with predicate_scope=
 * "original-search-observation", expression_qualified=true and
 * expression_revalidated=false. Its mode/case flags remain frozen. Retained
 * history keeps that small query provenance independently of active-query
 * replacement; it does not retain old full search tables or reread predicates.
 * Retained-window navigation afterward performs no file I/O.
 */
char *fcb_observed_reader_observe_hit(uint64_t handle, uint64_t generation,
    uint64_t hit_index, uint64_t context_bytes, uint64_t window_bytes,
    fcb_observed_reader_poll poll, void *context);

/* Cancellation revokes in-flight read delivery without waiting on source work.
 * Close removes authority immediately; its admission survives in-flight calls.
 * Entered exporters still deliver their terminal write-effect receipts.
 * Returns 1 on success, 0 for unknown/busy/exhausted handles. */
uint8_t fcb_observed_reader_cancel(uint64_t handle);
uint8_t fcb_observed_reader_close(uint64_t handle);

/* Compare two explicitly retained observed passages, including windows in files
 * larger than complete-capture admission. No stat, pathname reopen, payload
 * reread, decoding, or replacement observation occurs. Run on a worker. Distinct
 * before/after handles must belong to this loaded library; both owners are held
 * through the bounded response. Cancel/close of EITHER owner revokes delivery.
 * Concurrent use returns Busy without waiting; reciprocal pairs cannot deadlock.
 *
 * Each [start,end) is an absolute original-byte interval inside that exact
 * observation's requested_visible_range intersected with captured_range, at
 * most 262144 bytes. Decoder context outside that interval is not selectable.
 * Empty intervals at observed points are valid; unknown holes and evicted IDs
 * are explicit errors. Ranges may split UTF-8/UTF-16 units or malformed input.
 *
 * generation strictly increases per before handle across admitted attempts,
 * including cancellation and across separate comparison views. It is separate
 * from search generations. max_edit_distance <= 512; max_work <= 67108864.
 * Zero work/edit allowances are valid and may return unresolved regions.
 *
 * fcb.observed-reader/1 command=compare-ranges retains the before reader's normal
 * top-level owner/file/path header. comparison_scope=retained-observed-ranges;
 * before_input_range/after_input_range bound the absolute span partition.
 * before_source/after_source preserve each ORIGINAL owner/file/source_revision,
 * observation ID, path, encoding, requested/captured ranges, observed lengths,
 * extent SHA-256, consistency and original observation I/O receipt. Additional
 * I/O is zero, source_reopened=false and whole_file_comparison=false.
 * comparison_owner is a fresh private analysis identity, not a reader handle.
 *
 * Inspect comparison_complete, comparison_quality and relation: exactness and
 * equality describe only these selected immutable passages, never a whole live
 * file, coherent snapshot, history, rename or annotation reattachment. Metadata
 * consistency and an extent digest are not whole-file immutable identity.
 * The entire bounded partition has at most 1029 spans, including unresolved
 * interiors; no source payload is embedded. Equal spans are byte verified.
 *
 * Copy through fcb_observed_reader_copy using the SAME owner/observation and
 * original span range while retained, or use the host's already frozen input
 * bytes. Navigation/close/eviction cannot authorize rereading an old identity.
 * Refinement must reuse the same retained identities and input ranges; failure
 * does not replace a previously accepted host result. Non-null JSON is owned
 * independently; release once with fcb_free_string from this loaded library. */
char *fcb_observed_reader_compare_ranges(
    uint64_t before_handle, uint64_t before_observation, uint64_t before_start, uint64_t before_end,
    uint64_t after_handle, uint64_t after_observation, uint64_t after_start, uint64_t after_end,
    uint64_t generation, uint64_t max_edit_distance, uint64_t max_work);

#ifdef __cplusplus
}
#endif
#endif
