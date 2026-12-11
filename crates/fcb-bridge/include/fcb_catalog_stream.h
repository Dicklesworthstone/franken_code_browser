#ifndef FCB_CATALOG_STREAM_H
#define FCB_CATALOG_STREAM_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Progressive whole-file workspace content search without an atlas file-count
 * cutoff. This owns an independent repository-rules-v1 discovery cursor and
 * bounded streaming matcher. Discovery, source I/O and result-row coverage are
 * reported separately; discovered-so-far counts are not a frozen workspace size.
 *
 * Each handle owns one immutable query. Query edits and ordinal result windows
 * use a new handle and a new per-file observation. Four live or retiring handles
 * are admitted. Handles never alias reader, atlas, catalog or finder identities.
 * All calls except create/cancel are worker operations. There are no callbacks.
 *
 * Non-null JSON is independently owned and must be released exactly once with
 * fcb_free_string. Errors are below 4096 bytes; allocation/panic failure may
 * return null. Wire schema is fcb.catalog-stream/1. Wide integer fields are
 * canonical decimal strings, and paths preserve reversible native bytes.
 * No report claims an atomic workspace snapshot or a full source-file capture.
 */
uint64_t fcb_catalog_stream_create(void);

/* root: NUL-terminated UTF-8. query: 1..1024 readable UTF-8 bytes, no terminating
 * NUL required. generation: nonzero. mode: 0 text, 1 identifier occurrences,
 * 2 bounded expression. case_sensitive and count_all: exactly 0 or 1.
 * Occurrences use exact-case or Unicode lowercase identifiers; expressions use shared syntax
 * and count all matching occurrences within the requested I/O bounds.
 *
 * Null extensions AND filenames means all types; a non-null empty list is an
 * explicit empty predicate. Lists use shared comma-separated ASCII tokens, at
 * most 1024 bytes each. path_kind: 0 workspace, 1 directory, 2 exact file,
 * 3 explicit raw visible membership. Directory/file paths are NUL-terminated relative native bytes,
 * at most 4096 bytes. Workspace requires null/empty path. Visible membership is
 * a canonical sorted unique lowercase-hex CSV (at most 1048576 bytes, 20000
 * paths), not atlas frame proof. Membership is applied before source I/O.
 *
 * max_matches: 1..256, or 0 with count_all=1 for counts without witnesses, max_scan_bytes: 1..4294967296, max_read_calls: 1..1048576.
 * count_all continues counting beyond retained rows within the same I/O bounds.
 * start_after skips matching ordinals; each such window starts a fresh scan.
 * Open fixes the query and admits its first metadata batch at revision 1.
 * It performs no source-content reads. Advance begins content search; info
 * recovers the accepted initial state after a lost open response.
 */
char *fcb_catalog_stream_open(uint64_t handle, const char *root, uint64_t generation,
    const uint8_t *query, uint64_t query_bytes, uint64_t mode, uint64_t case_sensitive,
    uint64_t count_all, uint64_t start_after, const char *extensions, const char *filenames,
    uint64_t path_kind, const char *path, uint64_t max_matches, uint64_t max_scan_bytes,
    uint64_t max_read_calls);
/* Additive explicit discovery scope. Policy 0 is repository-rules-v1 (also the
 * unchanged legacy open behavior); 1 includes ignored/generated regular files
 * and reports all-regular-files/no-rule-files-v1, with rule_files_enabled=false
 * and rule_policy=null. No ignore configuration is read in policy 1; an ignore
 * file selected as source is still subject to ordinary source I/O accounting.
 * Root grants, own-artifact exclusions, symlink/special-file refusal, all query
 * predicates and work/retention bounds remain effective. Policy is immutable
 * through progress, row paging and witness replay. Invalid policy values
 * refuse before dereferencing any foreign input or opening the handle.
 */
char *fcb_catalog_stream_open_with_policy(uint64_t handle, const char *root,
    uint64_t generation, const uint8_t *query, uint64_t query_bytes, uint64_t mode,
    uint64_t case_sensitive, uint64_t count_all, uint64_t start_after,
    const char *extensions, const char *filenames, uint64_t path_kind,
    const char *path, uint64_t max_matches, uint64_t max_scan_bytes,
    uint64_t max_read_calls, uint64_t discovery_policy);

/* Additive explicit text decoder with the same discovery policy and scopes.
 * encoding: 0 auto (UTF-8 or BOM-marked UTF-16), 1 UTF-8, 2 UTF-16LE, 3 UTF-16BE.
 * Explicit UTF-16 also reads BOM-less sources. The selected decoder applies to
 * every admitted file; it skips a matching BOM and does not switch decoders
 * for a conflicting BOM. Malformed text retains ordinary unsupported coverage.
 * Both older text opens keep encoding=0. The query itself remains UTF-8.
 *
 * Info/advance/page/hit/stop echo immutable requested_encoding as auto, utf8,
 * utf16le or utf16be; each retained hit reports its actual encoding separately.
 * Changing a decoder or opening another ordinal window requires a fresh handle.
 * Every scalar, including encoding and start_after + max_matches + 1 overflow,
 * is checked before reading any foreign pointer or opening the handle.
 */
char *fcb_catalog_stream_open_with_encoding_policy(uint64_t handle, const char *root,
    uint64_t generation, const uint8_t *query, uint64_t query_bytes, uint64_t mode,
    uint64_t case_sensitive, uint64_t count_all, uint64_t start_after,
    const char *extensions, const char *filenames, uint64_t path_kind,
    const char *path, uint64_t max_matches, uint64_t max_scan_bytes,
    uint64_t max_read_calls, uint64_t discovery_policy, uint64_t encoding);

/* Continuous, case-sensitive Regex over progressively discovered files.
 * pattern is 1..1024 readable UTF-8 bytes (no terminating NUL required). The
 * first-party compiler accepts finite maximum match widths; unbounded *, + and
 * {m,} are refused with REGEX_UNBOUNDED_MATCH before discovery/content reads.
 * The separate complete-capture Regex API retains its existing syntax.
 *
 * max_regex_work is 0..1073741824 (recommended 67108864). One allowance covers
 * all visited files and survives pause/continue and replayed advance calls.
 * It is independent of max_scan_bytes/max_read_calls; exhaustion reports
 * regex-work-limit and incomplete counts, never a complete no-match result.
 * Counts, fresh ordinal windows, decoder choices, scope and discovery policy
 * have the contracts above. Every row owns its exact variable-length witness
 * and bounded context from the same observation. Read boundaries are not EOF.
 * Info/advance/page/hit/stop/cancel/close reuse this accepted query handle.
 * All scalars are validated before reading any foreign pointer.
 */
char *fcb_catalog_stream_open_regex_with_encoding_policy(uint64_t handle,
    const char *root, uint64_t generation, const uint8_t *pattern, uint64_t pattern_bytes,
    uint64_t count_all, uint64_t start_after, const char *extensions, const char *filenames,
    uint64_t path_kind, const char *path, uint64_t max_matches, uint64_t max_scan_bytes,
    uint64_t max_read_calls, uint64_t discovery_policy, uint64_t encoding,
    uint64_t max_regex_work);

/* Exact original-byte variants. query is 1..1024 arbitrary readable bytes;
 * embedded NUL, malformed text, BOMs and partial code units are valid needles.
 * Matching is always case-sensitive and has no decoder/normalization contract.
 * All other scopes, quotas, discovery policies and fresh ordinal-window rules
 * above remain effective. No source content is read until advance. Invalid
 * scalars (including start_after + max_matches + 1 overflow) refuse before any
 * foreign input is read. The ordinary raw entry selects discovery_policy=0.
 *
 * Responses identify mode=exact-raw-bytes, needle=null, canonical needle_hex
 * and decimal needle_bytes, with requested_encoding=null. Hit witnesses use
 * encoding=raw-bytes, text=null and exact original_hex; bounded context retains
 * bytes without guessing text.
 * Info/advance/page/hit/stop/cancel/close reuse the same immutable query owner.
 * A retained witness proves its observed extent, never an atomic whole file or
 * workspace snapshot. Discovery coverage and source/count coverage are separate.
 */
char *fcb_catalog_stream_open_raw(uint64_t handle, const char *root,
    uint64_t generation, const uint8_t *query, uint64_t query_bytes,
    uint64_t count_all, uint64_t start_after, const char *extensions,
    const char *filenames, uint64_t path_kind, const char *path,
    uint64_t max_matches, uint64_t max_scan_bytes, uint64_t max_read_calls);
char *fcb_catalog_stream_open_raw_with_policy(uint64_t handle, const char *root,
    uint64_t generation, const uint8_t *query, uint64_t query_bytes,
    uint64_t count_all, uint64_t start_after, const char *extensions,
    const char *filenames, uint64_t path_kind, const char *path,
    uint64_t max_matches, uint64_t max_scan_bytes, uint64_t max_read_calls,
    uint64_t discovery_policy);

/* Info, page and hit do not advance discovery or reopen source. Page/hit require
 * the current query generation and revision. Pages contain at most 32 rows.
 * Retained witnesses survive discovery-page eviction and later file mutation.
 */
char *fcb_catalog_stream_info(uint64_t handle);
char *fcb_catalog_stream_page(uint64_t handle, uint64_t generation, uint64_t revision,
    uint64_t start, uint64_t count);
char *fcb_catalog_stream_hit(uint64_t handle, uint64_t generation, uint64_t revision,
    uint64_t position);

/* max_steps: 1..256 bounded discovery/matcher steps (at most 4 MiB source work per
 * call, also constrained by cumulative byte/read limits). The current revision
 * authorizes new work. Retrying the most recently accepted predecessor replays
 * its accepted progress instead of advancing. Other stale/future tokens refuse.
 * Each accepted advance updates revision before fallible publication.
 */
char *fcb_catalog_stream_advance(uint64_t handle, uint64_t generation,
    uint64_t after_revision, uint64_t max_steps);

/* Stop scheduling advances, await the bounded in-flight call, then stop. This
 * retains proved active-file witnesses and their already-observed context,
 * finalizes metadata and reports user-stopped partial coverage without another
 * source read. The active file reports file_state=user-stopped and is incomplete;
 * unfinished Regex/token boundaries are not EOF, and unqualified expression
 * candidates are discarded. Existing terminal file/limit outcomes are preserved.
 * Repeated Stop is idempotent. A stopped query needs a new handle to restart.
 * Cancel is nonblocking epoch revocation for an in-flight call. If it interrupts
 * a shared matcher, the query is revoked and must be restarted on a fresh handle;
 * already delivered JSON remains independently owned. Cancellation before work
 * may leave the accepted query recoverable. Close retires ownership; capacity is
 * returned only after all entered work has drained.
 */
char *fcb_catalog_stream_stop(uint64_t handle, uint64_t generation);
uint8_t fcb_catalog_stream_cancel(uint64_t handle);
uint8_t fcb_catalog_stream_close(uint64_t handle);

#ifdef __cplusplus
}
#endif
#endif
