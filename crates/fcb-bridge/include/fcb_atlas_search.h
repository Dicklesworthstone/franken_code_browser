#ifndef FCB_ATLAS_SEARCH_H
#define FCB_ATLAS_SEARCH_H
#include <stdint.h>
#include "fcb_atlas_sessions.h"
#include "fcb_reader_sessions.h"
#ifdef __cplusplus
extern "C" {
#endif

/* All calls are synchronous host-WORKER operations, not input/render callbacks.
 * Reuse an opened fcb_atlas_create/fcb_atlas_open handle. No extra discovery or
 * execution of repository content occurs. Search and search_step read source;
 * begin, page, overlay and result activation do not open source paths.
 * Free every non-null returned string exactly once with fcb_free_string.
 * Null indicates marshaling/panic failure; non-null may contain an error object.
 * Successful search JSON is fcb.atlas-search/1. Errors use fcb.atlas-session/1.
 * Full-width IDs, counts, offsets and ranges are canonical decimal JSON strings.
 * Native paths retain reversible payloads; display strings are not path grants.
 */

/* New generation per attempt. Literal UTF-8 query <=1024 bytes, interpreted via
 * the existing UTF-8/UTF-16 decoder, never as regex/query syntax. Limits:
 * max_matches 1..4096, max_files 1..4096, max_file_bytes 1..1048576,
 * max_source_bytes 1..33554432. The source-read budget includes failed reads.
 * Frozen-catalog membership is not a current/atomic filesystem snapshot.
 * Old finished results/captures survive failed/canceled replacement; an admitted
 * new attempt supersedes pending work. Check every returned status and generation.
 * Successful partial completion may replace finished results; unavailable_files,
 * pending_files, truncated and search_complete have separate meanings.
 * needle is null or valid NUL-terminated UTF-8 stable throughout the call.
 * This compatibility call scans to a terminal state. First page has <=64 hits.
 */
char *fcb_atlas_search(uint64_t handle, uint64_t generation, const char *needle,
    uint64_t max_matches, uint64_t max_files, uint64_t max_file_bytes,
    uint64_t max_source_bytes);

/* Same query/options as search, but begin only admits the work and copies the
 * bounded needle. No source bytes are read. Release needle after begin returns.
 * step examines <=1 file per call under max_file_bytes (hard maximum 1 MiB).
 * I/O/decoding are still worker operations; filesystem calls have no hard deadline.
 * Allow camera, result paging, activation and cancellation between step calls.
 * JSON search_in_progress=true means more steps remain. search_complete=false
 * does NOT mean keep stepping: a terminal quota/unavailable result is incomplete.
 * stop_reason is null while running, otherwise all-files-examined, file-limit,
 * source-byte-limit or match-limit. step_count/last_step_* report performed work.
 * Partial rows append with stable IDs. The last finished generation stays usable
 * until replacement finishes; failure/cancel invalidates only provisional rows.
 * fcb_atlas_cancel invalidates paused work without taking its operation lock;
 * the next worker access or close retires that work before further delivery.
 */
char *fcb_atlas_search_begin(uint64_t handle, uint64_t generation, const char *needle,
    uint64_t max_matches, uint64_t max_files, uint64_t max_file_bytes,
    uint64_t max_source_bytes);

/* Frozen query scope, applied BEFORE capture, file, source-byte and hit limits.
 * Both list pointers null selects all files (legacy behavior). Any non-null list,
 * including "", selects the union of allowed extensions and exact basenames.
 * Both explicit empty lists select no files: begin is running, its first step
 * finishes with zero source I/O. A new scope requires a new query generation.
 * Lists are NUL-terminated UTF-8 stable until return, <=1024 bytes each, with
 * <=32 distinct comma-separated tokens of 1..64 ASCII bytes. Extensions omit
 * dots and accept [A-Za-z0-9_+-]; basenames also accept dots except "." and "..".
 * ASCII case is ignored, duplicates removed and tokens sorted in the JSON echo.
 * Basenames/extensions match raw native path bytes, not escaped display paths.
 * search_scope is "all" or "file-types"; scope_extensions/scope_filenames are
 * canonical CSV echoes. eligible_files + excluded_files = catalogued_files.
 * workspace_files/catalogued_files retain the original catalog denominator;
 * examined/scanned/unavailable/pending and retained hits cover query scope only.
 * Legacy "scope" still names the independent atlas display filter.
 */
char *fcb_atlas_search_scoped(uint64_t handle, uint64_t generation, const char *needle,
    const char *extensions, const char *filenames, uint64_t max_matches,
    uint64_t max_files, uint64_t max_file_bytes, uint64_t max_source_bytes);
char *fcb_atlas_search_begin_scoped(uint64_t handle, uint64_t generation, const char *needle,
    const char *extensions, const char *filenames, uint64_t max_matches,
    uint64_t max_files, uint64_t max_file_bytes, uint64_t max_source_bytes);

/* Path scope INTERSECTS the existing file-type selection before every source,
 * file and match quota. path_kind: 0 workspace, 1 directory, 2 exact file,
 * 3 frozen visible files. The same contract applies to indexed and structural
 * entrypoints; a visible region selects whole files, not source byte windows.
 * Workspace requires null/empty path. Directory/file require a nonempty relative
 * NUL-terminated native path of <=4096 bytes with no NUL, leading/trailing slash, repeated slash,
 * or "." / ".." component. The directory path excludes a trailing slash and
 * selects descendants at a slash boundary ("src" excludes "src-old/file.rs").
 * Case and Unicode bytes are not normalized. Backslash is an ordinary Unix
 * filename byte. Matching never resolves a path or expands the atlas grant.
 * The strings may be freed after this call. begin performs no source I/O.
 * Visible requires a canonical lowercase hex CSV of exact raw relative Unix
 * path bytes, sorted lexicographically with no duplicates. Null/empty CSV is
 * an explicit EMPTY visible region; it never means workspace. At most 20000
 * paths, 1048576 encoded bytes including commas, 4096 decoded bytes per path.
 * Each decoded path follows the same component rules above but need not be
 * UTF-8. Display labels, response-local file IDs and preview residency must not
 * be substituted for exact paths. This manifest is host-declared membership;
 * it does not prove a native frame was displayed or expand the root grant.
 * JSON scope_path_kind is "workspace", "directory", "file" or "visible"; for
 * the first three, scope_path_hex contains the original bytes in lowercase
 * hex. scope_path contains the exact UTF-8 string or JSON null for undecodable bytes. Legacy entrypoints emit workspace + empty path. search_scope still
 * identifies the file-type component. Visible emits empty scope_path and
 * scope_path_hex, plus scope_region_sha256 (SHA-256 of the canonical input CSV),
 * scope_region_files and scope_region_path_bytes (sum of decoded path lengths).
 * scope_region_catalogued_files + scope_region_missing_files equals the
 * requested region count, independently of file-type filters. Missing requested
 * files force incomplete coverage. Existing eligible/excluded counts describe
 * the search catalog, which may differ from the host's display catalog. These
 * region fields are absent for other path kinds. Validate the frozen digest,
 * counts and BOTH scope components on every reply, including repeated pages.
 * Invalid inputs do not replace a running/accepted query. A valid new request
 * uses a fresh generation; changing selection elsewhere cannot change its scope.
 */
char *fcb_atlas_search_path_scoped(uint64_t handle, uint64_t generation, const char *needle,
    const char *extensions, const char *filenames, uint64_t path_kind, const char *path,
    uint64_t max_matches, uint64_t max_files, uint64_t max_file_bytes, uint64_t max_source_bytes);
char *fcb_atlas_search_begin_path_scoped(uint64_t handle, uint64_t generation, const char *needle,
    const char *extensions, const char *filenames, uint64_t path_kind, const char *path,
    uint64_t max_matches, uint64_t max_files, uint64_t max_file_bytes, uint64_t max_source_bytes);

/* Matching semantics are frozen with the query. case_sensitive: 1 exact source
 * spelling (the legacy default), 0 Unicode lowercase comparison; all other
 * values fail before replacing any query. This does not enable full Unicode
 * case folding, canonical normalization or regex. Path/type semantics remain
 * unchanged. Begin performs no source I/O; use the same step/page operations.
 * Every query page echoes case_sensitive and mode: "exact-decoded-literal" or
 * "unicode-lowercase-literal". Validate these before accepting delayed output.
 * Text hits include matched_text: the ORIGINAL decoded source spelling at the
 * original_range, <=4096 UTF-8 bytes. It is neither normalized query text nor
 * permission to open a live path. Captured-reader hosts can use this spelling
 * with exact fcb_reader_find to establish the selected retained occurrence.
 */
char *fcb_atlas_search_begin_matching(uint64_t handle, uint64_t generation, const char *needle,
    const char *extensions, const char *filenames, uint64_t path_kind, const char *path,
    uint64_t case_sensitive, uint64_t max_matches, uint64_t max_files,
    uint64_t max_file_bytes, uint64_t max_source_bytes);

/* Counted variant with the same 0/1 case choice as begin_matching.
 * max_matches (0..4096, including count-only) bounds retained rows;
 * scanning continues through the frozen scope until ordinary source/file limits.
 * search_complete/match_count_complete may be true with truncated=true:
 * matches_seen is then complete for the admitted observation while only
 * retained_hits rows are actionable. matching_files includes every observed
 * matching file; retained_matching_files includes only files backing rows.
 * With a nonzero row limit, all counted matching captures remain retained
 * within the original source budget, permitting exact later result windows.
 * Count-only requests retain no source and do not offer windows.
 */
char *fcb_atlas_search_begin_counted_matching(uint64_t handle, uint64_t generation, const char *needle,
    const char *extensions, const char *filenames, uint64_t path_kind, const char *path,
    uint64_t case_sensitive, uint64_t max_matches, uint64_t max_files,
    uint64_t max_file_bytes, uint64_t max_source_bytes);
char *fcb_atlas_search_step(uint64_t handle, uint64_t generation);

/* Revisit a finished counted live literal/expression/regex query without source I/O.
 * source_generation is its original result_source_generation, even after later
 * windows. generation is fresh and greater than every accepted attempt.
 * accepted_generation names the displayed report creating this request. Its
 * rows stay pinned for activation even if multiple completed replacements are
 * canceled before native presentation. Only one displayed snapshot is pinned.
 * result_offset skips matching occurrences (not files); max_matches is 1..4096.
 * Scope/options, source membership, original bytes and coverage remain pinned.
 * No new query text is accepted. Each source uses the shared capture matcher.
 * Counted matches include only admitted verification; unavailable/unexamined
 * source never becomes complete merely by paging. result_captured_matches
 * states the exact navigable count; result_capture_policy is
 * "all-counted-matching-captures". Call step until search_in_progress is false.
 * Failed/canceled windows preserve the previous accepted rows and independently
 * opened readers. This is neither an index build nor a fresh live observation.
 */
char *fcb_atlas_search_begin_live_window(uint64_t handle, uint64_t generation,
    uint64_t source_generation, uint64_t accepted_generation, uint64_t result_offset, uint64_t max_matches);

/* Pages contain <=limit (1..128) rows. next_offset is a zero-based continuation,
 * not coverage. null means end of CURRENT rows: a running query can append more.
 * Activation uses (generation, hit_id), never a visual row or an ID alone.
 * Finished and running generations can be paged. Replaced/canceled ones reject.
 */
char *fcb_atlas_search_page(uint64_t handle, uint64_t generation,
    uint64_t start, uint64_t limit);

/* One overlay entry per matching file, not per occurrence. Counts cover retained
 * hits only, including running progress; validate layout_revision and generation.
 * clear consumes a fresh generation, retiring both finished and pending results.
 */
char *fcb_atlas_search_overlay(uint64_t handle, uint64_t generation);
char *fcb_atlas_search_clear(uint64_t handle, uint64_t generation);

/* Produces an UNPRESENTED plan. Use the existing fcb_atlas_present protocol.
 * Does not reread source, repack the atlas or replace the acknowledged pick frame.
 */
char *fcb_atlas_search_focus(uint64_t handle, uint64_t generation,
    uint64_t hit, uint64_t plan_generation);

/* reader must be an existing EMPTY fcb_reader_create handle. The entire retained
 * source is copied to that reader before delivery; use all fcb_reader_* methods
 * afterward. Reader ownership is distinct and linked explicitly in the JSON.
 * No live path is reopened. Overwriting an already-open reader is refused.
 * Works for running-query hits too. Cancel either handle to abort preparation.
 * Reader-only cancellation leaves the shared query alive. A late cancellation
 * may suppress a reply AFTER installation: inspect/close that known reader.
 * Closing/clearing/canceling the atlas does not retract independently delivered
 * readers. Cancel after final query acceptance is not a rollback of that result.
 */
char *fcb_atlas_search_open_reader(uint64_t handle, uint64_t reader,
    uint64_t generation, uint64_t hit);

#ifdef __cplusplus
}
#endif
#endif
