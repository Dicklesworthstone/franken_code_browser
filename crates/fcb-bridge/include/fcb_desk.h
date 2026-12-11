#ifndef FCB_DESK_H
#define FCB_DESK_H
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif

/* All work except create/cancel belongs on a host worker. No runtime or native
 * event loop is acquired. Two live/retiring desks are admitted. Each desk uses
 * the existing public defaults: 8 panes, 32 retained sources, 32 MiB aggregate
 * original bytes, 4 MiB per source, 64 history positions and 32 named bookmarks.
 * Every non-null response is fcb.reading-desk/1 JSON; free it exactly once with
 * fcb_free_string. Integers are canonical decimal STRINGS. Check status.
 *
 * create returns zero on admission failure; start initializes its empty handle.
 * Mutations require current model_revision and a fresh attempt > last_attempt.
 * They return the full new state; a lost/canceled reply is NOT rollback. Recover
 * with state before trying another action. Old attempts never add a second note.
 * Captures stay exact across edits/deletes, pane closure, history and bookmarks.
 */
uint64_t fcb_desk_create(void);
char *fcb_desk_start(uint64_t handle);
char *fcb_desk_state(uint64_t handle);
/* First-class observed passages retain a bounded extent, not a complete file.
 * State has separate observations and observed_passages arrays. Original byte
 * offsets remain full-width absolute coordinates; paths are provenance only.
 * Observations share the source/byte limits, passages share the bookmark limit.
 * Checkpoints preserve their bytes, decoder and consistency evidence offline.
 * Import binds a retained observed-reader handle plus observation identity and
 * nonempty visible selection. Keep both handles alive until the worker returns.
 * Repeated selections share immutable observation backing, with distinct notes.
 * Passage records include passage_kind: decoded-text or original-bytes.
 * Read returns command observed-passage, nested observation/passage, top-level
 * passage_kind, exact selected original_hex, text and contains_replacements. It performs no
 * live source reads and never claims the unseen file is immutable.
 * Edit/forget additionally require the accepted passage update_sequence.
 * Label/body contracts match fcb_desk_annotate; late cancel is not rollback. */
char *fcb_desk_import_observation(uint64_t handle, uint64_t expected, uint64_t attempt,
    uint64_t reader, uint64_t observation, uint64_t start, uint64_t end);
/* Explicit original-byte Keep: <=256 KiB inside the accepted byte_window,
 * including partial UTF-8/UTF-16 units, BOM bytes and malformed input. Decoder
 * context outside that window is refused. No source I/O or decoding occurs.
 * The saved kind is original-bytes; observed-passage replies have text:null,
 * contains_replacements:null and text_unavailable_reason:"original-bytes".
 * Notes, recovery and exact byte export retain this kind. The text import
 * above preserves its existing scalar/BOM validation. Handle lifetime,
 * mutation attempts and returned-string ownership follow the same contract. */
char *fcb_desk_import_observation_bytes(uint64_t handle, uint64_t expected, uint64_t attempt,
    uint64_t reader, uint64_t observation, uint64_t start, uint64_t end);
/* Keep a search result's full lossless captured excerpt as an observed passage.
 * family=0: frozen atlas stream, revision MUST be 0. family=1: progressive
 * catalog stream, revision MUST be the accepted nonzero publication revision.
 * generation/index bind the accepted result; engine-owned bytes, decoder and
 * source observation supply all provenance. No current source path is read.
 * Both handles stay alive through return. Unsupported partial evidence or
 * malformed text fails without importing. Reconcile a lost reply with state;
 * never blindly repeat an attempt. Return/free ownership matches other calls. */
char *fcb_desk_import_stream_excerpt(uint64_t handle, uint64_t expected, uint64_t attempt,
    uint64_t stream, uint64_t family, uint64_t generation, uint64_t revision, uint64_t index);
/* Same accepted result and lifetime contract, retaining the complete bounded
 * original-byte context with passage_kind="original-bytes". No decoding or
 * scalar boundaries are required. Raw queries record encoding="unselected";
 * checkpoints containing that evidence use FCBK/1.4. Exact earlier text and
 * typed-byte checkpoint encodings remain unchanged. No source is reread. */
char *fcb_desk_import_stream_byte_excerpt(uint64_t handle, uint64_t expected, uint64_t attempt,
    uint64_t stream, uint64_t family, uint64_t generation, uint64_t revision, uint64_t index);
char *fcb_desk_observed_passage(uint64_t handle, uint64_t expected, uint64_t passage);
char *fcb_desk_edit_observed_passage(uint64_t handle, uint64_t expected, uint64_t attempt,
    uint64_t passage, uint64_t sequence, const char *label, const uint8_t *body, uint64_t body_bytes);
char *fcb_desk_forget_observed_passage(uint64_t handle, uint64_t expected, uint64_t attempt,
    uint64_t passage, uint64_t sequence);
/* Explicit current-file observation. UTF-8 path is host authority; no implicit
 * root access is conferred. Regular source files only, no source writes. */
char *fcb_desk_open(uint64_t handle, uint64_t expected, uint64_t attempt, const char *path);
/* kind: 0 focus pane; 1 navigate pane/start; 2 select pane/[start,end);
 * 3 bookmark pane/label; 4 recall bookmark; 5 forget bookmark; 6 pin pane;
 * 7 unpin pane; 8 close pane; 9 back; 10 forward; 11 clear history;
 * 12 deliberately reattach bookmark: subject=bookmark, start=target pane,
 * end=expected bookmark update_sequence. The current model_revision binds both
 * captured locations. Both selections must be nonempty and byte-identical.
 * This explicit correspondence preserves label/body/ID, increments the note
 * sequence, and grants no file continuity or live-path access. Stale or
 * mismatching selections leave the original note and anchor unchanged.
 * subject is pane or bookmark as appropriate. Label is <=256 UTF-8 bytes;
 * null is empty and accepted for commands that do not use a label. */
char *fcb_desk_apply(uint64_t handle, uint64_t expected, uint64_t attempt,
    uint64_t kind, uint64_t subject, uint64_t start, uint64_t end, const char *label);
/* Personal annotations share the bookmark IDs/retention/recall/forget commands.
 * Create uses the pane's exact current capture/range. Edit preserves that anchor
 * and ID, updating label/body and update_sequence only. Empty body is allowed.
 * Labels are nonempty UTF-8 C strings <=256 bytes. Bodies are length-prefixed
 * UTF-8 <=16384 bytes, including embedded NUL/newline; null is valid only when
 * body_bytes==0. Borrowed inputs remain readable through return and are copied.
 * Source files are never changed. Full state replies include body and canonical
 * decimal update_sequence on every bookmark. Lost replies require state
 * reconciliation, never replay of the same attempt. Explicit checkpoints retain
 * note text; old checkpoints restore empty bodies without reopening live paths. */
char *fcb_desk_annotate(uint64_t handle, uint64_t expected, uint64_t attempt,
    uint64_t pane, const char *label, const uint8_t *body, uint64_t body_bytes);
char *fcb_desk_edit_bookmark(uint64_t handle, uint64_t expected, uint64_t attempt,
    uint64_t bookmark, const char *label, const uint8_t *body, uint64_t body_bytes);
/* Read-only guided recovery of a bookmark with a nonempty saved selection. Its
 * original capture survives pane closure. Compare against an explicitly chosen
 * retained pane, with <=67108864 work units and <=512 edit-distance allowance.
 * Each source is <=4 MiB; zero work/edits are valid partial-comparison budgets.
 * command="suggest-reattachment" reports both capture identities, bounded
 * previews, original byte ranges and alignment quality. An unchanged or mapped
 * range lies wholly within a verified equal span. When alignment cannot map the
 * selection, the remaining work budget can locate one exact copy (relocated)
 * or establish that several exist (ambiguous). Only verified target ranges
 * may be confirmed. changed/unresolved can carry passage_search=work-limit.
 * passage_work_units counts additional work against the same budget. The
 * operation reads retained captures and leaves the desk and bookmark intact. */
char *fcb_desk_suggest_reattachment(uint64_t handle, uint64_t expected,
    uint64_t bookmark, uint64_t sequence, uint64_t pane, uint64_t max_work, uint64_t max_edits);
/* Browse byte-identical copies in source order. Each page contains up to four
 * original byte ranges with bounded previews. Start at zero, then pass the
 * returned next_start_byte. A null cursor proves exhaustion. A work-limited
 * page may return the same cursor if a larger budget is needed. */
char *fcb_desk_bookmark_copies(uint64_t handle, uint64_t expected, uint64_t bookmark,
    uint64_t sequence, uint64_t pane, uint64_t start, uint64_t max_work);
/* Find byte-identical copies of a saved observed passage in one retained
 * destination capture (<=4 MiB). The original complete source is not required.
 * command=observed-passage-copies returns passage/observation identity, target
 * capture identity and at most four source-ordered copies with bounded previews.
 * selection_compatible is false when an exact byte copy cannot retain a text
 * passage's encoding/scalar/CRLF boundaries. Original-byte passages keep byte
 * semantics even for malformed/split text. Old offsets remain full-width u64.
 * Start at zero, then use next_start_byte; a work-limited page is incomplete,
 * even when it contains one match. max_work is at most 67108864. No source is opened.
 * This operation does not mutate the desk, passage, note or pane selection. */
char *fcb_desk_observed_passage_copies(uint64_t handle, uint64_t expected,
    uint64_t passage, uint64_t sequence, uint64_t pane, uint64_t start, uint64_t max_work);
/* Explicitly reattach ONE saved observed passage to an exact byte-identical
 * destination in a retained complete pane. Rechecks expected revision, passage
 * sequence, pane/file/source_revision and text encoding/scalar/CRLF boundaries.
 * Keeps passage ID/kind/label/body, increments sequence and creates fresh bounded
 * host-supplied evidence with up to eight context bytes on each side. Other notes
 * continue to reference their original observation. No path is opened; pane
 * selection, focus and navigation history are unchanged. The returned desk state
 * is authoritative. Reconcile a lost reply through state before another mutation,
 * because cancellation after publication does not undo the accepted change. */
char *fcb_desk_reattach_observed_passage_range(uint64_t handle, uint64_t expected,
    uint64_t attempt, uint64_t passage, uint64_t sequence, uint64_t pane,
    uint64_t file, uint64_t source_revision, uint64_t start, uint64_t end);
/* Explicit confirmation, independent of the proposal receipt: validates current
 * desk revision, bookmark sequence and target pane/file/source_revision, then
 * re-compares the actual retained original bytes. Moves only this note's anchor
 * to [start,end), with offset=start; preserves ID/label/body and increments its
 * sequence. Pane selections, active focus and history remain unchanged. Empty,
 * mismatching, stale or canceled mappings leave the note unchanged. As with all
 * mutations, a lost reply requires a state read before another action. */
char *fcb_desk_reattach_range(uint64_t handle, uint64_t expected, uint64_t attempt,
    uint64_t bookmark, uint64_t sequence, uint64_t pane, uint64_t file,
    uint64_t source_revision, uint64_t start, uint64_t end);
/* SourceReader logical text with original byte ranges. 4..65536 requested
 * bytes, <=1024 rows. Page text is not copied back into source storage. */
char *fcb_desk_window(uint64_t handle, uint64_t expected, uint64_t pane,
    uint64_t offset, uint64_t bytes);
/* Find across all distinct COMPLETE captures in currently open panes. The
 * accepted scope freezes their original file/revision identities and bytes;
 * duplicate panes do not duplicate a source. History-only captures and saved
 * observed passages are outside this scope. Pane labels confer no path access.
 * mode: 0 decoded literal, 1 bounded expression, 2 whole-token text candidate,
 * 3 case-sensitive Regex (fcb-bounded-regex/1). Regex forbids flag bit 0;
 * bit 1 still selects count-all. Regex uses the shared first-party engine,
 * leftmost-longest nonoverlapping Unicode-scalar matches, <=1 MiB original
 * AND decoded bytes per source and <=67,108,864 aggregate NFA transitions.
 * Regex source/decoded/work/byte limits and malformed text remain explicit
 * incomplete coverage; no tentative matches from those members are emitted.
 * Retained Regex witnesses require <=16 KiB original AND decoded bytes;
 * DESK_REGEX_MATCH_LIMIT preserves the prior accepted query. Count-only mode
 * can count longer matches without retaining witnesses. No literal prefilter
 * restricts Regex eligibility. Unsupported syntax receives a REGEX_* error.
 * flags: bit 0 Unicode lowercase matching; bit 1 count every match. Other bits
 * are invalid. Lowercase is not Unicode normalization or compiler resolution.
 * Expressions qualify within each complete source; path/lang filters fail.
 * query is 1..1024 exact UTF-8 bytes, including NUL/newline, stable through
 * return. Pointer/length, flags and mode are checked before source work. Limit
 * is 0..4096 stored rows; scan_bytes is the aggregate original-byte allowance.
 * Zero rows plus counting yields count-only results. Counts, scan coverage,
 * omitted rows and continuation are distinct in the response.
 * generation is fresh and independent of pane-local Find. Search/next/clear
 * leave the model revision unchanged. Failure/cancellation before publication
 * preserves the prior accepted query. A late canceled/lost foreign response may
 * follow acceptance: inspect desk_state's accepted_capture_query_generation
 * before retrying. Use the returned query_generation and zero-based
 * hit index for exact activation. All calls belong on the serialized worker;
 * fcb_desk_cancel invalidates in-flight work through the normal Desk epoch.
 * Every non-null response is Desk JSON owned by fcb_free_string. */
char *fcb_desk_find_captures(uint64_t handle, uint64_t expected, uint64_t generation,
    uint64_t mode, uint64_t flags, uint64_t start_after, uint64_t max_matches,
    uint64_t max_scan_bytes, const uint8_t *query, uint64_t query_bytes);
/* Advance the SAME accepted frozen scope. Reuses query/options/row limit/scan
 * allowance; does not add newly opened panes or reread source paths. Requires
 * the exact accepted generation and a fresh generation for the next page.
 * Offset advances by actual retained rows. No-progress/count-only/end requests
 * are explicitly refused; inspect continuation before requesting another page. */
char *fcb_desk_find_captures_next(uint64_t handle, uint64_t expected,
    uint64_t accepted_generation, uint64_t generation);
/* Navigate/focus the exact source and range from an accepted row. This is a
 * model mutation requiring expected revision and a fresh attempt. Requires a
 * current pane displaying that exact capture; if every alias closed or changed
 * source, activation is stale and does not implicitly reopen it. Later query
 * pages still retain the frozen source. A canceled or lost reply may follow a
 * committed navigation: reconcile with desk_state. */
char *fcb_desk_activate_capture_hit(uint64_t handle, uint64_t expected,
    uint64_t attempt, uint64_t generation, uint64_t index);
/* Clear requires the CURRENT ACCEPTED generation and leaves the attempt
 * high-water unchanged. A stale clear cannot release a newer query. */
char *fcb_desk_clear_capture_query(uint64_t handle, uint64_t expected, uint64_t generation);
/* Search saved observed-passage SELECTIONS, never unknown holes, neighboring
 * retained context, whole files or personal-note text. Each saved passage is a
 * separate member; overlapping saved selections keep separate occurrences.
 * Text searches decoded text passages only and explicitly exclude byte passages.
 * flags bit 0 selects Unicode lowercase; other bits are invalid. query is
 * 1..1024 exact UTF-8 bytes, including NUL/newline, stable through return.
 * Raw searches exact original bytes in every saved passage without decoding.
 * Their query is 1..1024 arbitrary initialized readable bytes, not hex framing.
 * Every query counts all admitted occurrences. max_matches is 0..4096; zero
 * requests count-only. start_after skips occurrence ordinals. max_scan_bytes
 * is 0..33554432 and bounds matcher input (decoded UTF-8 for text, original
 * bytes for raw); whole members are admitted, never truncated into artificial
 * EOF. Coverage, counts,
 * exclusions and retained rows are separate. No call rereads a source path.
 * Generations increase independently of pane and open-source Find. begin/next/
 * read/clear leave the Desk model revision unchanged. Failed/canceled work
 * preserves accepted results unless publication already completed: reconcile
 * accepted_passage_query_generation and last_passage_query_attempt in desk_state
 * after uncertain delivery. Every call belongs on the serialized worker and
 * every non-null response is Desk JSON owned by fcb_free_string. */
char *fcb_desk_find_passages(uint64_t handle, uint64_t expected, uint64_t generation,
    uint64_t flags, uint64_t start_after, uint64_t max_matches, uint64_t max_scan_bytes,
    const uint8_t *query, uint64_t query_bytes);
char *fcb_desk_find_passages_bytes(uint64_t handle, uint64_t expected, uint64_t generation,
    uint64_t start_after, uint64_t max_matches, uint64_t max_scan_bytes,
    const uint8_t *query, uint64_t query_bytes);
/* Continue the SAME frozen passage selections, query and limits under a fresh
 * generation. Uses the actual returned row continuation. Count-only/no-more
 * requests are refused. New notes/passages do not join an accepted scope. */
char *fcb_desk_find_passages_next(uint64_t handle, uint64_t expected,
    uint64_t accepted_generation, uint64_t generation);
/* Read one zero-based hit from the exact accepted page. Checks passage identity
 * and update sequence; edits/forget/restore cannot retarget an old result.
 * Returns the ordinary observed-passage payload plus exact match evidence;
 * no navigation or personal-state mutation occurs. */
char *fcb_desk_read_passage_hit(uint64_t handle, uint64_t expected,
    uint64_t generation, uint64_t index);
/* Release only this accepted passage query, retaining its attempt high-water. */
char *fcb_desk_clear_passage_query(uint64_t handle, uint64_t expected, uint64_t generation);
/* Import exact retained reader bytes across owner domains without reopening a
 * path. Caller holds reader+native grant through return. start/end select the
 * original range. Repeated source identities reuse the receiving capture. */
char *fcb_desk_import_reader(uint64_t handle, uint64_t expected, uint64_t attempt,
    uint64_t reader, uint64_t start, uint64_t end);
/* Keep [start,end) from a retained fcb_reader as a saved passage. Nonempty,
 * <=256 KiB selection; UTF-8/UTF-16 scalar and CRLF boundaries must be exact.
 * Retains only the selection plus <=8 context bytes per side, with original
 * owner/file/source_revision, raw path, encoding and capture length. Supports
 * the reader's full 32 MiB capture limit without a whole-capture desk import.
 * Evidence is an observed-extent with consistency host-supplied-sequence:
 * immutable captured bytes, no new live observation or whole-file desk claim.
 * Notes, recovery checkpoints and source-pack export use existing passage APIs.
 * Both handles must remain alive through return. Reconcile a canceled/lost
 * mutation reply through desk state before another action; never replay it.
 * Free every non-null response with fcb_free_string. */
char *fcb_desk_import_reader_passage(uint64_t handle, uint64_t expected, uint64_t attempt,
    uint64_t reader, uint64_t start, uint64_t end);
/* Explicit original-byte variant of retained reader passage Keep. Admits a
 * nonempty selection <=256 KiB inside the same immutable reader capture,
 * including partial UTF-8/UTF-16 units, BOM bytes and malformed input. It
 * retains a bounded host-supplied excerpt, never reopens a path or imports the
 * full capture. Saved passage_kind is original-bytes, with text:null and
 * contains_replacements:null on observed-passage reads. Notes, checkpoint
 * recovery and original-byte export preserve that kind. Handle lifetime,
 * mutation attempts and returned-string ownership match the text API above. */
char *fcb_desk_import_reader_byte_passage(uint64_t handle, uint64_t expected, uint64_t attempt,
    uint64_t reader, uint64_t start, uint64_t end);
/* Open a retained pane in an ALREADY CREATED EMPTY fcb_reader destination.
 * Copies <=4 MiB of exact original bytes under independent reader admission.
 * No path lookup, disk refresh, source grant or desk mutation is involved.
 * Success is desk/1 command "open-reader" with original pane/location/label,
 * captured_bytes and nested "reader" containing ordinary reader-session/1 info.
 * The nested owner is destination, capture_origin is host-supplied, initial read
 * counters are zero and the digest covers all imported original bytes. The new
 * reader supports the usual find/outline/Markdown/copy/fork/compare operations.
 * Both handles may be canceled during transfer. Keep both until return; retire
 * destination on any rejected/lost receipt (late cancellation is not rollback).
 * After accepted handoff, destination survives source desk closure or restore.
 * Saved labels never authorize fcb_reader_open or a native Refresh from disk. */
char *fcb_desk_open_reader(uint64_t handle, uint64_t expected, uint64_t pane,
    uint64_t destination);
/* Checkpoints contain ALL retained source, personal labels and notes, unencrypted.
 * User selects an explicit new destination and disclosure cap. Existing files
 * are not overwritten. Save returns effect/bytes_written even on failure: a
 * late cancel/close is never a no-effects claim. Preserve/inspect partial files.
 * Restore imports verified bytes with fresh local identities and no live-path
 * reopening. Invalid/canceled restore keeps the prior desk state. */
char *fcb_desk_save(uint64_t handle, uint64_t expected, const char *path, uint64_t max_source_bytes);
char *fcb_desk_restore(uint64_t handle, uint64_t expected, uint64_t attempt, const char *path);
/* Explicit bounded JSON source pack of ALL bookmark labels/notes and whole
 * saved selections, encoded reversibly as original-byte hex. No live reads or
 * observed-passage payloads/notes: excluded_observed_passages reports their
 * count explicitly. Use a checkpoint to preserve the entire Reading Desk.
 * inferred selection from a caret. Missing selections and budget omissions are
 * reported per entry; metadata refusal creates no file. Source limit includes
 * repeated selections; output bytes/scalars cover the complete escaped JSON.
 * output_bytes and output_scalars must each be in 1..16777216. Choose a NEW file
 * and review unredacted source, labels and notes before calling. No overwrite.
 * Returns command "export" with effect, bytes_written, digest, budgets and
 * coverage even after late cancel/close. Status "ok" proves publication, while
 * complete describes selection coverage independently. A lost response is an
 * uncertain effect: inspect the destination, never automatically replay. */
char *fcb_desk_export(uint64_t handle, uint64_t expected, const char *path,
    uint64_t source_bytes, uint64_t output_bytes, uint64_t output_scalars);
/* Read-only integrity check against a prior successful save receipt. The host
 * holds a valid readable regular-file descriptor and a 32-byte SHA-256 digest
 * through return; it must not close/reuse the descriptor concurrently. Streaming
 * uses <=64 KiB scratch and <=64 MiB input; body, header, trailer and final file
 * metadata are verified. The shared file cursor and caller's ownership are
 * unchanged. No source path, desk mutation, restore, or registry slot is used.
 * Call on a worker. Returns 1 only for full verification, 0 on every failure.
 * Does not qualify semantic invariants of a new, untrusted checkpoint: use the
 * normal restore path for that. No deletion may rely on a failed check. */
uint8_t fcb_desk_checkpoint_verify_fd(int32_t descriptor, uint64_t expected_bytes,
    const uint8_t *expected_digest);
uint8_t fcb_desk_cancel(uint64_t handle);
uint8_t fcb_desk_close(uint64_t handle);

#ifdef __cplusplus
}
#endif
#endif
