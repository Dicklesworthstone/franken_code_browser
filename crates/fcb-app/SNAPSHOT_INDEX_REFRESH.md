# Incremental saved-index refresh

Implementation and regression tests are committed. Independent Rust compilation
and strict-RCH execution are pending; no product gate is qualified here.

## Refresh a changed saved workspace

```sh
fcb snapshot index refresh after.fcbs \
  --base before.fcbs \
  --index before.fcbi --index-digest "$BEFORE_INDEX_DIGEST" \
  --output after.fcbi --json
```

`BEFORE_INDEX_DIGEST` must be retained from the original trusted index build,
not computed from an untrusted file merely to pass validation. The prior index
is checked against that digest and its selected base snapshot before any reuse.
Refresh creates a **new** index file and returns a new `index_digest`. Search the
new snapshot using that returned value:

```sh
fcb snapshot index search after.fcbs \
  --index after.fcbi --index-digest "$AFTER_INDEX_DIGEST" \
  --text 'pub fn' --json
```

This consumes two already saved observations. It does not recapture or inspect
live source roots, run Git, infer changes from timestamps, execute source content,
or update a background service. Existing ordinary build/inspect/search commands
continue to use the same public indexing and matching engines.

## Refresh native and demand-paged indexes

Native saved-workspace builds produce FCBD demand-paged indexes. Refresh can now
consume those same artifacts and publish a new attachable FCBD index:

```sh
fcb snapshot index refresh after.fcbs \
  --base before.fcbs \
  --index before.fcbd --index-digest "$BEFORE_INDEX_PIN" \
  --base-paged --paged --output after.fcbd --json
```

Input and output layout are independent. `--base-paged` selects the prior FCBD
manifest-pin contract; `--paged` selects the new FCBD output. The other prior
formats, FCBI and FCBO, are recognized by their existing resident decoder.

| Prior index | New FCBI | New FCBO | New FCBD |
| --- | --- | --- | --- |
| FCBI or FCBO | No layout flags | `--inverted` | `--paged` |
| FCBD | `--base-paged` | `--base-paged --inverted` | `--base-paged --paged` |

An FCBD pin is the SHA-256 of its complete page-manifest envelope, including the
page digests, rather than the hash of the entire artifact. Keep the original
trusted build pin. The command reports `base_index_pin_scope` and
`index_pin_scope` separately so a format conversion cannot silently change how a
stored pin is interpreted.

Before reusing FCBD keys, refresh verifies every old posting page and checks each
member's complete gram count. It materializes bounded per-file segments in memory,
then uses the same content-reuse engine as resident indexes. It does not reload
unchanged target source payloads during index construction. Archive validation
is separate work and can still read the prior document. This is bounded resident
reconstruction, not an out-of-core merge. The resulting index can be attached to
the target saved archive through the native index workflow.

## Native Saved Repository refresh

The Mac app exposes **Refresh from prior index…** in **Saved search index**.
Open the target archive, enter the trusted page-manifest SHA-256 from the prior
index receipt, select the prior FCBS and FCBD files, and choose a new destination.
The native action accepts FCBD as its prior and output layout; the CLI retains
the format conversion choices above.

`SavedRepositorySession::refresh_index` and `fcb_saved_refresh_index` compose the
same production validators, page materializer, reuse kernel and create-only
publisher. The base archive inherits the session's archive limits, is fully
verified on open, and must match the pinned prior index. Every old posting page
is verified before reuse. The target's retained descriptor is never reopened.
Both input read grants and the output write grant survive cancellation until
entered work drains. The native limits are 24 MiB of old page work, 256 KiB per
newly indexed member, 64 MiB of newly loaded target source, 2,097,152 posting
pairs, a 24 MiB output, and the existing shared 256 MiB managed session budget.

Fresh build and refresh share one monotonic operation sequence and retained
write-effect receipt. Refresh receipts keep `command: "index-build"` and add
`build_kind: "incremental-refresh"`, exact prior paths/pin, validation/page I/O,
and reuse/rebuild counts. Uncompleted stages report null counters. The app checks
those fields against the frozen request, including a recovered receipt after a
lost or canceled response. Recovery never repeats the write. Existing output
files are never overwritten; the previous attachment, queries and readers are
preserved, and attaching a complete result remains an explicit action.

The native workflow and its host/ABI/Swift regression sources are code-first;
executable verification, strict RCH and physical-Mac qualification are pending.

## What is reused

A complete prior segment is eligible only when the target member has the same
SHA-256 source digest, original-byte length, and the index format's matching
semantics. Raw native path, ordinal, file ID and mtime are not content proofs.
An equal-length edit therefore cannot inherit its old negative certificates.

A moved or duplicated file can reuse identical-content keys without loading its
payload. This is **not rename detection**: target paths, membership and process
identities still come exclusively from the target snapshot. Reuse copies the
complete gram set into the new generation, not the old source identity.

New or changed content uses the existing digest-verifying member loader and
`EphemeralIndex` builder. A previously uncovered member can become indexed.
Validated UTF-16 LE/BE rows retain their encoding certificates and original-byte
keys. Malformed sources and legacy rows retain the correct raw/text coverage
distinction; incompatible queries still fall back to the exact decoder.
The existing exact verifier, overlapping hits, short-query fallback, result-limit
lookahead and original-byte hit activation remain in charge of query results.

## Avoid rereading either archive body

Without catalog options both archives undergo ordinary full validation. Reuse
still avoids subsequent loads and segment reconstruction, but does not remove
those initial scans. Supply independent trusted catalogs to avoid them:

```sh
fcb snapshot index refresh after.fcbs \
  --base before.fcbs \
  --base-catalog before.fcbc --base-catalog-digest "$BEFORE_CATALOG_DIGEST" \
  --catalog after.fcbc --catalog-digest "$AFTER_CATALOG_DIGEST" \
  --index before.fcbi --index-digest "$BEFORE_INDEX_DIGEST" \
  --output after.fcbi --json
```

Each pinned archive open reads 56 boundary bytes plus an EOF probe, as described
in `SNAPSHOT_CATALOGS.md`. Catalog and old-index metadata are still read in full;
FCBD refresh also verifies every old posting page.
Selected new members are hashed before publication. Unread backing-file damage
remains unchecked: the result describes trusted saved observations, not a fresh
health check of all archive bytes. A bad pin fails rather than silently rebuilding
or treating an empty candidate set as complete. A fresh explicit build remains
available without trusting an old index.

The receipt reports `base_archive_validation_bytes` separately from target
`archive_validation_bytes`, and both body-validation flags. `reused_source_bytes`
is the logical size of reused members (including each duplicate), NOT a measured
disk-byte or elapsed-time saving. `member_payload_bytes_loaded`, `loaded_members`,
`new_segment_source_bytes_loaded`, and `index_build_source_bytes` report actual
construction activity separately. `reused_files`, `reused_grams`, `attempted_files`,
`rebuilt_files`, and `reuse_quota_refusals` explain the resulting coverage.

## Limits and partial results

For FCBD input, `--max-index-page-bytes N` separately bounds the complete posting
payload that must be verified. It requires `--base-paged`, defaults to 24 MiB,
and accepts 0 through 24 MiB. Cached page evidence still counts against this
allowance; it is a work-admission limit, not an actual disk-read counter. Admission
happens before page I/O and materialization. A zero allowance accepts an empty
posting payload and refuses a nonempty one. The four-page cache remains 64 KiB;
retained reconstruction memory is charged separately.

On success, `base_index_all_pages_verified` is true.
`base_index_verified_page_bytes` reports the complete verified payload, while
`base_index_open_bytes_read`, `base_index_page_bytes_read`,
`base_index_page_loads`, and `base_index_read_calls` report actual index I/O.
These do not include archive validation or newly loaded source members.

Refresh accepts the existing build options `--max-grams`, `--max-file-bytes`, and
`--max-source-bytes`. The first two bound the new retained generation. The source
budget bounds newly loaded construction input, so `--max-source-bytes 0` can still
reuse complete old segments. The public API similarly treats scratch as a fresh
construction limit rather than requiring scratch to copy existing keys.

Target members are processed deterministically in raw-path order. A reusable
segment is copied whole or refused; it is never truncated into an unsound
negative certificate. Per-file or generation quota refusal leaves an uncovered
row eligible for exact scan fallback. Missing target captures stay unavailable;
old captures are never substituted for them. Omitted old members are not injected
into the requested new scope. Incomplete target discovery remains incomplete.

A refresh can return exit 3 for useful partial index coverage while a later query
returns a complete result by scanning uncovered members. Exit 0 does not certify
live-root freshness or native performance. Source/archive/gram size ceilings are
unchanged. The 256 MiB CLI guard charges old and new retained segments, reuse
lookup scratch, member loads, engine scratch and encoded output independently.
No shared mutable gram storage or uncharged source payload escapes are introduced.

## Publication and host API

The old index is immutable during construction and remains usable after refusal,
cancellation, or a failed target load. The new candidate owns its keys; dropping
the prior index does not invalidate it. Fresh builds and refreshes share one
construction path. Outputs use the existing FCBI/1, FCBO/1, or FCBD/1 formats,
with no external references to old files. With sufficient quotas, an incremental
and fresh index for the same target and layout encode identically.

`fcb::search::snapshot_index::SnapshotIndex::refresh` returns `SnapshotRefresh`,
which exposes the new `SnapshotIndex` and `RefreshStats`. Hosts supply five
distinct allocation identities: new index, member load, capture copy, indexing
engine and temporary reuse lookup. Library calls perform no pathname lookup,
filesystem publication, runtime construction or background scheduling.

`PagedPostings::materialize_segments` admits a complete posting-payload work limit
and an independent resource allocation before reconstructing a `SnapshotIndex`.
It preserves source digests, byte lengths and encoding coverage, including legacy
rows without newer certificates. Failure or cancellation releases the candidate
without publishing partial segments. Integrity failures latch the old page owner
as failed, including queries that could otherwise finish from metadata fences.

CLI publication uses the existing exclusive, no-overwrite, effect-aware writer.
The base snapshot, target snapshot and prior index are never modified. Interrupted
new outputs remain explicitly reported; lost response delivery cannot undo a
completed file. Retain the new artifact digest before using it after reopen.
There is no automatic active-generation manifest switch, atomic database commit,
old-generation garbage collection, or power-loss qualification in this command.

Regression suites cover fresh-build wire equality, direct-query equivalence,
same-length edits, changed encodings, moved/duplicate content, unavailable members,
reduced quotas, canceled/failed replacement, independent old/new leases, pinned
catalogs, non-reading guards, read-only inputs, publication effects and the actual
binary. The guarded reader rejects every reused-payload read, independently of
reported counters. FCBD regressions additionally cover all input/output layouts,
fresh-build equality, native build/refresh/reattach interoperability, UTF-16 reuse
with independent catalogs, page-work admission, cache hits, cancellation/retry,
late page corruption and forged per-member cardinality. Committed tests are not
execution receipts.
