#ifndef FCB_CATALOG_REGEX_H
#define FCB_CATALOG_REGEX_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Progressive workspace Regex over bounded complete captures, independent of
 * the atlas's retained file-count prefix. The shared fcb-bounded-regex/1 engine
 * owns syntax and leftmost-longest nonoverlapping matching. This is a distinct
 * route from continuous literal streaming: each admitted file must fit BOTH
 * the 1 MiB original-byte and 1 MiB decoded-UTF-8 limits before any hits publish.
 * Unsupported text, oversized members and exhausted source/read/transition
 * allowances remain explicit partial coverage, never successful no-match proof.
 *
 * One immutable pattern/scope/policy per handle. Four live or retiring handles
 * are admitted; the shared handle allocator prevents cross-family aliases.
 * Except create/cancel, calls perform worker work. There are no callbacks or
 * clipboard writes. Close retires the handle; entered work retains its capacity
 * and root ownership until it drains. Cancel suppresses an entered reply.
 *
 * JSON schema: fcb.catalog-regex/1. Counts and identities are canonical decimal
 * STRINGS; paths preserve native bytes. Every non-null response is independently
 * owned and must be freed exactly once by fcb_free_string. Errors are bounded
 * below 4096 bytes; allocation/panic failures may return null.
 */
uint64_t fcb_catalog_regex_create(void);

/* root is NUL-terminated UTF-8. pattern is 1..1024 readable UTF-8 bytes without
 * NUL; no terminating NUL is required. All foreign inputs remain immutable
 * through return and are not retained. Invalid scalar limits/tags refuse before
 * reading any foreign pointer. generation is nonzero. Matching is case-sensitive;
 * unsupported syntax/empty-match patterns fail through the shared regex engine.
 *
 * Null extensions AND filenames selects every type; a non-null empty list is
 * an explicit empty predicate. Scope lists use comma-separated ASCII tokens,
 * at most 1024 bytes each. path_kind: 0 workspace, 1 directory, 2 exact file,
 * 3 explicit visible membership. Directory/file paths are NUL-terminated native
 * relative bytes (at most 4096 bytes). Workspace requires null/empty path.
 * Visible membership is a sorted unique lowercase-hex CSV (at most 1048576
 * bytes, 20000 paths), not a claim about a current atlas frame. Scope filters
 * apply before source I/O. discovery_policy: 0 honors repository rules, 1
 * includes excluded regular files without reading rule configuration.
 *
 * max_matches: 0..256 retained rows (0 counts without retaining sources).
 * max_scan_bytes: 1..4294967296 original
 * bytes; max_read_calls: 1..1048576; max_transitions: 1..4294967296 engine work
 * units (recommended 268435456). Each member also has a 67108864-transition
 * ceiling. Counts continue after row storage fills. start_after skips matching
 * ordinals; another window requires a fresh handle and a new live observation.
 * At most 32 MiB of matching source is retained. Discovery/count coverage and
 * result/source retention omissions are reported separately.
 *
 * Open admits metadata and fixes the pattern at revision 1, without reading
 * source payload. Info can recover an accepted open after a lost reply.
 */
char *fcb_catalog_regex_open_with_policy(uint64_t handle, const char *root,
    uint64_t generation, const uint8_t *pattern, uint64_t pattern_bytes,
    uint64_t start_after, const char *extensions, const char *filenames,
    uint64_t path_kind, const char *path, uint64_t max_matches,
    uint64_t max_scan_bytes, uint64_t max_read_calls, uint64_t max_transitions,
    uint64_t discovery_policy);

char *fcb_catalog_regex_info(uint64_t handle);

/* Advance 1..16 bounded discovery/file steps. Repeating the immediately accepted
 * predecessor revision replays retained progress without repeating I/O/counts.
 * Page count is 1..32. Page and hit requests require the exact accepted query
 * and revision.
 */
char *fcb_catalog_regex_advance(uint64_t handle, uint64_t generation,
    uint64_t after_revision, uint64_t max_steps);
char *fcb_catalog_regex_page(uint64_t handle, uint64_t generation,
    uint64_t revision, uint64_t start, uint64_t count);

/* A hit includes the complete original/decoded target ranges and a scalar-safe
 * prefix witness capped at 1024 original bytes. witness_range and
 * witness_complete explicitly distinguish a clipped preview from the full
 * match. Pattern text is never treated as selected text. Returned witnesses
 * remain tied to the captured digest after pathname mutation or page eviction.
 */
char *fcb_catalog_regex_hit(uint64_t handle, uint64_t generation,
    uint64_t revision, uint64_t position);

/* Install the hit's complete retained capture into an EMPTY reader handle.
 * The response echoes the hit and destination owner, plus reader info and a
 * bounded initial source window. Wide matches remain full range descriptions;
 * the ordinary reader can navigate, select and export them without reopening
 * the path. Failed/canceled admission leaves the destination uninitialized.
 * A successful destination is independent of this search's later retirement.
 */
char *fcb_catalog_regex_open_hit_reader(uint64_t handle, uint64_t reader,
    uint64_t generation, uint64_t revision, uint64_t position);

/* Stop after entered work drains, keeping accepted sources and explicit partial
 * coverage. Cancel is nonblocking epoch revocation; close is idempotence-free
 * retirement (1 success, 0 unknown/already-closed/refused).
 */
char *fcb_catalog_regex_stop(uint64_t handle, uint64_t generation);
uint8_t fcb_catalog_regex_cancel(uint64_t handle);
uint8_t fcb_catalog_regex_close(uint64_t handle);

#ifdef __cplusplus
}
#endif
#endif
