<div align="center">

<h1><img src="native/macos/swiftui/Resources/AppIcon.png" alt="FrankenCodeBrowser icon" width="64"> FrankenCodeBrowser <code>fcb</code></h1>

**A spatial source browser with a Rust engine and a native Metal app for Apple Silicon.**

Explore the repository. Zoom into exact source. Search without losing your place.

Initial idea and visual inspiration: [Rik Arends (@rikarends)](https://x.com/rikarends?lang=en).

[![Status](https://img.shields.io/badge/status-developer%20preview-d29922)](#what-exists-today)
[![Target](https://img.shields.io/badge/target-Apple%20Silicon-555555)](#platform-and-distribution)
[![Design](https://img.shields.io/badge/design-Rust%20%2B%20Metal-b7410e)](ARCHITECTURE.md)
[![License](https://img.shields.io/badge/license-MIT%20%2B%20rider-blue)](LICENSE)

</div>

## Install on Mac

For Apple Silicon Macs running macOS 14 or later, [download the notarized DMG](https://github.com/Dicklesworthstone/franken_code_browser/releases/latest/download/FrankenCodeBrowser-macos-arm64.dmg), open it, and drag `FrankenCodeBrowser.app` to Applications. Or install with either command:

```sh
brew install --cask dicklesworthstone/tap/franken-code-browser
```

```sh
curl -fsSL https://raw.githubusercontent.com/Dicklesworthstone/franken_code_browser/main/scripts/install.sh | bash
```

The shell installer downloads the current release and its SHA-256 sidecar, verifies the signed app and Gatekeeper assessment, and installs to `~/Applications`. It preserves an existing installation; use `--force` when you want to replace it and keep a dated backup. Run `bash scripts/install.sh --help` from a clone for version pinning, alternate destinations, and offline installation. The [release page](https://github.com/Dicklesworthstone/franken_code_browser/releases) has the checksum and release notes.

Open FrankenCodeBrowser and choose a project folder. Drag or scroll with two fingers to pan the atlas. Pinch, use a mouse wheel, or hold Command or Control while scrolling to zoom around the pointer. The View menu’s **Zoom with Two-Finger Scrolling in Atlas** option switches ordinary trackpad scrolling to zoom. Use `⌘F` to search exact text, click an atlas parcel to select it, double-click to fit it, and press Return or choose **Read source** to open it. Choose a file-type filter from the toolbar (Markdown, Python, Rust, or custom extensions).

Retained readers also connect dragged text selections to exact captured byte
ranges. Use **Copy selection** for logical text, text with source provenance, or
original-byte hex; use **Keep selected text** to add the passage to your Reading
Desk for bookmarks and personal notes. See [selected passages, copying, and notes](native/macos/README.md#selected-passages-copying-and-notes).
This source addition awaits executable and physical-Mac qualification.

Current source includes **Expression** Find in retained and pinned readers:
quoted phrases, required terms and exclusions are checked against the same
immutable file before primary matches become navigable. Java and C# also join
live/saved **Symbols** search and retained **Outline**, with exact original-byte
selection and explicitly heuristic declaration evidence. See
[retained Find](native/macos/README.md#finding-text-in-a-retained-file) and
[Java/C# navigation](native/macos/README.md#navigating-java-and-c-declarations)
for supported syntax and limits. Executable/native qualification is pending.

**Hex bytes Find now searches retained and pinned source readers.** Enter an
exact hexadecimal byte pattern to inspect binary data, BOMs, malformed text or
fragments inside UTF-8/UTF-16 characters. Match counts and later result pages
stay attached to the same immutable capture after the live file changes.
Raw selections retain exact bytes without inventing a Unicode highlight; they
can be copied as hex and used with the reader's source-range actions. See
[retained Find](native/macos/README.md#finding-text-in-a-retained-file).
Executable and physical-Mac qualification remain pending.

**Compare with current file** keeps the source you are reading beside one new
capture of its authorized live file. The comparison preserves the original
selection, Find results and reader history, with independent retained sides and
a 4 MiB limit per complete source. Failed or canceled capture leaves the original
reader available. See [retained source comparisons](native/macos/README.md#comparing-retained-source-ranges).
Executable/native qualification remains pending.

**Compare current page** extends that workflow to complete retained captures up
to **32 MiB**. It compares the page you were reading with a bounded passage at
the same original byte offset in one new current-file capture, adjusting text
boundaries safely. A current file that ends before the old page produces an
explicit empty passage. The exact ranges stay fixed during **Refine**, and the
original reader, selection, Find and history remain available. It admits at most
**1 MiB per compared side**; executable/native qualification is pending.

**Compare visible pages** compares passages in two pinned retained sources,
including captures larger than the complete-source comparison limit. It admits
up to 1 MiB of original bytes per side, preserves each full capture's identity,
and reports absolute byte ranges. **Refine** keeps those input ranges fixed even
after navigating to a change. The comparison sheet identifies exactly which
passages were compared; completion applies to those passages. See
[retained source comparisons](native/macos/README.md#comparing-retained-source-ranges).
Executable/native qualification remains pending.

**Project relationships** also offers a bounded
[Direct neighborhood map](native/macos/README.md#direct-relationship-neighborhoods)
for the selected file's documentation links or import candidates. Follow a
neighbor while keeping the exact evidence list and captured readers available;
the map reports omitted and unresolved records explicitly.

**Documentation navigation follows captured link chains.** In Project
relationships, select a file and use **Linked descendants**, **Link ancestors**
or **Link cycle** to explore more than its direct neighbors. **Explain link
chain** shows the shortest ordered route, with each hop opening its original
Markdown evidence or captured target. Queries use the retained inventory without
source reads, preserve duplicate link occurrences, and disclose omitted targets
and incomplete extraction. See [documentation relationships](native/macos/README.md#project-documentation-links-and-backlinks).
Executable and physical-Mac qualification remain pending.

**Saved repositories now support the same documentation journeys offline.**
Build the archive's documentation links, select a captured member, and explore
**Linked descendants**, **Link ancestors** or **Link cycle**. **Explain path**
shows a shortest directed chain; each hop opens its original archived Markdown
evidence or captured target. Paging and path queries use retained metadata,
and incomplete extraction or uncaptured destinations remain visible. The native
UI, headless Desk commands and C interface share these source identities. See
[saved documentation chains](native/macos/README.md#following-documentation-chains-in-a-saved-repository).
Executable and physical-Mac qualification remain pending.

**Import navigation now follows transitive dependencies and dependents**, and
can show the import cycle containing a selected file. These modes work in
Project relationships, saved repositories and the saved-import Desk commands.
They use the first-party FrankenNetworkX kernel over accepted captured target
candidates, preserve every statement's original evidence and reader action,
and report omitted targets alongside extraction coverage. A shortest import
distance accompanies each row. See [project import navigation](native/macos/README.md#project-import-navigation)
and [saved import commands](crates/fcb-app/README.md#follow-saved-imports-in-a-persistent-reading-desk).
Executable and physical-Mac qualification remain pending.

**Explain dependency now shows the shortest captured import chain.** From a
Dependencies, Dependents or Import cycle result, follow each hop in order and
open its exact statement evidence or captured target. Project relationships
and saved repositories keep the original import page available while you page
through the explanation; a failed or canceled request preserves the accepted
chain. The same operation is available as `saved-import-path` in the Reading
Desk CLI. Paths use unit import costs, deterministic tie choices and the
existing captured-candidate coverage limits. See [project import navigation](native/macos/README.md#project-import-navigation)
and [saved imports](native/macos/README.md#following-imports-in-a-saved-repository).
Regression cases are authored; executable and native qualification remain
pending.

**Project relationships can start at a folder or one exact file.** Its capture
controls discover that location directly under the existing project grant, so
files beyond the whole-project catalog or capture limits can still provide
import and documentation evidence. The browser inherits the current discovery
scope and ignore policy, offers explicit replacements, and keeps accepted
results and captured readers through canceled or failed preparation. Coverage
names the chosen catalog; a complete folder or file is not a complete project.
See [relationship capture scopes](native/macos/README.md#relationship-capture-scopes).
Executable and physical-Mac qualification remain pending.

**Quick Open** can search inside a project folder or open one exact project
path. Pick **Folder** to search filenames in a subtree, or **Exact path** when
you know the file. Pasting a diagnostic such as `src/parser.rs:48:7` in
**Project** mode goes directly to that file. Ignore rules apply to its ancestor
folders, and the reader uses the selected file for the line and column jump.

**Project Files** can start progressive discovery directly in a folder under the
open project. Enter its project-relative path or choose **Browse containing
folder**, then use **Back**, **Forward**, **Up**, or **Whole project**. Each change
keeps the accepted page until the new folder's first page is verified, preserves
captured readers and the current atlas, and retains at most four metadata pages.
Refresh keeps the selected folder and discovery policy; folder completeness
never establishes whole-project coverage. This source integration awaits
independent executable and physical-Mac verification.

In **Project Files**, **Focus this file** gives a selected file its own atlas,
including files discovered beyond a folder's 20,000-file map limit. Refresh,
Back/Forward, saved landmarks and visible-file search preserve that exact file
target and the selected discovery policy. The native integration and its
regression sources await independent executable and physical-Mac verification.

Use **Browse all files in batches** to explore the project or selected folder
beyond the initial 20,000-file map. **Previous batch**, **Next batch**, and
**Latest batch** navigate the retained discovery window. **Discover remaining**
continues in bounded steps until discovery finishes or you choose **Stop discovery**.
Each map contains at most one 256-entry discovery page. A separate cursor leaves
Project Files and captured readers intact. Batch maps preserve raw file paths and the selected ignore
policy, retain at most four metadata pages, and never imply whole-workspace
coverage when discovery finishes. Returning to the ordinary atlas restores its
semantic view; transient batch positions do not overwrite saved landmarks or
folder history. This integration awaits independent executable and physical-Mac
verification.

The main retained reader's **Locate** menu also reaches these destinations
directly from Quick Open, source links and reader history, without retaining a
discovery row or initial atlas entry. **Focus file in atlas** and **Focus folder
in atlas** include all file types; atlas Back restores the previous filter and
map position. **Browse containing folder** opens Project Files with its current
filter. These actions discover the current path while keeping the captured
source and reading position available. Native qualification remains pending.

The global search sidebar also offers **Occurrences** for exact whole-token
identifier text across the selected workspace, folder, file or visible scope.
Results include comments and strings and open their retained source with exact
occurrence highlighting. See [workspace identifier occurrences](native/macos/README.md#workspace-identifier-occurrences)
for encoding, coverage and capture limits.

**Imports now cover larger captured sources.** Project and saved-repository
relationship inventories admit source files up to 1 MiB, with exact UTF-8/UTF-16
statement evidence, incoming/outgoing navigation and independently retained
readers. Extraction shares the bounded mapping cache used by Symbols and
releases parsing scratch before retaining facts. Existing fact, destination,
aggregate-work and Go metadata limits remain explicit; executable verification
of this expansion is pending in the independent batch lane.

**Outline and Symbols now admit larger source files.** Retained readers, workspace
search, saved repositories and CLI declaration lookup share a 1 MiB limit for
both original and decoded source, with up to 65,536 physical lines. The existing
4,096-candidate and nesting limits remain explicit. UTF-8 and UTF-16 declarations
keep exact original-byte selections, and accepted results continue to use their
retained capture after the live file changes. This source addition awaits
independent executable and physical-Mac verification.

**Symbols can distinguish declarations by captured parent names.** Search for
`api::run` or `Service.run`, or apply Prefix/Contains to the final name while
matching the written parents exactly. Live, progressive and saved searches show
the qualified label and navigate to the original leaf bytes. **Match case** now
also controls live Symbols and Headings. Unknown or synthetic parents remain
explicit boundaries. See [qualified declaration search](native/macos/README.md#qualified-declaration-search).
Executable/native qualification remains pending.

The retained reader's **Occurrences** tool now reports the complete match count
and offers **Previous results** / **Next results** beyond its 4,096-row window.
Later workspace occurrence hits also open their exact range in the same captured
source, with bounded rank probes instead of retaining every preceding match.
See [identifier occurrences in retained source](native/macos/README.md#identifier-occurrences-in-retained-source)
for limits and pending executable verification.

**Live-project search now includes Hex bytes.** In **Search large project files…**,
choose **Hex bytes** to find NUL, binary patterns, BOMs or malformed encodings
without requiring a saved archive. Whole-project, folder and file searches use
progressive discovery; visible-atlas search keeps its selected membership.
Counts, later result windows, pause/continue, Stop and cancellation retain their
existing bounds. Matches and nearby bytes remain inspectable and copyable as
hex after the live file changes. See [live byte search](native/macos/README.md#searching-original-bytes-across-a-live-project)
for exact evidence, current-context behavior and pending native qualification.

The current source also adds **Search large project files…** in the search sidebar.
It progressively discovers and streams UTF-8 or UTF-16 files beyond
ordinary capture limits and the initial atlas's 20,000-file ceiling, with a selectable
256 MiB–4 GiB total I/O budget,
progressive finalized-file previews, **Pause** / **Continue** for the same scan,
**Stop and keep matches**, optional
**Count all matches** beyond the retained-result limit, explicit partial-coverage
reporting, retained-match copying, and separately verified current-context reads.
Workspace, folder and exact-file searches keep bounded discovery pages while
visiting later files; visible-atlas searches retain their explicit map membership.
For Text, Expression and Occurrences in a progressive workspace, folder or file
search, **Text encoding** offers Auto, UTF-8, UTF-16 LE and UTF-16 BE. Explicit
UTF-16 admits files without a BOM. Decoder choice stays fixed through pause,
continue and later result windows; changing it leaves old evidence readable and
requires a new search. Auto retains UTF-8/BOM-declared UTF-16 detection, including
for frozen visible-atlas searches. Hex bytes remains independent of text decoding.
Pausing a progressive query makes all retained results selectable and available
to keep in the Reading Desk while preserving the unfinished file and remaining
scan budget. Continuing keeps the query and source identities unchanged.
Whole-identifier searches in this sheet and the Observed Range Reader support
**Match case** or Unicode lowercase matching, retaining each original spelling
and byte range. The CLI exposes the same option with
`fcb search ./project --workspace --whole-file --identifier Name --ignore-case --count-all --json`.
See the [native search workflow](native/macos/README.md#searching-large-files-across-a-project)
for discovery, I/O and result limits. This addition still requires executable and
physical-Mac qualification; it is not a claim about an already released binary.

Line navigation in a retained capture now bounds line-location work by the
requested page and decoder context after finding the target line's start. A
multi-megabyte line does not need to be scanned to its end before its first page
can appear. The reader labels an unscanned remainder explicitly and continues
from exact original-byte offsets. These changes include UTF-8/UTF-16 boundary
and cancellation regressions; executable/native qualification remains pending.

The large-file **Observed Range Reader** supports bounded line-number and exact
line/column navigation, including columns deep inside a line too large to retain
in full. Choose Unicode-scalar, UTF-16 or decoded UTF-8 columns. It scans the
opened file and keeps the point's surrounding bytes from that same pass, with
explicit scan and selection limits, cancellation, and retained history. See [line navigation in large files](native/macos/README.md#line-navigation-in-large-files).
This source addition likewise awaits executable and physical-Mac qualification.

**Large observed files can stay beside other source readers.** In the main
project's Observed Range Reader, choose **Pin in workspace** to transfer the
already-open reader into a pane. Two observed files can be read side by side,
or one can sit beside the current complete capture. Pinning preserves the
accepted observations, selections, Find state and Back/Forward history without
reopening the file. Same-folder refresh keeps the pins; changing the project or
its access grant closes them. See [pinning observed files](native/macos/README.md#pinning-observed-files-in-the-workspace).
Native lifecycle tests are included; physical-Mac qualification remains pending.

**Compare retained passages from large observed files.** With two observed pins,
choose **Compare passages → Compare selections** or **Compare visible passages**.
The comparison freezes up to **256 KiB of original bytes per side**, preserves
each observation's identity and SHA-256 receipt, and shows equal, changed and
unresolved ranges without rereading either file. Inspect and copy either frozen
side, then refine the same inputs if needed. Accepted results remain readable
while the comparison is open even if an original reader moves or closes.
See [observed-passage comparisons](native/macos/README.md#comparing-retained-observed-passages).
Independent executable and physical-Mac verification remain pending.

**Complete reader arrangements can be saved and restored.** The project menu's
**Save reader arrangement** records the current complete source reader, up to
two complete-source pins, their page positions and the selected pin. **Restore
readers** reopens them under the current project grant and verifies every
capture before replacing the panes together. Changed or unavailable sources
leave the existing readers and saved locators intact. See
[reader arrangement recovery](native/macos/README.md#saving-and-restoring-reader-arrangements)
for scope and limits. Regression sources are included; executable and
physical-Mac verification remain pending.

The Observed Range Reader also offers **Export byte range…** for ranges spanning
many windows. Choose original-byte offsets and a new destination to stream up to
**4 GiB** from the already opened file with a fixed **64 KiB** buffer. This makes
a fresh observation; the result reports source consistency, exact written bytes
and their SHA-256, including partial or complete output after cancellation.
See [large-file range export](native/macos/README.md#exporting-a-fresh-range-from-a-large-file).
The host, C and native regression sources await executable qualification.

> [!IMPORTANT]
> This repository contains the Rust engine, C ABI bridge, headless `fcb` source tools, and the
> SwiftUI/Metal app under [`native/macos/`](native/macos/). A single checkout can build the app and
> a drag-to-Applications DMG. A notarized, stapled DMG containing the Developer ID-signed app is
> available as a public developer-preview release (the v0.1.0 disk image itself is unsigned; see
> [#1](https://github.com/Dicklesworthstone/franken_code_browser/issues/1)). A separate sandboxed Mac App Store build was submitted for review
> on September 23, 2026. Version 0.1.0 is now available on the
> [Mac App Store](https://apps.apple.com/us/app/frankencodebrowser/id6815480105),
> whose public listing records an October 3, 2026 release. Availability does not establish
> current-source native or performance qualification.
> The [implementation status](IMPLEMENTATION_STATUS.md) document is a dated September 14
> snapshot; code and current qualification evidence take precedence where it has gone stale.

## Why a spatial source browser?

A file tree tells you how a project is organized, but following search hits and opening tabs can
make it difficult to remember where you are. FrankenCodeBrowser's repository atlas gives
directories and files stable places. Zooming reveals structure and then readable source; selecting
a file opens a crisp reading lens without losing its location on the map.

The Rust engine identifies source captures, layout, and search results separately. A search hit
names captured bytes, so native navigation can reject a stale or mismatched match instead of
highlighting an approximate rectangle. Broader Markdown and relationship workflows remain under
development.

## What exists today

| Surface | Current state |
|---|---|
| Rust engine and bridge | Workspace discovery, exact source captures, layout, search, saved-repository and reader services, retained City geometry/cameras/CPU picking, plus a C ABI for the native shell. |
| Headless `fcb` binary | Explicit file/workspace inspection, bounded reading and exact text/byte search with versioned JSON; saved archives and reading-trail creation, reading and export. On macOS, bare `fcb` and human `fcb open` can hand off to an installed native app. |
| Native app | [`native/macos/`](native/macos/) contains a SwiftUI shell with dense text parcels, directory outlines, Monokai-inspired color, Metal glyph presentation, camera gestures, exact-text search with a match count, file-type filters, a source reader and local prepared-text cache. The source also includes an optional retained Metal City view with metric heights and selection into the existing reader. A notarized developer-preview DMG is available. |
| Future work | Full rich Markdown reading, complete native accessibility/IME, City GPU/interaction qualification, release-grade smoothness, clean-machine distribution qualification and independent native verification remain open. |

The core interaction is deliberately continuous:

```text
Open a repository → explore its atlas → select a file → read exact source
                            ↑                              │
                            └── search / links / history ──┘
```

The browsing product does not execute project code to open a directory. Editing, builds,
debuggers and terminals are outside its initial release scope.

**Large-file passages can be kept with notes and recovered offline.**
Retained and pinned readers now allow **Keep selected text** on complete captures
larger than 4 MiB. The Desk saves the exact selection, or the current page when
there is no selection, up to 256 KiB plus bounded decoding context. The passage
preserves the original capture identity, path, encoding and byte offsets and
supports notes, checkpoint recovery and source-pack export. It stays available
after the reader closes or the live file changes. The separate 4 MiB limit for
importing a complete source into a Desk pane remains in effect.
Hex selections in retained and pinned readers can be kept as original-byte
passages at any supported capture size. The same action works in comparison
readers and in readers reopened from the Desk. A byte passage retains up to
256 KiB of selected bytes plus bounded context, with its exact capture identity.

Streamed workspace search also offers **Keep captured bytes** for its complete
bounded retained context. Binary and malformed input can be saved with notes,
recovered offline and exported in a source pack without selecting a decoder or
reopening the source. See [live byte search](native/macos/README.md#searching-original-bytes-across-a-live-project).
Executable and physical-Mac verification remain pending.

In the Observed Range Reader, select text and choose **Keep selected passage**,
or select original bytes in **Hex** and choose **Keep selected bytes**.
The Reading Desk's **Observed passages** section keeps the original byte offsets,
exact observed bytes, decoding context and personal notes through checkpoint
save and recovery. Closing the reader or replacing the live file does not change
that saved evidence. Saved byte passages open in Hex and preserve arbitrary
binary data, BOM bytes and selections inside Unicode characters without decoding
or widening the selection. See [keeping observed passages](native/macos/README.md#keeping-large-file-passages-in-the-reading-desk)
for limits. **Export source pack…** also includes saved observed passages and
all their notes, including desks recovered without access to the source files.
The pack preserves each absolute selection and its observation evidence, with
readable Unicode text beside authoritative original-byte hex for text passages.
Byte passages remain explicitly byte-only in the pack. UTF-8 and UTF-16 text
selections keep their line endings. Each entry reports when a split scalar,
malformed encoding or output limit prevents including readable text; original
bytes and notes remain available. This source implementation awaits
independent executable and physical-Mac verification.

**Regex can search the Reading Desk's open sources.** Choose **Open sources**
and **Regex** to search exact captured files together, including restored
checkpoints and sources from different projects. Results retain the matched
spelling and original byte ranges, support later pages over the same frozen
scope, and activate an existing pane of the exact capture. The shared bounded
engine reports oversized, malformed or work-limited sources as incomplete
coverage. See [Find in open sources](native/macos/README.md#searching-the-reading-desks-open-sources)
for syntax, limits and exact navigation. Production and regression sources are
included; executable and physical-Mac verification remain pending.

**Find can search the Reading Desk's kept passages.** Choose **Kept passages**
to search saved selections from large-file readers, retained captures and
streamed search, including passages recovered from checkpoints. **Text** finds
literal text with optional Unicode lowercase comparison; **Hex bytes** searches
the original bytes of every selection, including binary and malformed input.
Results retain their original scope for later pages and open the exact saved
passage with its match highlighted. Edited or forgotten passages cannot receive
an old hit. Counts and incomplete coverage are shown separately from displayed
rows. See [Find in kept passages](native/macos/README.md#searching-the-reading-desks-kept-passages).
Production and regression sources are included; executable verification remains
pending.

**Saved repositories can preserve larger workspaces with bounded capture memory.**
The Mac save workflow offers an explicit **Large workspace** preset for up to
65,536 known files, 32 MiB per member and 1 GiB of source. The standard preset
remains available. Exports retain one captured file at a time and preserve the
existing FCBS format; paged offline readers, pinned catalogs and saved comparison
can reopen the larger archives. CLI callers select the same larger budgets
explicitly. See [streaming saved snapshots](crates/fcb-app/README.md#streaming-saved-snapshots)
for commands, discovery limits and partial-export behavior. This source addition
awaits independent executable and physical-Mac verification.

The persistent CLI Reading Desk can also export its saved selections, observed
passages and complete notes using `export` or `export-hex`, with explicit source
and output budgets. It uses retained evidence after live files change or a Desk
checkpoint is restored. See [CLI source-pack export](crates/fcb-app/README.md#export-reading-desk-source-packs-from-the-cli).

**Atlas folders and landmarks survive reopening.** Folder Back/Forward history,
file filters, named landmarks and parcel-relative camera positions are saved
for each project and discovery policy. Reopening resolves saved views through
the current project's access and catalog. Newer navigation takes precedence,
with an explicit return to the saved view; conflicting or corrupt records
preserve the existing data. See [returning to atlas folders](native/macos/README.md#returning-to-atlas-folders).
Independent native execution remains pending.

**Saved indexes accelerate case-insensitive literal search.** Fresh index builds
qualify ASCII source rows for bounded upper/lowercase trigram pruning. Validated
UTF-16 rows also support pruning for ASCII queries of at least three bytes with
an adjacent pair excluding `i` and `k` in either case. This preserves Unicode
lowercase matches such as `KEY` against `Key`, using its safe `ey` pair. Other
queries and unqualified records keep exact verified fallback scans, with the
same original-byte matches, counts and result-window order. Existing version 3
UTF-16 indexes gain this optimization without rebuilding. See
[the host and CLI contract](crates/fcb-app/README.md#indexed-case-insensitive-search-in-saved-repositories).
Independent executable verification remains pending.

**Saved indexes accelerate exact UTF-16 text search.** Fresh builds preserve
validated UTF-16 little- and big-endian coverage in all three saved index
layouts. Searches use necessary original-byte trigrams in the matching encoding,
then verify candidates with the existing decoder and exact captured source.
Old indexes remain readable; malformed, unqualified and short UTF-16 queries
keep conservative fallback scans. Rebuilding adds coverage to unqualified old
records. Independent executable verification remains pending.

**Saved indexes can be refreshed incrementally in the Mac app.** In **Saved
search index**, enter the trusted SHA-256 from the prior index receipt and choose
**Refresh from prior index…**. Select its prior archive and FCBD index, then a new
output filename. Refresh verifies the full prior archive and every posting page,
reuses compatible unchanged content, and rebuilds eligible changed/new members
for the archive already open. The receipt reports reuse, rebuild and verification
work. Active searches and the previous attachment stay available; attaching the
completed output is explicit. The CLI also accepts prior FCBD indexes and can
publish any of the three existing index layouts. Pins, source-read work,
page-verification work and memory remain separately bounded. See
[incremental saved-index refresh](crates/fcb-app/SNAPSHOT_INDEX_REFRESH.md).
Executable/native verification remains pending.

**Saved archives can reopen through a trusted opening catalog in the Mac app.**
After a normal archive open, choose **Save opening catalog…** and retain the
returned full-artifact SHA-256 separately in trusted state. Later, enter that pin
and choose **Open archive with catalog…**. The engine authenticates the FCBC
metadata before opening the FCBS archive, then reads **56 archive boundary
bytes** instead of scanning its body. Catalog-file I/O is reported separately;
every selected member is still digest-verified before use. Failed or canceled
opening preserves the accepted archive and readers. Catalog saves use new
filenames and retain their write outcome for recovery after a lost reply. See
[trusted native catalog opening](native/macos/README.md#opening-saved-archives-with-a-trusted-catalog).
Executable/native qualification remains pending.

**Saved repositories now support exact original-byte search in the Mac app.**
Choose **Search → Hex bytes** and enter pairs such as `00 ff 61` to find NUL,
binary data, malformed text, BOMs or byte fragments within UTF-8/UTF-16 source.
The existing scopes, counts, result windows and compatible saved index remain
available. **Read source** verifies the member and retains the exact byte
witness, including ranges that cannot form a decoded text selection. Copy or
keep that saved match independently of later queries and archive closure.
See [saved byte search](native/macos/README.md#searching-original-bytes).
Regression sources are included; independent executable/native qualification
remains pending.

**Saved text and expression searches now keep their selected folder or file.**
The Saved Repository search scope applies to Literal, Expression, Symbols,
Headings and Occurrences. Direct and indexed text searches select raw archive
members before source reads, keep exact counts and later result windows within
that scope, and preserve it when opening retained readers. A known exact member
can finish searching even when the broader archive has incomplete discovery;
missing members and partial directory inventories keep explicit incomplete
coverage. The CLI accepts the same `--directory`, `--member` and raw-byte
`--directory-hex` / `--member-hex` choices for saved text and expression search.
Indexed text and original-byte searches use the same scope choices. See the
[CLI reference](crates/fcb-app/README.md) and
[native saved-repository workflow](native/macos/README.md).
This source addition awaits executable and physical-Mac verification.

**Saved expression searches now use attached indexes.**
Multi-term expressions use the same saved posting indexes as literal search to
skip members whose mandatory positive terms are provably absent. Per-member
indexes check every required term; global and demand-paged postings select a
necessary term using bounded metadata estimates. A short or common primary
term can therefore benefit from a more selective required term, while result
ranges still identify the primary term. Candidate members
still verify every required and excluded term against the same captured bytes;
short queries, unsupported index semantics and uncovered members retain direct
verification. Counts, later windows and exact readers keep their query-time
index provenance after an index is detached or replaced. The CLI also accepts
`--query` with all three saved index layouts, including demand-paged FCBD:

```sh
fcb snapshot index search saved.fcbs --index saved.fcbd --index-digest TRUSTED_SHA256 --paged \
  --query 'needle required -excluded lang:rust' --directory src --count-all --json
```

The public library, CLI and native Saved Repository consume the same expression
engine. Independent executable and physical-Mac verification remain pending.

**Saved Regex can search large captured files with bounded source buffers.**
Finite-width patterns such as `needle[0-9]{2}` or `(?:TODO|FIXME)` search admitted
members up to **32 MiB**, including UTF-16 and matches across read boundaries.
The native Saved Repository and direct/indexed CLI routes share the same scanner.
Rows and counts become available only after the entire member passes its saved
SHA-256 check and matching completes. The source-byte and transition budgets still
apply; unread, malformed or work-limited members cannot become complete misses.
Unbounded repetitions such as `.*` and `+` retain the **1 MiB original/decoded**
complete-scanner limit. Indexes preserve that distinction when ruling out members.

```sh
fcb snapshot search saved.fcbs --regex 'needle[0-9]{2}' --count-all --json
```

**Matching brackets connects exact selections across retained source pages.**
Select one parenthesis, square bracket or brace and choose **Go to matching
bracket**. The reader skips comments and strings, checks the destination in the
same captured source, and preserves selection and history on failed or canceled
work. UTF-8 and UTF-16 use original byte offsets. The bounded lexical analysis
currently admits complete sources up to 1 MiB; see
[matching-bracket navigation](native/macos/README.md#going-to-a-matching-bracket)
for language limits and pending independent native verification.

**Saved reading trails connect exact source with user notes.** The native Saved Repository
window opens FCBT trails, keeps mixed-archive and unavailable visits visible, and follows
ordered ranges through independently verified archived readers. For a visit in another
archive, **Choose archive and open…** verifies an explicitly selected FCBS file and opens
its exact range while retaining the current archive and trail. Back/Forward keeps both
captures available. Ranges can be retained in the Reading Desk, including point bookmarks
and selections spanning several pages. See
[the native workflow](native/macos/README.md#following-saved-reading-trails) to create a new
trail or append a saved-source selection with a rationale. Each save creates a new file,
preserving the previous trail and all its visits. The CLI offers the same immutable trail
workflow. This source implementation still requires
independent native verification.

**Saved trails can be revised without reopening their source archives.**
The native Reading trail panel offers **Rename trail…** and an **Edit visit** menu
for rationale changes, moves and removals. The CLI offers the same four edits. Each edit creates a new FCBT file linked to the
previous digest; retained visits keep their exact source references, including
repeated visits and references to unavailable archives. Positions are one-based:

```sh
fcb trail edit reading.fcbt --title "Trace the request lifecycle" --output renamed.fcbt
fcb trail edit renamed.fcbt --item 3 --note "Return here after the parser" --output annotated.fcbt
fcb trail edit annotated.fcbt --item 3 --to 1 --output reordered.fcbt
fcb trail edit reordered.fcbt --item 2 --remove --output shortened.fcbt
```

Removing the last visit leaves a valid empty trail. Existing destinations are
refused; `--json` includes the edit, parent digest, resulting trail identity and
filesystem effect. In the native app, open the saved revision explicitly to follow
it or make a cumulative edit; the current attachment and draft remain available.
See [editing a saved trail](native/macos/README.md#following-saved-reading-trails).
This source addition awaits independent executable and physical-Mac verification.

**Native trail exports can include several saved repository versions.**
Choose **Export source pack… → Include other saved archives…** and select the
additional captures. The export combines exact selections and notes in one JSON
file, routes each visit by verified archive digest and preserves repeated visits.
Native and CLI trail packs include readable selected text when exact decoding
and the output budget permit, with explicit per-entry status otherwise.
The current retained archive plus up to seven explicitly selected archives share
bounded validation and source-work allowances. Existing destinations are never
overwritten. See [source-pack export](native/macos/README.md#exporting-a-saved-trail-with-its-source)
for coverage limits and pending independent native verification.

**Offline Desk navigation connects saved search to retained reading work.**
The persistent `fcb desk --stdio` session now offers `saved-paths` Quick Open
and `saved-structure` searches for declaration candidates, Markdown headings
and whole-token occurrences. Path matching reads archive metadata only.
Activating a result verifies the captured member and retains it in the ordinary
Desk, where exact selections can be annotated, bookmarked and checkpointed after
the archive is detached. Repeated filename, structural and literal hits reuse
the same capture. Queries have independent generations, explicit work limits,
raw-path/UTF-8 hex forms and bounded pages; later structural match windows do
not alias earlier hit IDs. `fcb desk --help` lists the protocol commands.
This source addition awaits independent executable verification.

**Recover a bookmarked passage after code moves.** Compare a saved note with a
retained pane in the Reading Desk. If alignment loses the passage, the desk can
search for the exact original bytes anywhere in that capture. A unique match
shows both passages for review. Multiple copies or an unfinished search leave
the choice with the reader. Confirming a move checks the saved and destination
bytes again and preserves the note text.

**Reading Desk recovery preserves accepted work between sessions.** The native
desk's **Recovery…** controls can enable local automatic checkpoints containing
captured sources, bookmarks, reading locations and accepted notes. The bounded
store keeps the two latest confirmed copies per desk and exposes interrupted
copies for explicit recovery or deletion. Restoring never reopens saved source
paths; unsubmitted note-editor drafts remain protected separately. See
[local recovery](native/macos/README.md#recovering-reading-desk-work) for the
opt-in, storage limits and pending native verification.

**Captured workspace search reaches later matches.** With **Captured index**
enabled, Text, Expression, Symbols, Headings and Occurrences searches offer
**Previous results** and **Next results** beyond the first 1,000 hits. Every
window uses the same retained captures, exact query scope and name-matching
mode, with bounded witnesses, separate total counts and explicit partial
coverage. Structural windows skip matching ordinals without retaining the
earlier rows; **Count all matches** can finish counting while keeping only the
selected window. Extractor limits and missing captures remain visible, and
lexical counts never claim compiler semantics. The accepted results and reader
survive canceled or failed replacements. See
[later result windows](native/macos/README.md#later-result-windows-in-a-captured-index).
Executable and physical-Mac verification remain pending.

**Large finite Regex now reaches the main search and Reading Desk.** Sidebar
Regex and **Captured index** can verify complete captures up to **32 MiB** using
bounded decoder and matcher windows, including UTF-16 and late matches. Finite
patterns such as `needle[0-9]{2}` and `(?:TODO|FIXME)` share the same engine with
Reading Desk searches across their admitted captures. Unbounded patterns keep
their 1 MiB original/decoded limit. Index retention expands independently of
the 1 MiB gram-building ceiling, so larger sources use exact-scan fallback.
Malformed suffixes or exhausted work cannot publish tentative member counts;
retained result windows and reader activation preserve exact original bytes.
The separate progressive **Search project Regex…** profile remains described
below. Regression sources are included; executable qualification remains pending.

**Regex queries reuse the captured workspace.** Select **Regex** with
**Captured index** to try new patterns against the same retained source bytes.
Queries and later result windows perform no source reads; **Refresh** captures
the current scope and file edits. Every eligible capture is checked with the
shared bounded Regex engine. Each window retains up to 64 exact matches while
counting all admitted occurrences, with original byte witnesses and per-file
ordinals for reader activation. Missing captures and exhausted work budgets
remain explicit partial coverage. See
[workspace Regex search](native/macos/README.md#workspace-regex-search).
Executable and physical-Mac verification remain pending.

**Project Regex now discovers files beyond the atlas limit.** Select **Regex**
and choose **Search project Regex…** to progressively search the selected
workspace, folder, file or frozen visible-file scope. The sheet offers
**Pause** / **Continue**, **Stop and keep matches**, retained-result paging and
later match windows, with separate source-I/O and matcher-work budgets. Each
admitted file must fit **1 MiB in both original and decoded form**; skipped or
unfinished files remain explicit partial coverage. Counts continue after the
256-row retention limit, and opening a result selects its full original match
from the retained capture even when the list preview is clipped. The CLI exposes
the same discovery service through
`fcb search ./project --workspace --progressive --respect-ignores --regex 'TODO|FIXME' --json`
or `--stream`. See [progressive project Regex](native/macos/README.md#progressive-project-regex)
for scope, limits and pending executable/native qualification.

**Regex supports counted patterns, word boundaries and multiline matching.** Use
`[0-9]{4}` for four digits, `(?:ERROR|WARN)[ ]+[0-9]{3,5}` for grouped alternatives
with a bounded count, or `item[0-9]{2,}` for an open upper count. `\bTODO\b`
matches an ASCII-delimited word; `(?m)^pub[ \t]+fn\b` finds line-start function
declarations, and `(?s:BEGIN.+END)` can span line feeds. Prefix/scoped `m` and `s`
flags can be enabled or disabled without changing absolute `\A`/`\z` anchors.
Retained readers,
captured and progressive workspaces, saved repositories and open Desk sources
use the same first-party compiler. Nested counts are admitted against the
existing 256-state limit before expansion; exact captured ranges, counts and
later result pages retain their existing semantics. Regression sources are
included; executable and physical-Mac qualification remain pending.

**Continuous Regex search reaches files beyond the capture ceiling.** The CLI's
`--whole-file --regex` route streams a named file or a frozen workspace inventory,
keeping exact UTF-8/UTF-16 match witnesses and bounded surrounding bytes. Patterns
must have a finite maximum match length: literals, alternatives, assertions,
optional terms and bounded counts share the existing Regex syntax. Unbounded
`*`, `+` and `{m,}` receive `REGEX_UNBOUNDED_MATCH` on this route; they remain
available in complete-capture searches.

```sh
fcb search large.log --whole-file --regex '(?m)^ERROR[^\n]{0,120}' \
  --count-all --max-regex-work 1073741824 --json
fcb search ./project --workspace --whole-file --regex '\bTODO\b|\bFIXME\b' \
  --count-all --stream
```

Read boundaries and pauses never act as file boundaries. Longest nonoverlapping
matches, later result windows, original-byte copying and explicit partial counts
are preserved; `--max-regex-work` bounds instruction/comparison work across the
entire invocation, separately from source I/O. The native **Observed Range Reader**
also offers **Regex**, with explicit work controls, later result pages, exact
captured excerpts and retained navigation history. It verifies old match bytes
separately from the original Regex assertions when reading fresh context. See
[Regex in the Observed Range Reader](native/macos/README.md#regex-in-the-observed-range-reader).
Library, CLI, host, C and Swift regression sources cover boundaries, cancellation,
malformed input and work limits; independent executable and physical-Mac
verification remain pending.

**Continuous Regex now reaches large files throughout a project.** Select
**Regex** in the sidebar and choose **Search Regex in large files…**. The existing
large-file search sheet streams finite-width patterns through progressively
discovered workspace, folder or file scopes; visible-atlas scope keeps its
explicit file membership. A single adjustable Regex-work allowance covers the
whole query, including pauses and later files, separately from source I/O.
Results retain each match's exact UTF-8/UTF-16 bytes and surrounding excerpt,
with count-all, later match windows, pause/continue, Stop, copying and keeping
evidence in the Reading Desk. Fresh context verifies the retained match bytes
and identifies the Regex assertions that remain tied to the old observation.
The CLI exposes the same discovery service:

```sh
fcb search ./project --workspace --whole-file --progressive --respect-ignores \
  --regex '(?m)^ERROR[^\n]{0,80}' --count-all --max-regex-work 1073741824 --stream
```

The separate **Search project Regex…** route still admits unbounded patterns in
complete captures. See [continuous project Regex](native/macos/README.md#continuous-regex-across-large-projects)
for pattern, work, scope and evidence limits. This integration is code-first;
independent executable and physical-Mac verification remain pending.

**Project relationships keep your reading place.** Documentation links and
backlinks open exact captured sources. Their Markdown preview can follow local
links through the retained inventory, with Back/Forward across three retained
readers and exact selection handoff to the Reading Desk. A missing or canceled
destination preserves the current source and forward history. See
[project documentation navigation](native/macos/README.md#project-documentation-links-and-backlinks).

**UTF-16 documentation keeps its original source identity.** BOM-marked UTF-16
in either byte order now supports outgoing links, backlinks, heading navigation,
Text and Styled Markdown previews, rendered Find and exact original-source copy.
Live projects, saved archives, retained readers, Reading Desk and CLI document
routes use the shared decoder and preserve original byte coordinates through
non-BMP characters and BOMs. Opened readers remain usable after the live file
changes or the originating index/archive closes. Source and decoded-input bounds
apply independently; malformed documents and unqualified mappings remain explicit.
Executable and native verification are pending.

**Retained Markdown previews admit larger documentation.** Text and Styled
preview now have a 512 KiB ceiling for both original source and decoded UTF-8.
The reader uses bounded pages and a separate document admission budget to keep
larger layouts and reflow candidates accountable. Exact source coordinates,
heading navigation and copy remain tied to the retained capture. Link
inventories keep their 256 KiB limit, and atlas parcels keep their smaller
profile. Parser complexity and layout limits can still require fallback.
Executable and physical-Mac verification remain pending.

**Styled Markdown supports direct text selection and copy.** Drag within a
displayed text run, extend the selection with Shift-arrow, or use Command-A
to select that run and Command-C to copy its reading text. Selection uses the
shared engine's cluster boundaries, preserving ligatures and Unicode offsets.
**Copy enclosing Markdown block** is a separate action that includes the source
markup. Both actions validate the accepted capture, page and layout before
publishing to the clipboard. Selection across styled runs still requires an
upstream reading-order association; this slice does not join separate runs.
Regression sources are included; executable and physical-Mac verification are pending.

**Find in a Markdown preview searches the rendered document.** Literal phrases can
cross emphasis or link markup, with a complete match count and Previous/Next navigation
through bounded result pages. Each match opens its logical text context using the retained
layout and highlights the selected occurrence, including visible segments across
wrapped rows. Find temporarily shows Text while preserving the chosen Styled
preference for a later reflow; source actions keep their existing provenance checks. See
[finding rendered text](native/macos/README.md#finding-text-in-a-markdown-preview)
for exact matching rules, limits and pending independent verification.

**CLI Markdown previews open the selected search region.**
`fcb atlas . --text needle --markdown-hit 0 --json` starts at the first rendered
row of the hit's qualified enclosing Markdown region. An explicit
`--markdown-heading` still selects that heading. Standalone `fcb markdown`
also accepts `--source-byte N`, a zero-based offset in the original captured
bytes (UTF-8 or BOM-marked UTF-16), including the BOM. Unmapped or unqualified automatic anchors keep
a labeled document-start preview and a partial result; explicit source-byte
requests refuse them. Navigation reuses the captured source, performs no extra
source reads, and does not claim a rendered-text hit highlight. Executable
regression verification remains pending.

**Relationship refresh preserves the working view.** Refresh builds and validates
a separate source capture before replacing the accepted rows, filter and owner.
Failure or cancellation leaves the existing view and captured document navigation
usable, including after repeated failed attempts. **Reload view** reuses the
accepted inventory without reparsing or losing the current page. Regression
fixtures cover both documentation and imports; native execution remains pending.

**Explicit Rust module paths navigate captured source.** A supported top-level
`#[path = "platform/custom.rs"] mod child;` opens the exact catalogued file relative
to its declaring source, including flat modules and saved repositories. The
attribute and path retain exact original-byte evidence. Conditional attributes,
macros and unsupported spellings stay unresolved; no Cargo or compiler inference
is introduced. Native and executable regression verification remain pending.

**Rust imports now navigate through named inline modules.** Inside a plain
`mod outer { … }` body, child-module declarations and qualified
`self`/`super` imports retain the containing module's directory. Matching
`crate::` paths can also cross a known inline ancestor without requiring a
separate file for that ancestor. Links to an inline module itself open the
same captured source. The live-project, saved-repository and Reading Desk
routes preserve exact statement evidence, including UTF-16 and native paths.
Ambiguous roots, unsupported scopes and exhausted bounds remain explicit.
See [project import navigation](native/macos/README.md#project-import-navigation)
for the qualified subset. Executable and physical-Mac verification remain pending.

**Rust imports can cross captured path dependencies.** An explicit Cargo
`[dependencies]` path entry connects a dependency alias to its retained
library and module candidates. Project Imports, Saved Repository Imports and
Reading Desk navigation use captured importer/target manifests, preserve exact
UTF-8/UTF-16 statement evidence and keep activated sources after detachment.
Missing metadata, competing module files and unsupported dependency selection
remain explicit. This bounded policy does not run Cargo or claim compiler
resolution. See [project import navigation](native/macos/README.md#project-import-navigation)
for the supported manifest subset. Independent executable verification is pending.

**TypeScript imports can navigate from emitted extensions to captured source.**
In TypeScript and TSX files, a relative import such as `./worker.js` can open a
unique captured `worker.ts`, `worker.tsx`, or `worker.d.ts` when the exact written
path is absent. The same bounded policy supports `.jsx` → `.tsx`, `.mjs` →
`.mts`/`.d.mts`, and `.cjs` → `.cts`/`.d.cts`. It works in live-project and saved
repository relationships, including incoming links and exact source readers.
The literal path wins when present; competing typed files remain ambiguous.
These are labeled source candidates, without compiler ordering. Native
regression execution remains pending.

**TypeScript aliases use captured project configuration.** Live-project and saved
repository import navigation now read the nearest catalogued `tsconfig.json`
for a bounded JSONC subset of `compilerOptions.paths` and explicit legacy
`baseUrl`. Exact aliases and single-wildcard mappings can lead to retained
source files, including typed extensions and directory indexes. The same
relationships support incoming links, independent source readers and saved
Desk history. Source evidence keeps original byte ranges, including UTF-16
imports and native paths.

An unavailable or unsupported nearest configuration remains explicit; the
resolver does not skip it for an outer configuration. Competing targets and
equally ranked patterns remain ambiguous. Relative `extends` chains use captured
configuration files, including extensionless references to `.json` files. Child
`paths` replace inherited mappings; `baseUrl` inherits independently. An absent,
unavailable, cyclic or unsupported parent leaves the relationship unresolved.
Package-based or array inheritance, escaped JSON strings and compiler-dependent
overrides are outside this finite policy.
The resolver reads captured metadata only and does not run TypeScript or claim
compiler binding. Each configuration is limited to 64 KiB, with at most 128
mappings and 16 alternatives per mapping. An inheritance chain admits at most
eight files and 256 KiB of configuration source. See
[project import navigation](native/macos/README.md#project-import-navigation)
for the complete supported subset and pending independent verification.

**JavaScript and TypeScript imports can navigate captured workspace packages.**
A root `package.json` with `"workspaces": ["packages/*"]` and an importer declaring
`"@local/core": "workspace:*"` can connect `import '@local/core'` to the uniquely
named captured member. `workspace:^` and `workspace:~` are also supported. The
resolver reuses package exports, import/require conditions, entry fields and
typed source candidates. Live Project Imports and Saved Repository Imports keep
exact statement evidence, incoming relationships and independent target readers.
Duplicate names, unavailable member metadata and exhausted discovery budgets
remain explicit unresolved or ambiguous outcomes. Membership uses a bounded
`package.json` array policy; pnpm YAML, general glob syntax and semver resolution
remain outside it. See [project import navigation](native/macos/README.md#project-import-navigation)
for the supported subset. Independent executable verification is pending.

**Go imports connect captured package sources.** Project and saved-repository
import navigation now recognize single/grouped imports and aliases. A retained
`go.mod` supplies module-local package candidates, with exact import evidence,
incoming-import lists and independent target readers. Missing metadata and
nested-module boundaries remain explicit. The target is a representative package
file; build constraints and Go compiler binding are outside this lexical policy.
See [project import navigation](native/macos/README.md#project-import-navigation)
for limits and pending independent verification.

**Java imports now lead to retained source candidates.** Ordinary imports,
nested types and static members participate in outgoing and incoming relationship
lists across projects and saved repositories. Navigation checks common source
roots and keeps exact statement evidence, including UTF-16 captures. Ambiguous
paths and package wildcards retain readable evidence without choosing a target.
These are conventional filename candidates; Java declarations, classpaths and
build configuration are not resolved. See
[project import navigation](native/macos/README.md#project-import-navigation)
for the supported layouts and pending independent verification.

**Python absolute imports now navigate project-local candidates.**
`import package.worker` and `from package.worker import Tool` check conventional
catalog, `src/` and enclosing regular-package roots in live projects and saved
archives. Unique candidates open retained source and participate in incoming
relationships; competing paths stay ambiguous. This finite filename policy
does not establish Python runtime binding or execute package code. See
[project import navigation](native/macos/README.md#project-import-navigation)
for limits. Executable and native verification remain pending.

**City uses the same map.** Its buildings retain the current file footprints and IDs;
height is a bounded logarithmic transform of **observed file bytes**, capped at 1 GiB,
with explicit unknown and partial-catalog counts. Camera movement does not discover
files, read source, or rebuild the map. The native controls provide deliberate orbit,
pan, zoom, keyboard file navigation, the existing frontal source reader, and return to
the retained 2D camera. Picking is bound to an acknowledged displayed camera and uses
the shared Rust hierarchy. The implementation and regression fixtures are code-first;
independent batch verification and physical-Mac Metal qualification remain pending.

## How the design stays responsive

The engine retains source captures, indexes and layout identities; the native app also caches
prepared text and retains Metal glyph resources. Camera movement projects existing geometry rather
than reparsing files on every frame. Source and search operations have explicit admission limits,
partial-result states and identity checks.

Atlas construction now computes each subtree's weight once and evaluates packing rows from
running aggregates, preserving the existing deterministic ordering and geometry. Local updates
consume occupied slack once, so later additions cannot overlap those parcels; saved layout
generations also retain their complete owner identity. Geometry and update regressions accompany
these changes; executable verification and physical-Mac performance measurements remain pending.

The live viewport worker now restores persistent prepared glyphs and fitted
pixels for unchanged sources after reopening or eviction. It verifies the
current source capture, fonts and layout dependencies before reuse and falls
back to normal preparation on a cache miss or rejection. See
[prepared viewport source cache](native/macos/README.md#prepared-viewport-source-cache)
for admission limits and pending native verification.

This is still a performance campaign, not a finished 120 Hz claim. Physical-Mac traces show that
frame delivery and continuous zoom can stutter even when individual GPU draws are fast. See the
[release qualification plan](LOCAL_QUALIFICATION_AND_RELEASE.md) for the proof needed before a
shipping smoothness claim.

## One library, one application

```text
franken_code_browser (one public repository)
  ├── fcb library and source / search / map / UI-model crates
  ├── fcb-app: headless `fcb` command-line source tools
  ├── fcb-bridge: C ABI for the native host
  └── native/macos
       ├── SwiftUI project picker, atlas, reader and search
       ├── retained Metal glyph rendering and camera presentation
       └── franken-macos crate: typed AppKit / Metal ownership facade
```

The default library is intended to be inert: construction creates no window, runtime, thread,
database, filesystem scan or process-global handler. Hosts grant providers and explicitly supply
or delegate runtime, storage and rendering resources. Closing one view must leave its host and
other browser instances operational.

`fcb-app` now produces the headless `fcb` executable using the public library; it does not launch
the native GUI. The native app consumes `fcb-bridge` from the same workspace. The longer-term component and
consumer design is in [ARCHITECTURE.md](ARCHITECTURE.md), a design summary written before these
integrations landed.

Embedders selecting the `map` feature can use `fcb::map::city::{Scene, Record, Camera}`
without a native window. Supply the existing owner-qualified layout, file footprints,
metadata observations, and a resource budget; retain the resulting frame alongside the
instance buffer actually displayed. The native host consumes the same engine through
[`fcb_city.h`](crates/fcb-bridge/include/fcb_city.h), including presentation acknowledgment
and stale-frame rejection. A picked file ID remains a metadata identity; the host's
existing source grants and reader action determine whether it can be opened.

## Shared components and ownership

| Owner | Planned role in FCB |
|---|---|
| Asupersync | Structured background work, cancellation, bounded admission and deterministic orchestration tests |
| FrankenMarkdown | All reusable highlighting, Markdown semantics, flow, source maps, fonts, text, mathematics and document display output |
| FrankenSQLite | Optional persistence with explicit connection/worker ownership and commit outcomes |
| FrankenTUI | Narrow non-terminal pane, focus and checked wide-height utilities |
| FrankenNetworkX | Selected compact directed graph views and algorithms |
| FrankenTerm | Narrow glyph-key and atlas-management primitives |
| FrankenManim | Selected retained-rendering, digest, canonical-envelope and cache primitives |
| FrankenThreeD | Qualified generational handles and resource identity primitives |
| CASS | Factored bounded evidence-selection/readiness policy for source trails |

Reusable improvements land in their owner repositories and are consumed through committed public
APIs. `fcb-document` remains a thin integration layer; it does not implement a private Markdown
engine. The first-party `franken-macos` crate and Metal renderer now live in this checkout;
the full upstream dependency and release graph still needs qualification.

The shipping graph must satisfy a strict first-party dependency rule, including transitive edges.
The plan identifies upstream factoring still needed to achieve it. There is no blanket third-party
exception for sibling dependencies. See [DEPENDENCY_CONSTITUTION.md](DEPENDENCY_CONSTITUTION.md).

## Platform and distribution

The published GUI build requires an Apple Silicon Mac running macOS 14 or later. Larger projects
benefit from more unified memory; the original performance plan uses late-model M4/M5 Macs with at
least 24 GB for its target workload, but that is not an installation requirement. Headless library
components must also work on supported non-Mac test hosts without Apple frameworks. Native Windows,
Linux, iOS and browser UIs are not initial release commitments.

The headless `fcb` executable exists in source, and the native app links this engine.
Version 0.1.0 has a physical-Mac app build and a public notarized, stapled
drag-to-Applications DMG with a checksum sidecar. The app inside is Developer ID-signed and
notarized; the v0.1.0 disk image itself carries no code signature. Quarantined first-launch and
clean-machine qualification remain open. A separate sandboxed and distribution-signed Mac App
Store version 0.1.0 is publicly available from the
[Mac App Store](https://apps.apple.com/us/app/frankencodebrowser/id6815480105), with an
October 3, 2026 release date. The public listing does not identify its build number or
source revision. This separate distribution cannot be made by renaming or uploading the DMG.

The release DMG bundles the native app. The app's code signature, the image's notarization ticket,
the checksum and the app's local Gatekeeper assessment have been checked; offline first launch from a quarantined download
remains part of clean-machine qualification.

The native app currently targets macOS 14+ on Apple Silicon; the full clean-machine installation
matrix remains unverified.

## Build and install the Mac app

On macOS 14+ with Xcode command-line tools and Rust installed, clone this **one repository** and run:

```sh
git clone https://github.com/Dicklesworthstone/franken_code_browser.git
cd franken_code_browser
./scripts/install_macos_app.sh --build
```

This builds the Rust bridge and SwiftUI/Metal shell from the same checkout, then copies the app to
`~/Applications/FrankenCodeBrowser.app`. It preserves any existing installation. To build without
installing, or to inspect the app first:

```sh
APP="$(./scripts/build_macos_app.sh)"
open "$APP"
```

To make a **local-test** drag-to-Applications disk image from that same app:

```sh
./scripts/package_macos_dmg.sh --app "$APP" \
  --output "$PWD/dist/FrankenCodeBrowser-local-test.dmg" --local-test
```

Mount the DMG and drag `FrankenCodeBrowser.app` onto its `Applications` alias. `--local-test` does
not notarize the image. For a signed image, set `DEVELOPER_ID` to the exact Developer ID Application
identity reported by `security find-identity -v -p codesigning`, then use either an authenticated
`asc` CLI or a `notarytool` Keychain profile:

```sh
./scripts/package_macos_dmg.sh --app "$APP" \
  --output "$PWD/dist/FrankenCodeBrowser-notarized.dmg" \
  --identity "$DEVELOPER_ID" --notary-asc
```

Use `--notary-profile PROFILE` instead of `--notary-asc` for `notarytool`. The script signs the
app and then the disk image with that identity, waits for Apple's acceptance, staples the ticket,
and finally runs `scripts/verify_macos_dmg.sh`, which fails unless both the image and the app are
Developer ID-signed, notarized and accepted by Gatekeeper. Run that verifier on the exact file
again before uploading it to a release. See [distribution status](DISTRIBUTION.md) for the
remaining release checks. The separate App Store build and review status are recorded there as
well.

## Build and inspect the headless tools

```bash
git clone https://github.com/Dicklesworthstone/franken_code_browser.git
cd franken_code_browser
cargo build --locked -p fcb-app
cargo run --locked -p fcb-app -- --help
cargo run --locked -p fcb-app -- inspect . --workspace --json
cargo run --locked -p fcb-app -- search . --workspace --text 'Metal' --json
```

The command-line app provides bounded source tools. For example:

```text
fcb inspect /path/to/repository --workspace --json
fcb read /path/to/file.rs --offset 0 --bytes 65536 --json
fcb search /path/to/repository --workspace --text "cancel" --json --limit 50
fcb capabilities --json
fcb doctor --json
```

Those source commands, macOS native launch handoff and bounded `trail` commands are implemented
in `fcb-app`. See the [CLI reference](crates/fcb-app/README.md) for supported flags,
scope limits, output schema and qualification boundaries. `doctor` is a static capability report,
not a benchmark or repair command. On this development machine, Cargo builds use the configured
remote-compilation lane and require disk-pressure preflight.

## Shared managed-resource admission

The application places its Rust host and CLI resource ledgers under one **6 GiB
shared admission guard**. Readers, document reflows, searches, atlas state,
source-loading scratch and native handle registries retain their existing local
limits while competing for the same aggregate capacity. Opening another reader
or window does not create another global allowance. Shared capture leases count
once and remain charged until the final reader or retained output releases them.

Embedding hosts can explicitly compose their own smaller `ResourcePool` through
the public `fcb` facade; standalone `ResourceBudget::new` remains independent.
The guard covers enrolled Rust managed reservations, not Swift/AppKit/Metal
allocations, allocator overhead or measured resident memory. Concurrent admission,
reconciliation, shared ownership and reader-lifetime regression sources are
included; executable and native pressure qualification remain pending.

## Performance objectives

The plan sets initial objectives for a qualified standard workload: roughly 100,000 files and
10 million lines, with bounded visible detail. It includes 120 Hz presentation goals, warm path
search results within 30 ms at p95, and a 3 GiB managed-resource target with a 6 GiB admission guard.

These are **targets, not achieved product SLOs**. Native GPU and frame-delivery experiments exist,
but no complete standard-workload qualification establishes the targets. Managed bytes are not
total process footprint. Stress qualification includes approximately one million files and 10–20 GiB of source, as well as
huge lines, malformed text and changing repositories. Every result must name its hardware, display,
corpus, source revision and cache state. See plan §21 and
[LOCAL_QUALIFICATION_AND_RELEASE.md](LOCAL_QUALIFICATION_AND_RELEASE.md).

## Roadmap and documentation

The plan defines 97 work packages and eight product gates, G0–G7. Substantial source, search,
cache, native renderer and UI work has landed since the last dated implementation-status snapshot.
Gate and release claims still need the specified independent verification, native usability, clean
dependency closure and distribution evidence. The immediate work is to qualify sustained zoom on
physical Macs and the published DMG's first launch on clean machines.

| Read | For |
|---|---|
| [Comprehensive plan](COMPREHENSIVE_PLAN_FOR_FRANKEN_CODE_BROWSER.md) | Full product specification, research ledger and work-package dependencies |
| [Agent instructions](AGENTS.md) | Engineering rules, shared-tree safety and verification workflow |
| [Architecture](ARCHITECTURE.md) | Component boundaries, identity and lifecycle design |
| [Dependency constitution](DEPENDENCY_CONSTITUTION.md) | Allowed closure and upstream ownership |
| [Roadmap](ROADMAP.md) | Product milestones and initial implementation order |
| [Implementation status](IMPLEMENTATION_STATUS.md) | Historical September 14 snapshot; newer code and receipts supersede it |
| [Qualification and release](LOCAL_QUALIFICATION_AND_RELEASE.md) | Semantic, native, performance and packaging evidence |
| [Security](SECURITY.md) / [Privacy](PRIVACY.md) | Root authority, untrusted source and export handling |
| [Changelog](CHANGELOG.md) | Durable repository changes |

## Limitations and common questions

**Can I run it now?** Yes. Install the notarized Mac developer preview using the DMG, Homebrew, or
shell installer above. You can also build the headless `fcb` source tools and SwiftUI/Metal app from
this checkout.

**Is it an IDE?** The planned product focuses on reading and navigation. It does not need to
execute source, compile projects or run language servers to open a directory.

**Will it understand every reference?** Exact bytes, lexical classifications, structural facts,
resolved relationships and heuristics have separate evidence levels. A highlighter is not a compiler.

**Will Markdown use a browser?** No. The design consumes native, renderer-neutral output from
FrankenMarkdown. Required flow and provenance extensions must land there first.

**Will source leave my machine?** The product contract forbids default telemetry and source
uploads. Review [privacy](PRIVACY.md) and the actual selected host/build before relying on a
specific distribution's privacy properties.

**Where should I report a problem?** Use the repository's issue templates for design defects and,
once implemented, reproducible bugs. Include the exact revision and expected behavior. Keep private
source and credentials out of public reports; see [SECURITY.md](SECURITY.md).

## About Contributions

*About Contributions:* Please don't take this the wrong way, but I do not accept outside contributions for any of my projects. I simply don't have the mental bandwidth to review anything, and it's my name on the thing, so I'm responsible for any problems it causes; thus, the risk-reward is highly asymmetric from my perspective. I'd also have to worry about other "stakeholders," which seems unwise for tools I mostly make for myself for free. Feel free to submit issues, and even PRs if you want to illustrate a proposed fix, but know I won't merge them directly. Instead, I'll have Claude or Codex review submissions via `gh` and independently decide whether and how to address them. Bug reports in particular are welcome. Sorry if this offends, but I want to avoid wasted time and hurt feelings. I understand this isn't in sync with the prevailing open-source ethos that seeks community contributions, but it's the only way I can move at this velocity and keep my sanity.

## License

[MIT License with OpenAI/Anthropic Rider](LICENSE), matching the owner's example repositories.
The rider is part of the license; see the exact terms. Future fonts, assets and dependencies must
retain their own license and provenance records.
