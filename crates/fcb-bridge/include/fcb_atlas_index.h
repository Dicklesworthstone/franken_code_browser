#ifndef FCB_ATLAS_INDEX_H
#define FCB_ATLAS_INDEX_H
#include <stdint.h>
#include "fcb_atlas_search.h"
#include "fcb_atlas_regex.h"
#ifdef __cplusplus
extern "C" {
#endif

/* Reusable capture index on an existing OPEN atlas handle. All operations are
 * synchronous host-worker calls; the library does not start a background task.
 * Free every non-null response exactly once with fcb_free_string, including
 * errors. Null means marshaling/panic failure. Success: fcb.atlas-search/1;
 * errors: fcb.atlas-session/1. Full-width numbers are decimal JSON strings.
 * No repository content is executed by opening, indexing, querying or reading.
 */

/* Capture and index to completion using the same one-file pipeline as begin/
 * step below. Limits: files 1..4096, file bytes 1..33554432, actual source reads
 * 1..33554432, retained trigrams 0..2097152. Failed reads consume source budget.
 * Gram construction remains capped at 1 MiB per file (or the smaller requested
 * file cap), independently of capture retention. Larger captures and other
 * quota-uncovered segments retain their complete source for exact-scan fallback;
 * they are not capture failures or proof of absent matches. Inspect
 * capture_complete, pending_files, unavailable_files and uncovered_files.
 * Membership stays the frozen atlas catalog: no new filenames are discovered.
 * Per-file observations are NOT an atomic workspace snapshot or Git history.
 * Preparation/query/result-clear/index-clear attempts share a strictly
 * increasing generation sequence. Failed admitted attempts consume their ID.
 */
char *fcb_atlas_index_prepare(uint64_t handle, uint64_t generation,
    uint64_t max_files, uint64_t max_file_bytes, uint64_t max_source_bytes,
    uint64_t max_index_grams);

/* Begin index preparation without source I/O or segment construction. Continue
 * using index_step, NOT search_step. One replacement builder may coexist with
 * queries on the previous accepted index. New build/index-clear supersedes an
 * older builder; ordinary queries and result-clear do not cancel the builder.
 * Starting a build still supersedes an unfinished query. Failure/cancellation
 * preserves the old accepted index and completed result/source pins.
 */
char *fcb_atlas_index_begin(uint64_t handle, uint64_t generation,
    uint64_t max_files, uint64_t max_file_bytes, uint64_t max_source_bytes,
    uint64_t max_index_grams);

/* Prepare the frozen file-type/path intersection before capture quotas. Type
 * lists and path_kind use fcb_atlas_search_path_scoped: 0 workspace, 1 directory,
 * 2 exact file, 3 canonical raw-byte hex CSV of visible files. Null/null type
 * lists mean all; present empty lists mean none. An empty visible manifest
 * selects zero files. Strings are copied during admission and need not survive
 * the call. The existing begin/prepare APIs remain all/workspace operations.
 * Build counters (examined/pending/captured/unavailable) describe admitted
 * capture membership; catalogued_files still describes the full atlas catalog.
 * capture_eligible_files/capture_excluded_files and capture_* scope echoes pin
 * that preparation independently of later queries. A query outside those
 * captures remains incomplete; only an explicit new preparation reads disk.
 */
char *fcb_atlas_index_prepare_scoped(uint64_t handle, uint64_t generation,
    uint64_t max_files, uint64_t max_file_bytes, uint64_t max_source_bytes,
    uint64_t max_index_grams, const char *extensions, const char *filenames,
    uint64_t path_kind, const char *path);
char *fcb_atlas_index_begin_scoped(uint64_t handle, uint64_t generation,
    uint64_t max_files, uint64_t max_file_bytes, uint64_t max_source_bytes,
    uint64_t max_index_grams, const char *extensions, const char *filenames,
    uint64_t path_kind, const char *path);

/* Capture AND index at most one catalog member, then return. Finalization moves
 * completed storage without a full-source scan/rebuild. Use
 * index_build_in_progress, NOT capture_complete, to decide whether to continue.
 * Actual read quotas and gram quotas apply across all steps. A completed build
 * can remain incomplete/uncovered. A step bounds members, not elapsed time;
 * OS I/O and the bounded per-file sort do not gain a hard cancellation deadline.
 * A replacement is published only after preparing its full response. Publication
 * retires unfinished queries tied to the replaced index; completed result pins,
 * opened readers and independent live queries remain usable.
 * Lost nonterminal replies reconcile through progress. Another step advances
 * work; completed-step retries are read-only. Wrong generations never advance
 * or discard a newer builder. Use existing atlas_cancel/close for cancellation.
 */
char *fcb_atlas_index_step(uint64_t handle, uint64_t generation);
char *fcb_atlas_index_progress(uint64_t handle, uint64_t generation);

/* Accepted index information, distinct from provisional build progress. The
 * legacy source_manifest identifies the catalog; capture_manifest names source.
 */
char *fcb_atlas_index_info(uint64_t handle);

/* Literal UTF-8 needle 1..1024 bytes. NOT regex, filters, or query syntax.
 * index_generation must name the accepted preparation. max_matches: 1..4096;
 * max_scan_bytes: 0..33554432 captured verification bytes, NOT disk I/O.
 * UTF-16, short queries and uncovered segments use shared exact verification.
 * Uses the same cursor as the progressive query form, to completion. Results
 * support existing search_page/overlay/focus/open_reader. Original captures
 * survive live changes and index replacement through independent result pins.
 * needle is null or valid NUL-terminated UTF-8 stable until the call returns.
 */
char *fcb_atlas_search_indexed(uint64_t handle, uint64_t generation,
    uint64_t index_generation, const char *needle, uint64_t max_matches,
    uint64_t max_scan_bytes);

/* Admit without verifying source. Query text is copied. Continue using the
 * EXISTING fcb_atlas_search_step(handle, generation), not index_step. Each step
 * visits one captured member without rebuilding descriptors/grams. Query-wide
 * verification/lookahead limits remain global. Use search_in_progress to
 * continue; next_offset=null means end of current rows, not a complete query.
 * Early pages, overlays and captured reader activation are usable immediately.
 * IDs append stably, completed-step retries do no more work, and paused epoch
 * cancellation prevents stale resumption. Reader-only cancel does not affect
 * the atlas. No measured speedup or native presentation is inferred here.
 */
char *fcb_atlas_search_indexed_begin(uint64_t handle, uint64_t generation,
    uint64_t index_generation, const char *needle, uint64_t max_matches,
    uint64_t max_scan_bytes);

/* The same immutable query scope and list contract as search_scoped. Exclusion
 * happens before gram candidates, exact verification and occurrence quotas.
 * Reuses the accepted index; never silently rereads live files. Resume the begin
 * form with search_step. eligible_captured_files and
 * scoped_capture_unavailable_files describe selected retained membership.
 * unavailable_files additionally includes unsupported selected verification.
 * Selected catalog entries missing because of index build limits remain pending.
 * A closed catalog with every selected file verified can complete even when the
 * index omitted only excluded files. No scope change broadens the source grant.
 */
char *fcb_atlas_search_indexed_scoped(uint64_t handle, uint64_t generation,
    uint64_t index_generation, const char *needle, const char *extensions,
    const char *filenames, uint64_t max_matches, uint64_t max_scan_bytes);
char *fcb_atlas_search_indexed_begin_scoped(uint64_t handle, uint64_t generation,
    uint64_t index_generation, const char *needle, const char *extensions,
    const char *filenames, uint64_t max_matches, uint64_t max_scan_bytes);

/* Same path-kind/input/echo contract as fcb_atlas_search_path_scoped. Intersect
 * the selected directory/exact file with types BEFORE gram candidates, captured
 * verification bytes and hit quotas. The index and original capture identities
 * remain unchanged. A selected catalog member omitted by index build limits is
 * pending, not an empty successful result. Excluded omissions do not prevent a
 * complete query. No live recapture or index rebuild occurs when scope changes.
 */
char *fcb_atlas_search_indexed_path_scoped(uint64_t handle, uint64_t generation,
    uint64_t index_generation, const char *needle, const char *extensions,
    const char *filenames, uint64_t path_kind, const char *path,
    uint64_t max_matches, uint64_t max_scan_bytes);
char *fcb_atlas_search_indexed_begin_path_scoped(uint64_t handle, uint64_t generation,
    uint64_t index_generation, const char *needle, const char *extensions,
    const char *filenames, uint64_t path_kind, const char *path,
    uint64_t max_matches, uint64_t max_scan_bytes);

/* Frozen case choice: 1 exact spelling, 0 Unicode lowercase comparison. Invalid
 * values preserve accepted/pending work. All scope and matched_text contracts
 * match fcb_atlas_search_begin_matching. Captures are reused across case changes;
 * incompatible exact-case gram exclusions cannot remove candidates from an
 * insensitive query. Verification retains the same source-byte budget. */
char *fcb_atlas_search_indexed_begin_matching(uint64_t handle, uint64_t generation,
    uint64_t index_generation, const char *needle, const char *extensions,
    const char *filenames, uint64_t path_kind, const char *path,
    uint64_t case_sensitive, uint64_t max_matches, uint64_t max_scan_bytes);

/* Count every verified occurrence over the selected retained captures while
 * retaining the first max_matches rows (0..4096; zero supports count-only).
 * max_scan_bytes stays an independent verification bound; cancellation and
 * omitted captures still make counts partial. matches_seen is the occurrence
 * count, retained_hits bounds navigation, and match_count_complete reports
 * count coverage independently of truncated (retained_hits < matches_seen).
 * match_count_complete equals search_complete: a closed, fully examined
 * selected universe with no unavailable/pending files is required.
 * matching_files counts all observed matching files; retained_matching_files
 * counts files that back retained rows. Both Unicode matching modes are supported.
 * Existing indexed entrypoints preserve their early-stop/nonzero-limit contract.
 * Resume the begin form with fcb_atlas_search_step. Same pointer/owned-string
 * contract as indexed_begin_matching; no source pathname is reopened.
 */
char *fcb_atlas_search_indexed_begin_counted_matching(uint64_t handle, uint64_t generation,
    uint64_t index_generation, const char *needle, const char *extensions,
    const char *filenames, uint64_t path_kind, const char *path,
    uint64_t case_sensitive, uint64_t max_matches, uint64_t max_scan_bytes);
char *fcb_atlas_search_indexed_counted_matching(uint64_t handle, uint64_t generation,
    uint64_t index_generation, const char *needle, const char *extensions,
    const char *filenames, uint64_t path_kind, const char *path,
    uint64_t case_sensitive, uint64_t max_matches, uint64_t max_scan_bytes);

/* Retain a bounded occurrence window beyond the first max_matches results.
 * This restarts verification over the SAME accepted index; no live path is
 * reopened. Use a fresh query generation and the current index_generation.
 * text is UTF-8, <=1024 bytes, readable through NUL or 1025 bytes. expression
 * is 0 for literal text or 1 for the existing bounded expression grammar.
 * case_sensitive and count_all_matches are also strictly 0/1. File/path scopes
 * follow indexed_begin_matching. max_matches is 1..4096, or 0 when counting;
 * max_scan_bytes is <=32 MiB for literal text, <=256 MiB for expressions.
 * skip_matches is a zero-based occurrence ordinal, not a source byte offset.
 * Preceding matches consume verification work but no retained-row capacity.
 * Conjunction/exclusion predicates still apply to the same complete capture.
 * Begin returns command begin-indexed or begin-indexed-expression. Continue
 * with ordinary search_step/page; hit_id restarts at 1 within the NEW query
 * generation. Existing accepted results survive failed/canceled replacement.
 * Indexed text/expression replies include result_offset (requested skip),
 * skipped_matches (preceding verified occurrences), has_more_matches and
 * next_match_offset. All offsets/counts are decimal strings; next is null
 * unless an actual lookahead proves more rows AND this window retained rows.
 * matches_seen includes skipped occurrences; truncated means any observed
 * rows were omitted, including earlier windows. A null next offset does not
 * establish complete coverage. Offsets beyond the total return an empty
 * window with skipped_matches < result_offset, never a clamped source target.
 * Counts, unavailable/pending files and verification budgets retain their
 * independent meanings. Existing calls behave as result_offset=0.
 * Every non-null result must be freed once with fcb_free_string.
 */
char *fcb_atlas_search_indexed_begin_window(uint64_t handle, uint64_t generation,
    uint64_t index_generation, const char *text, const char *extensions,
    const char *filenames, uint64_t path_kind, const char *path,
    uint64_t case_sensitive, uint64_t expression, uint64_t count_all_matches,
    uint64_t skip_matches, uint64_t max_matches, uint64_t max_scan_bytes);

/* Regex over the SAME accepted immutable index, with no source I/O during
 * query admission, verification or later result windows. Uses the bounded,
 * case-sensitive fcb-bounded-regex/1 profile documented in fcb_atlas_regex.h.
 * The compiled pattern can rule out a compatible indexed capture using
 * necessary literals. Arbitrary pattern text is never a probe. Each search_step
 * verifies at most one complete capture. Finite-width patterns use bounded
 * decoder/matcher windows through captures up to 32 MiB of original bytes;
 * unbounded patterns retain the 1 MiB original/decoded member limits. Both use
 * the same 64 Mi-transition member allowance as live Regex. The independent
 * aggregate max_transitions is 0..FCB_ATLAS_REGEX_MAX_TRANSITIONS.
 * max_scan_bytes is 0..33554432; incomplete members do not contribute tentative
 * hits/counts. Excluded, unavailable and uncaptured files remain explicit.
 *
 * result_offset skips that many verified occurrences in the frozen scope;
 * skipped matches still consume verification work. max_matches is 0..4096;
 * zero counts without retaining rows. Counts always continue beyond the row
 * window. Responses use command begin-indexed-regex and strategy
 * retained-capture-regex, retain index_generation/capture_manifest and the
 * indexed result_offset/skipped_matches/has_more_matches/next_match_offset
 * fields. source_bytes_read and read_calls stay zero. regex_literal_probes
 * reports 0..16 conditions. skipped_by_index counts proved negatives.
 * verified_files counts exact scans, including fallback_files which lack
 * applicable negative evidence. source_limited_files counts retained captures
 * excluded by the pattern's original-byte limit before verification. Those
 * members count as examined/unavailable, not verified or skipped_by_index; in
 * particular a captured file above 1 MiB makes an unbounded query explicitly
 * partial while later eligible members can still match. matcher_strategy,
 * max_match_scalars and source/step bounds follow fcb_atlas_regex.h.
 * Count completeness is
 * separate from omitted rows, byte/work limits and capture completeness.
 *
 * Use ordinary search_step/page/overlay/focus/open_reader after begin. Each
 * row carries its original captured bytes, decoded spelling and whole-source
 * occurrence identity. Later queries/windows may reuse that index after live
 * files change. Index clear/replacement cannot retarget already opened readers.
 * Invalid/canceled replacements preserve accepted queries. Query attempts use
 * fresh generations; each non-null response has independent string ownership.
 * pattern is UTF-8 <=1024 bytes, readable until NUL or 1025 bytes, whichever is
 * first. Scope pointers obey indexed_begin_window and need survive only this
 * call. All operations and destruction belong on a host worker.
 */
char *fcb_atlas_search_indexed_begin_regex(uint64_t handle, uint64_t generation,
    uint64_t index_generation, const char *pattern, const char *extensions,
    const char *filenames, uint64_t path_kind, const char *path,
    uint64_t result_offset, uint64_t max_matches, uint64_t max_scan_bytes,
    uint64_t max_transitions);

/* Clear index and builder, not completed result captures or opened readers.
 * Result-clear leaves index/build state intact. Atlas cancellation invalidates
 * provisional query AND build state; accepted state is not rolled back. A late
 * cancellation can suppress a committed reply: reconcile info/progress/page.
 * Destruction and close belong on a worker, not an input/redraw callback.
 */
char *fcb_atlas_index_clear(uint64_t handle, uint64_t generation);

#ifdef __cplusplus
}
#endif
#endif
