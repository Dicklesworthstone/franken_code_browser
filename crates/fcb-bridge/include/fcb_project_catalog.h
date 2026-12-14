#ifndef FCB_PROJECT_CATALOG_H
#define FCB_PROJECT_CATALOG_H
#include <stdint.h>
#include "fcb_reader_sessions.h"
#ifdef __cplusplus
extern "C" {
#endif

/* Worker-only metadata discovery/projection through the shared atlas engine.
 * root is a readable NUL-terminated UTF-8 path, max_files is 1..20000.
 * poll/context stay alive until return; no callbacks escape. A nonzero poll
 * result requests cooperative cancellation, not interruption of a syscall.
 * Null means failure/cancellation. Non-null UTF-8 JSON uses fcb.project-catalog/1
 * and must be freed exactly once with this library's fcb_free_string.
 * discovery_complete=false means known partial membership, not missing files.
 * IDs and byte lengths are canonical decimal strings. Paths are reversible
 * native payloads; display labels are not openable paths. IDs are response-local,
 * not retained handles. No source payload, profile, highlighting or cache work
 * is performed; this response does not establish a source capture or frame.
 */
char *fcb_project_catalog_cancelable(const char *root, uint64_t max_files,
    int32_t (*poll)(void *), void *context);

/* Read and highlight one UTF-8 atlas member on a worker. Pass the original
 * absolute project root and the exact UTF-8 relative path as NUL-terminated
 * strings. Symlinks at or below the root are refused, including on cache hits.
 * Handle 0 disables caching and ignores out_key. A live cache handle requires
 * 32 writable non-aliasing bytes, updated only on successful return. Inputs
 * and callback storage must remain valid until return. Poll must not reenter.
 * Null means failure or cancellation. Free each non-null fcb.source-document/1
 * JSON response once with fcb_free_string. */
char *fcb_project_source_document_cancelable(uint64_t cache_handle,
    const char *root, const char *relative_path, uint8_t *out_key,
    int32_t (*poll)(void *), void *context);

/* Same scoped input, cancellation and ownership contract, returning complete
 * original UTF-8 text including any initial BOM. NUL and invalid UTF-8 refuse.
 * No JSON, highlighting or cache access. */
char *fcb_project_read_file_cancelable(const char *root, const char *relative_path,
    int32_t (*poll)(void *), void *context);

/* Same worker/cancellation/result ownership contract, with an explicit
 * discovery policy shared with fcb_catalog_open_with_policy: 0 applies
 * repository-rules-v1; 1 includes ignored/generated regular files under
 * all-regular-files/no-rule-files-v1 without reading ignore configuration.
 * Other values return null before dereferencing root or invoking poll.
 * Root grants, symlink/special-object refusal and all discovery/layout limits
 * still apply. Responses name the admitted policy and rule-file evidence;
 * repository-rules-v1 may carry a :SHA256 observation fingerprint.
 * The old entrypoint above retains policy 0 for source/ABI compatibility.
 */
char *fcb_project_catalog_with_policy_cancelable(const char *root,
    uint64_t max_files, uint64_t discovery_policy,
    int32_t (*poll)(void *), void *context);

/* Independently bounded atlas of one existing directory under the ORIGINAL
 * project root. directory is 1..2048 raw Unix bytes, with nonempty slash-separated
 * components, no ".", "..", NUL, leading/trailing slash, or normalization. Names
 * may be non-UTF-8 and backslashes are literal bytes. Existing depth bounds
 * apply (up to 31 directory components); max_files remains 1..20000.
 * discovery_policy has the same 0/1 meaning as the root endpoint above. Invalid
 * policy/length/file bounds return null before dereferencing inputs or polling.
 * Policy 0 loads root and ancestor rules before descending; excluded parents
 * cannot be bypassed by child negations. Policy 1 reads no rule configuration.
 * Sibling directories are not enumerated. Own-artifact and symlink exclusions
 * remain active. The original project root remains the access boundary; the
 * selected directory never becomes a replacement root. No source capture or
 * network access is made; existing path-based confinement limits still apply.
 * Non-null fcb.project-directory-catalog/1 JSON has command directory-catalog,
 * path_basis "project-root", and an exact reversible "directory" echo. All file
 * paths retain their original project-root-relative bytes. Completeness refers
 * only to the echoed directory; partial membership is never whole-root absence.
 * Missing/non-directory/symlink inputs refuse; excluded or unavailable-policy
 * scopes remain explicitly incomplete. Empty permitted directories are complete.
 * root, directory, poll and context remain valid through return. Worker-only;
 * free every non-null response once with fcb_free_string. Other metadata,
 * configuration-I/O counters and response-local IDs follow the root contract.
 */
char *fcb_project_directory_catalog_cancelable(const char *root,
    const uint8_t *directory, uint64_t directory_len, uint64_t max_files,
    uint64_t discovery_policy, int32_t (*poll)(void *), void *context);

/* Metadata atlas of exactly one existing regular file under the ORIGINAL
 * project root. file is 1..2048 raw Unix bytes, with up to 32 nonempty path
 * components; no ".", "..", NUL, leading/trailing slash or normalization.
 * Backslashes and non-UTF-8 names preserve their original bytes. max_files is
 * 1..20000; at most one row is returned. Siblings are never enumerated and do
 * not consume the selected file's allowance. discovery_policy is 0 or 1 as
 * above; inherited rules, own-artifact exclusions and original grants apply.
 * Invalid policy/length/file limits or null file pointers return null before
 * input dereference or polling. Missing, directory and symlink targets refuse.
 * Non-null fcb.project-file-catalog/1 JSON has command file-catalog, an exact
 * reversible "file" echo and path_basis "project-root". Every returned row
 * names exactly that file; discovery_complete refers ONLY to the selected
 * file, never its parent or the project. A rule-excluded file may yield an
 * explicitly empty catalog; unresolved policy remains incomplete. No source
 * payload is read. This route does not change another catalog or reader.
 * root, file, poll and context remain valid through return. Worker-only;
 * free each non-null reply once with fcb_free_string. Cancellation, integer
 * encoding and response-local IDs follow the existing metadata contracts.
 */
char *fcb_project_file_catalog_cancelable(const char *root,
    const uint8_t *file, uint64_t file_len, uint64_t max_files,
    uint64_t discovery_policy, int32_t (*poll)(void *), void *context);

/* Progressive project file discovery with retained page/row authority.
 * Four live/retiring handles; shared identity allocator with reader/atlas/saved
 * sessions. Create reserves an EMPTY cancelable handle without filesystem I/O.
 * All other work except cancel belongs on a host worker. No runtime is started.
 * Every non-null JSON result, including errors, must be released exactly once
 * with fcb_free_string. Null is marshaling/panic failure, not an empty catalog.
 * Schema: fcb.project-catalog-session/1. Full-width integers are JSON strings.
 * Successful replies are bounded to 1 MiB. Inspect status/state and omissions.
 */
uint64_t fcb_catalog_create(void);

/* UTF-8 root must remain readable/NUL-terminated until return. Opens the root
 * and consumes ONE bounded discovery batch, not the complete directory tree.
 * No source payload is read. The repository-rules-v1 policy reads bounded
 * nested .gitignore/.fcbignore configuration with separate counters and limits;
 * unresolved rules leave affected scope partial. Symlinks are not followed.
 * Default traversal bounds: 256 entries and 64 KiB of batch paths (at most one
 * additional 2048-byte path), depth 32, queue 4096, one directory descriptor.
 * At most FOUR pages / 1024 file rows remain retained; there is no global file
 * admission cutoff. Dropped pages lose row activation authority.
 * Returns page 1 and current info fields, possibly empty with more=true.
 */
char *fcb_catalog_open(uint64_t handle, const char *root);
/* Explicit policy, fixed for the session: 0 is the legacy repository-rules-v1
 * scope; 1 is all-regular-files/no-rule-files-v1 and includes ignored/generated
 * files without reading .gitignore/.fcbignore as configuration. Root grants,
 * symlink/special-object refusal, independent own-artifact exclusions and all
 * work/retention limits still apply. Any other value refuses before reading
 * root. A different policy requires a new handle. Every reply identifies the
 * admitted policy; policy 1 reports rule_files_enabled=false/rule_policy=null.
 */
char *fcb_catalog_open_with_policy(uint64_t handle, const char *root,
    uint64_t discovery_policy);

/* Progressively browse one existing directory under the ORIGINAL project root.
 * directory is 1..2048 raw Unix bytes with at most 31 nonempty slash-separated
 * components; '.', '..', NUL and leading/trailing slashes are rejected. Raw
 * non-UTF-8 names and literal backslashes are preserved. The original project
 * root, root-relative paths and depth-32 bound remain unchanged; sibling
 * directories are not enumerated. Policy 0 loads inherited root/ancestor rules
 * before descending; excluded ancestors cannot be bypassed by child negations.
 * Policy 1 reads no rule configuration. Own-artifact, symlink and special-object
 * exclusions still apply. Missing/non-directory/symlink targets refuse; an empty
 * allowed folder can complete, while withheld ancestors remain partial.
 *
 * The empty handle, first-page publication, cancel/close and four-page retention
 * contracts above apply. This does not reset an already opened handle. A new
 * target or policy needs a fresh handle. No source payload is read at open.
 * Invalid policy, zero/oversized directory_len or null directory is refused
 * before dereferencing either input. Otherwise both inputs stay readable and
 * unchanged through return. Free each non-null reply once with fcb_free_string.
 *
 * All successful catalog-session replies now include discovery_scope
 * ("workspace" or "directory"), discovery_directory (null or reversible native
 * path), and path_basis:"project-root". These fields survive stop, replay and
 * completion. Counts and discovery_complete refer ONLY to that fixed scope,
 * never absence elsewhere in the project. Explicit reader/document-link opens
 * still use the original project grant; discovery scope is not a new grant.
 */
char *fcb_catalog_open_directory_with_policy(uint64_t handle, const char *root,
    const uint8_t *directory, uint64_t directory_len, uint64_t discovery_policy);
char *fcb_catalog_info(uint64_t handle);

/* Page IDs begin at 1; old pages can be replayed while retained. Metadata-only.
 * All current navigation/completeness counters describe the CURRENT session,
 * even when replaying an older page. Only page_id/after_page/files are the
 * immutable page record. Ordering is provisional discovery order, not sorted.
 */
char *fcb_catalog_page(uint64_t handle, uint64_t page);

/* Project exactly one retained page into bounded atlas geometry. This is a
 * replay-only metadata operation: it neither advances discovery nor reads any
 * source payload. Use the existing advance(after_page) contract to discover a
 * successor, then request its atlas. Page zero, future or evicted pages refuse;
 * closed/foreign handles never acquire another session's row authority.
 *
 * Successful JSON retains schema fcb.project-catalog-session/1, command
 * "atlas-page", exact owner/page/scope/policy and CURRENT discovery/retention
 * counters. atlas_is_full_scope is always false: discovery_complete describes
 * the whole walker, never coverage of this page's map. atlas_files is the
 * number of projected files (at most 256); empty pages may still have more=true.
 * The world and each file's x/y/w/h are finite bounded geometry from the shared
 * map engine. IDs/path/observed_bytes name the same immutable retained rows.
 * Geometry is deterministic within this page, not a global workspace order.
 *
 * Hosts must replace batch-local map/residency identity atomically, retain the
 * original project grant, and keep transient batch cameras out of semantic
 * folder history. This endpoint is not an accepted frame or source capture.
 * Source activation still requires the existing retained page/file proof or
 * an independently admitted scoped capture. Cancellation observes the handle's
 * epoch; delivered output remains independent after close. Worker-only; free
 * every non-null result exactly once with fcb_free_string. The existing 1 MiB
 * response bound and four-page retention apply.
 */
char *fcb_catalog_atlas_page(uint64_t handle, uint64_t page);

/* If after_page is latest, consume one batch and retain its successor. If that
 * successor already exists and is retained, replay it without another walk.
 * Future/evicted cursors fail. The consumed page is retained BEFORE delivery;
 * a lost or canceled response is recovered with info/page or the same advance.
 * Each bounded batch completes before cooperative cancellation is observed;
 * cancellation cannot roll back ReadDir or interrupt a blocking system call.
 * Empty pages with more=true are useful progress, not complete empty results.
 */
char *fcb_catalog_advance(uint64_t handle, uint64_t after_page);

/* Pause with pages and bounded cursor retained. Advance after latest resumes.
 * Already opened readers remain independent of pause, eviction and close.
 */
char *fcb_catalog_stop(uint64_t handle);

/* Activate exactly (handle,page,file) as a NEW source capture, not a frozen
 * version of earlier metadata. An existing EMPTY reader destination is required
 * and admitted before path resolution or source I/O. The selected raw path is
 * resolved by the engine; no caller path string is accepted. Stale/evicted rows
 * fail before source access. max_source_bytes: 1..32 MiB; oversize files refuse.
 * Receipt includes new-capture-after-metadata-selection, reader metadata and
 * its first byte window. Continue with fcb_reader_* operations afterward.
 * Uses existing path checks and leaf no-follow policy, not a race-safe sandbox.
 */
char *fcb_catalog_open_reader(uint64_t handle, uint64_t reader,
    uint64_t page, uint64_t file, uint64_t max_source_bytes);

/* Follow an inventoried local document link from a catalog-issued reader.
 * origin must still be open with the exact captured bytes, current document
 * generation and retained link occurrence. source_page/source_file must match
 * its catalog-issued receipt. That receipt retains the exact bounded raw path
 * independently of metadata-page eviction. The shared Markdown resolver
 * supplies the logical candidate under the active root grant; targets need not
 * be present in the four metadata pages. No caller path or URI is accepted,
 * and following a link does not advance discovery or scan the project.
 * At most eight capture receipts are retained by each catalog; receipt eviction
 * or a closed catalog revokes new link activation, not existing source bytes.
 * An EMPTY destination is admitted before target resolution/I/O; origin and
 * destination must differ. The origin remains unchanged. Cancellation checks
 * include all three handles. The target is a NEW capture and is independent
 * after acceptance; max_source_bytes: 1..32 MiB. Existing path/leaf policy
 * applies, with the same confinement limits as open_reader above.
 * source_authority is retained-catalog-capture. target_resolution distinguishes
 * retained-catalog-entry (current page/file) from root-grant-path (page zero,
 * file ID >= 2^63). Page-zero identities name captures, never discovery rows.
 * Direct identities publish only with destination acceptance and can originate
 * further links through this same API. The receipt names both captures.
 * A target #fragment is
 * decoded once and matched to a uniquely qualified canonical Markdown heading.
 * Fragment qualification is bounded to 256 KiB .md/.markdown captures and the
 * shared document flow limits; it does not consume a reader preview generation.
 * fragment_status is none/document-start/resolved/missing-heading/ambiguous/
 * limited/unsupported/invalid. Only resolved supplies a nonempty target_range
 * and begins the receipt window at its original-byte start (including BOM).
 * Other outcomes keep a readable target at byte zero with explicit status;
 * incomplete or unsupported heading provenance is never reported as missing.
 * fragment_slug is the once-decoded identity or null, never a native slug.
 */
char *fcb_catalog_open_document_link(uint64_t handle, uint64_t origin,
    uint64_t destination, uint64_t source_page, uint64_t source_file,
    uint64_t document_generation, uint64_t link_id, uint64_t max_source_bytes);

/* Explicitly follow a local link from an independently retained reader, such
 * as an atlas/search capture, supplied source, Quick Open result or pin. No
 * caller destination path is accepted. The exact document generation and link
 * occurrence are checked before filesystem access. The source label supplies
 * only a candidate relative path (or an absolute path under the canonical root
 * or the exact root spelling originally admitted when this project opened).
 * The shared host verifies that candidate under the active root grant and
 * always reads through the canonical grant, and compares its complete original
 * bytes with the retained origin before opening
 * the link target. A changed origin refuses with ORIGIN_CAPTURE_CHANGED; it
 * does not replace the retained bytes. Existing path/leaf checks still apply.
 * Destination admission and cancellation follow open_document_link above.
 * Source verification and target capture are separately bounded by
 * max_source_bytes (1..32 MiB); neither operation advances discovery.
 * The response uses command open-document-link and source_authority
 * verified-current-source, plus source_verification_bytes_read and
 * source_verification_read_calls. source_bytes_read/source_read_calls continue
 * to describe target acquisition only. Source receipt identities use page zero
 * and file IDs >= 2^63; target_resolution follows the ordinary link contract.
 * No source or target receipt publishes unless the destination is accepted.
 */
char *fcb_catalog_open_verified_document_link(uint64_t handle, uint64_t origin,
    uint64_t destination, uint64_t document_generation, uint64_t link_id,
    uint64_t max_source_bytes);

uint8_t fcb_catalog_cancel(uint64_t handle);
uint8_t fcb_catalog_close(uint64_t handle);

#ifdef __cplusplus
}
#endif
#endif
