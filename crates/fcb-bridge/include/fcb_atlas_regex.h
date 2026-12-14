#ifndef FCB_ATLAS_REGEX_H
#define FCB_ATLAS_REGEX_H
#include <stdint.h>
#include "fcb_atlas_search.h"
#ifdef __cplusplus
extern "C" {
#endif

#define FCB_ATLAS_REGEX_MAX_PATTERN_BYTES UINT64_C(1024)
#define FCB_ATLAS_REGEX_MAX_MATCH_BYTES UINT64_C(16384)
#define FCB_ATLAS_REGEX_MAX_TRANSITIONS UINT64_C(1073741824)
#define FCB_ATLAS_REGEX_MAX_MEMBER_TRANSITIONS UINT64_C(67108864)

/* First-party bounded regex over complete UTF-8/UTF-16 source captures. The
 * fcb-bounded-regex/1 profile is case-sensitive Unicode scalar matching with
 * leftmost-longest, nonoverlapping occurrences. Supported syntax includes
 * literals, ., classes/ranges, groups, (?:...), alternation, *, +, ?, counted
 * repetition, ASCII \d/\w/\s and \b/\B boundaries. Prefix/scoped m and s flags
 * are supported; ^/$ name the whole input unless m is active, while \A/\z
 * remain absolute. Other flags, lookaround, backreferences and nullable whole
 * patterns return a specific REGEX_* error; no literal or expression fallback
 * occurs. Use the two-byte escape \0 to match NUL. A C string cannot contain a
 * literal NUL in the pattern.
 *
 * Admission compiles once and freezes the same type/path/visible intersection
 * as begin_matching before file or source quotas. Begin reads no source. Each
 * search_step examines at most one complete capture. Finite-width patterns use
 * bounded decoder/matcher windows through captures up to 32 MiB of original
 * bytes, without a whole decoded-source allocation. Unbounded patterns retain
 * the 1 MiB original AND decoded UTF-8 limits; their original-byte admission is
 * clamped before source I/O. A smaller requested max_file_bytes stays in force.
 * Cancellation is checked during verification. A decoder window is not regex
 * EOF or a worker-step boundary. Source I/O has no wall-clock deadline. This
 * entrypoint does not prepare or consult a trigram index.
 *
 * max_matches is 0..4096 retained rows; all admitted complete-source matches
 * count even when the row table fills. max_files is 1..4096, max_file_bytes is
 * 1..33554432, max_source_bytes is 1..33554432. max_transitions is 0..1073741824
 * total instruction/class-comparison work for the query, not a per-file grant.
 * Each member also has a 67108864-transition cap, matching retained-reader
 * replay. A member exceeding it is unavailable; other files may continue under
 * the remaining aggregate allowance. Zero work is an explicit partial request.
 * Incomplete sources contribute no speculative prefix counts or matches.
 * Inspect search_in_progress separately
 * from search_complete, match_count_complete, unavailable_files and truncated.
 * Only search_in_progress requests another step. Aggregate work exhaustion
 * terminates with stop_reason "verification-work-limit" and incomplete coverage.
 *
 * Receipts identify requested_mode "regex", realized_mode "decoded-text-regex",
 * query_syntax "fcb-bounded-regex/1" and match_policy
 * "leftmost-longest-nonoverlapping". matcher_strategy is
 * "streamed-complete-capture" with decimal max_match_scalars for finite-width
 * patterns, or "bounded-complete-capture" with null width for unbounded ones.
 * max_regex_source_bytes and max_verification_step_bytes report the respective
 * 32 MiB or 1 MiB matcher bounds. source_limited_files counts original-byte
 * admission exclusions before verification, also counted in unavailable_files;
 * such members contribute no scanned bytes or matches. Retained live windows
 * preserve that original coverage. The original pattern is distinct from
 * each row's matched_text, original_hex and 1-based source_occurrence_id.
 * Original ranges and source occurrence IDs refer to the complete captured
 * file. Each retained match is <=16384 original AND decoded UTF-8 bytes; a
 * larger witness is an explicit error preserving the previous accepted query.
 * Pages may contain fewer rows than requested to fit their JSON byte budget;
 * advance by the returned rows/page cursor, not the requested page width.
 *
 * A nonzero retained-row limit keeps all matching captures under the source
 * budget. search_begin_live_window replays their original compiled pattern
 * without reopening source. Count-only retains no navigable captures. The
 * ordinary page/overlay/focus/open_reader routes preserve source ownership;
 * exact reader activation uses the row's source occurrence and original bytes.
 * Failed or canceled replacement leaves accepted results intact. Attempt IDs,
 * cancellation/close, worker affinity and owned-response rules are unchanged.
 *
 * pattern is UTF-8 <=1024 bytes, readable until NUL or 1025 bytes, whichever is
 * first. Other pointers obey begin_matching's nullable scope lists and exact
 * native path contract. All pointers need survive only this call. flags must
 * be zero. Free each non-null response exactly once with fcb_free_string.
 */
char *fcb_atlas_search_begin_regex(uint64_t handle, uint64_t generation,
    const char *pattern, const char *extensions, const char *filenames,
    uint64_t path_kind, const char *path, uint64_t max_matches,
    uint64_t max_files, uint64_t max_file_bytes, uint64_t max_source_bytes,
    uint64_t max_transitions, uint64_t flags);

#ifdef __cplusplus
}
#endif
#endif
