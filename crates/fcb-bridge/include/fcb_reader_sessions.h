#ifndef FCB_READER_SESSIONS_H
#define FCB_READER_SESSIONS_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define FCB_READER_MAX_SOURCE_BYTES UINT64_C(33554432)
#define FCB_READER_MAX_WINDOW_BYTES UINT64_C(262144)
#define FCB_READER_MAX_SELECTION_WINDOW_BYTES UINT64_C(262160)
#define FCB_READER_MAX_CONTEXT_BYTES UINT64_C(16384)
#define FCB_READER_MAX_MATCHES UINT64_C(4096)
#define FCB_READER_MAX_NEEDLE_BYTES UINT64_C(4096)
#define FCB_READER_MAX_EXPRESSION_BYTES UINT64_C(1024)
#define FCB_READER_MAX_DELIMITER_SOURCE_BYTES UINT64_C(1048576)

/*
 * Retained SINGLE-FILE reader sessions; no runtime or worker is created.
 * create reserves one of eight live/retiring handles and performs no I/O.
 * open captures one complete regular file on the calling host worker. A loaded
 * handle never reopens or replaces that source, even after working-tree edits.
 * Failed initialization can be retried while the handle remains empty.
 * max_source_bytes is 1..32 MiB; larger files are refused without publishing
 * a prefix. This retains a bounded complete capture, not out-of-core storage.
 * Legacy whole-text and supplied-buffer transfers remain capped at 4 MiB;
 * comparison, desk, outline and document services retain their own limits.
 *
 * Handles are opaque integers, not pointers. Never reuse a handle after close
 * or move it between processes/loaded library instances. JSON's owner is this
 * handle; match it and the query generation before accepting delayed output.
 * Separate one-shot workspace/atlas calls still have independent observations.
 *
 * Every non-null string argument must be readable NUL-terminated UTF-8, stable
 * until return. Null or invalid UTF-8 arguments produce structured errors when
 * a response can be handed off. Invalid/dangling foreign pointers are NOT safe.
 * Every non-null returned string must be released once by fcb_free_string from
 * the same library. Closing a handle does not free previously returned strings.
 *
 * Responses use fcb.reader-session/1. status=error, search_complete, range_limited
 * and boundaries_adjusted must be inspected; non-null alone is not success.
 * Info includes capture_sha256: lowercase SHA-256 of the complete original
 * bytes, computed once at capture admission and retained across forks. The
 * digest is an integrity witness, not a file ID or an access grant.
 * Unwinding service panics return NULL. Aborts cannot be recovered here.
 * All source, search, copy and close operations belong on a worker, not redraw.
 * cancel never waits on source/query work; concurrent operations on the same
 * handle return READER_HANDLE_BUSY instead of queuing or blocking.
 */
uint64_t fcb_reader_create(void); /* 0 on admission/identity failure. */
char *fcb_reader_open(uint64_t handle, const char *path, uint64_t max_source_bytes);
/* Capture a UTF-8 project member using a no-follow open at the selected root
 * and every descendant. relative contains raw Unix component spelling joined
 * by '/'. The complete capture and handle follow fcb_reader_open ownership. */
char *fcb_reader_open_project_file(uint64_t handle, const char *root,
    const char *relative, uint64_t max_source_bytes);
char *fcb_reader_info(uint64_t handle);

/* Original-byte windows: 4 <= bytes <= MAX_WINDOW_BYTES. Text uses the shared
 * UTF-8/BOM-UTF-16 decoder with exact raw hex and explicit replacement flags.
 * The additive highlight object carries capture-derived, page-local UTF-16
 * token runs (at most 8192) or an explicit plain-text fallback. Validate the
 * enclosing owner/capture and full run coverage before styling; token offsets
 * are NOT original-byte copy positions. Lexing uses the complete retained
 * capture once, never an arbitrary page as a new file. No C ABI change.
 * This is logical text, NOT measured/shaped native font or bidi geometry. */
char *fcb_reader_window(uint64_t handle, uint64_t offset, uint64_t bytes);

/* Physical source lines: first >= 1, 1 <= count <= 1024, bounded by max_bytes.
 * CR/LF/CRLF are terminators; a trailing terminator creates no phantom line.
 * Oversized lines return a range_limited window, not a full-line claim. */
char *fcb_reader_lines(uint64_t handle, uint64_t first, uint64_t count, uint64_t max_bytes);

/* Exact one-based physical line and logical column. column_kind is 1 for
 * Unicode scalars, 2 for UTF-16 code units, or 3 for decoded UTF-8 bytes.
 * Tabs count as one logical unit; these are not visual or grapheme columns.
 * Leading BOM and line terminators are excluded. The content-end caret is
 * valid; missing lines, past-end columns and interior scalar/surrogate offsets
 * fail without clamping. max_bytes has the same bounds as a byte window.
 * The capture-bound page has command "position", selection null and a position
 * receipt containing line, column, column_kind, original_offset and
 * window_utf8_offset. Integer fields are canonical decimal strings. The
 * receipt proves a logical source position, not a native shaped caret. */
char *fcb_reader_position(uint64_t handle, uint64_t line, uint64_t column,
    uint64_t column_kind, uint64_t max_bytes);

/* Exact case-sensitive literal matching. Generations must strictly increase
 * across attempts, including canceled scans. Retained rows are indexed from 0.
 * needle is nonempty UTF-8, at most MAX_NEEDLE_BYTES. The allowance includes
 * original spellings of case-insensitive workspace hits; Find remains exact.
 * max_matches <= MAX_MATCHES; zero is bounded lookahead, not exhaustive counting.
 * max_scan_bytes is original input work over the already captured source. */
char *fcb_reader_find(uint64_t handle, uint64_t generation, const char *needle,
    uint64_t max_matches, uint64_t max_scan_bytes);

#define FCB_READER_FIND_IGNORE_CASE UINT64_C(1)
#define FCB_READER_FIND_COUNT_ALL UINT64_C(2)
/* Additive Find options; flags=0 preserves fcb_reader_find exactly. Rejects
 * unknown flag bits. IGNORE_CASE uses Rust Unicode lowercase comparison, not
 * locale rules, full case folding or canonical normalization. Each insensitive
 * row includes matched_text and original_hex for its own original source range;
 * the query text is never substituted for that spelling. literal_original_hex
 * is null for insensitive results. Overlapping occurrences remain distinct.
 * COUNT_ALL continues within max_scan_bytes after retained rows fill, including
 * zero-row counting. match_count_complete/search_complete remain false after
 * byte exhaustion or unsupported decoding. rows_truncated is independent.
 * Responses name case_sensitive, count_all_matches and retained_limit. Long
 * needles may lower retained_limit to bound the complete response and witness
 * storage. max_matches=0 requires COUNT_ALL on the IGNORE_CASE route.
 * Cancellation/failure preserves the previously accepted query and capture. */
char *fcb_reader_find_with_options(uint64_t handle, uint64_t generation,
    const char *needle, uint64_t max_matches, uint64_t max_scan_bytes, uint64_t flags);
/* Page through literal occurrences without retaining every earlier row.
 * start_after is an occurrence count (0 selects the first page), NOT a source
 * byte offset; it must not exceed captured_bytes. Overlapping matches keep
 * their ordinary stream order. Each request replays the same immutable capture
 * from byte 0; max_scan_bytes includes the work spent skipping earlier matches.
 * No live-path read or source-byte cursor can replace this capture replay.
 *
 * flags and upper row/needle limits match find_with_options; max_matches=0
 * requires COUNT_ALL for every paged query. Each attempted page requires a
 * strictly newer generation, even when needle/options are unchanged.
 * Acceptance replaces retained rows: index 0 now means this page's
 * first row, and old generations cannot select or copy any of the new rows.
 * Failed/canceled pages preserve previously accepted rows.
 *
 * Responses add page_start_after (requested ordinal), skipped_matches (actual
 * occurrences skipped) and has_more_matches (a later occurrence was observed).
 * matches_seen remains GLOBAL from capture start, including skipped matches;
 * retained_hits counts only this page. COUNT_ALL may finish counting beyond it.
 * has_more_matches=false alone is not an exhaustive-search claim: always inspect
 * search_complete/match_count_complete and the scan state. An ordinal beyond
 * the final occurrence yields an empty page when the scan reaches the end. */
char *fcb_reader_find_page(uint64_t handle, uint64_t generation, const char *needle,
    uint64_t start_after, uint64_t max_matches, uint64_t max_scan_bytes, uint64_t flags);
/* Exact original-byte Find; no text decoding, case conversion or expression
 * interpretation. needle points to needle_bytes stable readable bytes, 1 through
 * MAX_NEEDLE_BYTES, and may include NUL, BOMs and malformed/partial source units.
 * The pointer is borrowed only for this call. Null/empty/oversized needles and
 * count_all_matches values other than 0/1 are refused before borrowing bytes.
 * Page/generation/row/work bounds match find_page; max_matches=0 requires
 * count_all_matches=1. Overlapping occurrences are counted independently.
 *
 * mode is "raw-bytes"; needle and needle_hex are the same canonical lowercase
 * contiguous hex, case_sensitive is true, and literal_original_hex is the shared
 * exact witness (null for zero retained hits). Counts and occurrence IDs refer
 * to original-byte matching, including bytes excluded from decoded text.
 * fcb_reader_hit returns selection:null and a distinct raw_selection containing
 * query_generation, original_range and original_hex; selection_namespace is
 * "raw-byte-search". Decoded context is independent and may omit a BOM or have
 * replacement text. Never derive a Unicode highlight from the byte range.
 * fcb_reader_copy_hit continues to return the exact accepted original bytes.
 * Queries rejected/canceled before publication preserve the accepted hit table.
 * The capture remains retained; an epoch canceled after publication can suppress
 * its reply, so clients must revoke actions for that attempt until a fresh Find. */
char *fcb_reader_find_bytes_page(uint64_t handle, uint64_t generation,
    const uint8_t *needle, uint64_t needle_bytes, uint64_t start_after,
    uint64_t max_matches, uint64_t max_scan_bytes, uint64_t count_all_matches);

/* Expression Find is explicitly selected, never guessed from literal text.
 * The shared bounded parser accepts phrases, conjunctions and exclusions in
 * at most MAX_EXPRESSION_BYTES UTF-8 bytes / 64 terms. Regex requires its separate API.
 * Path/lang/type filters fail with READER_SESSION_EXPRESSION_SCOPE_UNSUPPORTED.
 * Flags and page/generation bounds are identical to find_page (including
 * max_matches=0 requiring COUNT_ALL). Qualification scans the entire retained
 * capture within max_scan_bytes even when COUNT_ALL is absent.
 *
 * mode/realized_mode are "decoded-text-expression"; requested_mode is
 * "expression". needle and expression preserve the raw query; primary_needle
 * names the text whose occurrences are returned. query_syntax is
 * "fcb-bounded-expression/1"; predicate_scope is "retained-source-capture".
 * expression_qualified is true only after all predicates succeed, false after
 * complete rejection, or null when work/decoding prevents a complete answer.
 * False/null expose zero hits/counts; never treat null as a complete no-match.
 * Match witnesses, original ranges, paging and copy/hit authority refer only
 * to the primary term under the accepted capture/query generation.
 * Failed/canceled requests preserve the previous accepted page. */
char *fcb_reader_find_expression_page(uint64_t handle, uint64_t generation,
    const char *expression, uint64_t start_after, uint64_t max_matches,
    uint64_t max_scan_bytes, uint64_t flags);

/* Explicit case-sensitive Unicode-scalar Regex Find. Syntax version
 * "fcb-bounded-regex/1" supports literals, dot (except LF), groups, alternation,
 * classes/ranges, * + ?, repetition counts, ASCII \d/\w/\s and \b/\B,
 * capture-boundary ^/$ and \A/\z, and lexical/scoped m/s flags. Lookaround,
 * backreferences, other flags, lazy repetition and empty-match patterns are
 * refused with a REGEX_* diagnostic.
 *
 * The first-party matcher admits at most 1024 UTF-8 pattern bytes, 256 compiled
 * states and 64 Mi transition/probe work units. Finite-width patterns (maximum
 * 255 consumed scalars) use the shared streaming matcher over the complete
 * retained capture, up to 32 MiB original bytes, with no filesystem reads.
 * Unbounded repetition keeps the complete matcher's 1 MiB original AND decoded
 * source admission. Neither route increases the matching-work allowance.
 * max_scan_bytes must cover the entire original capture; an incomplete scan
 * returns an error, preserving the previous accepted search. The matcher never
 * treats a byte-limited prefix as EOF. flags must be 0 (reserved).
 *
 * Success always counts all leftmost-longest, nonoverlapping nonempty matches.
 * start_after/max_matches select a bounded row page, including zero-row counts.
 * Each attempted page requires a fresh generation, as for find_page.
 * mode/realized_mode are "decoded-text-regex"; requested_mode is "regex";
 * match_policy is "leftmost-longest-nonoverlapping"; needle is the pattern.
 * Every hit carries its own matched_text and original_hex; literal_original_hex
 * is null. Source NULs are JSON-escaped, never interpreted as C terminators.
 * A retained hit admits at most 16 KiB of original AND decoded witness; larger
 * matches fail explicitly with READER_REGEX_MATCH_LIMIT. Wire admission may
 * lower retained_limit; counts/has_more_matches expose the omitted later rows.
 * Existing hit/copy calls select exact bytes in this same retained capture. */
char *fcb_reader_find_regex_page(uint64_t handle, uint64_t generation,
    const char *pattern, uint64_t start_after, uint64_t max_matches,
    uint64_t max_scan_bytes, uint64_t flags);
char *fcb_reader_hit(uint64_t handle, uint64_t generation, uint64_t index, uint64_t context_bytes);

/* Exact byte exports as JSON hex; no clipboard or filesystem write. The range
 * is half-open and cannot exceed MAX_WINDOW_BYTES. NUL/malformed/scalar-partial
 * source remains lossless. A hit uses its accepted generation, never newer rows. */
char *fcb_reader_copy_range(uint64_t handle, uint64_t start, uint64_t end);
char *fcb_reader_copy_hit(uint64_t handle, uint64_t generation, uint64_t index);

/* Stream one exact original-byte range to an explicit NEW destination. Run on
 * a host worker; this does not reopen a source, decode bytes or copy a monolithic
 * payload. start/end are half-open ORIGINAL offsets within the retained capture
 * (up to 32 MiB), independent of the clipboard/window limit. Empty ranges create
 * empty files. The destination is a readable NUL-terminated UTF-8 ABSOLUTE path,
 * at most 16384 native bytes. Existing files/symlinks are never overwritten.
 * Keep the destination's write grant, poll and context valid through return.
 * Optional poll runs only on this thread: nonzero cancels. It must not block,
 * unwind or reenter this export. reader_cancel/close also revoke cooperatively;
 * neither interrupts a blocking syscall nor rolls back a completed effect.
 *
 * fcb.reader-export/1 JSON includes immutable owner/file_id/source_revision,
 * capture_sha256, captured_bytes, original_range, export_bytes=end-start,
 * destination {encoding:"unix-bytes",hex,display}, export_domain:"original-bytes",
 * actual bytes_written, status, complete and error. Every integer is a canonical
 * decimal string. complete means all requested bytes reached the destination,
 * independently of cancellation or sync failure; it is false for effect "none".
 * Effects: none, destination-created-incomplete, complete-file-sync-unconfirmed,
 * complete-file-sync-requested, complete-file-and-parent-sync-requested.
 * Interrupted destinations remain for inspection. Files are created mode 0600;
 * no overwrite, source reread, rollback or power-loss qualification is claimed.
 *
 * ALWAYS deliver the terminal receipt, including errors and late cancel/close.
 * Recognized fcb.reader-session/1 argument/admission/registry errors precede
 * destination effects. Null or malformed/missing delivery is uncertain, never
 * proof that nothing was written. Inspect the destination; do not retry
 * automatically. Free each non-null response once with fcb_free_string. */
char *fcb_reader_export_original_cancelable(uint64_t handle, uint64_t start,
    uint64_t end, const char *destination, int32_t (*poll)(void *context), void *context);

/* Resolve one nonempty native text selection within a retained reader page.
 * window_start/end are its accepted visible ORIGINAL-byte bounds, at most
 * MAX_SELECTION_WINDOW_BYTES; utf8_start/end are half-open DECODED UTF-8
 * offsets in that page's logical text, not original bytes or UTF-16 units.
 * Native hosts must first validate their grapheme/UTF-16 selection and bind the
 * receipt to the exact presented page, source identity and navigation request.
 * A reconstructed page must have exactly these visible bounds. Split scalars,
 * empty/reversed/past-end ranges and selected source > MAX_WINDOW_BYTES fail.
 * No new source I/O or query/outline/reference generation mutation occurs.
 *
 * Success uses command "resolve-selection", selection_namespace "native-text",
 * window_original_range, window_utf8_range, original_range, selected decoded
 * text, exact original_hex, and contains_replacements (selected text only).
 * The usual owner/file_id/source_revision/path/captured_bytes/encoding identify
 * the immutable capture; all integer coordinates are canonical decimal strings.
 * A real U+FFFD is not a malformed replacement. Neither Unicode normalization
 * nor line-ending normalization is applied. This returns data only: it never
 * writes the clipboard, creates an annotation or exports a file. */
char *fcb_reader_resolve_selection(uint64_t handle, uint64_t window_start,
    uint64_t window_end, uint64_t utf8_start, uint64_t utf8_end);

/* Resolve the whole identifier at a decoded UTF-8 caret in an accepted page.
 * Tokens may cross page edges. Uses retained bytes and the occurrence policy,
 * including comments/strings, with at most 1024 decoded UTF-8 identifier bytes.
 * At a trailing token boundary, selects the token immediately before the caret.
 * Success uses command "identifier-at-caret", window_original_range,
 * window_utf8_caret, caret_original_offset, original_range, text, original_hex,
 * and evidence_level "whole-token-text-candidate". All coordinates are decimal
 * strings. Invalid boundaries, oversized tokens and malformed token bytes fail.
 * No source I/O, query replacement, text selection or native action occurs. */
char *fcb_reader_identifier_at_caret(uint64_t handle, uint64_t window_start,
    uint64_t window_end, uint64_t utf8_caret);

/* Find the lexical mate of one selected ()[]{} scalar in a retained complete
 * capture with at most MAX_DELIMITER_SOURCE_BYTES original and decoded bytes.
 * start/end are half-open ORIGINAL-byte offsets; UTF-16 code units,
 * decoded UTF-8 offsets and visual positions must not be substituted. The
 * shared source decoder and upstream language lexer establish eligible code;
 * brackets inside recognized comments/strings do not participate. This is
 * lexical-delimiter-candidate evidence, never compiler or semantic resolution.
 *
 * Success uses command "matching-delimiter", selected_range, matching_range
 * (null unless matched), delimiter_state, language, source_context
 * "complete-capture", evidence_level "lexical-delimiter-candidate", and
 * semantic_resolution=false. States: matched, unmatched, mismatched, not-code,
 * not-delimiter. Invalid boundaries, unsupported language/encoding and bounded
 * source/nesting/resource limits return explicit errors, not false no-matches.
 * Validate the ordinary owner/file_id/source_revision/capture identity and the
 * original requested selection before navigating to the returned range.
 *
 * Run on a host worker. No source I/O, clipboard effect or accepted-query
 * mutation occurs. fcb_reader_cancel/close revoke in-flight delivery through
 * the existing handle epoch; free every non-null JSON with fcb_free_string. */
char *fcb_reader_matching_delimiter(uint64_t handle, uint64_t start, uint64_t end);

/* Find the smallest lexical pair strictly containing the selected original
 * bytes. Repeat on the returned range to expand to its parent. Empty ranges
 * are bookmarks and must lie between the two brackets. Split scalars and
 * BOM bytes are invalid. Same limits, evidence, cancellation and ownership
 * as matching_delimiter. Command "enclosing-block" echoes selected_range.
 * When delimiter_state is "matched", block_range includes both ends and
 * delimiter_pair is "()", "[]" or "{}". Both fields are explicitly null
 * for "unmatched" (no larger block) or "mismatched" (inconsistent nesting). */
char *fcb_reader_enclosing_block(uint64_t handle, uint64_t start, uint64_t end);

/* cancel invalidates in-flight work, leaving the capture available afterward.
 * It is cooperative, not interruption of an OS syscall or rollback of already
 * accepted state. Retry only after the current worker call has returned.
 * close immediately invalidates the handle, retaining its admission until all
 * in-flight work releases it. Neither function frees returned JSON strings.
 * 1 = effect performed; 0 = invalid/busy/exhausted handle, no success claim. */
uint8_t fcb_reader_cancel(uint64_t handle);
uint8_t fcb_reader_close(uint64_t handle);
void fcb_free_string(char *result);

#ifdef __cplusplus
}
#endif
#endif
