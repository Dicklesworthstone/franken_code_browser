# Native macOS app

This directory contains the SwiftUI/Metal FrankenCodeBrowser app and the narrow `franken-macos` Rust facade. It is part of the **same `franken_code_browser` repository** as the engine. The app links the workspace's `fcb-bridge` static library; no second checkout is needed.

From the repository root on macOS 14+:

```sh
./scripts/install_macos_app.sh --build
```

To inspect a built app before installation, run `APP="$(./scripts/build_macos_app.sh)"`,
then `open "$APP"` and `./scripts/install_macos_app.sh "$APP"` if desired.

## Open files and project folders

Use **File → Open…** (**Command-O**), the toolbar **Open** button, Finder's
**Open With**, or drop one local file or folder onto the main window. A folder
uses the existing project access and progressive catalog workflow. A file opens
in an independent **Selected File** reader. Files up to **32 MiB** have retained
source pages, Find, Outline, Markdown and original-byte selection/copy. Opening a file leaves the
current project available. The app registers as an alternate viewer for text,
source-code files and folders; it does not take over default file associations.

Larger files open directly in the **Observed Range Reader** using the selected
file's own access. Opening reads metadata and the first **64 KiB** range with
bounded decoding context. Byte navigation, physical-line and typed-column navigation,
bounded Find, retained observation history and original-byte selection/copy work without
capturing the whole file or choosing its containing project. The first range
uses explicitly labeled UTF-8 decoding; choose UTF-16LE or UTF-16BE when needed.
Each range is a separate observation; unread regions remain unknown.
Symbolic links, special files, remote URLs, multiple items and
paths that cannot be represented losslessly as UTF-8 are refused. Use the
project catalog's native path support for filenames outside this entry point's
UTF-8 contract.

In sandboxed builds, the selected file has its own in-memory, read-only native
grant. Its containing folder is only a path component: it is not authorized,
remembered as a project, scanned, or used to load neighboring Markdown images
or links. **Open Project Folder…** makes that broader choice explicit.
**Refresh from Disk** and the range reader's **Reopen current file** retain the
original file-only scope.

Only one opening operation and one newest pending choice are admitted per
window. Typed file-URL drop providers have their own one-active/one-pending
admission and stay retained through canceled callbacks. Canceling, closing or making a newer choice fences late panel/drop and
worker results. A replacement file appears only after its first page validates;
failure preserves the current reader and its accepted bytes. Finder events route
to one existing window, or wait for a window on launch/reopen.

The focused regression entry point is
[swiftui/tests/test-native-open.sh](swiftui/tests/test-native-open.sh).
It exercises production intake/routing and reader models with controlled
transports. SwiftUI typechecking, actual Finder/drop delivery, security-scoped
grants and physical-Mac interaction still require the independent native
qualification lane; these fixtures do not constitute a rendered-product pass.

## Open the current file in an editor

The retained source reader and Observed Range Reader provide **Open Current
File in Editor…**. On first use, choose an installed application in the native
panel. The app remembers that editor for this session. The adjacent menu lets
you choose another editor or forget the selection. Saved-source readers without
current file access keep the action disabled; choose the file with **Open** to
provide that access explicitly. A pinned live reader keeps its own file access
after its original reader closes.

This opens the **current disk file**, which can differ from the retained capture
or range observation. Captured bytes remain unchanged, and captured line/column
coordinates are not passed as if they described the current disk version. The
native host passes separate application and document URLs to `NSWorkspace`,
without a shell, guessed editor command-line flags, or path decoding. It honors
the selected application installation instead of substituting a different
running copy. Paths must round-trip losslessly as UTF-8 and contain no control
or directional-spoofing characters.

An editor choice that finishes after its reader closes or is replaced cannot
send a file or change the configured editor. Cancellation withdraws an action
before OS submission, and another action waits until the old choice drains.
After submission, the OS request is allowed to finish with both the file and
application access leases retained. Forgetting the editor or closing the reader
does not release a grant still used by that request. Application metadata checks
run on the bounded native worker.

The focused injected-boundary fixtures are in
[swiftui/tests/test-editor-handoff.sh](swiftui/tests/test-editor-handoff.sh),
with live/fork/retained-only capability checks in the existing reader fixtures.
They are code-first additions pending strict-RCH execution. Actual application
launching and sandboxed macOS handoff still require native qualification.

## Returning to atlas folders

In **Project Files**, open a current row's context menu and choose **Focus this
file** to build an exact single-file atlas. This also reaches files discovered
after the initial 20,000-file atlas prefix, including files in a flat folder
whose containing-folder atlas is still capped. **Focus containing folder**
remains available. The file scope uses the current discovery policy and the
original project root; it performs metadata discovery without reading source
payloads. A file receipt can contain zero or one entry. Its completeness applies
only to that selected file, never to its folder or the whole project.

An accepted main-window reader also has **Locate → Focus file in atlas**,
**Focus folder in atlas**, and **Browse containing folder**. These actions use
the reader's original project-relative path bytes, including non-UTF-8 names,
so they remain available after a Quick Open result page is discarded or when
the file never belonged to the initial atlas catalog. The two atlas actions
use **All** file types, then record the old filter and map position for Back
only when the new layout is accepted. Browsing the folder retains the current
Project Files filter and does not require its old discovery page.

Locate discovers the current pathname under the current project grant and
discovery policy. It leaves the reader's exact captured bytes, page, Find state
and selection available. Replacing the reader, project or access grant retires
an outstanding reader-specific atlas focus; failed or canceled preparation
keeps the accepted map and navigation history. These code-first additions and
their raw-path, authority and history regressions await strict-RCH and physical-Mac
qualification. File/folder catalog and path limits remain explicit.

The bar identifies the accepted **Atlas file** or **Atlas folder**. Its
**Previous file or folder** and **Next file or folder** buttons (**⇧⌘[** and
**⇧⌘]**) return through accepted scopes and file-filter changes, including the
camera position where you left each map. **Containing folder**, **Up one
folder**, **Whole project**, and **Focus selected folder** enter the same
history. The existing **Atlas Back/Forward** controls still navigate camera
locations within one map. Two files sharing a folder remain separate destinations,
and a root-level file remains distinct from the whole-project view.

Use **Landmarks → Save current view…** to name a file or folder, its file filter and
its map position. The menu keeps up to **32 landmarks** for the project and
discovery policy; choose a name to return, or use **Remove landmark** to remove
it. Accepted scope changes, landmark edits and settled map positions save
automatically. **Landmarks → Save current view now** explicitly saves the
current view. File and folder history and landmarks survive project closure and later
application launches.

Reopening the project restores its saved file or folder, filter and map position after
current project access is accepted. A startup file choice or newer map/filter
interaction takes precedence; **Landmarks → Return to saved view** remains
available to apply the saved map explicitly. Discovery policies keep separate
records. Replacing a root or access grant clears the old in-memory routes
before restoration under the newly opened project. Saved paths remain locators
and never grant source access.

A return prepares the saved exact-file or bounded folder catalog and layout
under the original project root. Refresh and optional preview rebuilding retain
that same target; they do not widen a single file to its containing folder.
Visible-file search also retains the file catalog target, so a late-discovered
file is not lost by reopening the capped parent catalog. The current map, Back/Forward routes and independent source
readers stay available if preparation fails or is canceled. Filters are
published with the accepted destination; editing a filter while a return is
pending prevents the older request from overwriting that edit.

Camera positions are relative to a raw-path file parcel and the viewport,
so a return can resolve the parcel in a newly built layout. A missing parcel
falls back to the scope overview with an explicit notice; it never opens a
different source or treats a current pathname as an old exact capture. Project
Files stays open if it owns a reader. Choose **Show text atlas** to see the
accepted destination; deferred camera restoration waits for usable geometry.

History retains at most 128 previous/forward destinations and no catalog or
source payloads. Personal navigation is stored separately from derived caches,
bound to the original root bytes and discovery policy. The store admits up to
16 root/policy records, 2 MiB per record and 64 MiB overall, with a previous
accepted generation retained. Unusually large histories can remain usable in
the current window even when they exceed persistence admission.

Another window's newer save is preserved. **Reload saved views…** explicitly
reloads that record after reviewing replacement of this window's unsaved views;
**Retry saving** is available after retryable failures. Corrupt current or prior
records are kept intact and block overwrite. An unavailable saved file or folder
leaves the current map and source reader available for an explicit retry. File
targets use the atlas admission limits of 2,048 raw path bytes and 32 path
components. Saved records containing file targets use version 2, so older
applications refuse them instead of restoring a broader folder; existing
folder-only records remain compatible.

The production regression sources are in `AtlasFolderNavigationTests.swift`,
`AtlasFolderPersistenceTests.swift` and `AtlasCameraTests.swift`, with
`test_swiftui_folder_navigation.sh`, `test_swiftui_folder_persistence.sh` and
`test_swiftui_camera.sh` entry points. Independent executable and physical-Mac
verification remain pending. Continuous precision rebasing across a hierarchy
and restoration of observed-range panes remain separate work.

## Saving and restoring reader arrangements

Choose **Save reader arrangement** in the project menu to retain the current
complete source reader and up to two complete-source pins. The saved record
keeps each source's raw relative path, capture SHA-256 and page offset, the pin
order and selected pin, and whether the current pane is visible. Saving is
explicit; it does not automatically replace the arrangement while browsing.

After reopening the project, use **Restore readers** in the saved-arrangement
bar or **Restore saved reader arrangement** in the project menu. Restoration
uses the current project access grant and discovery policy. It opens the saved
sources sequentially, verifies every capture digest and page position, then
replaces the current reader and pins together. A changed, missing, excluded or
over-budget source leaves the existing readers and saved locators intact.
Canceling, changing the project grant or navigating elsewhere prevents an older
restore from replacing the newer reading state.

Arrangements use version 4 of the existing private AtlasViews store, with its
bounded records, checksum validation and revision conflict checks. Earlier
navigation records remain readable; saving an arrangement preserves the
separate single-file reading place, map history and landmarks. Saved paths
locate sources and never grant access by themselves.

The format records page positions, not selections, Find state, exact pixel
scroll offsets or the reader's Back/Forward history. Observed-range pins remain
session-only; keep important observed passages on Reading Desk for independent
recovery. The production ownership and persistence regressions include atomic
publication, source refusal, cancellation, grant replacement, migration and
late replies after window teardown. They are authored but unexecuted in this
session; independent executable and physical-Mac verification remain pending.

## Browse the 2D atlas with the keyboard

Choose **Atlas files** in the map's lower-left controls to open its native file
list. Tab reaches the navigator and its buttons. Up and Down focus files;
**Reveal in atlas** moves the camera to the focused file, while **Read source**
or Return opens it through the existing project reader. Escape or **Close**
returns keyboard focus to the Atlas files button. Focusing a row by itself
does not replace the source you are reading.

In a live metadata atlas, select a row and choose **Focus → File in its own
atlas** or **Focus → Containing folder** to repack that scope around the file.
On the map, **Option-click** a parcel to focus its file or **Option-Shift-click**
to focus its folder. Both preserve the file-type filter and use the displayed
file's original path bytes. Use the folder navigation **Back** and **Forward**
controls to move between these scopes and recover your map position.

When a parcel's shorter side would still be under 16 points at the 4,096×
camera ceiling, **Reveal in atlas** opens the single-file atlas directly.
Continuing to zoom in over such a parcel at the displayed ceiling does the
same. The existing map stays visible while the scoped catalog is prepared.
If the file has disappeared from the new catalog, the map and history stay
at the previous location.

To search that location, choose **File** or **Folder** in the search sidebar,
then **Use focused atlas file** or **Use focused atlas folder**. **Use open
file** and **Use open file’s folder** also accept a current retained reader.
The search keeps the selected path if you navigate elsewhere. A non-UTF-8
name appears as hexadecimal bytes. **Enter another path** switches back to
typed input. Literal, indexed, whole-file and structural searches use the
same exact filename or folder boundary.

The navigator shows at most 32 rows at once. **Previous files** and **Next files**
move through the known atlas catalog, and arrow navigation crosses page
boundaries. The count describes the current scope and filter; it does not claim
that undiscovered or filtered-out files are present. No source read or new
project discovery is needed to browse this list.

A replacement layout resets the page and focus. Source-preview replacement
keeps them while disabling file actions until the matching atlas content has
been displayed. Actions retain the original file ID and path bytes, so a stale
row or escaped display label cannot select a replacement file. Files with non-UTF-8 names can be revealed and read using their original
path bytes. The bounded range reader also handles files beyond the complete
capture limit. Project Files and the atlas apply file-type filters to the raw
filename, including ASCII extensions such as `.rs` under a non-UTF-8 folder.

This supplies a conventional native list for keyboard and screen-reader use.
The catalog regression harness covers bounded pages, focus, replacement
receipts and raw path identity. Executable keyboard/VoiceOver and physical-Mac
qualification remain pending; this is not a full accessibility qualification.

## City view

After preparing a text atlas, choose **City** in the toolbar. The City uses the
same file identities and footprints as 2D; switching projection does not repack
the repository or read source. It starts at the current 2D neighborhood. **Fit
City** fits all known buildings, including their elevated extents. Returning to
**2D** preserves its camera and history, while the selected file and open reader
remain available.

Building height represents **observed file bytes**, with a logarithmic transform
capped at **1 GiB**. Known files have a 2% minimum height, including known empty
files; the maximum height is 12% of the atlas's larger ground dimension. Unknown
sizes are gray flat parcels, and partial catalog membership remains explicit in
the legend. These metadata observations are not exact source line counts or a
claim that every project file has been discovered.

| Action | Control |
| --- | --- |
| Pan | Drag, two-finger scroll, arrow keys, or the four pan buttons |
| Orbit | **Option-drag**, **Option-left/right**, or the rotate buttons |
| Tilt | **Option-up/down** or the tilt buttons; tilt is bounded to 75° |
| Zoom | Pinch, **Command-scroll** or **Control-scroll**, or the zoom buttons |
| Read a building | Click its visible surface; the existing frontal source reader opens |
| Read files with the keyboard | **Read previous/next file**, or **Command-Option-[ / ]** |
| Return | **Return to 2D** or the toolbar projection picker |

Camera changes and projection switches are direct, including reduced-motion
use. City keeps reading frontal instead of putting text on oblique faces.
Clicking a building or using **Read previous/next file** opens files with
non-UTF-8 names and oversized files in the bounded range reader. Keyboard
navigation resumes at that building after an admitted open. Workspace, directory, file and saved-capture
search remain available; choosing a new visible-file search scope requires 2D.

The Rust scene owns the checked camera matrix and CPU hierarchical picking.
Native code uploads canonical instances once, draws with depth32Float and
strict less-than depth, and acknowledges a frame only after Metal's actual
presentation callback. Camera publication, resize, layout replacement and
closing fence activation of older pixels. A picked building is a file identity,
not an exact text location; source activation follows the existing capture path.

Native preparation, response decoding, and final retirement run off the UI
thread. There are two globally admitted City scene lifetimes, one coalesced
waiting gesture per scene, at most two submitted draw commands per surface,
and bounded depth/drawable allocations. Graphics unavailability or admission
refusal leaves **Return to 2D** and **Retry City** available. The first native
qualification batch, including actual GPU shared-edge coverage and physical-Mac
interaction, is pending; authored fixtures are not a rendered-product pass.

The focused native regression entry point is
[`swiftui/tests/test-city.sh`](swiftui/tests/test-city.sh). It compiles the
production City sources and checks worker scheduling, lost-reply recovery,
presentation/resize fences, identity, and admission using injected wire replies.
Run it in the independent native verification lane; it does not exercise GPU
pixels. Rust geometry, host, registry, and C ABI regressions live alongside their
production implementations.

## CLI to native project workflow

Direct-distribution builds now include the matching `fcb` executable at
`Contents/MacOS/fcb`. The build script builds the bridge and CLI together, signs
the nested executable before sealing the bundle, and the installer preserves it.
No shell profile, PATH directory, or existing command is changed automatically.

```sh
APP="$(./scripts/build_macos_app.sh)"
"$APP/Contents/MacOS/fcb" open /absolute/path/to/project
"$APP/Contents/MacOS/fcb" .
"$APP/Contents/MacOS/fcb" read README.md --json
```

On macOS, bare `fcb` launches/activates a compatible app. With a direct-download build,
`fcb ROOT` and `fcb open ROOT` start a new native instance with that explicit project directory.
Relative roots are resolved against the invoking directory. The existing native
`ContentView` consumes the per-launch `fcb.root` argument-domain override; the
launcher does not rewrite the preferences database or execute anything from the
project. Search, catalog discovery and reader admission remain native engine work.

A separately installed CLI locates the app using `FCB_APP_BUNDLE` (an absolute
`.app` path), its own enclosing bundle, `~/Applications/FrankenCodeBrowser.app`,
then `/Applications/FrankenCodeBrowser.app`. An invalid explicit override or
invalid enclosing bundle is an error, never permission to launch another copy.
For a local build in a nonstandard location:

```sh
FCB_APP_BUNDLE="$APP" fcb open /absolute/path/to/project
```

The launcher requires a versioned marker created by the current bundler. Older
bundles support the capabilities declared by their markers. App Store builds
omit the unsandboxed CLI. A separately installed CLI can send one selected file
or directory to a sandboxed bundle advertising `fcb-launch-document-v1` through
Launch Services. The app receives the same open event as a Finder selection
and acquires access to the selected item. Older picker-only bundles still need
the in-app folder picker.

`--json`, `read`, `search`, `desk` and other machine commands retain their headless
routes. The reusable `fcb_app::run` service does not start native applications;
this handoff belongs only to the macOS executable. Other platforms remain
headless. Non-UTF-8 project and filename arguments are refused by the UTF-8
native startup path rather than being lossily rewritten.

### Repository ignore rules

The native file browser, Quick Open, project-wide source search, 2D atlas and
City use the engine's bounded repository-rule policy by default. Discovery reads nested
`.gitignore` and `.fcbignore` files; `.fcbignore` follows `.gitignore` within each
directory. The existing product exclusions and protected internal directories
still apply. Rule files are configuration inputs, never commands to execute.

The browser and filename finder report how many rule files were applied. Rule
reads have their own counters and limits: 16 KiB per file, 64 KiB in total,
256 admitted files and 1,024 patterns, with separate compile and matching-work limits.
Metadata discovery still reads no source payload. An unsupported, unreadable,
oversized or unsafe rule file leaves the affected scope unknown and reports
partial coverage and a diagnostic; it cannot turn hidden files into proven
no-match results or deletion evidence. Excluded-directory counts do not invent
a count for their unvisited descendants.

Use **Refresh project**, or the search surface's **Refresh file catalog**, after
changing ignore rules. Captures and searches already retained by an earlier
catalog keep their original identity and coverage.

**Project Files → Include ignored and generated files** prepares replacement
Project Files and atlas metadata under the selected policy. The worker verifies
that the metadata receipt matches the requested policy before publishing it;
unknown policy names, malformed rule fingerprints and mismatched receipts are
rejected. The previous project and readers remain available until preparation
and first-page validation succeed. Failed or canceled switches preserve the
previous scope, and **Refresh project** keeps the accepted policy.

A policy change starts a fresh atlas membership set, including when the new
scan is partial: files excluded by the new scope cannot survive from the old
map as unconfirmed parcels. A partial refresh under the same policy still
preserves prior unconfirmed observations. Camera and stable layout are retained
where applicable; the receipt's partial coverage is not deletion evidence.

**Quick Open → Include ignored files** restarts filename discovery for the current query. **Search large
project files… → Include ignored files** applies to the next **Search** and
survives **Reset search**. Superseded rows cannot authorize new actions; retained
source evidence remains readable.

Project Files' accepted discovery policy also governs ordinary sidebar search
and captured-index preparation. Switching policy invalidates stale search
actions and prevents reuse of an index prepared under the other policy.
Visible-atlas search keeps its frozen path membership within the selected
discovery policy. Quick Open and Search large project files retain their own
independent controls. Search and index replies must match their opened catalog's
policy, including the exact rule-observation fingerprint when present. The override reports
`all-regular-files/no-rule-files-v1`, with no repository-rule configuration reads.
Root confinement, symlink and special-object refusal, resource limits and
independent exclusions for FCB's own artifacts still apply.

### Browsing a folder directly in Project Files

**Project Files** shows observed immediate child folders alongside each page's
files, including empty folders and names that are not valid UTF-8. Click a folder
to browse it, use a breadcrumb to return to an ancestor, enter a path in **Browse
folder**, or choose **Browse containing folder** from a current file row.
**Back**, **Forward**, **Up** and **Whole project** move between scopes without
replacing the project, rebuilding the text atlas or closing retained readers.
Navigation history keeps at most 32 destinations in each direction; returning
to a destination starts a new bounded discovery cursor.

Folders and files share the existing 256-entry and 67,584-path-byte page limits
and four-page retained window. Folder rows are immediate children; file rows
can include deeper descendants. The file filter leaves folder navigation
visible. Continue discovery to reveal later folders; a metadata page is not a
complete sorted tree. Folder identities are separate from file-reader identities.

The original root grant and discovery policy remain authoritative. Directory
requests preserve raw native bytes, including non-UTF-8 names reached through a
folder row, breadcrumb, file row or navigation history, with a 2,048-byte and
31-component limit. A folder observed at depth 32 remains visible with its
browsing action disabled. Paths
in every page remain relative to the original project root. Rule-aware discovery
retains ancestor ignore rules; Include ignored and generated files applies to
the chosen folder. Explicit local-document links may open another file inside
the granted project even when that target is outside the browsed folder.

A new folder becomes visible only after its first page proves the requested
raw directory, policy, owner and path basis. Invalid, failed or canceled work
leaves the accepted page and navigation history intact. Old page rows cannot
borrow the replacement cursor. **Refresh project**, policy changes and live
refresh preserve the current browse folder and bounded history. A complete
folder scan never acknowledges whole-project filesystem-change hints; returning
to Whole project requires a new root discovery. An unchanged change ticket
receives at most one automatic refresh attempt.

Focused sources in
[`swiftui/tests/test-project-catalog.sh`](swiftui/tests/test-project-catalog.sh)
cover raw paths, scope-echo refusal, sibling-row rejection, transactional
navigation/cancellation, retained readers, explicit links outside the folder,
history bounds and scoped refresh. This is a **fcb-mhpb** code-first checkpoint;
batch verification and physical-Mac interaction checks remain pending.
The **fcb-g50a.2** folder-row slice adds host, C ABI and native regressions for
folder-only pages, mixed retention limits, raw-path drilling, stale actions and
the visible depth boundary. Focused portable Rust diagnostics pass; C ABI and
native execution and independent batch qualification remain pending.

### Reading large files from Project Files

Every **Project Files** row offers **Read ranges**, so a file can be read directly
from a discovery page even when it is larger than the complete reader's **32 MiB**
limit. Files whose observed size exceeds that limit recommend this action.
Clicking the filename still requests an independent complete capture; an earlier
size observation does not decide whether the current file fits that request.
If capture reaches its input limit, its message points to **Read ranges**.

**Read ranges** opens the existing **Observed Range Reader** with a bounded first
range. It supports byte and physical-line navigation, literal and occurrence
search, and exact copying from retained observations. Each newly read range is
an observation of the current file, with its own identity and coverage. It does
not claim a whole-file immutable revision or replace an earlier exact capture.

In the decoded text view, an outward scroll gesture or **Page Up**/**Page Down**
at the corresponding page edge reads the adjoining bounded range. The same native text view
keeps keyboard focus and horizontal position; the next range arrives at its top
and the previous range at its bottom. Each accepted range keeps its own
observation in the existing eight-entry Back/Forward history. A failed or
canceled read leaves the accepted page readable. Paging waits while Find,
selection resolution, export, or another page request owns the reader.

The clicked file must still belong to the displayed retained discovery page and
the same project root and access grant. Raw native filenames, including names
that are not UTF-8, follow their retained byte identity. The app closes this
current-source surface when the project is replaced or refreshed, or its access
grant changes. Entered range work drains before its descriptor and access lease
retire; independently retained complete readers remain usable.

Focused native cases in
[`swiftui/tests/test-project-catalog.sh`](swiftui/tests/test-project-catalog.sh)
cover oversized metadata, explicit range admission after capture refusal, raw
filenames, stale rows and grants, cancellation/drain, and surviving exact readers.
Executable verification and physical-Mac interaction checks remain pending.

### Refreshing an open project

**Refresh project** prepares a new bounded metadata page while the accepted
project remains usable. If an atlas is already open, the same transaction also
stages a fresh bounded catalog, incremental parcel placement, and its spatial
index on the project worker. You can keep browsing, searching, moving the atlas,
and reading captured source during that work. **Cancel refresh**, a failed scan,
or a rejected layout leaves the accepted project in place. Only one replacement
may be pending; after cancellation, another refresh waits for entered I/O to drain.

A replacement is installed only while the same window, project, byte-exact root,
access grant, atlas revision, and file scope still own the request. Successful
refresh restarts current-project search against the new catalog. Existing raw-path
parcels keep their position and dimensions even when observed file sizes change.
New files are packed with the existing Rust layout engine in a new neighborhood
beyond the previous coordinate frame. **Show added files** takes you there; your
current camera position, Back/Forward history, and selection otherwise remain in
place. When City is visible, its last displayed center, zoom, orbit, and tilt are
carried into the refreshed scene. Explicit file-scope repacking still compacts
the selected membership and uses the ordinary camera initialization.

Viewport source previews are observed again after publication under the new
layout revision, so a late old preview cannot populate the refreshed atlas. The
open captured reader keeps its source, page, Find selection, and navigation.
Quick Open, pinned readers, and Reading Desk captures also keep their original
source bytes. Current-range observations are closed because they belong to the
retired current-project authority. File and directory search scopes remain
selected; an old visible-atlas search scope must be selected again.

A partial metadata scan under the same discovery policy never proves that a missing path was deleted. Earlier
parcels not re-observed in that scan stay on the map, are counted as unconfirmed
in the refresh notice, and show an explicit qualification in the inspector.
Only a complete scan removes absent paths from map membership; it does not delete
captured sources, annotations, or reader history. The retained union is bounded
at 20,000 files. If that union or layout admission exceeds its limits, the entire
refresh is refused and the previous project remains available; choose a narrower
file scope before retrying. Refresh before first preparing an atlas still does
only progressive discovery and does not force atlas construction.

Filesystem-change notices remain hints to refresh. A partial first page remains
partial, and the notice clears only after complete discovery without omissions
or a newer observed change. Choosing a different folder or granting access again
replaces the project through the normal opening flow. Refresh does not migrate
annotations between different source captures.

### Automatic live refresh

Enable **Live refresh** in the toolbar's **Refresh** menu to keep this window's
project catalog, atlas and project search current after observed filesystem
changes. It is off initially and scoped to this window. Changes are coalesced
for 750 milliseconds and use the same bounded, cancelable refresh transaction
described above. Repeated saves update the pending change without creating
parallel scans or postponing the coalescing interval indefinitely.

Automatic work waits while you interact with search or move the camera, while
project loading/export is active, and while current-range, streaming-search,
relationship, file-finder, Reading Desk, saved-repository or comparison workflows
are open. These conditions are checked again before installing the replacement.
Open captured and pinned readers keep their original bytes, selection and
navigation. A successful replacement restarts project search under the new
catalog authority.

A newer filesystem event, queued watcher hint, changed grant/root or newly
opened protected workflow prevents an older automatic candidate from replacing
the project. The latest observed change stays pending for a later available
turn. A partial, failed or canceled attempt is not retried indefinitely without
a new change: the notice offers **Refresh project** for an explicit retry or
continued discovery. Partial discovery still cannot establish deletion.

**Pause live refresh** turns the option off and cancels an automatic attempt
while its entered work drains. Turning the toggle off leaves a manual refresh
under its existing explicit cancellation control. Unavailable monitoring or a
moved root suspends automatic work; choosing the folder again restores the
normal access and monitoring flow. Native lifecycle tests cover coalescing,
protected workflows, new-event publication races and retained-reader continuity;
physical-Mac qualification remains pending.

### Opening a source file

```sh
"$APP/Contents/MacOS/fcb" open /absolute/path/to/src/main.rs
"$APP/Contents/MacOS/fcb" open /absolute/path/to/src/main.rs --line 120
"$APP/Contents/MacOS/fcb" open --line 120 -- -notes.rs
```

A regular-file request opens its **immediate parent directory** as the project
and selects that filename once the project root is ready. It does not walk
ancestors looking for a repository root, prepare all source previews, or execute
anything from the project. Parent-directory metadata discovery is part of this
native operation; use `read FILE` or `open FILE --json` for a file-only headless
read without that discovery.

The filename is passed as a bounded hex encoding of its original UTF-8 bytes.
The native endpoint accepts it only against the matching established root,
then opens that exact single-component filename through the retained reader.
Quoting, spaces, tabs, newlines and native
backslashes do not turn into command syntax. Unicode-equivalent but byte-distinct
filenames are not interchanged. A filename is a request for a **new capture**,
not an exact anchor into bytes observed by the launcher.

An explicitly named file does not wait for the optional 20,000-entry atlas
catalog and remains openable when discovery ignores or display filters hide it.
Normal source admission still applies: the retained reader accepts a complete
regular-file observation up to 32 MiB, with no prefix substituted for an
over-limit or failed capture. The startup request is consumed once under the
matching root; project replacement or refresh cannot replay it. It is never
persisted as a filename preference.

`--line N` selects one-based physical line N at Unicode scalar column one using
the reader's checked position service over that same immutable capture. The
native caret uses the validated source-to-UTF-16 mapping. Zero, signed,
noncanonical, repeated and overflowing line arguments are rejected. If the
line cannot be resolved, the native reader keeps its captured first page and
reports the requested line failure. Canceling or opening another source revokes
pending line publication. Refresh from disk starts new capture history without
replaying the startup location. For headless line output, use
`fcb open FILE --line N --json` or `fcb read FILE --line N`.

File requests require the additional `fcb-launch-file-v1` bundle marker. Rebuild
older bundles; the launcher refuses a file request instead of silently dropping
its selection. Line requests additionally require `fcb-launch-line-v1`, so an
older file-capable bundle cannot silently open at line one. Project-only older
bundles retain their directory-launch behavior.
Sandboxed bundles advertising `fcb-launch-document-v1` can receive a single
file as a macOS open event. This opens the independent native file reader. The
event carries no initial line, so the CLI refuses `--line` on that route.

The Foundation-only endpoint regressions are in
`tests/AtlasStartupFileRegressionTests.swift`, compiled together with
`swiftui/AtlasProjectCatalog.swift` in the configured qualification lane. Rust
launcher tests remain in `crates/fcb-app/src/native_launch.rs`. The production
reader startup/cancellation tests are in `tests/AtlasReaderStartupRegressionTests.swift`,
using the existing `AtlasReaderRefreshFixture.swift` with the production reader
model, coordinator and queue. The existing `swiftui/tests/test-project-catalog.sh`
and `swiftui/tests/test-reader-position.sh` runners include these fixtures for
the strict-RCH qualification lane. Neither these
unexecuted suites nor portable packaging checks qualify native file activation
on a physical Mac.

`CLI_NATIVE_LAUNCH_SUBMITTED` means Launch Services accepted the handoff, **not**
that project discovery finished or a frame was presented. A canceled/timed-out
handoff can already have launched a window; inspect it before retrying. The
launcher reaps only its own `open` helper, never that window. Native compilation,
physical-Mac launch tests and product-gate qualification remain pending.

The portable packaging contract checks can be run with:

```sh
python3 scripts/test_native_launch_packaging.py
```

They execute the actual packaging scripts with fake compiler/signing tools and
retain their fixture logs. They establish packaging control flow, not native
compilation, code-signing validity, Launch Services behavior or rendering.

## Saving the current project

Open **Saved Repository → Save current project…** to choose a new FCBS archive
destination. The action captures current on-disk observations using repository
ignore rules. **Capture limits → Standard** remains the default: 20,000 known
files, 1 MiB per member and 64 MiB of total captured source. Choose **Large
workspace** explicitly to allow 65,536 known files, 32 MiB per member and 1 GiB
of total captured source. The chosen limits are frozen into the save-panel
request and shown before saving. Source bytes and filenames are stored as plaintext. The
receipt reports captured and unavailable members, discovery coverage and the
actual destination effect, including when cancellation arrives after writing.
Existing destinations are never overwritten. **Open saved archive** opens the
completed saved observation independently of subsequent live edits.

The shared native/CLI writer captures and writes one member at a time. It
retains bounded discovery metadata and the current member, then releases that
member before capturing the next. Finalization hashes the output
in bounded chunks. It does not retain every captured file or a whole encoded
archive in memory. The FCBS format and checksum remain compatible with existing
archives, and the 256 MiB managed budget stays unchanged. Each member's working
overlap is reserved before reading; unavailable and over-budget members remain
explicit. Cancellation during a streamed write reports an incomplete destination;
a completed write keeps its distinct synchronization outcome.

Saved Repository and saved-capture comparisons open the paged profile: up to
1 GiB of source and 16 MiB of archive overhead. Ordinary opening validates the
entire selected archive in bounded chunks and retains its directory. The trusted
catalog route below can avoid that initial source-body scan. A selected captured member
can open independently up to 32 MiB; source search, copying, indexing and
structural extraction keep their separate work/output budgets. Larger archive
admission does not silently widen those operations. Existing compact archives
continue to open unchanged.

`crates/fcb-app/tests/snapshot_export_capacity.rs` covers production-host capture
capacity and partial quotas. C-boundary regressions save a member beyond both
the previous 1 MiB archive member limit and the 4 MiB text-transfer limit, then
open it through saved and comparison readers after a live edit. Swift fixtures
cover explicit preset forwarding, receipt bounds, full-width archive metadata
and cancellation effects. These are unexecuted code-first regressions;
independent batch verification and physical-Mac execution remain pending.

## Opening saved archives with a trusted catalog

In **Saved Repository**, open an FCBS archive normally and choose **Save opening
catalog…**. Select a new FCBC destination, then retain the displayed **Full
catalog SHA-256** separately in trusted state. This pin authenticates the entire
catalog file. It differs from the page-manifest pin used by a saved search index.

Catalog creation uses the already validated directory and held archive identity;
it does not reopen the original source pathname or read member payloads again.
The catalog records native paths, source digests, lengths, offsets and discovery
coverage without copying source payloads. It remains sensitive, unencrypted
metadata. A catalog-opened session cannot create another catalog: open the
archive normally first to establish full-body validation.

For later use, paste that trusted pin into **Trusted full FCBC catalog SHA-256**
and choose **Open archive with catalog…**. Select the FCBS archive, then its FCBC
catalog. The worker authenticates the complete catalog before opening the
archive. It then checks **24 header bytes and 32 footer bytes**, archive length
and an EOF probe. The app displays catalog bytes and archive bytes separately.
The catalog is still read in full; 56 bytes describes only source-archive opening
I/O. The archive body is not rehashed during this route.

Every member loaded for reading, searching or exact-hit activation still passes
the existing source-digest verification. Unread corruption can remain unknown;
trusted metadata and complete query coverage do not establish the current health
of every archive byte. Historical incomplete discovery and unavailable captures
keep their original meaning. Catalogs can be combined with a separately trusted
saved search index; they do not replace its independent pin or exact matcher.

The prior archive, accepted query and readers remain available until the new
archive's opening proof and first member page are accepted. A bad pin, wrong
archive, malformed response or cancellation preserves that prior state. There
is no inferred sidecar, generated expected pin or fallback to a different opening
route. Both input grants remain held through entered work; the catalog grant is
released after the worker drains, while the archive grant follows the retained
session and its readers.

Saving is create-only and does not attach or open the output. Its receipt
separates no creation, incomplete creation, complete bytes with unconfirmed
synchronization, and synchronization-requested completion. **Reload catalog
receipt** recovers that immutable result after a lost reply without repeating the
write. An unknown outcome blocks reuse of the same destination; an explicit
retry requires a different new filename. Late cancellation can leave a complete
artifact. Inspect the reported destination
before choosing a new filename; these receipts do not qualify power-loss safety.

Catalog files are capped at **16 MiB**, with at most **131,072 read calls** in
chunks no larger than **64 KiB**. Metadata, current search/index state and write
buffers share the saved session's **256 MiB** managed limit. The existing archive
profile remains 65,536 members, 32 MiB per member and 1 GiB of source. This is an
opening improvement within those bounds, without a measured wall-clock claim.

The production host and C ABI regressions are in
`crates/fcb-app/tests/saved_repository_catalog.rs` and
`crates/fcb-bridge/src/saved_catalog_ffi_tests.rs`. The native harness
`swiftui/tests/test-saved-catalog.sh` covers typed proofs, retained state,
cancellation, access lifetimes and receipt-only recovery; the existing bridge
harness covers C argument ownership and marshaling. These regression sources
await independent strict-RCH execution and physical-Mac qualification. See the
[shared catalog contract](../../crates/fcb-app/SNAPSHOT_CATALOGS.md) for CLI use
and trust boundaries.

## Finding filenames in a saved repository

Open an FCBS archive in **Saved Repository** and use **Find filename or path**
in the **Saved members** sidebar. **Exact**, **Prefix** and **Fuzzy** use the
shared ranked path engine over every recorded member, including files whose
source was unavailable when the archive was created. **Match case** is optional;
the default uses Unicode scalar lowercase matching without normalization.
Finding names and paging results use archive metadata only.

The finder retains up to 256 ranked names. **Next names** and **Previous names**
browse that accepted ranking; **Read** verifies and opens the selected captured
member in an independent reader. Selecting a name also makes that member
available to the documentation and import direction filters, even when it is
outside the ordinary member page. Unavailable entries remain visible with their
recorded reason and cannot open a source reader. Original native filename bytes
remain the identity behind the escaped display label.

Partial filename results show how much of the saved manifest was examined.
**Search more** repeats the same accepted query with a larger bounded allowance,
keeping the current results available through failed or canceled replacements.
A complete ranking with more than 256 matches reports its separate retention
limit. Narrow the query to reach other matches. Historical incomplete project
discovery remains distinct from searching all names actually in the archive.

Changing query options disables the previous rows until **Find** runs again;
**Use accepted query** restores their options without searching. **Reload names**
recovers retained results after an unavailable reply. **Clear** removes filename
results independently of source searches and relationship inventories. Activated
readers remain usable after clearing results or closing the archive. Host, C ABI
and native regression cases cover these flows; independent executable
verification and physical-Mac qualification remain pending.

## Searching saved repository text

Open **Saved Repository → Search → Literal** to search the captured FCBS archive.
**Match case** starts enabled. Turn it off for the same Unicode scalar lowercase
matching used by live text search; neither mode applies full case folding,
canonical normalization, or expression syntax. **Count all matches** remains
independent of the 4,096 retained result limit and does not turn partial archive
coverage into a complete count.

Literal queries may use a compatible attached index to eliminate candidates
within the selected scope; remaining members are verified directly. Lowercase
matching uses compatible ASCII case variants where supported and source
fallback elsewhere. The accepted query's scope and case policy follow its
counts, result pages and source activation. Changing the draft's policy or
scope disables actions on the previous results; **Use accepted query** restores
those inputs without rescanning.

**Read source** opens the exact original-byte occurrence, preserving the actual
UTF-8 or UTF-16 spelling even when the query matches a lowercase expansion.
The source reader remains independently usable after the archive closes.
Case/mode, byte-witness, index-bypass, cancellation and native ABI regressions
are included; executable verification remains pending.

Literal, byte and expression queries stream each selected archive member through
bounded buffers; a search step does not load a whole member before it can yield.
Expression predicates share the existing decoder pass. Per-step byte and
read-call allowances cover both matching and digest verification, including
short or interrupted reads.

A member's results and counts become publishable only after its complete
observed byte stream matches the saved SHA-256 digest. Reaching a match limit
or expression work limit still verifies the unread suffix in bounded steps;
it does not silently accept an unverified prefix. Cancellation stops this work
and preserves the prior accepted query and its readers. Search I/O counters
include verification bytes, while scanned-byte counters measure matcher work
and peak-source counters measure occupied input buffers. Opening **Read source**
continues to verify and retain the complete selected capture explicitly.

The **fcb-g50a.1** saved-query streaming slice includes low-memory large-member,
per-step I/O, corrupt-tail, cancellation, expression and retained-reader
regressions. Focused portable Rust diagnostics pass; pinned-toolchain, independent
batch and native qualification remain pending for this checkpoint.

### Searching original bytes

Choose **Saved Repository → Search → Hex bytes** to search the original captured
bytes exactly. Enter hexadecimal pairs such as `00 ff 61`; upper- or lowercase
digits are accepted, and ASCII spaces, tabs or line breaks may separate complete
pairs. Queries admit **1–1,024 actual bytes**, with a 4,096-byte limit on the
editable spelling. Incomplete pairs, other characters and oversized input are
rejected before searching. The accepted query is displayed as canonical
lowercase hex.

This mode can find NUL bytes, binary data, malformed text, encoding markers and
byte fragments inside UTF-8 or UTF-16 units. It compares bytes without decoding,
normalization or case conversion. For example, `41` searches one byte, while
`41 00` searches that exact two-byte sequence; **Literal** continues to search
decoded text across supported encodings.

**Whole archive**, **Selected file** and **Selected file’s folder** scopes,
**Count all matches**, the 4,096-match retained window, metadata pages and
**Later matches** use the existing saved query machinery. Overlapping
occurrences count separately. An attached FCBD index can eliminate candidates
through compatible original-byte postings, with exact fallback for short
needles and uncovered members. Unavailable captures and incomplete discovery
still prevent a complete count where they affect the chosen scope.

**Read source** verifies the selected member digest and the exact matched bytes
before opening an independent retained reader. Its saved-match panel shows the
query, original range and authoritative hexadecimal witness. **Copy match bytes
(hex)** copies those bytes; **Keep saved match in Desk** uses the existing
retained-range workflow and its limits. The surrounding reader page is decoded
independently: a BOM or partial character can fall outside its adjusted visible
text. Such a match remains an exact byte range and does not acquire a fabricated
text selection.

The accepted query keeps its byte mode, needle, scope, count policy and index
provenance through metadata paging, lost replies and failed or canceled
replacement. **Use accepted query** restores those controls, including the
mode. Later windows submit the accepted bytes and scope in a fresh generation.
Already opened readers remain usable after query replacement or archive close;
opening a new reader still rejects backing bytes that changed.

The focused native tests are in `swiftui/tests/AtlasSavedRawSearchTests.swift`
and run through the existing `test-saved-search.sh` harness. C fixtures exercise
binary pointers, embedded NUL, raw paths, full-width identities/offsets and owned
reply retirement. Production host and real C ABI regressions are in
`crates/fcb-app/tests/saved_raw_search.rs` and
`crates/fcb-bridge/src/saved_raw_search_ffi_tests.rs`. They include direct/indexed
oracle equivalence, overlapping windows, corruption, cancellation, BOM-only
captures and split code units. These are code-first regression sources;
strict-RCH execution and physical-Mac qualification remain pending.

### Saved search scope

The scope menu above **Literal**, **Hex bytes**, **Expression**, **Symbols**,
**Headings**, and **Occurrences** applies to every mode. Choose **Whole archive**, or select a
member in **Files** and choose **Selected file** or **Selected file’s folder**.
A folder includes its descendants at a raw path-component boundary; a similarly
named sibling folder is excluded. Exact-file scope preserves the member's
original path bytes, including non-UTF-8 names.

Literal, byte and expression coverage reports selected recorded and captured
members. Unavailable captures outside that selection do not make its count
partial. A known exact member has closed membership even when archive discovery
was interrupted; folder and whole-archive searches retain that discovery
limitation, and an unknown exact member does not claim complete absence.
Archive-wide coverage remains visible separately. Expression `path:` and
`lang:` filters further narrow the selected scope before source reads.

Scope belongs to each accepted query and stays fixed across metadata pages,
**Later matches**, index attachment changes and source activation. Editing the
scope makes earlier rows inactive until the accepted inputs are restored or a
replacement search succeeds. Lost replies and cancellation recover the
accepted scope without repeating the scan. Reader receipts must echo the same
raw selection before exact source navigation is admitted; already opened
readers remain independent when the archive is replaced or closed.

Native regression source covers scoped indexed counting, metadata pages and
later windows, raw path boundaries, exact-member coverage in incomplete
archives, draft changes, lost/canceled replacements, forged scope receipts and
UTF-8/UTF-16 reader witnesses. C fixtures cover raw path bytes, whole-archive
null/zero framing, full-width offsets and owned-response cleanup. These additions
have been reviewed as source; executable Swift and physical-Mac verification
remain pending.

### Saved result windows

Literal, expression, symbol, Markdown heading and identifier-occurrence results
offer **First matches**, **Earlier matches** and **Later matches**, alongside
the ordinary **Previous page** and **Next page** controls. Each result window
retains at most 4,096 hits. Later follows the producer's verified match offset,
so results beyond the first retained table—including more than 4,096 identifier
occurrences in one member—remain reachable without increasing that cap.

Earlier repeats the accepted query up to 4,096 qualified positions earlier;
First returns to offset zero. The displayed skipped count belongs to the current
window. Each new window uses a fresh query generation and freezes the accepted
query, raw member scope, matching/count policy and source budget. It revalidates the opened
archive's captured members and rechecks whole-member expression predicates;
it never opens a current-project path.

Counts include skipped matches, while complete coverage and evidence of later
matches remain separate. After cancellation or a failed/lost reply, the browser
reconciles the host's accepted table without repeating the scan. Already opened
readers remain usable. Previous/Next page within one retained window still reads
only metadata.

## Searching saved repository structure

Open **Saved Repository**, choose an FCBS archive, and use **Search** to select
**Symbols**, **Headings**, or **Occurrences**. The shared scope menu selects the
whole archive, a folder, or one exact member. Search runs on the worker over
verified captured bytes; saved member names are labels and never open
working-tree paths.

| Mode | Matching and evidence | Per-member source limit |
| --- | --- | --- |
| Symbols | Exact, prefix, or contains matching against shared outline names, including qualified names. Rust, Python, JavaScript, TypeScript, Go, C/C++, Swift, Java and C# declarations are heuristic candidates. | 1 MiB |
| Headings | Exact, prefix, or contains matching against FrankenMarkdown heading titles. Results retain duplicate-aware slugs and qualified original source ranges. | 512 KiB of original and decoded UTF-8 source |
| Occurrences | One exact identifier token, including spelling matches in declarations, comments and string literals. Supported UTF-8 and BOM-marked UTF-16 keep their original byte coordinates. | 32 MiB |

Symbols and retained-reader **Outline** independently admit up to **1 MiB** of
original bytes and **1 MiB** of decoded UTF-8, with at most **65,536 physical
lines**. UTF-16 source keeps original byte coordinates. Symbol queries retain
up to **4,096 matching candidates per window**, applying the name filter during
extraction so later declarations remain reachable. Outline keeps its bounded
inventory. Language-specific complexity limits still apply; refused files
remain readable and search coverage identifies the omission. This expansion
requires independent executable and physical-Mac verification.

These evidence levels remain visible in each result. Symbols and occurrences do
not claim compiler binding or a call graph. Search preserves Unicode spelling
without normalization. Each request accepts up to 1,024 UTF-8 query bytes,
retains up to 4,096 results, and reads at most 64 MiB of aggregate member source.

**Match case** controls symbol and heading searches. Turn it off for Unicode
lowercase matching. The result keeps its original spelling and source range.
Occurrences always use the exact token spelling.

**Count all matches** keeps scanning after the window fills, within the same
source and extraction limits. The result shows an exact total when coverage is
complete and a lower bound otherwise. Omitted row metadata can prevent opening
a result even when its match was counted. **Later matches** starts at the first
candidate beyond the retained window.

The coverage summary distinguishes unsupported language or decoding,
unavailable captures, per-member source limits, extractor limits, omitted
metadata, a result cap and an exhausted aggregate source budget. It reports
how many manifest members were visited. **Complete extraction processing**
describes the admitted extraction pass, not semantic completeness. Incomplete
archive discovery also keeps coverage partial; empty partial results cannot
establish that a name is absent.

Choose **Read source** to reverify the selected saved member and transfer it to
an independent retained reader. Symbol query text may be a qualified name while
the selected source bytes contain only its local name. Heading ranges can
include Markdown syntax. Ranges up to 2,048 bytes expose an exact original-byte
selection witness; larger targets open a bounded 16 KiB context window and
retain their full target range for navigation. Opened readers keep their own
capture after the archive closes, and can be pinned or kept in the Reading Desk.

Symbol and parent IDs identify declaration ordinals within the original source,
including declarations after the first 4,096 entries. A result carries its own
bounded lexical ancestry evidence when its parents are outside the retained
window. Opening it verifies the accepted result identity and original name or
declaration range against the retained capture; it does not depend on rebuilding
the first Outline page. Later windows keep these IDs and source coordinates.

Editing the query, mode, matching options or count policy disables actions on earlier
rows. **Use accepted query** restores their exact accepted inputs. Pagination
and **Reload results** read retained metadata without repeating extraction.
Failed or canceled replacements preserve the previous accepted structural
query when its state can be verified. Structural results have their own
generation namespace; clearing them leaves accepted literal and expression
results, documentation links and independent readers available.

The shared engine, host and C boundary have structural-search regression cases.
The native decoder/model/retained-reader cases are included in
`swiftui/tests/test-saved-search.sh`, using the shared saved-repository fixture.
They cover qualified names whose source spelling differs, headings, UTF-16
occurrences, large target ranges, partial coverage, independent generations,
lost replies, cancellation and stale or forged activation receipts. Executable
Rust/Swift verification and physical-Mac qualification remain pending.

## Qualified declaration search

In **Symbols**, use captured parent names to distinguish declarations that share
a leaf name. For example, `api::run` selects a Rust function in the named
`api` module, while `Service.run` selects a Python method in the named
`Service` class. Rust and C++ use `::`; the other supported declaration
languages use `.` where the extractor has named lexical parents.

| Query and rule | Matching behavior |
| --- | --- |
| `run`, Exact | Keep the existing bare-name search. |
| `Service.run`, Exact | Match that complete parent and leaf, including a suffix of `Outer.Service.run`. |
| `Service.ru`, Prefix | Match the complete parent and a leaf beginning with `ru`. |
| `Service.unn`, Contains | Match the complete parent and a leaf containing `unn`. |

Every written ancestor must match a complete component. Go struct fields,
embedded field names and explicit interface methods have their named type as a
parent, so `Server.Port` and `Service.Read` find those members. Promoted members,
package ownership and out-of-line receiver types are not inferred.

For an out-of-line C++ definition such as `int net::Client::read() { … }`,
search for `net::Client::read` or `Client::read` to open the definition at
the captured `read` token. Constructors and destructors accept the same
written scope. Whitespace and comments between components do not affect
matching. The result uses the qualifier spelled in the declarator and keeps
the outline parent from the enclosing source. Templates in the qualifier
leave the callable available by its bare name.

For C and C++ enums, `State::Ready` finds the enumerator and selects its
original name bytes. `api::State::Ready` distinguishes two enums with the same
name. A single plain typedef alias can supply the name of an anonymous enum.
A standalone anonymous enum exposes its members in the enclosing outline.
Enumerator attributes and supported initializer text belong to the declaration
range. Groups such as `mask(1, 2)` stay opaque. An unparenthesized template
or comparison using `<`, a conditional `?:`, or a macro-shaped enumerator can
leave that member and subsequent members of the same enum undiscovered.

Rust supports `Service::run` and `api::Service::run` for an explicit unqualified
inherent target, including `impl<T> Service<T> where T: Clone`. The extractor
records the actual target token separately from the synthesized impl label;
the label and exact method-name selection stay unchanged. Trait implementations
and qualified/projected or compound targets remain boundaries. An unknown scope
is never skipped. These remain lexical declaration candidates, not compiler
bindings.

Live atlas search, **Search project structure…**, and Saved Repository share
this behavior. **Match case** now controls live Symbols and Headings as well as
the catalog and saved routes. Turning it off compares Unicode scalar lowercase
while preserving source spelling and exact byte ranges.

Results show the qualified label when available. **Read source** still opens
the exact captured leaf name, with its original UTF-8/UTF-16 selection; ancestry
is not inserted into source text. Retained result identities include the
qualification, so a changed or forged ancestry receipt cannot activate a
different accepted result.

Qualified labels have a 4,096-byte UTF-8 limit within the existing metadata
budget. A bare-name result can remain available without an oversized optional
label. A result found only through qualification is counted but omitted when its
ancestry receipt cannot fit; the coverage summary reports the metadata omission.
Legacy results without qualification remain readable.

Regression sources exercise shared validation, live/captured/catalog/saved
responses, exact source receipts, case-policy echoes, metadata accounting,
malformed qualification, and retained-reader activation. Executable and
physical-Mac qualification remain pending.

## Recovering Reading Desk work

Open **Reading Desk → Recovery… → Enable automatic recovery** to keep local
copies of that desk's captured sources, bookmarks, reading locations and
accepted notes. This is an explicit choice for each open desk. Constructing the
model, opening a repository or merely listing recovery copies does not enable
writes. Copies live in the app's private Application Support folder and are
**unencrypted**. Text still in an open note editor is not included until its
change has been accepted by the desk.

Automatic saves coalesce nearby accepted changes and run on the existing desk
I/O worker. A verified save protects only the exact revision it captured. A
newer edit, an unverified mutation, or an unconfirmed write keeps the existing
close/quit protection active. **Pause automatic recovery** preserves existing
copies. **Save recovery copy now** and **Retry recovery save** let you request
an immediate attempt; **Save new checkpoint…** remains available for an explicit
destination outside the recovery store.

The store keeps the two latest confirmed copies for each desk, with at most
eight desk sessions and 256 MiB in total. Each checkpoint is limited to 64 MiB;
admission reserves space for a new candidate before writing, including overlap
with earlier copies. A successful replacement is published only after the
checkpoint and its separate commit record have been synchronized. It never
evicts another desk's notes to make space. Interrupted or unconfirmed generations
remain visible for inspection and explicit deletion instead of silently consuming
all available capacity. Their source-byte count is unknown until core validation.

A confirmed copy must pass a full checksum check against its original save
receipt, including every captured source and note byte. The core streams this
check through the already-open file descriptor with at most 64 KiB of scratch
space. A damaged body with an intact checksum trailer becomes unconfirmed;
it cannot displace an earlier intact backup during rotation. If verification
is unavailable, the store cannot confirm or automatically retire those copies.

Use **Refresh copies**, select a copy and choose **Open copy…** to restore. A
populated desk requires review before replacement, and an open note editor must
be finished or dismissed first. The core validates saved bytes before adoption;
source paths inside the checkpoint grant no working-tree access. Restoring an
unconfirmed copy still requires a new confirmed save before the desk is treated
as safely persisted. A missing or incomplete payload is delete-only. Deleting
the current persistence copy, or an uncertain deletion outcome, restores the
desk's unsaved-work protection when no other confirmed checkpoint covers it.

Private file permissions, descriptor-relative no-follow operations and a
cross-process lock protect store-owned I/O. Checksum verification uses the pinned
file descriptor without changing its cursor. Save and restore still pass paths
to the native bridge, bracketed by directory identity checks; this is not a
confinement claim against a hostile process running as the same user. Filesystem
and injected model regressions cover body corruption, rotation, quotas,
interrupted copies, accepted revisions, cancellation, lost replies and close
protection. Their execution through the
required verifier, app-bundle compilation and physical-Mac qualification remain
pending. The focused fixtures are in `swiftui/tests/test-desk-recovery-store.sh`
and `swiftui/tests/test-reading-desk.sh`; the existing desk close, note and reader
suites compile the same recovery-enabled model.

## Navigating C and C++ declarations

C and C++ **Symbols** search and retained-reader **Outline** use the pinned
FrankenMarkdown C++ lexer. Comments, quoted literals and raw strings stay
opaque. The shared recognizer follows namespace and type scopes to find
ordinary function definitions and header prototypes, methods, constructors,
destructors, named classes/structs/enums and supported type aliases. Function
bodies and variable initializers cannot contribute declaration-looking decoys.

Each candidate keeps a separate exact name range and declaration range in the
retained capture. Selecting a method highlights its name; copying its
declaration includes its recognized body. Both UTF-8 and BOM-marked UTF-16
preserve original bytes. The same route serves live project search, saved
repositories and retained readers, including captures whose live files have
changed or whose original directory no longer exists.

The language picker calls this **C / C++**. Case-insensitive `.c`, `.h`,
`.cpp`, `.cc`, `.cxx` and `.hpp` filenames use the canonical `cpp` route.
Candidates remain **heuristic outline candidates**: no preprocessor execution,
macro expansion, compiler name binding or complete declaration inventory is
claimed. Function pointer declarators, overloaded operators and advanced
constraint syntax are outside the recognized subset. Conditional branches are
not evaluated; a lexical declaration is not proof that a compiler enables it.

The shared limits are 1 MiB each of original and decoded source, 65,536
physical lines and 4,096 retained rows, with bounded scope depth. Unsupported lexical transformations and malformed delimiters fail
explicitly while ordinary source reading remains available. Authored regressions
cover comment/raw-string decoys, nested methods, header declarations, exact
UTF-16 names, saved archives and opening a retained search result after a live
edit. Independent executable and physical-Mac verification remain pending.

## Navigating Python declarations

Python **Symbols** search and retained-reader **Outline** recognize `class`,
`def` and `async def` candidates through the pinned FrankenMarkdown lexer.
Comments, docstrings, raw/bytes/formatted strings and multiline expression
contents stay opaque, so declaration-looking text inside them cannot create
false navigation entries.

The bounded recognizer follows logical statements and indentation iteratively.
It supports multiline signatures, explicit line continuations, decorators before
declarations, generic type-parameter headers, nested classes and functions, and
methods under classes. Names have exact ranges separate from the declaration
range; copying a declaration includes its recognized indented body. Both UTF-8
and BOM-marked UTF-16 copies retain the original captured bytes after live files
change. Live projects, saved repositories and retained readers share the route.

Search also finds direct class fields such as `Record.path`, including dataclass
annotations and fields initialized with `field(...)`. At module scope it finds
annotated names and ASCII uppercase bindings such as `MAX_SIZE`. Explicit
`type Pair[T] = tuple[T, T]` aliases are searchable at module or class scope.
Selecting a field opens its original name, and its declaration range includes
a multiline annotation or initializer. Method locals, destructuring, chained
targets and assignments inside conditional suites are outside this subset.

These are **heuristic outline candidates**. Decorators and initializers stay
unevaluated. LF/CRLF input, space/tab indentation, 1 MiB each of original
and decoded source, 65,536 physical lines, bounded scopes and bounded output
define the supported subset.
Incomplete strings, mismatched delimiters, unsupported whitespace and incomplete
declaration headers fail explicitly while the ordinary source reader remains
available. Unit regressions and a C-ABI retained-reader journey cover opaque
strings, nested declarations, cancellation and UTF-16 name/body copying;
executable and physical-Mac qualification remain pending.

## Navigating Go declarations

**Symbols** search and retained-reader **Outline** now use the shared
FrankenMarkdown Go lexer to recognize declaration candidates. Comments, raw
strings, interpreted strings and rune literals cannot create outline entries
from declaration-looking text.

The supported navigation subset includes package-level functions and methods,
generic functions, individual and grouped type declarations, and grouped or
individual `const`/`var` bindings. Generic parameters stay outside the selected
name. Struct and interface declarations have distinct kinds; their fields and
methods, function-local declarations and initializer bodies remain opaque.
Receiver methods are listed as method candidates without claiming that a
receiver has been resolved to a particular type.

Selecting a result highlights its exact name in the same retained capture.
Copying the declaration uses its captured source range, including a recognized
function body. UTF-8 and BOM-marked UTF-16 preserve original-byte selection and
copying even after the working-tree file changes. Live workspace search, saved
repository search and retained outlines use the same adapter.

These remain **heuristic outline candidates**, not compiler definitions or a
complete package inventory. The shared 1 MiB original/decoded-source,
65,536 physical-line and 4,096-row window limits apply. Unsupported or malformed lexical context is
reported explicitly, with the ordinary source reader still available. Focused
unit and live/saved-to-retained-reader regressions are included; executable and
physical-Mac qualification remain pending.

## Navigating Swift declarations

Swift source now participates in **Symbols** searches in live projects and saved
repositories, and in the retained reader and Reading Desk **Outline** tools.
The reader infers Swift from the filename (including an uppercase suffix); its
language selector also offers **swift** for captures with another extension.
Choose a candidate to select its original name bytes, or copy its declaration
evidence from the same retained capture. UTF-8 BOM and BOM-marked UTF-16 captures
preserve their original byte coordinates.

The Swift route recognizes structs, classes, actors, enums, protocols,
extensions, nested types, functions, methods, initializers, deinitializers,
subscripts, simple stored/computed properties and type aliases. Protocol
requirements without bodies remain navigable. Single escaped identifiers select
the spelling inside their backticks; qualified extension names retain their
complete original spelling. Access modifiers, attributes and generic signatures
do not change the candidate's identity.

The pinned FrankenMarkdown Swift lexer owns comment and string boundaries.
Nested comments, raw/multiline strings, imports, function bodies, property
bodies and closures do not contribute declarations. This is a conservative
declaration recognizer: local declarations, enum cases, tuple and secondary
comma-separated bindings, macro expansion and compiler name resolution are
outside its scope. It does not evaluate conditional compilation or claim a
complete Swift grammar or symbol inventory.

The shared 1 MiB original/decoded-source, 65,536-line and 4,096-row window limits
apply. Swift additionally caps delimiter nesting at 128 and a retained name at
4,096 UTF-8 bytes. Mismatched or unclosed delimiters produce an explicit
extraction refusal while the source remains readable; reaching the item limit
keeps the existing partial-result label. Cancellation and replaced query
generations retain the existing reader/session authority checks.

Regression cases cover actual extraction, CLI file/workspace/offline-archive
routes, retained-reader selection and copy, original UTF-16 offsets, protocol
requirements, opaque syntax, limits and cancellation. The native decoder admits
the Swift language without changing evidence or capture validation. These
cases are authored; executable Rust/Swift verification and physical-Mac
qualification remain pending.

## Navigating Java and C# declarations

Java and C# source now participates in **Symbols** searches in live projects,
retained indexes and saved repositories, and in retained-reader and Reading Desk
**Outline** tools. Filenames ending in `.java` or `.cs` select the language,
including uppercase suffixes. The reader also offers **Java** and **C#** for
captures with another extension. The headless language selectors are `java`
and `csharp` (`cs` and `c#` are aliases).

| Language | Navigable declaration candidates |
| --- | --- |
| Java | Classes, interfaces, enums, records, annotation types, nested types, ordinary and compact constructors, methods, generic methods, interface/abstract signatures and annotation member defaults. |
| C# | Block and file-scoped namespaces, classes, structs, interfaces, enums, records, nested types, constructors, generic methods, explicit-interface methods, tuple-returning methods and accessor/expression-bodied properties. |

Choosing a candidate selects its exact original name bytes; declaration copying
uses the same captured source. UTF-8 BOM and BOM-marked UTF-16 in both byte
orders preserve their original coordinates. A C# `@name` selects the name after
the escape prefix; a dotted namespace preserves its full source spelling,
including intervening separators and spacing.

The existing FrankenMarkdown lexers own comments, strings, text blocks,
interpolation and token boundaries. Method bodies, field initializers, local
declarations and enum constants do not contribute candidates. Fields, delegates,
events, indexers, destructors and operator declarations are outside this slice.
C# conditional compilation is not evaluated. Every result remains a
`heuristic-outline-candidate`, without compiler binding or an exhaustive
symbol-inventory claim.

The shared limits are 1 MiB each of original and decoded source, 65,536 physical
lines, 4,096 retained rows, 128 delimiter/scope levels and 4,096 UTF-8 bytes per
retained name.
Unbalanced delimiters fail closed. Java pre-token Unicode escapes and
unsupported line terminators, and C# identifier escapes outside opaque
comments/strings, return `SYMBOL_UNSUPPORTED_LEXICAL_CONTEXT`. Refusal leaves
the source readable and keeps search coverage explicitly incomplete.

Authored regressions exercise the shared extractor, CLI file/workspace/offline
archive routes, live and indexed structural search, retained C-bridge selection
and copy, and strict native language admission. Independent executable and
physical-Mac verification remain pending.

## Following documentation chains in a saved repository

Open an FCBS archive in **Saved Repository** and choose **Build links and
backlinks** in **Documentation links**. Select a member on the left to inspect
its **Outgoing** links or **Backlinks**. A member with captured source bytes
also supports **Linked descendants**, **Link ancestors** and **Link cycle**.
These views use the archive's accepted Markdown-link inventory and the same
first-party graph kernel as live project navigation.

Descendants follow captured destinations transitively; ancestors find captured
documents that can reach the selected file. Each result retains its original
link occurrence, whole-document evidence and minimum source-document depth.
Ancestor depths count hops **to** the selected file; descendant depths count
hops **from** it. **Link cycle** shows links in the selected file's strongly
connected component when it belongs to a cycle, including a self-link. The
cycle indicator describes the selected file's membership; an unrelated or
downstream cycle does not change that answer.

Choose **Explain path** on a graph row to follow a shortest directed chain.
For ancestors, the chain runs from the row's source document to the selected
file; for descendants and cycles, it runs from the selected file to the row's
target. Each link costs one hop. Ties follow ascending file IDs and the first
retained occurrence for parallel links. Hop order can therefore differ from
the inventory's link-ID order. **Previous steps**, **Next steps** and **Back
to links** preserve the originating graph page. Previous/next navigation uses
actual returned page boundaries, including pages shortened by the response
byte allowance.

Every step offers the existing **Read source document** and captured-target
actions. Source evidence opens the exact archived Markdown bytes; qualified
heading and source-line destinations retain their original selections.
Independent readers remain usable after closing the archive. Missing or
uncaptured destinations cannot become path endpoints, including a same-member
zero-hop request. A zero-hop path means the captured endpoints are identical;
it does not establish a cycle.

Graph and path requests read accepted metadata only. Their coverage summary
keeps extraction limits, omitted destinations and incomplete discovery visible;
an absent path applies only to that captured projection. Failed, lost or
canceled query replies preserve the accepted page, while rebuilt inventories
and changed roots retire stale paths. Documentation state remains separate
from import state. Older injected transports retain direct links/backlinks and
do not gain graph capability implicitly.

Rust, C and stdio entrypoints are documented in
[saved documentation chains](../../crates/fcb-app/README.md#follow-documentation-chains-in-a-saved-repository).
Production and focused host, CLI, ABI and native regression sources are
included. The native regression runner is
`swiftui/tests/test-saved-document-graph.sh`; it exercises production wire,
model and reader handoffs with an injected saved transport. Executable and
physical-Mac verification remain pending under the code-first campaign.

## Following imports in a saved repository

Open an FCBS archive in **Saved Repository**, choose **Imports**, and select
**Build imports**. This uses the same Rust, JavaScript/TypeScript/JSX/TSX,
Python, C/C++, Go and Java lexical import engine and finite catalog policies as Project relationships.
The archive supplies both source evidence and target membership; opening an
import does not require a working-tree checkout or grant access to live paths.

**All imports** lists the retained statements. Select a member on the left and
choose **Outgoing** or **Imported by** to inspect either direction. Each row
keeps the original statement and specifier byte ranges and reports whether its
target is captured, unavailable, missing, ambiguous, external or unresolved.
**Read statement** opens the original source near that exact statement range.
**Open target candidate** is available only for a unique captured catalog target.
Both actions reverify the member digest from the already opened archive before
installing an independent reader; in-place corruption never substitutes live
source. Opened readers remain usable after the import inventory or archive closes.

The import direction menu also offers **Dependencies**, **Dependents** and
**Import cycle** for the selected member. Dependencies follows captured target
candidates through every reachable level; Dependents follows them backward to
files that can reach the selected member. Import cycle shows the selected
member's cyclic component, including self-imports. A downstream cycle that does
not return to the selected member is outside that component.

These pages preserve each original statement's ID and exact source actions.
Rows show the source file's minimum import distance from the selected member,
or to it for Dependents. The summary counts reachable captured files, distinct
candidate edges and omitted import occurrences. Missing, unavailable, external,
ambiguous and unresolved targets cannot become graph edges; unparsed sources
remain visible in the existing coverage summary. An empty result describes
only the retained candidate projection. Changing graph modes reads accepted
metadata without loading archive members again. Host, CLI, bridge and native
regression cases are authored; executable and physical-Mac verification remain
pending.

Select **Explain dependency** on a Dependencies, Dependents or Import cycle
row to open **Dependency explanation**. For Dependencies and Import cycle,
the chain runs from the selected member to the row's target; for Dependents,
it runs from the row's source to the selected member. Each hop keeps the
original statement ID and offers **Read statement** and **Open target
candidate**. **Previous steps** and **Next steps** follow the actual returned
page boundaries, and **Back to imports** restores the retained import page.
Canceling or rejecting a page preserves the accepted explanation and its
navigation position. Opened readers remain independent of the explanation.

The explanation chooses the fewest captured candidate edges, charging one
hop per import. Equal-length choices follow ascending file IDs; duplicate
statements for one edge use its first retained occurrence. Rows appear in hop
order, so their original occurrence IDs need not increase. Endpoints at the
same member produce zero hops, which does not establish a cycle. A missing
route describes only the captured candidate projection; omitted targets and
unparsed sources remain explicit coverage limits. Path queries read accepted
metadata without reloading archive payloads. The Reading Desk command is
`saved-import-path TOKEN GEN FROM_MEMBER TO_MEMBER OFFSET COUNT`.

The build processes one source member at a time, admits at most **1 MiB of
original source bytes** and **32 MiB** in aggregate, and retains up to **4,096
import occurrences**. UTF-8 and BOM-marked UTF-16 retain their original
statement and specifier coordinates. These limits apply independently of the
symbol, heading and occurrence search limits.
Accepted inventory data contains metadata, with no retained source payloads.
Pagination and direction changes use that inventory without repeating source
reads. Missing captures, unsupported sources, parser diagnostics, source limits,
row truncation and incomplete archive discovery remain visible coverage limits.
An empty partial result does not establish the absence of incoming imports.

Import builds and clears have their own generation, independent of text,
structural and documentation-link searches. Failed or canceled replacements
preserve the previous accepted inventory; **Reload** reconciles a lost response
with the same open archive. Original UTF-8 and UTF-16 byte evidence, native path
bytes, cancellation, stale identities, corruption and independent reader
lifetimes have host, C-ABI and native regression cases. Executable verification
and physical-Mac qualification remain pending.

## Saved repository search indexes

In **Saved Repository → Search → Literal**, **Expression**, or **Regex**, expand **Saved search index**
and choose **Build and save index…** to create an FCBD index from the archive
already open in the app. Choose a new destination in the save panel. The build
uses the retained archive descriptor and verifies captured members; it does not
reopen the archive's original pathname or read the live project. An existing
destination is never overwritten. The output contains unencrypted source-derived
search data, so choose its destination with the same care as the saved sources.

The native build admits up to **256 KiB per member**, **64 MiB of source** and
**2,097,152 posting pairs**, with a **24 MiB** encoded output ceiling. It uses the
existing bounded resident builder, inversion and demand-paged encoder. Members
outside the build quotas remain explicitly uncovered and can still be searched
by exact source scanning. The receipt shows indexed, uncovered and unavailable
counts and retains the archive's historical discovery completeness.

To update an index for a newer saved capture, first open that **target archive**
in Saved Repository. In **Saved search index**, paste the trusted page-manifest
SHA-256 from the **prior** index's build receipt, then choose **Refresh from prior
index…**. The panels select the prior FCBS archive, its FCBD index, and a new
output destination. The prior pin is separate from the pin used to attach an
index to the current archive. Refresh requires the original trusted pin; it does
not manufacture one by hashing the selected index.

Refresh fully validates the prior archive and verifies every prior posting page
before reusing compatible complete segments. Unchanged content can be reused
after a rename or move, and eligible changed/new members use the existing bounded
builder. Source length, digest and encoding semantics determine reuse. The
target is the archive descriptor already held by the app. Refresh leaves active
searches, the accepted index, and captured readers intact, and creates a new FCBD
artifact for that target. It does not overwrite either prior input or attach the
new index automatically.

The refresh receipt reports reused and rebuilt member counts, reused source
bytes, newly loaded target source bytes, prior archive validation bytes and
verified posting-page bytes. These measurements distinguish construction reuse
from full prior-input validation. Prior page work is limited to **24 MiB**;
archive validation inherits the open session's large-archive limits, and all
retained inputs, outputs and current state share the existing **256 MiB** managed
budget. Refresh uses bounded resident reconstruction; an admission refusal leaves
the old state available. Both input grants are held until the worker drains and
then released; the destination grant remains available for explicit attachment.
Host, real C-ABI and native request/receipt/lifetime regression sources cover this
workflow. Executable and physical-Mac qualification remain pending.

When complete bytes have been written, choose **Attach built index**. This uses
the trusted page-manifest pin returned by the build and revalidates the file and
its exact archive binding. Building alone preserves the current attachment,
search results and captured readers. Keep the displayed **Build receipt SHA-256**
with the FCBD file if it will be attached in another session. To attach an
existing index, paste that trusted pin and choose the file in the same panel.
No index is inferred from a neighboring filename or loaded automatically.

Cancellation waits for entered work to drain. A retained write receipt records
whether nothing was created, an incomplete destination remains, or complete
bytes were written with file/directory synchronization requested. A failed sync
or late cancellation can leave a complete file available for explicit verified
attachment. **Reload write receipt** recovers the same immutable result without
building, writing or rereading source. An uncertain outcome never retries a
write automatically; inspect the destination before choosing another filename.
The app retains destination access through entered work and subsequent explicit
attachment. These receipts do not certify durability across power loss.

The matching CLI can also build an index explicitly; retain its receipt:

```sh
fcb snapshot index build /absolute/path/source.fcbs \
  --output /absolute/path/search.fcbd --paged --json
```

Use the receipt's `index_digest` when `index_pin_scope` is
`page-manifest-envelope-sha256`. This pins the metadata envelope and its page
hashes; a whole-file checksum is a different value. Native attachment reads the
bounded manifest and keeps a 64 KiB page cache. Posting pages are verified when
read, and candidate matches still verify the exact saved source. The UI shows
indexed, uncovered and unavailable member counts. Short literals, uncovered
members and text encodings without compatible postings retain direct scanning.
Case-insensitive literal searches use bounded case variants for ASCII-qualified
rows, with exact verification of every candidate. Unicode, UTF-16, malformed,
uncovered and legacy rows keep direct scanning. Fresh builds qualify ASCII rows;
older indexes remain readable but need a fresh build to gain this pruning.
Expression searches now use the attached FCBD index for their first positive
term. For example, `"pub fn" Result -unsafe path:src/ lang:rust` can discard an
eligible indexed member that cannot contain `pub fn`; candidates still verify
`Result` and the absence of `unsafe` across the same complete captured member.
Raw file/folder scope and path/language filters apply before this candidate
selection. Short or incompatible primary terms retain exact source fallback.
Structural searches retain direct source extraction. The accepted query reports
which policy actually ran.

Regex searches also use an attached index. The compiled pattern identifies
necessary exact literals and combines them according to its alternatives and
required terms. For example, `(?:TODO|FIXME)[^\n]*` can skip an eligible member
only when the index rules out both markers. Every remaining candidate is
matched against its complete saved source, with results held private until the
entire member passes its saved SHA-256 check. Original
byte ranges, occurrence order and result-window counts use the same matcher as
an unindexed search.

Finite-width patterns such as `needle[0-9]{2}` search saved members up to **32 MiB**
through bounded source windows. Original UTF-8 and BOM-marked UTF-16 coordinates,
cross-window matches and true end-of-member assertions retain their exact meaning.
No whole member is loaded into matcher memory. Unbounded patterns such as
`needle[0-9]+` or `.*` keep the **1 MiB original/decoded** complete-scanner limit;
an explicit bounded repetition, such as `{1,32}`, selects the streaming route
when the compiled pattern fits the shared state limit. The **256 MiB** query
source allowance and **67,108,864**-transition allowance span all selected members.
Later result windows replay the same saved input and count all completed members,
including when no rows are retained. A work or decoding cutoff still verifies the
member's unread suffix for integrity, but contributes no tentative matches or count.
Native receipts accept large original ranges and distinguish these integrity-only
reads from scanned text. Physical-Mac qualification remains pending.

The Regex result summary shows how many members the index excluded without
reading their source and how many require direct checks. Short or unconstrained
patterns, uncovered or malformed text, and encodings without compatible evidence
retain direct scanning. Original and decoded source limits still apply; index
evidence cannot turn a member outside those limits into a complete miss. Regex
counts include verified matches, and complete coverage accounts for both searched
members and certified exclusions. A negative singleton can therefore complete
without a source payload read.

Each accepted literal or expression result reports its own index generation,
eliminated members, direct-scan fallbacks and postings visited. Expression results
also distinguish posting candidates from fallback members. Those member counters
cover captured members admitted by the selected raw scope and expression filters;
excluded and unavailable members do not inflate the pruning count. A completed
expression accounts for every eligible captured member through source verification
or compatible index elimination. An empty filtered scope can complete without
reading posting pages, while a work-limited scan keeps its explicit partial coverage.

**Reload index status** refreshes cumulative page I/O without reopening either
selected path. **Detach index** changes subsequent literal, expression and Regex searches.
Regex windows retain their query-time index generation, trusted pin, and source
classifications. Attaching, replacing or detaching an index requires a fresh
Regex search before requesting another result window; previously accepted hits
remain available to open. Warm-cache page I/O can differ between windows without
changing their search identity.

Literal and expression searches also use the current attachment for newly
requested result windows. The expression, scope, matching and
counting options stay fixed across those windows; each new generation uses the
index attached when it is submitted. Existing metadata pages and exact-reader
receipts retain their original query-time index pin, generation and diagnostics.
A rejected replacement preserves the prior index and accepted results. Lost or
canceled replies recover the accepted generation without repeating the scan.
If status remains unknown, new index changes and literal/expression/Regex searches wait
for a successful reload or archive close; retained results and readers remain
usable. Both possible index grants stay retained until that outcome is known,
and entered work drains before closure releases archive and index access.

The native model/receipt and public-header C marshaling regressions are in
`swiftui/tests/test-saved-search.sh` and `test-saved-index-build.sh`; actual
FCBS/FCBD construction, create-only publication, cancellation, receipt recovery
and ABI cases are in `crates/fcb-app/tests/saved_repository_index_build.rs`,
`crates/fcb-bridge/src/saved_sessions_tests.rs`, `saved_index_build_ffi_tests.rs`
and `saved_ffi_tests.rs`.
The indexed-expression native regressions additionally cover complete additive
receipts, legacy direct responses, filtered-scope counter bounds, a pending
work-limited candidate, empty filtered scope, frozen metadata/reader provenance,
detach and replacement between windows, lost/canceled replies and exact UTF-16
activation. They reject missing, downgraded or changed index receipts before
publishing a reader. These additions are code-first source changes and still
require the configured independent strict-RCH verifier. Physical-Mac picker,
sandbox access and native UI qualification remain pending.

## Following saved reading trails

Open an FCBS archive in **Saved Repository**, choose **Reading trail**, then
**Open reading trail…** to select an FCBT file. The list preserves the saved
order, repeated visits, exact original byte ranges and user rationale. Use
**Previous item**, **Next item** or the paged list to select an entry, then
**Open selected source** to read it.

A trail can reference several archives. Every entry remains visible, including
ones marked **Requires a different saved archive**, missing, uncaptured or
changed. For an entry in another archive, choose **Choose archive and open…**
and select its FCBS file. The selected file must match the visit's archive
digest, then prove its exact member path, source digest, length and original
range before the independent reader opens. The current archive, accepted trail
and search stay available; the selected file is used for this capture only.
A wrong archive or failed read leaves the current reader intact.

The archive picker is also available when **Previous trail item** or **Next
trail item** reaches an other-archive visit. **Back** and **Forward** restore
retained primary and supplemental readers, and the same trail controls keep
following the original sequence. The supplemental reader supports exact source
copying and **Keep trail range in Desk** after its temporary file grant ends.
Archive-local document links, images and trail authoring require their own
archive authority; a supplemental reader does not inherit the primary
archive's authority for those operations.

The reader's **Previous trail item** and **Next trail item** follow the saved
sequence across page boundaries. An unavailable visit leaves its rationale
selected and the current reader intact; navigation can continue from that
visit. **Back** restores an earlier retained reader. **Return to trail range**
returns to its context, and **Keep trail range in Desk** preserves the complete
original range for notes and bookmarks, including zero-length point bookmarks
and selections that span several reader pages.

Attachment reads at most 4 MiB and 1,024 entries. Pages contain at most 32
entries and load reference metadata only. Source comes from the retained primary
archive or the explicitly selected supplemental file, with a bounded initial
16 KiB context window. Supplemental opening reuses full-envelope validation
with a 256 MiB byte allowance and 64 MiB directory admission; a stale trail
selection is rejected before opening the supplied path. The file grant lasts
through verification and capture, including canceled worker drain. An independent
reader retains its verified bytes after the trail or archive closes. Failed or
early-canceled replacements preserve the preceding attachment. Late cancellation
can arrive after acceptance; **Reload state** recovers the accepted attachment
after an unavailable reply without reopening the trail pathname.

Supplemental visit opening has host, registry, C ABI and native fixture coverage
in source. Executable regression and physical-Mac picker/lifetime verification
remain pending the independent strict-RCH verification campaign.

### Creating and extending a trail in the native reader

Open a captured member, search hit or trail entry, then choose **Reading trail →
Add exact source range…** in its saved reader. Choose **New trail** with a title, or **Append to
attached trail**. The editor starts from the verified selected text or the
source's exact match/trail range when available. **Use source range** also offers
the current window, the complete member and a point bookmark. Original byte
offsets remain editable within the verified member length.

Add an optional rationale and choose **Save new trail file…**. Titles admit up
to 256 UTF-8 bytes and rationale up to 4,096 bytes. An append preserves every
existing visit, repeated selection and note, including entries for other
archives, and records the original trail's digest as its parent. The source is
verified through the already opened archive descriptor, so replacing the
archive or trail pathname cannot silently substitute new content.

Every save uses an explicit new destination and refuses to overwrite an
existing file. The attached trail remains available until you deliberately
choose **Open reading trail…** for the new file. Cancellation or an unavailable
reply may follow a filesystem effect; the editor reports the retained write
outcome and **Reload write receipt** retrieves it without repeating the write.
Uncertain or refused outcomes preserve the draft. Source/range/parent changes
while the save panel is open require reviewing the draft again.

CLI commands also create and append immutable trails with an explicit new
destination. For example, after saving `project.fcbs`:

```sh
fcb trail add project.fcbs --member src/main.rs --start 0 --end 80 \
  --note 'Start at the entry point' --title 'Project tour' --output tour.fcbt
fcb trail add project.fcbs --member src/lib.rs --start 0 --end 120 \
  --note 'Follow the public interface' --from tour.fcbt --output tour-expanded.fcbt
```

Choose ranges within each captured member. Ranges are half-open original byte
offsets, not text columns. Trail files contain notes and references; the saved
archive supplies the source. The native attachment, authoring, reader navigation
and Desk handoff have host, C-boundary and Swift regression fixtures. Independent
execution and physical-Mac qualification remain pending.

### Building a contextual reading trail

In an exact saved-source reader, choose **Reading trail → Build contextual trail…**.
The draft freezes the current original-byte selection (or the current source range
when no explicit selection exists). The shared Rust host verifies that captured
member, then proposes nearby declaration ranges and qualified Markdown heading
ranges from the existing extractors. The selected range is always first and
required. Each optional visit shows its exact original range, label, evidence
qualification and rationale; include only the visits you have reviewed.
**Read this exact range** opens that visit in the retained source reader, with
the exact original-byte range selected. Returning to the review preserves the
draft's original selection and choices without reopening a live pathname.

The native review admits up to 16 candidates, verifies one member of at most
32 MiB, and allows 256 KiB of reviewed reference ranges. Optional extraction has
its own smaller source/work limits, so a large or unsupported source can still
retain its explicit selection with an honest extraction status. The review shows
duplicate ranges, row/label omissions and unavailable contextual extraction.
Cross-source relationships and full Markdown section bodies are explicitly
omitted in this slice. Reference bytes count overlapping ranges separately;
they are neither export bytes, Unicode-scalar counts nor token counts.

**Save reviewed trail…** creates one new FCBT file containing the checked visits
in their frozen order, or appends them after the unchanged attached parent in a
new child file. The host re-verifies the member before publication. The required
selection uses the user's rationale; optional visits retain their source-evidence
qualification in their notes. Saved entries remain ordinary explicit selections,
and the existing trail navigation, editing and source-pack export routes work
with the result. A new file is opened only through **Open reading trail…**.

Preparation and writing run off the interaction thread, including response
decoding. A canceled or lost preparation reply requires fresh accepted-state
metadata and a matching retained plan before row actions are enabled. A missing
state field revokes that authority. Writes share the existing operation clock
and recover their terminal receipt without replaying publication. The reviewed
draft and destination outcome remain visible after a failed or uncertain write.

`swiftui/tests/test-saved-trails.sh` includes the contextual draft/model/decoder
suite and public-header C/Swift marshaling cases for the 32-bit candidate mask,
full-width IDs, embedded NUL/Unicode rationale, cancellation and response ownership.
These additions are code-first; batch verification and physical-Mac UI
qualification remain pending. No tests or build compilations were executed by
the implementation worker.

### Editing an attached reading trail

In **Saved Repository → Reading trail**, choose **Rename trail…** to change the
title. Each visit has an **Edit visit** menu with **Edit rationale…**,
**Move visit…** and **Remove visit…**. Move uses the visit's **final one-based
position** in the result: moving visit 2 to position 5 places it fifth, while
the other visits keep their relative order. Removing the last visit produces
an empty trail with the same title.

Choose **Save edited trail as…** to apply the reviewed edit to a new FCBT file.
Each save applies one edit to the complete retained parent, preserving visits
on other pages, repeated visits, exact source references and untouched notes.
A visit can be edited even when its source is unavailable or belongs to another
archive; metadata edits perform no source payload reads. The result records the
parent digest. Title and rationale limits remain 256 and 4,096 UTF-8 bytes.

The save panel freezes the reviewed edit and parent identity. If the attached
trail changes, the draft stays available and saving requires reopening the
editor for the current parent. Existing files are never overwritten, and the
accepted attachment remains unchanged until you explicitly choose **Open reading
trail…** for the saved revision. Open that revision before making a cumulative
second edit.

**Cancel write** requests cancellation and waits for entered work to drain.
A late cancellation or lost reply may follow a complete or partial destination
write. **Reload write receipt** retrieves the actual retained outcome without
repeating the edit; uncertain outcomes preserve the form and require a different
new filename for another write. Native admission, lifecycle and public-header
marshaling fixtures are included in source. Execution and physical-Mac
qualification remain pending the independent strict-RCH verification campaign.

### Exporting a saved trail with its source

In **Saved Repository → Reading trail**, choose **Export source pack…** to save
the attached trail's notes, exact source references and verified selections in
a new self-contained JSON file. Presets admit up to **64 KiB**, **1 MiB** or
**4 MiB** of selected original bytes. The save panel explains that source,
paths and notes may contain secrets; the export does not redact or encrypt
them. Existing destinations are never overwritten.

The pack uses the same `fcb.trail-source-pack/1` representation as CLI trail
export: exact original bytes are lowercase hex, preserving malformed text,
byte-order marks and selections inside a text scalar. Each entry also includes
`selected_text` when UTF-8 or UTF-16 decoding is exact and the remaining output
budget admits the entire text. `selected_text_status` explains unavailable text;
malformed bytes and split scalars retain their original hex. The source encoding
and any omitted initial byte-order mark are explicit, while interior byte-order
marks and original line endings remain text. Saved order, repeated visits, zero-length bookmarks and rationale
remain intact. It is a source-evidence artifact, not an FCBT trail attachment or
an archive, and its notes are never executed.

Original-byte coverage determines `complete`. Readable text is an additional
representation: the exporter reserves all admitted original selections and
notes before spending spare output capacity on text. A text omission never
truncates a selection or prevents a later smaller text selection from fitting.

The ordinary presets use the currently retained FCBS archive descriptor.
To include visits from other repository captures, choose **Export source pack…
→ Include other saved archives…**, pick a size preset and explicitly select
**one to seven additional archives** in the file panel. Then choose a new export
destination. The retained archive is always included, for at most eight inputs.
Supplemental selections belong to that export only; they do not attach archives
to the browsing session or change which trail entries can be opened there.

Every supplemental archive is fully validated before source selection. Routing
uses its verified archive digest, so identical paths in different captures
cannot substitute for one another. Duplicate digests share the first verified
handle after all supplied copies have been validated; explicit trail visits and
their notes are still preserved separately. Replacing the current archive's
pathname or the attached trail pathname cannot substitute new source.

Supplemental envelope validation has a separate **256 MiB** aggregate limit.
Admission counts each selected file's observed length plus one EOF probe; each
archive retains the **80 MiB** envelope ceiling, and supplemental directories
share **64 MiB** of managed admission. Invalid, unreadable or over-budget
supplemental files refuse the export before creating its destination. Receipts
include the ordered selected-path inventory, validation work and duplicate
counts. The existing member-verification and selected-source budgets apply
across all archives, including repeated visits.

Visits referencing an archive that was not supplied, missing members or changed
captures keep their notes and explicit unavailable reasons. Source limits omit
whole selections, with the omission recorded beside the reference. This can
produce a complete JSON file with partial source coverage; the receipt reports
those outcomes independently.

Each operation admits at most **1,024 visits**, **64 MiB** of whole-member
verification and **16 MiB** each of complete encoded bytes and Unicode scalars
in the JSON representation. All admitted notes and provenance are reserved
before source reads. An oversized metadata envelope refuses before creating
a destination. Only one selected member is retained during verification;
repeated visits count against the source-work allowance separately.

The accepted trail, queries and opened readers remain available after export.
Cancellation waits for the entered worker to drain, then reports the actual
destination effect. **Reload export receipt** recovers the retained terminal
result without reading or rewriting the destination. A missing reply never
automatically retries a write; inspect an uncertain destination and choose a
different new filename for another export. The destination and selected-archive
grants remain held until the entered worker finishes, including cancellation
or closing the view.

The host, registry, public-header marshaling and native model regression sources
cover exact bytes, unavailable visits, whole-selection limits, metadata refusal,
retained descriptors, mixed-archive digest routing, duplicate inputs, validation
limits, exclusive creation, cancellation, lost replies and grant retirement.
Independent strict-RCH execution and physical-Mac save-panel
qualification remain pending.

## Comparing retained source ranges

Choose **Compare with current file** in a retained project reader to compare the
source you were reading with one explicit new observation of that file. Before
keeps the exact old capture; After captures the current file through the reader's
existing project access. Both sides open in the same comparison view used by
pinned sources. Your original source, selected range, Find results, and reader
Back/Forward history remain available.

Each complete capture must fit within 4 MiB. The current-file limit is admitted
before its first page is read. Failed reads, cancellation, oversized files, and
source replacement preserve the original reader. Preparation has one bounded
slot: canceling waits for pending native work to drain before another attempt.
The accepted comparison owns two independent retained readers, so later file
edits or closing the original reader cannot change either side. Those comparison
readers do not gain another current-file capture action.

Choose **Compare current page** to use the same current-file capability with a
complete retained source up to **32 MiB**. The current file is captured once,
within that same 32 MiB limit. Before is the exact page visible when the action
starts; After is a bounded decoded passage starting at the same original byte
offset in the new capture. UTF-8 and UTF-16 boundaries may adjust the current
passage, and the sheet reports the actual original-byte intervals. This does
not infer a matching location after insertions or compare the entire file.

If the current file ends at or before the old page's starting offset, After is
an explicit empty interval at the new end of file. An empty old capture can be
compared with the first page of newly written text. Both intervals admit at most
**1 MiB**, retain their complete captures' identities and stay frozen during
**Refine**, even after navigating either comparison reader. Failed capture,
cancellation or a changed original navigation intent discards the prepared pair
and preserves the original reader. The current-page regression cases cover large
captures, truncation, Unicode boundaries and worker drain; executable/native
qualification remains pending.

This action requires the original reader's current-file capability. A saved,
imported, or supplied-only source path is a label, not permission to reopen a
live file. Readers without that capability can still use retained comparisons.

Use **Pin source** in two retained readers, then choose **Compare** in **Pinned
sources**. The first pin is Before and the second is After. Each source can
contain up to 4 MiB for this comparison; the comparison uses their retained
bytes without reopening either live file. Saved-capture **Compare file** uses
the same reader controls.

For larger retained sources, position each pin at the passage you want, then
choose **Compare visible pages**. This action is also available inside the
comparison sheet. It compares the two displayed original-byte pages, admitting
up to **1 MiB per side** within complete retained captures of up to **32 MiB**.
The before/after input ranges and both capture identities are frozen when the
action starts. The sheet shows the exact input ranges, and an exact or identical
result describes only those passages. Other source bytes are outside this
comparison's scope. Whole-source **Compare** and **Compare with current file**
keep their existing 4 MiB limit per complete capture.

Range comparison uses retained source bytes and cached full-capture SHA-256
witnesses. Its reported spans use absolute original-source offsets, so opening,
copying or keeping a change reaches the same bytes in the original readers.
**Refine** reuses the frozen input ranges even after either reader has navigated;
choose **Compare visible pages** again to compare a different pair of pages.
Replacing either capture makes a pending result stale.

**Open pair** selects a reported range on both sides. **Previous change** and
**Next change** skip equal ranges and include explicitly unresolved ranges;
the selected row shows its position among the changes. **Show equal ranges**
also exposes unchanged spans. **Refine** retries a budget-limited comparison
with the larger bounded allowance. Both source windows are prepared before
either is installed, so a failed or canceled change navigation preserves the
previous accepted pair.

Each reader distinguishes the complete compared byte range from the part
displayed in its bounded page. For a long range, **Range → Show range start**
and **Show range end** reach its ends. **Copy range** offers the shown text,
the shown original bytes as hex, or the full range location with capture
identity. **Keep compared range** preserves the complete target in the Reading
Desk, including bytes beyond the displayed page. Ordinary page copying remains
separate from copying the compared range.

Added or removed spans can have an empty side: its point anchor remains empty
and uses an exact caret when representable. A difference can also split a
UTF-8 scalar, UTF-16 unit, composed character or CRLF pair. Those byte boundaries
are not rounded into an approximate text highlight; exact shown bytes and the
full location remain available. Pages with decoding replacements likewise keep
their byte evidence without claiming an exact native text selection. These
comparisons describe the chosen captures and do not establish Git history or
automatic note relocation.

The current-file preparation regression sources cover changed and unchanged
files, exact old-source preservation, failed opens and pages, both capture-size
checks, missing capabilities, cancellation while fork/open work drains, source
replacement, and independently retained comparison lifetimes. Explicit-range
regressions cover large captures with bounded inputs, absolute coordinates,
empty sides, source identity and scope validation, and refinement after page
navigation. Executable and physical-Mac qualification remain pending.

## Comparing saved project captures

Choose **Compare Captures** in the toolbar, or **Compare captures…** inside
**Saved Repository**. Select a **Before** and **After** FCBS archive, then choose
**Compare captures**. Use Saved Repository's save action to capture a project
at different observations. The comparison opens both archives together and
retains the accepted pair while a replacement opens or is canceled.

The file list aligns exact project-relative path bytes from the two saved
manifests. **Differences** includes changed, added, removed, one-sided and
unavailable entries. Choose **All** or a specific classification to inspect
the rest, including unchanged files. The header reports progress and coverage;
previous/next navigation follows the returned page boundaries.

| Classification | Evidence |
| --- | --- |
| Changed | Both sides captured the same exact path with different source bytes. |
| Unchanged | Both sides captured the same exact path with equal source bytes. |
| Added / Removed | A path occurs on one side, the capture policies agree, and the opposite manifest has complete membership. |
| Only before / Only after | A path occurs on one side, but policy or discovery coverage cannot establish its absence from the other observation. |
| Unavailable | A recorded path has unavailable source on one or both sides, including one-sided entries. |

**Read before** and **Read after** open the selected saved member.
**Compare file** opens both retained versions in the existing byte-comparison
reader, with paired range selection and Previous/Next change navigation as
described above.

For a file that changed names or directories, choose **Pair files → Use as
before member** on its earlier path. On the later path choose **Pair files →
Compare with marked before member**. The mark survives filter and page
changes. The two reader panes identify their respective archive and path.

Use **Go to path** to jump straight to a project-relative path anywhere in
the accepted comparison. **Hex bytes** accepts the exact native path in
hexadecimal, including names that cannot be represented as UTF-8. A match
opens the All files list at that row. Looking up a path reads only metadata.

An unavailable member stays visible with its recorded reason. A captured empty
file remains readable. **Keep in Reading Desk** retains a source for notes,
bookmarks and checkpoints after the comparison closes.

Opening a pair verifies both archives. Classification and paging then use
retained metadata without loading member payloads. Opening a member reads and
reverifies its bytes through the original archive descriptor before transferring
them to an independent reader. Replacing the archive pathname or editing the
live project cannot silently substitute another source. A changed archive
payload fails verification; an already opened reader retains its own capture.

Each native archive is limited to 65,536 members, 1 GiB + 16 MiB of archive bytes,
1 GiB of captured source, 32 MiB per captured member and 2,048 bytes per member
path. The two selected archives therefore admit at most 2 GiB + 32 MiB of initial
validation reads, processed in bounded chunks. Comparison progresses in steps of up to 256 merged paths; list pages
request 64 entries and may be shorter to respect the 4 MiB response bound.
Two comparison owners allow an accepted pair to remain available while a new
pair is validated. Cancellation, invalid archives and failed replacement leave
the prior accepted comparison intact.

The before/after roles are chosen explicitly. This workflow compares saved
observations by path; it does not infer renames, Git history, logical file
continuity or automatic annotation relocation. An incomplete capture remains
explicitly incomplete.

Rust host, registry, C-boundary and native regression fixtures accompany this
workflow. They are code-first additions and have not been executed in this
session. Independent Rust/Swift execution and physical-Mac qualification remain
pending.

## Folder and visible-atlas search

Choosing **Folder** in repository search now starts bounded metadata discovery
inside that directory. Files in unrelated siblings do not consume the catalog
allowance before the selected folder is reached. Live queries and **Captured
index** use this same discovery scope, so a folder atlas beyond the whole-project
file limit can also be searched.

Choosing **File** admits the exact project-relative file directly before the
metadata limit. It does not enumerate the file's siblings or depend on that
file appearing in the root or parent-folder catalog. Both live and captured-index
queries can therefore search a selected file beyond those catalogs' bounds.
File discovery admits at most one regular file, with up to 2,048 raw path bytes
and 32 components; folder discovery retains its 31-component bound.

The project root remains the access boundary and the basis for every returned
path. Repository rules inherited from the root and ancestor directories still
apply, together with the selected **Include excluded files** policy. Choosing a
folder does not create a different root or rewrite its source paths. Existing
metadata, capture, verification and result limits continue to apply within that
discovery scope; limited or unavailable sources keep results explicitly partial.

**Visible atlas files** uses the same file, folder or project catalog as the
accepted atlas whose membership was frozen. It retains that exact visible
membership rather than switching to a later layout. Raw native directory and
filename bytes remain the identity behind displayed labels, including non-UTF-8
names. A stale atlas, different target or changed grant cannot silently broaden
the request.

Completed indexes and paused index builds are reusable only under the same
project root, access grant, discovery policy and typed discovery scope, including
its exact raw path. Changing files, moving between folders, or broadening to a
parent folder or **Workspace** prepares the newly requested catalog and captures. Within the same catalog, file/type changes keep
the existing frozen-capture behavior: broadening beyond captured membership
reports uncaptured files until **Refresh**. Editing text, expressions, case or
counting options can reuse compatible captures without rereading live source.

Retained open, search, index and source replies identify the discovery universe
with `discovery_scope`, `discovery_directory`, `discovery_file` and
`path_basis=project-root`. The native host checks the typed scope through opening,
index preparation, query steps, result pages and captured-reader activation.
Later result windows retain that same scope and capture instead of reopening a
changed live path. A completed file or folder search remains distinguishable
from a completed workspace search.

Discovery exclusion, unavailability, skipped-symlink and special-object counters
remain separate from query/type exclusions and source-capture failures. When the
chosen file is excluded, the search summary explains why its source was not
searched. **Include excluded files** admits ignored and generated source where
that policy applies; independent artifact exclusions and source confinement remain
in force. Missing or unobservable sources never become a successful no-match
claim. Older workspace/folder hosts may consistently omit additive fields;
exact-file hosts must supply the complete scope and coverage receipt.

Focused host, registry, C ABI and native transport regression sources accompany
this integration. Independent executable verification and physical-Mac
interaction qualification remain pending.

## Searching project symbols and headings beyond the atlas

Choose **Symbols** or **Headings** in the sidebar, set the location and file
types, then open **Search project structure…**. The sheet keeps that location,
file-type selection, original project grant and discovery policy fixed. Exact,
prefix and contains matching apply to extracted declaration names and heading
titles. **Match case** defaults on; turning it off uses Unicode scalar lowercase,
preserving source spelling and UTF-8/UTF-16 byte ranges without full case folding
or canonical normalization. The case policy stays fixed in each accepted query
and its result windows. The sheet starts with the sidebar's query and case
selection; a nonempty query starts immediately. You can edit the query, matching
rule and case policy in the sheet.

Discovery continues through bounded catalog pages instead of stopping at the
retained atlas's file prefix. Each worker batch discovers metadata or analyzes
a bounded complete source. **Pause** waits for the current batch, then lets you
open or page through its accepted results. **Continue** resumes the same
observation. **Stop and keep results** ends it with explicit partial coverage.
Changing query inputs or canceling revokes result activation while preserving
an independently opened source reader; old rows keep their accepted query label.

Choosing a result initializes an ordinary selectable source reader from the
exact complete capture that produced it. The live pathname is not reopened.
The reader starts at the result's original byte offset, including UTF-16 source
coordinates, and retains its bytes if the working file changes. Symbols remain
heuristic outline candidates. Headings use the shared Markdown extractor and
qualified original-source mapping; neither mode claims compiler completeness.

The reader keeps a **Back / Forward** trail of the last three accepted source
captures, including each reader's position and selection. Moving through this
trail uses retained bytes. A failed or canceled result opening preserves the
current reader and its Forward history; a successful new destination replaces
the Forward branch. Editing the query, case policy or result window preserves
accepted readers while revoking old search-result actions.

Use **Pin source** to keep up to two independently retained readers beside the
current result. Pins keep their positions when another result opens, and two
pins can use the shared **Compare** action. **Keep in Reading Desk** is available
from the current source and pinned sources. It copies the actual selection or
current source window into the existing desk, where bookmarks, personal notes,
saved checkpoints and source-evidence exports remain available. Closing this
search sheet or replacing its project grant retires its history and pins; a
copy already accepted by the Reading Desk remains independently owned there.

The default total source-read allowance is **256 MiB**, with **1 GiB** and
**4 GiB** choices. Per-file extraction currently admits complete symbol sources
up to **1 MiB** of original and decoded text and **65,536 physical lines**, while
Markdown heading search admits **512 KiB** each of original and decoded text.
It uses the upstream source map independently of preview layout. Symbol queries
continue through the complete admitted source while retaining only the matching
window, including declarations after the former 4,096-entry inventory prefix.
At most **256 result rows** and **32 MiB of matching source** are retained independently of the scan
allowance. Counts continue after row storage fills. Unsupported, oversized,
unavailable and extraction-limited files, missing visible-scope members,
discovery limits and stopped work keep coverage explicitly incomplete.

**Previous page** and **Next page** browse the retained results without reading
source files. **Earlier matches…** and **Later matches…** start a new observation
of current files for another bounded match window; they are not pages of a
frozen workspace snapshot. Actual retained occurrence numbers determine the
next window even when some labels or captures could not be retained. Files,
ordering and counts can change between those scans. The open reader keeps its
original capture.

Application, registry, C ABI and native protocol/model regression sources cover
scope admission, continued discovery, count/row limits, original-byte witnesses,
stale identities, cancellation and retained-reader handoff. The native entry
point is `swiftui/tests/test-workspace-structure.sh`. The implementation remains
code-first; independent executable and physical-Mac qualification are pending.

## Composing a project search query

The **Search project** field keeps an input method's marked draft separate from
the committed query. Intermediate Japanese, Chinese or other composed text does
not start a workspace scan or replace the accepted query's results. Committing
the candidate starts the existing debounced search; Return submits committed
text immediately. Escape during composition stays with the native input method.

Search results displayed during composition still belong to the previous
committed query. A scope, case, mode or index-refresh change waits for composition
to finish, then searches with the current controls. Canceling a candidate back
to the same spelling also resumes such a deferred request. Clear and searching
a source selection supersede the draft, including late callbacks from its old
editor. Hiding the sidebar discards its unfinished draft and keeps the committed
query; replacing the project or closing the window retires that editor's input.

The production admission and AppKit field regressions are registered through
[swiftui/tests/test-project-search-input.sh](swiftui/tests/test-project-search-input.sh).
They cover exact UTF-8 query spelling, multi-stage composition, same-byte
unmarking, deferred requests and retired editors. This integration is code-first;
independent executable tests and installed-IME/physical-Mac qualification remain
pending.

## Workspace text search

Text search starts with **Match case** enabled. Turn it off to compare Unicode
lowercase forms across both live captures and a retained workspace index. For
example, `needle` can find `NEEDLE`, and `k` can find the Kelvin sign `K`. This is
literal lowercase comparison: it does not add regular expressions, accent
folding, Unicode normalization, or full case folding (`ss` does not match `ß`).
Symbol and Markdown-heading name search keep their existing matching controls.

Changing the case choice starts a new query and rejects responses from the
superseded choice. A retained index can serve either choice without recapturing
its sources. When its exact-case index cannot prove a negative for the selected
mode, the shared engine scans the retained source within the verification
budget. Limits and unavailable files still produce explicitly partial results.

Each text result retains the original matched spelling and byte range. Opening
a result uses that spelling to verify the exact location in the same captured
source, including UTF-16 and files changed on disk since capture. Copying a hit
preserves its original bytes. Workspace queries remain limited to 1024 UTF-8
bytes; the retained reader accepts up to 4096 bytes so that a short lowercase
query can activate a longer original Unicode spelling.

Sidebar results from live and captured-index search also preserve filenames
containing non-UTF-8 bytes. Text, Expression, Regex, Symbols, Headings and Occurrences
carry the original filename bytes through retained-source transfer and exact
activation; the escaped row label is only presentation. Source Back/Forward
retain the accepted reader. Current-file Open and Refresh from disk remain
unavailable when there is no exact UTF-8 pathname. Regression sources cover raw
identity validation, transfer, history and interrupted activation; executable
and native qualification remain pending.

Search rows also show bounded source context from the same retained capture,
with the exact matched span emphasized. This applies to live and captured-index
text search and to symbol and Markdown-heading results. Compact rows mark line
breaks with `↵`, tabs with `⇥`, and omitted context with `…`; they retain the
original source spelling and byte ranges for navigation. Excerpts use at most
8192 original bytes and 8192 decoded UTF-8 bytes. An unavailable or unrepresentable
excerpt leaves the exact result usable, and no excerpt rereads the live path.
Native accumulation preserves the existing 8 MiB allowance for mandatory hit
witnesses and admits up to 2 MiB of optional excerpt text and prepared fragments.
Excerpts that do not fit are omitted while the exact hits remain available;
these retained-text limits do not describe total or peak process memory.

The host, actual C-boundary, and native transport regression suites cover both
case choices, retained-index reuse, stale responses, spelling validation,
capture replacement, and Unicode source navigation. These are code-first
additions; executable Rust/Swift and physical-Mac qualification remain pending.

## Workspace Regex search

Choose **Regex** in the project sidebar to search patterns such as
`TODO|FIXME`, `issue-[0-9]+` or `fn\s+[A-Za-z_][A-Za-z_0-9]*`. The selected
file types, **Workspace**, **Folder**, **File**, frozen **Visible atlas files**,
and discovery-policy controls retain their normal meaning. Every request uses
the shared bounded Regex engine against complete captures; results arrive as
individual files finish verification.

The sidebar and **Captured index** routes below use a bounded admitted catalog.
Choose **Search project Regex…** for the separate
[progressive project Regex](#progressive-project-regex) workflow, which discovers
later files beyond that catalog and the atlas's file-count limit.

Enable **Captured index** to capture the selected scope once and reuse its
immutable bytes across new Regex patterns and result windows. These queries
perform no source reads. **Refresh** builds a replacement index from the current
scope and file contents; already opened readers keep their accepted captures.
The captured index can skip a file when its trigrams rule out every possible
match. For example, `load.*config|save.*result` requires both words from at
least one branch. The full matcher still verifies every candidate and scans
files lacking compatible postings. Skips consume no verification bytes. Index
preparation retains captures up to 32 MiB while gram construction stays capped
at 1 MiB per member; larger retained captures use exact-scan fallback. Sources
that exceed the current pattern's limit remain unavailable coverage, even when
they were captured successfully. If a later scope includes files outside the
original capture, or the capture omitted
files, those gaps remain explicit partial coverage until a suitable refresh.

The pattern language and occurrence policy match retained-reader Regex Find:
case-sensitive Unicode scalars, groups (including `(?:...)`), alternation,
character classes and ranges, `*`, `+`, `?`, `{m}`, `{m,n}`, `{m,}` repetition,
ASCII `\d`, `\w`, `\s` classes and their negations. Counted expansion must fit
the same 256-state limit, including nested counts; the full expansion cost is
checked before repeated instructions or predicates are copied.
Dot excludes LF unless `(?s)` enables dot-all. `^` and `$` anchor the
entire decoded input unless `(?m)` also enables LF line boundaries;
`\A` and `\z` remain strict input anchors. `\b` and `\B` use ASCII word
boundaries. Flags combine as `(?ms)`, may repeat idempotently, and can be
disabled with `(?-s)` or scoped with `(?m-s:...)`. Flag changes affect following
syntax until the enclosing group ends; earlier atoms keep their settings.
`\0` can match a decoded NUL. Matching chooses the earliest start and the longest
match at that position, then resumes after it. Empty matches, nullable repeated
operands, lookaround, backreferences, flags other than `m`/`s` and lazy repetitions are
explicitly refused. Native code does not reinterpret or execute the pattern.

**Match case** and **Count all matches** stay checked in Regex mode. The other
modes' stored preferences return when switching back. A completed file counts
all its nonoverlapping occurrences while the sidebar retains at most **64 exact
matches per result window**. Each match carries its actual decoded spelling,
original bytes and one-based occurrence ordinal within its file; the submitted
pattern stays separate. A result's local row number is never treated as its
source occurrence number.

The project profile admits **4,096 files**, **32 MiB of aggregate source work**,
**1,024 pattern bytes** and **256 engine states**. Finite-width patterns such as
`needle[0-9]{2}` or `(?:TODO|FIXME)` verify complete captures up to **32 MiB**
through bounded decoder and matcher windows. This includes UTF-16 whose decoded
text expands beyond the old 1 MiB limit. Unbounded patterns using `*`, `+` or
`{m,}` retain the **1 MiB original and decoded source limits**; direct searches
reject oversized members before reading them. Verifier work has a
**67,108,864-transition limit per capture** and **1,073,741,824 transitions across
the query**. A file that cannot
finish contributes no tentative matches or count; earlier completed files remain
available with explicitly partial coverage. A member work limit can leave that
file unavailable while other admitted files continue. Aggregate exhaustion stops
the remaining query. Oversized or unsupported captures remain outside coverage.
Stored matches admit at most **16 KiB of decoded text and 16 KiB of original
bytes** each; an oversized selected witness is an explicit refusal, never a
truncated or silently omitted match. Mandatory native witnesses retain their
separate 8 MiB allowance and optional excerpts retain their 2 MiB allowance.

Completed result windows retain the matching source captures. **Next results**
uses the actual returned continuation; **Previous results** starts at the exact
predecessor ordinal so variable witness sizes cannot skip backward or select a
later match. Keyboard previous navigation selects that first predecessor row.
Later windows perform no source I/O, and their counts and coverage remain those
of the original query. Cancellation or refusal leaves the accepted window and
reader available. With **Captured index**, use **Refresh** to include changed
files. Without it, a new search captures its selected sources again.

Opening a match transfers the full retained source to an independent reader and
replays the original pattern at that file's exact occurrence ordinal. The
reader verifies the actual text, original bytes and range before selection,
including UTF-16, NUL and non-UTF-8 filenames. Reader Back/Forward, pinning,
keeping the source on the Reading Desk, and the Hex presentation use the same
accepted capture. The per-file transition limit matches Reader Regex admission
so a published match can be verified by the reader's bounded engine.
Activation requests just the selected witness, so a later oversized match
outside the project result window cannot block opening an already admitted hit.

The additive `fcb_atlas_search_begin_regex` ABI carries the complete selected
scope and work budgets; its flags are reserved and zero.
`fcb_atlas_search_indexed_begin_regex` additionally binds the accepted index
generation and requested occurrence offset. Both use the shared matcher and
exact reader-activation witnesses. Native fixed-boundary regression sources
cover scoped dispatch, shortened metadata pages, UTF-16/NUL witnesses, exact
ordinal activation, retained continuation, query changes without recapture,
work-limited coverage, invalid receipts, unsupported routes and cancellation.
They are registered in
`swiftui/tests/test-progressive-search.sh`, `test-captured-search.sh` and
`test-indexed-search.sh`. These Swift sources have not been compiled or executed
in this session; independent native and physical-Mac qualification remain pending.

### Progressive project Regex

Select **Regex** in the project sidebar, then **Search project Regex…**. The
sheet fixes the selected workspace, folder, exact file or frozen visible-file
membership, file-type filters and discovery policy for the query. It discovers
and checks files progressively, including files beyond the atlas's retained
file-count prefix. Visible-file membership stays limited to the explicitly
selected set. This route uses the same first-party pattern language and
case-sensitive, leftmost-longest nonoverlapping matching described above.

Each file must be completely captured and decoded before any of its matches or
counts are accepted. Original bytes and decoded UTF-8 each have a **1 MiB**
per-file limit. UTF-8 and BOM-marked UTF-16 in either byte order preserve their
original byte coordinates. Oversized, unsupported, unavailable, decoded-size-
limited and work-limited files are reported separately. A completed discovery
does not make unfinished member scans complete.

The sheet provides a **256 MiB, 1 GiB or 4 GiB source-byte budget** and an
independent **256M, 1G or 4G matcher-transition budget**. Each file also has a
**64M-transition** allowance; these controls count binary multiples of
1,048,576. One query admits at most **1,048,576 source read calls**. Discovery,
I/O and matching run in bounded worker batches. **Pause** / **Continue** keep
the same query and observation; **Stop and keep matches** preserves accepted
results with explicit partial coverage.

The query counts every match in completed admitted files while retaining at
most **256 rows** and **32 MiB of matching source captures**. Result pages hold
up to **32 rows** and read no source payload. Source-retention omissions are
separate from scan completeness, so counts may exceed available rows. Later
and earlier match windows start a new live observation using matching ordinals;
files may have changed between those observations. Already opened readers keep
their accepted source bytes.

Each row carries the complete original and decoded match ranges plus a
scalar-aligned preview of at most **1 KiB of original bytes**. A clipped preview
is labeled explicitly. Opening a result transfers its complete retained
capture into an independent reader and selects the **full original match**,
including matches wider than the preview or initial reader page. It does not
reopen the live pathname. Reader Back/Forward, pinning, Copy, Keep and export
use that retained capture and full selection.

The same service is available from the CLI:

```sh
fcb search ./project --workspace --progressive --respect-ignores \
  --regex 'TODO|FIXME' --limit 100 --json
fcb search ./project --workspace --progressive --respect-ignores \
  --regex '(error|warning)[ \t]+[0-9]+' --stream
```

The `fcb_catalog_regex_*` C API owns a distinct search registry and the
`fcb.catalog-regex/1` wire schema. Native receipts validate the query, scope,
generation, revision, source identity, work limits and exact UTF-8/UTF-16
witnesses before accepting rows or readers. The bridge is included in the
native build manifests and `swiftui/tests/test-workspace-structure.sh`.
Regression sources cover malformed receipts, cross-registry requests,
Unicode witnesses, wide match selection and activation while discovery
continues. These sources have not been compiled or executed in this code-first
session; independent executable and physical-Mac qualification remain pending.

### Continuous Regex across large projects

Select **Regex** in the project sidebar, then **Search Regex in large files…**.
You can also choose **Regex** inside the existing **Search large project
files…** sheet. This route uses the continuous first-party matcher through files
beyond the 1 MiB complete-capture ceiling. Workspace, folder and exact-file
scopes use progressive discovery; visible-atlas scope preserves the explicitly
selected file set. File types, native access and discovery policy still apply.

Use finite-width patterns such as `id[0-9]{1,8}`, `\bTODO\b|\bFIXME\b`, or
`(?m)^ERROR[^\n]{0,80}`. Grouping, alternatives, classes, bounded counts, word
assertions and `m`/`s` flags share the existing Regex language. Matching is
case-sensitive, leftmost-longest and nonoverlapping. A pattern must have a finite
maximum match width; unbounded `*`, `+` and `{m,}` receive a compiler error. The
separate **Search project Regex…** route continues to support those constructs
inside its complete-capture limits. No fallback silently changes the pattern's
meaning. At most 1,024 pattern bytes, 256 compiled states and 255 matched scalars
are admitted.

**Regex work** offers **64 Mi units**, **256 Mi units** or **1 Gi units** of
matcher instructions/comparisons, defaulting to 67,108,864. The maximum is
1,073,741,824. All files share that one allowance, independently of the existing
source-byte and read-call budgets. Progress and the accepted report show spent
work; work in an unfinished file is still charged. **Pause** / **Continue** on
progressive discovery preserve the query, decoder, source identities and
remaining allowance. **Stop and keep matches** retains proved matches from the
active file as well as earlier files, with partial coverage and no further
source reads or matching work. Exhausting work reports `regex-work-limit`; it cannot prove
complete counts or no matches in the remaining sources.

Results retain up to 256 rows, with **Count all matches** continuing beyond row
retention within the same budgets. Later match windows start a new observation
using the selected ordinal offset. Opening ordinary retained result pages does
not read source again. UTF-8 and UTF-16 matches carry their own exact spellings,
original ranges, original bytes and bounded context from the same observation.
Progressive Text encoding controls also admit explicit BOM-less UTF-16; frozen
visible-file scans retain automatic UTF-8/BOM-marked UTF-16 detection. Read,
pause, budget and decoder boundaries never manufacture end-of-file assertions.

If decoding fails later in a source, Regex matches already proved in its valid
prefix remain selectable, copyable and available as retained evidence. Their
original bytes and context remain attached to that observation. The source is
marked unsupported and incomplete, and project counts stay partial; a valid
prefix never certifies the malformed remainder.

Select a match to inspect its captured excerpt, copy its exact text or bytes,
or keep evidence in the Reading Desk. Editing the pattern or work controls keeps
old evidence labeled with its accepted query and requires a new search for
result actions. **Read current context** opens a separate observation under the
current project grant. It verifies the old matched bytes before highlighting,
and explicitly leaves the original Regex's file anchors, word boundaries and
longest-match decisions attached to the original search. It does not claim
that the full Regex still matches a changed file.

The same progressive engine is available from the CLI:

```sh
fcb search ./project --workspace --whole-file --progressive --respect-ignores \
  --regex '(?m)^ERROR[^\n]{0,80}' --count-all --max-regex-work 1073741824 --stream
fcb search ./project --workspace --whole-file --progressive --include-excluded \
  --directory generated --regex 'id[0-9]{1,8}' --encoding utf16le --json
```

Additive C entry points are
`fcb_catalog_stream_open_regex_with_encoding_policy` and
`fcb_atlas_stream_search_scoped_regex_page_progress`; ordinary page, witness,
pause, Stop, cancellation and retirement operations keep their existing
ownership contracts. Regression sources cover the real core/host/CLI/C routes
and native receipt, bridge and model behavior. They are authored for independent
qualification; executable and physical-Mac verification remain pending.

## Workspace expression search

Select **Expression** in the search-mode picker to combine literal text with
required terms, exclusions and metadata filters. For example:

```text
"pub fn" Result -unsafe path:src/ lang:rust
```

This finds occurrences of `pub fn` in admitted Rust files whose path contains
`src/`, whose captured contents contain `Result`, and whose captured contents do
not contain `unsafe`. Whitespace between positive terms means AND; `-term`
means NOT. Required and excluded terms apply to the **same complete captured
file**, so they may occur on different lines. Results select occurrences of the
first positive term or quoted phrase. Other required terms qualify the file;
they do not create additional result rows.

| Syntax | Meaning |
| --- | --- |
| `needle required -excluded` | Find `needle` in files containing `required` and no `excluded`. |
| `"exact phrase"` | Keep spaces within a literal phrase; `\"` and `\\` escape a quote or backslash. |
| `path:src/ -path:generated/` | Include and exclude paths by substring. |
| `path:**/*.rs` | Apply a path glob; `*` and `?` stay within a path component, while a whole `**` component can cross directories. |
| `path:"directory with spaces/"` | Keep spaces inside a path-filter value. |
| `lang:rust`, `type:rs`, `-lang:python` | Include or exclude a language/file extension using the shared engine's aliases. |

An expression must contain a positive text term, fit within 1,024 UTF-8 bytes,
and contain at most 64 terms and filters. A filters-only or exclusions-only
request is refused. Regex directives are refused; OR and parentheses are not
Boolean operators in this language. Choose **Regex** for a regular expression,
or **Text** when the entire input
should be one literal. **Match case** applies to all content terms; when off,
comparison uses Unicode lowercase with the same exact-source-spelling rules as
ordinary text search. Path and language filters retain their own metadata
semantics.

Expression filters intersect the selected file types and **Workspace**,
**Folder**, **File**, or frozen **Visible atlas files** location. They cannot
widen that selection or grant access to another root. The summary separates
files outside the selected scope from files excluded by expression metadata.
Those metadata exclusions are decided before source reads and do not consume
the live query's file or capture budget.

Leave **Captured index** off to capture matching-scope sources during each
query. Turn it on to prepare the current file/location scope once and run both
Text and Expression queries against those retained bytes. Editing the
expression or changing **Match case** reuses the prepared captures. Changing
the accepted discovery policy starts a new catalog and capture preparation;
a paused build or completed index under the other policy is never reused.
**Refresh** captures current sources again. Expression filters narrow a query over the
prepared index; they do not change which sources the index originally captured.
Widening a query beyond that captured scope can therefore leave files
uncaptured until Refresh. Indexed queries and result activation do no live
source reads.

Each live or captured-index result window retains at most 1,000 primary matches. **Count all matches** starts
enabled for Text and Expression searches, with either case choice, across live
captures and the retained workspace index. Counting continues through the
admitted scope after navigation rows fill; expressions count primary occurrences
only after their same-capture predicates succeed. A complete scan can report an
exhaustive total while displaying a window of at most 1,000 selectable matches.
Eligible files outside the captured scope, unavailable captures and verification
limits still leave the count explicitly partial. Turn counting off to stop when
an additional match proves the navigation-row limit was exceeded. Changing the
choice starts a fresh query. Symbols, Headings and Occurrences also offer counting
when **Captured index** is enabled, within their declared extraction policy and
source limits. Live structural queries keep their bounded-result contracts.
Live Text and Expression capture admit at most 4,096 files, 1 MiB per file and
32 MiB of aggregate source-read work. Captured-index preparation uses the same
file-count and aggregate limits but can retain a complete file up to 32 MiB.
A prepared index admits at most 2,097,152 grams, with gram construction capped
at 1 MiB per file; larger captures and files without usable gram coverage use
retained-source verification. Each
expression has a separate **256 MiB verification-work budget**, shared across
all required, excluded and primary probes. Rechecking the same capture for
several terms spends that budget again. A limit can leave partial results even
when every source file fits the capture limits. An unsearched suffix never
proves that an excluded term is absent, and partial/no-proof outcomes never
become a complete empty result.

Opening a result imports its exact retained capture and verifies the primary
match at its original byte range, including UTF-16 or a file changed on disk
since capture. The reader's Find uses the original matched spelling rather
than the full expression. Source excerpts, atlas highlights, cancellation and
stale-result rejection use the existing search and reader routes.

Host, C-boundary and native decoder/transport regressions accompany this
integration. They have not been executed in this code-first session; Rust and
Swift compilation, executable qualification and physical-Mac interaction
verification remain pending.

### Later results from a live query

With **Captured index** off and **Count all matches** on, completed Text and
Expression searches also offer **Previous results** and **Next results** beyond
the first 1,000 matches. Matching files stay captured within the same 4,096-file,
1 MiB-per-file, and 32 MiB aggregate source limits, including files that supplied
no visible row in the first window. Count-only host requests do not offer windows.

Each window uses the original query, case choice, frozen file/location scope,
and retained bytes. It performs no live-source reads. Search again to capture
current files; paging never silently substitutes a changed file. Coverage and
counts stay tied to the original observation, so paging a partial search cannot
turn unexamined source into a complete result.

The accepted rows and current reader remain available while another window is
prepared. The request pins the generation that is actually displayed, including
when a replacement finishes in the host just before native cancellation hides
it. Repeated canceled replacements preserve that same displayed generation.
Successful presentation gives the new rows fresh identities; independent
readers retain their original bytes throughout.

Native transport and host regression sources accompany this workflow.
Compilation, executable tests, and physical-Mac qualification remain pending.

### Later result windows in a captured index

With **Captured index** enabled, **Previous results** and **Next results** reach
matches after the first 1,000 for Text, Expression, Symbols, Headings and
Occurrences searches. The sidebar
shows the current ordinal range separately from the total count and coverage.
Each window keeps at most 1,000 exact source witnesses, while a completed count
can include every match in the admitted captures.

Changing windows verifies the same immutable captures with the same query,
case choice, name-matching mode, counting choice, file types and location scope. It performs no
additional source reads. Skipped matches still consume the verification-work
budget, so a far window can remain partial when that budget is exhausted.
Next is available only when the engine has actually observed a later match;
an absent Next button does not make partial coverage complete.

Structural windows skip matching ordinals without retaining earlier rows.
**Count all matches** continues through admitted sources after the selected
window fills, so a complete count can accompany truncated row storage. Each
retained structural result carries its global match ordinal as well as the
query-local ID used for activation. Oversized names or other metadata omissions
consume their ordinal positions; Next can advance even when that window retains
no selectable rows. The summary reports those omissions and incomplete coverage.

Symbols remain heuristic declarations, Headings use the shared Markdown parser,
and Occurrences remain whole-token text candidates, including comments and
literals. Counting does not remove per-file extractor limits or recover sources
outside the captured scope. Those conditions keep coverage explicitly partial;
none of these totals claims compiler reference resolution.

The accepted rows and current reader stay available while a later window is
prepared. A failed or canceled replacement preserves them. Refresh, a changed
project grant, or another query invalidates the old continuation rather than
opening current files under its capture identity. A successful window receives
fresh query and presentation identities, keeping delayed clicks from selecting
a different occurrence with the same local row number.

Opening a late Text or Expression result seeks the captured match by its exact
original byte range. After the first adjacent reader page, activation narrows
the remaining occurrence ordinals instead of replaying every intervening page.
This keeps dense files navigable within the existing 64-request and 64 MiB
verification-work limits. UTF-16 offsets, overlapping matches, raw filename bytes,
capture identity and cancellation keep the same exact-source checks; an unverified
or inconsistent search response cannot authorize a selection.

The shared engine, host, C ABI, native worker and transport have regression
sources for later windows, overlapping matches, UTF-16, expression predicates,
all three structural modes, metadata omissions, independent counting,
cancellation, scope changes and retained reader ownership. Executable Rust/Swift
and physical-Mac verification remain pending.

## Project documentation links and backlinks

Choose **Documentation** in the toolbar, or use **Backlinks to this file** and
**Links from this file** in the Inspector. **Capture and build links** prepares
an independent captured project index, then extracts Markdown destinations
through the shared parser. This covers links from documentation to source files
as well as links between documents. File-type display filters and the visible
atlas region do not narrow this project capture.

Start with **All**, **Outgoing**, or **Backlinks** to browse the inventory. **Use path**
selects an exact project-relative filename; **Whole project** removes that file
filter. A path supplied from the Inspector keeps its original native bytes,
including a non-UTF-8 filename. A path from another atlas is resolved against
this inventory's own catalog instead of reusing a foreign file ID. An absent
catalog path is reported as unavailable, not as an empty complete backlink set.

Each row distinguishes a captured target from an unavailable, uncaptured,
missing, external or unresolved destination. **Links from source** and
**Backlinks to target** navigate between those file relationships.
**Read source document** opens the exact Markdown capture that supplied the
evidence. **Read captured target** opens a resolved target from the same index;
it is unavailable when no target capture exists. These actions neither reread
the working tree nor fetch external URLs. Pin a reader to keep code and its
documentation visible while following another link.

With a file selected, **Linked descendants** follows captured document links
outward through every reachable level. **Link ancestors** follows them backward
to files that can reach the selection. **Link cycle** shows the selected file's
cyclic component; a self-link counts as a one-file cycle. A cycle farther down a
chain belongs in that selected component only if it can return to the selection.
Each row retains its original link occurrence and minimum source-file distance.
Repeated links remain separate evidence rows even when traversal uses one edge.

Choose **Explain link chain** on a graph row to inspect its shortest ordered
route. Descendants and cycle views explain the selected file's route to the
row's target; ancestors explain the row's source route to the selected file.
Every hop offers **Read source document** and **Read captured target**.
**Previous steps**, **Next steps** and **Back to documentation links** preserve
the original result page. A failed or canceled request leaves the accepted
explanation and independently opened readers available.

Traversal requires a finished retained inventory, reserves a bounded 4 MiB
allowance, and performs no source reads. Only links with captured endpoints
enter the graph. Missing, external, unresolved and uncaptured targets remain
explicit omissions; unsupported or unparsed sources remain in coverage. A
no-route or no-cycle result describes this retained projection and cannot prove
absence in omitted documents. Each link costs one hop; equal-length routes use
ascending file IDs and the first retained occurrence for each edge. A zero-hop
route between the same captured file is separate from cycle evidence.

The relationship reader also follows local links from its Markdown preview.
It matches the exact preview occurrence against the retained documentation
inventory, including its original destination bytes and source capture, then
opens the captured target at its qualified heading or source-line range.
Resolving a link pages metadata without changing the Inspector's projection,
file filter or page. Missing targets and occurrences outside a partial inventory
leave the current reader in place.

**Back** and **Forward** restore the last three independently retained readers,
including their source positions and preview state. Failed or canceled opens
preserve Forward; a successful new visit releases the abandoned forward entries.
The oldest reader is released when the bound fills. **Keep in Reading Desk**
keeps the verified source selection or current byte window through the existing
capture-transfer path. Refreshing the project preserves reading history but
revokes onward links from sources belonging to the previous capture.

Evidence identifies the **whole captured Markdown document**. The parser's
destination establishes the relationship, but this surface does not claim an
exact source span for the link token. Opening `guide.md#section` now checks the
selected target's canonical heading identity through the shared Markdown
adapter, then starts the reader at the verified original byte range in that
**retained capture**. Percent escapes are decoded once; a query suffix does not
change the captured file. List pages do not parse target headings eagerly.
Missing, ambiguous, invalid, unsupported or over-budget fragments open the
captured file at its beginning with an explicit explanation. Non-Markdown line
fragments such as `code.rs#L20` use the shared retained-source line resolver;
unavailable line ranges fall back to the beginning with an explanation. Reading the
source evidence still starts at the beginning of the whole Markdown document.
These are documentation relationships; compiler imports, calls and dependency
completeness are not inferred. The heading-navigation addition requires
executable and physical-Mac qualification.

Source preparation admits at most 4,096 files, 1 MiB per file and 32 MiB of
source-read work. Link extraction visits at most one captured Markdown
document per worker step, parses at most 256 KiB per document and 32 MiB in
aggregate, and retains at most 4,096 links. Progress reports missing captures,
unsupported or oversized documents, parse limits, diagnostics and truncated
link output. A partial inventory cannot establish that a file has no backlinks.
Markdown link extraction accepts UTF-8 and BOM-marked UTF-16 in either byte
order. The 256 KiB source bound applies separately to original bytes and decoded
parser input. Each occurrence retains the whole original Markdown capture as
evidence, including its BOM. Malformed or oversized documents leave coverage
partial while other links remain available. UTF-16 targets support heading
navigation, Markdown preview and rendered Find through the same retained reader,
including after the project index or saved archive closes. Exact source copies
keep their original byte order and spelling.

**Reload view** reloads the accepted relationship inventory from the same captured
bytes and keeps the current page position. It performs no recapture or extraction.
An unbuilt projection still offers **Build links** or **Build imports**.
**Refresh sources** prepares a separate capture so file edits can affect the
inventory. The current rows, exact filter, page position and document-link
navigation remain accepted until the replacement capture, relationships and
selected filter all validate. A failed or canceled refresh leaves that view
usable; a disappeared selected path reports an error without widening the filter.
Progress is shown separately from the accepted rows. Switching to an unbuilt
projection also preserves the current projection if the build fails or is canceled.
Already opened readers and pins retain their original bytes after a successful
refresh; old link identities cannot authorize navigation against its new index.

Host, registry, C-boundary and native regression fixtures accompany this
workflow. They remain unexecuted in this code-first session; compilation and
physical-Mac interaction verification are pending.

## Direct relationship neighborhoods

**Project relationships** now shows a **Direct neighborhood** map when an exact
file is selected. Choose **Documentation** or **Imports**, build the retained
inventory, and use an Inspector relationship action or **Use path** to select a
catalog file. The current **All**, **Outgoing**, **Backlinks** or **Imported by**
filter determines which direct evidence records appear.

Arrows connect the source and target parcels at positions supplied by that
relationship inventory's own retained atlas. Orange indicates outgoing
connections and blue indicates incoming connections. Select a parcel to inspect
that file's incoming and outgoing relationships; the existing evidence list and
exact source/target reader actions remain available. A selected file with no
retained relationships still has its own parcel.

Use **Back** and **Forward** beside the path field to retrace up to 32
relationship locations. Returning restores the evidence type, file, direction
and results page, including the previous page when a response was shortened.
Paging updates your current location. Following a new file after going back
starts a new trail. Refreshing sources starts a fresh history once the new
inventory is accepted. The Back and Forward controls above the source reader
follow its separate history of opened captures.

The map groups repeated directed pairs and shows their per-page evidence count
as **×N**. At most **32 distinct connections** are drawn from the current
bounded result page. Its summary separately counts records without catalog
targets, records beyond the map limit, and records on other result pages.
Changing the page changes the displayed neighborhood. An uncaptured catalog
target can have a parcel without gaining a source-reader action.

Positions belong to this captured relationship inventory, independently of the
main atlas's current camera or display filter. Changing live files does not
change these retained positions or evidence; **Refresh sources** creates a new
inventory. Old-page clicks cannot activate a replacement page. Older hosts
without geometry continue to provide the evidence list.

This map presents direct documentation evidence and lexical import candidates.
The Imports direction menu provides separate transitive dependency, dependent
and cycle evidence lists through the shared FrankenNetworkX graph engine; those
pages do not reuse the direct-neighbor map. Authored host/native cases cover scope changes, live edits,
missing targets, zero-edge files, duplicate evidence, map limits, stale layouts
and malformed geometry; executable and physical-Mac verification are pending.

## Relationship capture scopes

**Project relationships** can prepare a whole project, a selected folder, or
one exact file. Its initial scope and discovery policy come from the accepted
atlas. In **Capture scope**, choose **Workspace**, **Folder**, or **Exact file**,
then **Apply and capture**. **Use selected file** and **Containing folder**
fill the location directly, including paths that are not UTF-8. **Include
excluded files** explicitly changes the discovery policy. These controls work
before the first build and can prepare a replacement while retaining the
current results. When the draft changes, the primary action becomes **Capture
proposed scope**; **Refresh sources** always retains the accepted scope.

Folder and exact-file preparation start metadata discovery at that location
under the unchanged project root grant. They do not filter a previously
truncated whole-project catalog. The existing catalog, capture, source-byte
and extraction limits apply independently within the chosen scope. Exact-file
discovery does not enumerate siblings; folder discovery can include local
target files and configuration needed by import resolution. All file types
are eligible inside the location so that a display filter cannot silently
remove documentation, target candidates or captured resolver metadata.

The discovery policy remains explicit, including the option to include
excluded files. Folder discovery preserves applicable ancestor ignore rules;
policy overrides retain root confinement and the existing symlink, special
object and application-artifact exclusions. The original relative path bytes
remain the identity of each captured source.

Scope and policy changes prepare a fresh owner and publish only after its
capture and relationship receipts validate. A failed, unavailable or canceled
replacement leaves the accepted scope, result page, dependency explanation
and independent readers available. Switching between Imports and
Documentation, reloading a page, and refreshing sources preserve the accepted
scope and policy. Unsupported scoped transports refuse before discovery or
source reads instead of falling back to a whole-project capture.

Coverage is relative to the selected catalog. Complete extraction in one
folder or file does not establish whole-project completeness, and missing
targets or empty incoming/dependency results do not establish absence outside
that catalog. Choose a containing folder or wider scope when neighboring
targets or parent resolver metadata are needed. Imported readers continue to
use their exact captured bytes after the scope changes.

The host and native regression cases cover direct local discovery, raw paths,
policy and capture receipt mismatches, canceled replacement, and retained
readers. These additions await independent executable and physical-Mac
verification.

## Project import navigation

In **Project relationships**, choose **Imports**, then **Capture and build
import candidates**. The inventory reuses the same captured sources as the
documentation view. **Outgoing** shows import statements in one file;
**Imported by** lists statements whose catalog candidate is that file.
**Read import evidence** opens the original statement's exact capture and byte
range. **Read target candidate** opens an independent reader over the retained
target, even if the live files have since changed.

Select a file and choose **Dependencies** to follow captured target candidates
outward through all reachable levels, **Dependents** to follow them backward to
files that can reach the selected file, or **Import cycle** to inspect the
selected file's cyclic component. Self-imports count as one-file cycles. A
cycle reachable farther down a dependency chain appears in Dependencies, but
belongs in the selected file's Import cycle only if it can return to that file.

Each row keeps its original occurrence ID, statement evidence, captured readers
and shortest source-file distance from the selected file, or to it for
Dependents. Duplicate statements remain separate rows. The summary identifies
the retained candidate projection and counts reachable files, distinct edges
and omitted import occurrences. Only captured endpoints enter the graph;
unresolved and uncaptured targets stay in the omission count, while unsupported
or unparsed sources remain in extraction coverage. An empty result describes
that captured projection only and does not establish compiler dependency or
cycle absence.

Choose **Explain dependency** on a graph result to see the ordered shortest
chain in **Dependency explanation**. Dependencies and Import cycle explain
the selected file's route to the row's target. Dependents explains the row's
source route to the selected file. Every hop offers **Read import evidence**
and **Read target candidate**, using the same exact captures as ordinary
import navigation. **Previous steps** and **Next steps** retain the accepted
page boundaries, and **Back to imports** returns to the original result page.
Failed or canceled requests keep the accepted explanation and its readers.

Each import costs one hop. Equal-length routes follow ascending file IDs;
duplicate edges use their first retained statement. The statement IDs stay
unchanged even when hop order makes those IDs decrease. A zero-hop route
between the same file is distinct from cycle evidence. A no-route response
is limited to the captured candidate projection and keeps its omission and
extraction coverage visible. Cross-page steps must join at the exact same
captured source proof before the next page replaces the current one.

Traversal uses an accepted immutable import inventory, reserves a bounded
4 MiB allowance and performs no source reads. Cancellation or a refused page
keeps the accepted inventory available. Documentation traversal uses its own
captured-link projection described above. The graph kernel is dependency-free first-party
FrankenNetworkX code pinned to an exact revision. Core, host, ABI and native
regressions are authored; executable, upstream DSR and physical-Mac
qualification remain pending.

In the relationship reader, select a module name or path and choose **Follow
selected import** to open its captured target. This works on an import
statement elsewhere in the open file, including occurrences beyond the
visible Inspector page. A selection can include the surrounding statement
when it identifies one specifier. For a grouped statement, select a single
leaf. Back returns to the retained source. Selection uses original byte
offsets, including for UTF-16, and requires an Imports inventory from the same
capture. Unavailable targets and ambiguous selections keep the source open.

The shared import engine supports Rust external module/use declarations,
JavaScript/TypeScript static imports, re-exports and literal load expressions
(including JSX/TSX), Python `import` and `from` statements in `.py` and `.pyi`
files, C/C++ includes, Go package imports and Java type/static imports. Python aliases,
comma-separated imports, parenthesized from-import lists and explicit line
continuations preserve their original statement evidence. Comments and strings
are classified by the shared FrankenMarkdown lexer.

Bare `require('./worker')` and literal `import('./worker')` expressions now
participate in the same **Outgoing**, **Imported by**, evidence and target-reader
flows. TypeScript `import Worker = require('./worker')` retains the exact
`require(...)` expression. Comments, newlines and an optional trailing comma
are admitted around one quoted argument. Each row keeps the original call and
specifier byte ranges, including BOM-marked UTF-16 coordinates.

These rows are lexical candidates. A bare `require` can refer to a locally
shadowed function; an `import()` spelling can occur in a TypeScript type query.
The labels do not establish a runtime load or compiler binding. Relative
specifiers resolve only against the captured catalog: an exact path takes
precedence; an extensionless path can otherwise offer a unique supported
extension or directory-index candidate. TypeScript/TSX sources also admit a
unique typed source when a written runtime extension is absent: `.js` checks
`.ts`, `.tsx`, and `.d.ts`; `.jsx` checks `.tsx`; `.mjs` checks `.mts` and
`.d.mts`; `.cjs` checks `.cts` and `.d.cts`. These rows explicitly report
`typescript-source-extension-candidate`; they do not infer compiler ordering
or omitted `.mts`/`.cts` extensions. The exact written path still wins.
Competing paths remain ambiguous. Bare specifiers use the captured TypeScript
and package metadata policies below. The resolver does not install dependencies,
run a package manager, or execute source.

TypeScript/TSX bare imports can also navigate candidates declared by the nearest
catalogued `tsconfig.json`. Project relationships use the retained index capture;
Saved Repository imports use the verified archived config, and their targets
transfer to Desk with the same retained source identity. The lookup inspects at
most **64 ancestor directories**, stops at the nearest config boundary even when
its bytes are unavailable, and never substitutes an enclosing config. A config
admits at most **64 KiB** of UTF-8 JSONC with comments, trailing commas and
unescaped strings, **128** path mappings and **16** target alternatives per
mapping. Config reads and parsing share the existing cumulative metadata limits.

A single relative `extends` string can inherit another captured configuration,
including a file with a name other than `tsconfig.json`. Lookup tries the exact
relative path and then its `.json` suffix; a known unavailable exact path remains
a boundary. Chains admit at most **eight files** and **256 KiB** of configuration
source. Each parent must be present and captured in the same catalog or archive.
Cycles, absent parents and exhausted budgets leave the configuration context
unavailable. Saved repositories resolve their archived ancestry without opening
the live project.

Supported `compilerOptions.paths` keys are exact names or one-wildcard patterns.
An exact key takes precedence; otherwise the longest matching prefix wins.
Tied patterns, multiple existing targets and multiple successful alternatives
(including repeated templates) stay ambiguous. A child's `paths` replaces the
entire inherited table, including an explicitly empty table; `baseUrl` inherits
independently. Mappings are relative to the effective explicit `baseUrl`, or to
the directory of the configuration declaring `paths` when it is absent. Each
`baseUrl` is relative to the configuration declaring that value. An explicit
legacy `baseUrl` also admits finite catalog source candidates for unmatched
bare names. Rows label these as `typescript-config-path-candidate` or
`typescript-base-url-candidate`; they do not claim a compiler's binding or search
order. Ordinary JavaScript/JSX imports do not acquire config-candidate authority.

A known config with unavailable, unsupported or over-budget bytes remains visible
as `typescript-config-context-unavailable`. Package or array `extends`, escaped
strings, duplicate relevant keys, `${configDir}` substitutions, `rootDirs`,
`moduleSuffixes`, and paths escaping the captured root are refused. An unavailable
target stays a visible catalog candidate without an enabled target reader.
Resolver **v17** adds captured configuration inheritance and its bounded metadata
allowance. Native inventory and repeated-reader receipts retain supported
**v13–v16** behavior; TypeScript config evidence requires **v16** or later.
Exact statement/specifier byte ranges,
source digests and archive or index identities remain the navigation authority.

**Workspace package imports** use the nearest captured `package.json` and the
nearest captured ancestor declaring `workspaces`. For example, a root manifest
with `"workspaces": ["packages/*"]`, an importer with
`"dependencies": {"@local/core": "workspace:*"}`, and a member manifest naming
`"@local/core"` allow `import '@local/core'` to navigate that member's source.
The exact `workspace:^` and `workspace:~` spellings are also supported. The root
can itself be the importer; an unnamed importer or unrelated unnamed member
does not block a uniquely named target.

The resolver inspects every admitted member manifest before accepting one name.
It then reuses the captured package resolver's exports, ordered import/require
conditions, entry fields and explicit subpaths, including TypeScript source
extension candidates. A selected TypeScript path alias or unavailable config
keeps its existing precedence. Package self-references, private imports and
explicit `file:`/`link:` dependencies retain their separate captured routes.
No import changes its original statement or specifier byte range.

Membership declarations must be a JSON array of relative literal directories
or whole-component `*` patterns, with at most **128 patterns**. A star matches
one directory; dot directories require literal declarations. Discovery excludes
`node_modules` and examines at most **eight ancestor manifests**, **256 member
manifests** and **1 MiB of workspace metadata work per import**, including the
selected member reload. Each manifest retains the **64 KiB** parser limit and
all metadata consumes the existing **32 MiB** cumulative parse or archive I/O
allowance. Saved imports also enforce their existing **1 MiB** simultaneous
source/configuration allowance. Parsers are released between census members.

Missing exact declarations, unavailable or malformed member captures and an
unfinished bounded census leave workspace context unavailable. Two members
declaring the requested name are ambiguous. A completed census with no matching
name reports a missing workspace package. Unsupported workspace objects,
globstars, exclusions, aliases and version-bearing protocols do not gain
workspace resolution. A catalogued `pnpm-workspace.yaml` between importer and
workspace root leaves this package.json-only policy unmodeled, including when
its apparent member list would be empty or ambiguous.

Live imports use accepted index captures, and saved imports use verified archive
members without opening the working tree. **Imported by**, dependency paths and
target-reader handoffs use the resulting captured candidate; a reader already
opened from it survives index retirement or archive detachment. Resolver **v22**
identifies these workspace outcomes, and native inventory and reader receipts
reject workspace claims under earlier resolver versions. Regression sources
cover captured metadata replacement, UTF-16 evidence, raw paths, incomplete and
duplicate membership, budgets and cancellation. Executable verification remains
pending under the code-first gate.

Member calls such as `loader.require(...)`, constructors and `require.resolve`
are outside the load-expression grammar. Computed expressions, template
specifiers and multiple arguments (including import options) disclose partial
coverage. Escaped quoted spellings retain unresolved evidence. If the pinned
lexer cannot safely classify a regex-versus-code boundary, extraction refuses
that source with partial coverage rather than publishing apparent imports from
inside the regex. This conservative boundary also declines newline-leading
division. The same policy applies to saved repository imports and their CLI
output.

Rust `use` trees produce one retained occurrence per imported path, including
aliases, nested groups, grouped `self`, and glob imports. For example,
`use crate::worker::{self, Task as Job};` produces `crate::worker` and
`crate::worker::Task`. Each occurrence keeps the exact original statement and
the original bytes of its own leaf (`self` or `Task`); the displayed destination
is a normalized path, not a verbatim source excerpt. Malformed or over-budget
trees remain unresolved evidence with partial coverage. Function/local blocks,
macros, attributed inline-module headers and explicit path overrides do not
acquire conventional module-context authority.

Qualified Rust `crate::`, `self::` and repeated `super::` paths can navigate
conventional module candidates in the captured catalog. The resolver checks
both `name.rs` and `name/mod.rs`; competing module files or inferred crate roots
remain ambiguous. A qualified path with a known module prefix, such as
`crate::worker::Task`, can open the captured worker module as a **containing-module
candidate**. The row and opened reader distinguish this from an exact module-file
candidate: neither establishes the imported item's definition or compiler binding.

Plain named inline modules now carry their containing-module context. For
example, in a captured `src/lib.rs`:

```rust
mod outer {
    mod child;
    use self::child::Thing;
    mod inner {
        use super::child::Thing;
    }
}
```

All three statements can navigate the unique `src/outer/child.rs` or
`src/outer/child/mod.rs` candidate. A competing `src/child.rs` is not substituted.
Flat module files add their stem before the inline directories; `lib.rs`,
`main.rs` and `mod.rs` use their containing directory. `self` and repeated
`super` first follow the named inline ancestry. A `crate::` path can cross an
inline ancestor proven in that same source without inventing an enclosing
module file. A link to the inline module itself opens its existing captured
source and is labeled separately from an external module file or item-prefix
candidate.

The displayed destination and original statement/leaf bytes remain unchanged;
module context only informs the bounded catalog lookup. Qualification admits
at most 32 named inline ancestors, 1,024 bytes of context and 128 enclosing
delimiters. Malformed/unbalanced scopes or exhausted context limits preserve
lexical evidence without granting a guessed target. These rules serve Project
Imports, Saved Repository Imports and the saved-import Reading Desk commands.

Qualified local-path root inference uses the nearest conventional `lib.rs` or `main.rs`,
with bounded ancestor and path-component traversal. It stops at automatic-target
boundaries such as `src/bin`, `tests`, `examples` and `benches`. Unknown roots,
unsupported module spellings and exhausted limits retain readable evidence
without a guessed target.

Rust imports can also cross an explicitly captured path dependency. For example,
`use worker_alias::task::Task;` can navigate from an application to the
unique captured `task.rs` or `task/mod.rs` in its dependency when the importing
package's `Cargo.toml` contains:

```toml
[dependencies]
worker_alias = { path = "../worker", package = "worker-package" }
```

The policy reads the nearest catalogued importer manifest and the dependency's
exact `Cargo.toml` from retained bytes. It checks the declared package and
library names, then uses the conventional `src/lib.rs` or an explicit `[lib] path`.
Ordinary `[dependencies.alias]` tables are admitted too. Module files and
containing-module prefixes have separate candidate labels; a root-item import
can point to the library source without claiming the item's definition.
Competing module files remain ambiguous. An uncaptured or unusable nested
manifest does not fall through to an ancestor package.

Workspace-inherited path dependencies use the same navigation. For example, a
captured workspace root can declare:

```toml
[workspace]
members = ["crates/app", "crates/worker"]

[workspace.dependencies]
worker_alias = { package = "worker-core", path = "crates/worker" }
```

A member can inherit it with `worker_alias.workspace = true`, an inline
`worker_alias = { workspace = true }`, or a `[dependencies.worker_alias]`
table containing `workspace = true`. The dependency path is resolved from the
captured workspace root. Root packages and virtual workspace manifests are
supported; member admission uses explicit members and exclusions with literal
paths or patterns such as `crates/*`, where `*` matches one complete directory
component. Unsupported patterns, implicit workspace membership and conflicting metadata keep the import unresolved.

Include the importer, workspace root and target `Cargo.toml` files in custom
capture scopes. The resolver consults at most one nearest ancestor manifest;
an unavailable or non-workspace boundary never falls through to an outer
workspace. Each manifest is limited to 64 KiB of UTF-8 source and bounded
nesting/path traversal, with at most 256 dependency aliases considered.
Unsupported TOML spellings, path-base configuration, registry/git dependencies,
conditional/dev/build dependency selection and compiler bindings remain outside
this finite policy. Missing metadata and exhausted budgets keep the original
statement readable with no guessed target. Navigation uses captured manifest evidence even after the live files change. This source addition awaits independent
executable and physical-Mac verification.
This applies to Project Imports, Saved Repository Imports, incoming links and
Reading Desk activation, with the same retained UTF-8/UTF-16 source evidence.

A single top-level `#[path = "platform/custom.rs"] mod child;` now offers an
explicit source-file candidate, including `pub` and `pub(crate/self/super)`
visibility. Its target is relative to the source file's directory, including
flat modules such as `src/parent.rs`; no stem directory or extension is guessed.
The row retains the complete attribute-through-semicolon evidence and exact
literal path bytes, with UTF-8 and UTF-16 mappings. Confined `../` components,
Unicode filenames and native catalog ancestors preserve their bytes. Conditional
or chained attributes, computed/raw/escaped strings, nested scopes and macros
remain unresolved. An explicit path does not authorize conventional module/use
guesses elsewhere in that file. The same navigation policy applies to saved
archive members without reopening a working tree.

Python navigation uses an explicit catalog policy. `from .worker import Tool`
looks for the unique `worker.py` or `worker/__init__.py` candidate beside the
source; additional leading dots ascend catalog directories without escaping
the root. `from . import helper` offers the corresponding `.helper` candidate.
Its exact specifier evidence is the imported name `helper`; the displayed
destination combines that name with the statement's relative prefix.
Absolute `import package.worker` and `from package.worker import Tool` consider
`.py` and `/__init__.py` paths under the catalog root, its conventional `src/`
directory, and at most one enclosing regular-package root established by
consecutive catalogued `__init__.py` parents of the importing source. A missing
marker stops that ancestry walk. Identical roots are deduplicated; multiple
possible paths remain ambiguous with no priority or target chosen. An absolute
name with no candidate remains external.

These lookups use catalog metadata only. They do not search `sys.path`, execute
package code, inspect build configuration, infer namespace-package roots or
installed dependencies, or resolve imported members to additional modules.
The native display labels absolute results as **Python source-file candidates**
and says that runtime import binding is not resolved. Absolute resolution admits
at most 64 source-directory and destination components, a 1 KiB destination,
16 KiB candidate paths and 70 catalog lookups, using fixed scratch storage.
Bare-relative wildcard imports have no guessed target. Live and saved regression
cases cover exact retained readers, UTF-16 ranges, raw parent names, conflicting
roots and unavailable captures; executable and native verification remain pending.

C and C++ literal includes participate in both Project and Saved Repository
Imports. Quoted `#include "header.h"` can open an exact source-relative catalog
candidate. Angle headers stay external; computed and macro includes stay
unresolved. Statement and specifier ranges preserve the original UTF-8/UTF-16
bytes, and evidence/target readers retain their accepted captures. The policy
does not infer compiler include directories, expand macros, or evaluate
conditional branches.

The pinned lexer's coverage limits are explicit: a capture containing any
backslash-newline (including multiline macros), trigraph, bare-CR line ending,
or raw-string delimiter outside the upstream-supported subset is counted
unsupported. Its import coverage stays partial and its source remains readable.

Go single and grouped imports in `.go` files keep aliases, blank imports and
dot imports in their exact source evidence. Quoted and raw import paths share
the original UTF-8/UTF-16 byte mapping. With a captured `go.mod`, a path inside
that module can navigate to the lexicographically first direct `.go` file in
the package directory, excluding `_test.go` and dot/underscore-prefixed files.
The row identifies this as a **representative Go package file**. **Imported by**
attaches to that representative file, not every source file in the package.
Build tags, operating-system/architecture constraints and compiler bindings are
not evaluated.

Resolution uses the nearest catalogued `go.mod` and its captured module
directive. Missing, uncaptured, unsupported or over-budget metadata leaves the
import explicitly unresolved; the resolver never falls through a nested module
to its parent. A local import that crosses another catalogued module boundary
is also unresolved. Imports outside the captured module remain external. The
policy does not interpret `go.work`, `replace`, vendor trees, module caches or
escaped path spellings, and does not run Go or fetch dependencies. Include
`go.mod` in a custom capture scope to enable module-local destinations.

Go and Cargo metadata are capped at 64 KiB per manifest and share the 32 MiB
aggregate work allowance. Project receipts report `parsed_module_bytes` separately from
`parsed_source_bytes`; both count against the parse limit. Saved-archive reads
verify the metadata digest, count it in `member_bytes_read`, and keep combined
source and metadata payloads within **1 MiB**. A source already using that
allowance keeps unresolved import evidence if its module metadata cannot fit. Paging accepted imports performs
no new source or metadata reads. Evidence and target readers keep their exact
captured bytes after metadata edits, projection replacement or archive detachment.

Java imports in `.java` files now participate in the same live, saved-repository
and reading-desk navigation. Ordinary type imports, nested types, static member
imports and static on-demand imports retain the whole original statement and
its exact specifier bytes, including BOM-marked UTF-16 coordinates. Comments,
strings and text blocks do not contribute import statements. Java pre-token
Unicode escapes, unsupported line terminators and malformed import statements
leave source coverage explicitly incomplete.

For `import example.Tool;`, the finite catalog policy considers
`example/Tool.java` beneath the repository root, `src`, `src/main/java` and
`src/test/java`. For a source within a conventional nested module, the same
four roots beneath the nearest `src`-owning module are also eligible. A static
import first removes its final member or `*` component. Shorter dotted prefixes
can identify an **enclosing Java type candidate**, as with
`import example.Tool.Nested;` and `example/Tool.java`. A target must be unique
across every eligible source path; competing roots or enclosing types remain
ambiguous, with no reader target authorized.

These are conventional **Java source candidates**: the policy does not inspect
package/type declarations, resolve classpaths, interpret Maven or Gradle, or
establish a compiler binding. It opens the retained candidate at its beginning,
without claiming the imported declaration's location. An ordinary on-demand
import such as `import example.*;` keeps readable evidence with no individual
target chosen. Missing, uncaptured and unavailable candidates likewise retain
their evidence and explicit status. Saved navigation uses archive catalog
membership and verified captured bytes without reopening a working tree.

The inventory admits **1 MiB of original bytes per source**, **32 MiB** of
aggregate parsing and **4,096 retained import occurrences**. Unsupported syntax, malformed decoding, parse limits and
omitted rows remain visible coverage conditions. These limits apply to the
captured project import browser. The **Saved Repository → Imports** workflow
applies the same lexical policies to archived members. Rust/Swift regression fixtures cover Rust
use trees, JavaScript literal loads, Python imports, C/C++ includes, Go module
candidates and Java type/static imports, UTF-16
coordinates, relative targets, ambiguity, stale captures and native evidence
validation. Executable and physical-Mac verification remain
pending.


## Workspace identifier occurrences

Choose **Occurrences** in the search-mode picker and enter one identifier-like
token to find its exact spelling across the selected project scope. For example,
`run` matches complete `run` tokens, including those in comments and strings,
while excluding `runner`, `_run`, `run_` and `$run`. Matching is case-sensitive;
Prefix, Contains and Match case controls do not change this mode.

The shared reference engine defines the token policy: ASCII letters, digits,
underscore and dollar belong to tokens. Non-ASCII non-whitespace, non-control
runs stay intact conservatively, including combining marks. A query must fit
within 1,024 UTF-8 bytes, contain one token, and not start with an ASCII digit.
There is no Unicode normalization. These are **whole-token text occurrences**,
including declarations, comments and literals; they do not establish compiler
name binding or a complete semantic-reference inventory.

Occurrences honors the selected file types and **Workspace**, **Folder**,
**File**, or frozen **Visible atlas files** location. Live search captures
sources as the query advances. With **Captured index**, an occurrence query
can skip a file when its index proves the identifier text is absent under the
selected case and encoding rules. Only files sent to the token extractor spend
its verification-byte budget. A substring inside a longer name still requires
whole-token verification. Unindexed and incompatible files use the same
extractor, and unreadable text keeps coverage partial. All file extensions can participate when their source encoding is supported;
this mode does not rely on the declaration extractor's language list.

The native atlas query retains at most 1,000 matches, examines at most 4,096 files
and spends at most 32 MiB of source-read work. Its live and indexed captures admit
**1 MiB per file**. The shared occurrence extractor also serves Reader and saved
repositories, where complete captures may reach **32 MiB**. UTF-8 and BOM-marked
UTF-16 in either byte order preserve original source ranges. Oversized sources,
malformed text, read failures and exhausted budgets
remain explicit incomplete coverage. Reaching the result allowance alone does
not prove omitted matches: the query can continue checking later files for a
further whole-token occurrence.

Selecting a result opens its exact retained source and revalidates the selected
original-byte range through the reader's existing Occurrences inventory. It
does not reopen the working file or substitute a substring hit. The resulting
highlight and copy actions retain their own occurrence identity, including when
the file changes after the workspace search. Results from superseded modes,
scopes or query generations cannot authorize a new selection.

The host, C boundary, native worker/decoder and retained-reader regression
suites cover the complete route. These code-first additions still await
executable Rust/Swift verification and physical-Mac qualification.

## Searching large files across a project

Choose **Search large project files…** in the search sidebar to search text,
hexadecimal byte patterns, expressions, whole identifiers or finite-width Regex
in the sidebar's selected location and file types,
using independent, progressive project discovery for workspace, folder and exact-file
scopes. Content search continues beyond the atlas's 20,000-file ceiling without
building a larger map or retaining every discovered pathname. Frozen visible-atlas
selections keep their explicit map membership. All four selections use the same
location and file-type predicates as ordinary search. Rust scopes
include `Cargo.toml`; custom extension scopes keep their exact selected keys,
and an empty custom scope searches no files.
This route streams file contents through the shared Rust matcher, including
files beyond the ordinary search's 1 MiB per-file and 32 MiB total capture limits.
Text modes recognize UTF-8 and UTF-16 in either byte order. Text queries
contain 1–1024 UTF-8 bytes; overlapping matches keep their exact original byte ranges.
Hex bytes mode searches 1–1024 original bytes independently of text encoding.

For progressive workspace, folder and exact-file searches, **Text encoding**
offers **Auto (BOM)**, **UTF-8**, **UTF-16 LE** and **UTF-16 BE** in Text,
Expression, Occurrences and Regex modes. Auto uses UTF-8 unless a supported BOM declares
UTF-16. An explicit UTF-16 decoder also searches files without a BOM; it applies
to every admitted file and never guesses a different byte order from the data.
A matching BOM is skipped, while malformed text remains incomplete coverage.
The frozen visible-atlas transport retains Auto decoding and does not expose
explicit choices. Hex bytes has no text decoder.

Decoder choice belongs to the immutable search request and is checked on every
progress, page, hit and stop receipt. Pause/Continue and earlier/later result
windows preserve it. Changing the picker cancels entered work and leaves prior
results readable with their original decoder, but revokes selection, Keep and
current-context authority until **Search** accepts a new observation. Retained
matches and current-context handoffs carry the decoder that produced their exact
original-byte evidence. This native integration uses the additive
`fcb_catalog_stream_open_with_encoding_policy` C entry point; older text-open
entry points preserve Auto behavior.

Choose **Text** for literal matching. **Match case** selects exact spelling;
turning it off uses Unicode scalar lowercase matching without canonical
normalization or full case folding. Lowercase results retain each match's
original spelling and encoded bytes.

Choose **Expression** to combine literal terms, quoted phrases, exclusions such
as `-generated`, and `path:` or `lang:` filters. For example,
`"retry request" timeout -deprecated path:src/ lang:rust` finds occurrences of
`retry request` in admitted files whose observed text also contains `timeout`
and does not contain `deprecated`. The first positive literal supplies the
counts, retained bytes and highlights. The shared engine parser admits up to
64 terms and filters within the 1,024-byte query limit. Select the separate
**Regex** mode for a pattern; see [continuous project Regex](#continuous-regex-across-large-projects).
**Match case** applies to all expression text predicates. Opening the
sheet from the sidebar's Expression mode preserves that mode and the raw query.

Every required and excluded term is checked against the same continuous file
observation, including terms beyond the retained-hit allowance or earlier
capture limits. An observation cut short by an I/O limit, Stop or a decoding
failure cannot provide expression hits. Reaching the observed end establishes predicates over
those observed bytes; it does not establish an atomic file snapshot. Changed or
unavailable final metadata remains disclosed and keeps overall coverage partial.
Retained result ranges identify primary literal occurrences. Their bounded
excerpts may include nearby text, but do not retain independent evidence for
every other required or excluded term.

Expression path and language filters intersect the frozen sidebar location and
file types before source reads. UTF-8 root-relative paths are filtered directly;
non-UTF-8 paths use the engine's escaped search key. The summary separately
reports files excluded by these expression filters and by native location/type
selection. **Count all matches** stays on in Expression mode because a file must
be observed through its end before all text predicates can be established. The
selected byte and read-call limits still apply, at most 256 rows are retained,
and **Stop and keep matches** remains available. Returning to Text, Hex bytes or Occurrences
restores the user's counting preference.

Choose **Occurrences** for one complete identifier. **Match case** starts enabled;
turn it off to compare the complete token using Unicode scalar lowercase. This route
continues beyond the captured occurrence extractor's 32 MiB source allowance,
subject to the same total scan limits as Text. It uses the same token policy as
captured occurrences: ASCII letters, digits, underscore and dollar are token
characters, and an identifier cannot start with an ASCII digit. Non-ASCII
non-whitespace/non-control runs use conservative boundaries. Comments and
string literals are included. These are text candidates, without compiler
resolution or a claim of semantic completeness.

The matcher carries token state across decoder windows and work quanta.
Only an observed delimiter or actual source end can finish a matching token;
a scan-budget cutoff does not turn a prefix of a longer token into a hit.
Occurrences supports the same scopes, progress, Stop, cancellation and
**Count all matches** options. Lowercase matching retains each hit's original
spelling and exact byte range: `k` can find `K` and `K`, while `i` does not match
only part of the lowercase expansion of the whole token `İ`. There is no full
case folding or canonical normalization. Opening from the sidebar's Occurrences
mode selects it automatically.

The sheet freezes the location and file-type selection when it opens. Moving the
camera, changing the sidebar or refreshing the sheet's catalog cannot widen that
selection. Reopen the sheet to choose another scope. Workspace, folder and exact-file
searches observe current membership anew on each query; their discovered and eligible
file counts grow as the walk advances. The progress display keeps the total unknown
while more discovery remains and separately reports discovered files awaiting scope
admission. For a visible-atlas scope,
choose the atlas view in the sidebar first. Files absent from the search catalog
remain separately reported as missing requested files, preventing a false
complete result. Location/type exclusions are reported separately from discovery
policy exclusions and do not consume file-read, byte or result budgets.

Open the sheet, enter the literal, byte pattern, expression or identifier, choose **256 MiB**, **1 GiB**, or **4 GiB** as
the total source I/O budget, and press **Search**. There is no per-file capture
ceiling. The scan admits at most 1,048,576 read calls and retains at most 256
matches. It uses a 16 KiB input buffer. Hex bytes and case-sensitive Text, Expression and Occurrences share one
original-byte primary witness per file with retained matches; their lowercase modes retain each
hit's original spelling and bytes. Each retained hit also keeps up to 160 original
bytes before and 160 after the match, from those same reads. Context residency
stays bounded per match; the scan does not retain a separate whole-file capture.
While the scan runs, select any of the first 32 matches from finalized file
observations. You can inspect or copy the retained excerpt while the search
continues. **Read current context** opens the working file under the project
grant and verifies the original match bytes before highlighting. When the scan
finishes, pauses or stops, the selected occurrence stays selected in the accepted
results. A result without a usable excerpt can be selected for inspection when
that retained result is accepted. Matches in the unfinished file appear after
that file observation finishes or you choose **Stop and keep matches**.

For progressive workspace, folder and exact-file searches, **Pause** stops
scheduling after the current bounded batch and makes all retained matches
(up to 256) available for selection, exact copying, verified current-context
reads and **Keep** in the Reading Desk. It preserves the unfinished file, its
decoder and matcher state, and the discovery cursor. **Continue** resumes that
same observation with the same query and source identities and the remaining
I/O budget. Reading a paused result uses its retained bytes and does not advance
the scan or reopen its source. Paused coverage remains explicitly incomplete;
an unfinished file's provisional matches are not published. Frozen visible-atlas
searches retain their existing preview and Stop workflow.

For Text, Hex bytes, Expression and Occurrences, **Scan later matches** and **Scan earlier matches**
open another bounded result window when available. Each action scans current
files again from the beginning, charging skipped matches against the same I/O
budgets. The new window replaces the previous observation and receives fresh
query and source identities; files may have changed between scans. Progressive
queries also rediscover membership, and discovery order can change between walks.
These ordinal windows therefore describe new observations, not stable pages of a
frozen workspace result set. A regular
**Search** starts again at the first window. Each Expression window counts all
qualifying primary matches within the I/O budgets and retains up to 256 results
after the requested number of skipped matches. Required and excluded predicates
are re-evaluated against each new file observation, including files whose
primary matches all precede the retained window.

Enable **Count all matches** to continue through the selected files after the
256 retained rows fill. The total includes overlapping occurrences and matching
files with no retained rows. The sheet distinguishes the total counted matches
from the rows available to open or copy. A finished, unchanged observation can
establish a complete count even when additional rows were omitted. If a byte or
read-call budget, unsupported text, unavailable file, changed source or Stop
prevents complete coverage, the displayed count remains partial. Counting uses
the same memory, I/O and cancellation limits; it does not retain more source or
occurrence rows. Without this option, the first additional match beyond the row
allowance still stops Text, Hex bytes and Occurrences scans. Changing the option revokes the previous query's
results and requires a new search.

Choose **Stop and keep matches** to accept proved results immediately after the
current scanner quantum drains, including matches already found in the active
file. That file is recorded as `user-stopped` and incomplete; its exact match
bytes and available surrounding context remain readable. Stop performs no new
source reads or matching work. If the requested context extends beyond observed
bytes, the excerpt stays explicitly incomplete.

Only matches already established by the scanner are kept. Stop does not supply
an end-of-file assertion, complete an unfinished identifier, or qualify an
expression whose required/excluded predicates remain unresolved. The accepted
partial result supports selection, exact copying, verified current-context
reads and keeping evidence in the Reading Desk. Stop is also available while
paused and ends the resumable query. If the search finishes before Stop is
observed, its completed result is preserved; repeating Stop preserves the same
accepted result. Counts remain partial when the source or discovery is unfinished.

**Cancel and discard**, query edits and replacement searches revoke the current
attempt's delivery while entered work drains on the worker. They do not convert
a canceled attempt into a stopped result. Previously accepted evidence remains
readable when retained by the surface, with obsolete actions disabled.

Workspace, folder and exact-file search has no total discovered-file cutoff. It
retains at most four discovery pages of 256 entries each, one active streaming
reader, 256 result rows and a bounded diagnostic prefix. By default, the shared
`repository-rules-v1` policy observes supported `.gitignore` and `.fcbignore`
rules. Traversal still has separate path, depth, pending-directory and rule-reading
limits; a refusal remains visible as incomplete discovery. Matches keep their raw
path and original bytes independently of discovery-page eviction, so a result
from a later file can still be copied or opened in the current-context reader.

Visible-atlas search opens the exact file, folder or project catalog belonging
to its frozen view and inherits that view's selected discovery policy. An exact
file is admitted directly without spending a parent catalog's allowance on its
siblings; folder and project catalogs retain their 20,000-file bound. The frozen
region membership remains unchanged, and an empty selection searches no files.
**Refresh file catalog** observes the same target and policy again. Reopen the
sheet to choose another scope or policy. **Reset search** releases results and
prepares another query within the frozen selection. A subsequent progressive
query observes current membership again, including new files.
Neither path claims an atomic workspace snapshot or treats undiscovered files as
proven no-match results. The summary separately reports incomplete discovery,
unexamined files, unsupported text, unavailable files, failed reads, and byte,
call or match-limit stops, and user-requested stops. Excluded entries include pruned directories; their
count is not an invented count of all files beneath them.

Result rows show a retained excerpt when its decoded boundaries can be verified.
Select a result to inspect the excerpt around the highlighted match. The excerpt
requests 160 original bytes on each side, clipped to the observed file bounds.
It uses only bytes already read by that search; reaching a byte, read-call or
match limit never triggers additional reads to fill its suffix. A short suffix
is labeled **partial excerpt**, independently of file or query completeness.

The displayed text uses scalar and CRLF boundary guards and can cover less than
the retained original-byte range. Both ranges are shown when they differ. CRLF
is preserved; a leading BOM is represented in the original bytes and excluded
from decoded text. **Copy excerpt** copies the verified displayed text, while
**Copy excerpt hex** preserves every retained excerpt byte, including edge bytes
that cannot form a text highlight. When guarded decoding is unavailable, the
literal and original hex remain inspectable. **Copy match** and **Copy original
hex** continue to copy only the exact match's decoded spelling and encoded bytes.
Selecting or copying these retained values performs no source I/O and remains
meaningful after the working-tree file changes or disappears.

Choose **Keep captured excerpt** to retain the verified displayed context in the
Reading Desk. The action uses the selected result's existing captured bytes and
performs no additional source reads. After Keep succeeds, **Read kept excerpt or
add note…** opens that exact saved passage directly. Its readable context,
original-byte coordinates, encoding and observation evidence remain available
after the search closes, a replacement query runs or the live path changes.
The retained record describes the captured excerpt and its known bounds; it
does not claim an immutable whole file.

**Keep captured excerpt** requires an accepted result with a verified lossless
text mapping and enough captured decoder context. **Keep captured bytes** saves
every original byte in the bounded retained context without decoding, including
edge bytes, malformed text and raw search results. The resulting byte passage
opens in Hex and supports notes, checkpoint recovery and source-pack export.
Both actions preserve the selected result's source identity, range, digest and
consistency evidence without reopening a path. Stale results cannot enter the
Desk through a newer query, and an unconfirmed Keep is reconciled before another
import is admitted.

**Read current context** explicitly opens the current canonical pathname
under the current project access grant, creates an independent observed reader,
and checks the literal's original bytes before highlighting. Changed bytes are
reported as changed; the earlier result never claims the new file's identity.
For an occurrence result, this comparison verifies the retained token bytes;
it does not re-establish surrounding token boundaries or compiler binding.
For an expression result, it verifies only the primary literal bytes; it does
not re-evaluate other required or excluded terms against the current file.
Changing the query, mode or case policy, refreshing the catalog, replacing the
project or closing the sheet closes this child reader and revokes its actions
synchronously.

The progressive host service is
`fcb_app::host::catalog_session::CatalogContentSearchSession`; native hosts use
[`fcb_catalog_stream.h`](../../crates/fcb-bridge/include/fcb_catalog_stream.h).
Each query owns an independent handle, bounded advance operations and
revision-checked result pages. Its `fcb.catalog-stream/1` receipts explicitly
describe progressive membership and never invent atlas node or layout identities.
The visible-atlas route retains `fcb_app::host::atlas_stream_search` and
[`fcb_atlas_stream_search.h`](../../crates/fcb-bridge/include/fcb_atlas_stream_search.h).
Both reuse the same streaming matcher, expression semantics and exact witness
representation. New receipts add per-hit `context` metadata, retain their schema
identifiers, and report `capture_kind: "literal-witnesses-with-context"`.
Existing literal witnesses keep their meaning; older witness-only receipts
remain readable without an invented excerpt. Added core, host, C ABI and native cases target large discovery,
encoding, original-byte retention, query replacement, cancellation, bounded
results, counted progress and Stop. They are code-first additions: executable
Rust/Swift verification and physical-Mac qualification remain pending.

## Searching original bytes across a live project

In **Search large project files…**, choose **Hex bytes** and enter complete
hexadecimal pairs, for example `00 ff 41`. Uppercase and lowercase digits are
accepted, with optional ASCII spaces, tabs or line breaks between complete
pairs. The limit is 1,024 actual bytes and 4,096 UTF-8 bytes of input spelling.
Half pairs, prefixes such as `0x`, and separators inside a pair are rejected
before starting a search. The accepted query is shown as canonical lowercase
hexadecimal.

This mode searches the original file bytes. NUL, binary data, malformed text,
BOMs, UTF-8 continuation bytes and partial UTF-16 units can all match. Byte
matches may overlap or cross read-buffer boundaries. **Match case** is hidden
because raw bytes have no case-folding or decoder policy. Workspace, folder and
exact-file queries use progressive discovery; visible-atlas queries preserve
their frozen membership. File types and the selected discovery policy continue
to constrain both routes.

The existing total I/O budgets, bounded retained results, **Count all matches**,
later/earlier result windows, **Pause** / **Continue** for progressive queries,
**Stop and keep matches** and cancellation behavior also apply. Counts distinguish
observed matches from retained rows. Raw matching does not report malformed
text as unsupported decoding, but unavailable files, changed observations,
scan limits and incomplete discovery still keep coverage partial.

Select a hit to inspect its exact original byte range and retained hexadecimal
witness. **Copy original hex** copies only the match; **Copy excerpt hex** copies
its bounded surrounding bytes from the same observation. **Keep captured bytes**
retains that complete bounded context in the Reading Desk, where it can be read
in Hex, annotated, recovered from a checkpoint and exported in a source pack.
These actions perform no additional source reads, including after the live file
changes. Desk passages kept from raw queries record `encoding: "unselected"` and
`passage_kind: "original-bytes"`; they do not invent a decoded spelling or a text
selection.

**Read current context** opens a separate current-file observation with an
explicit UTF-8 display. It compares the retained original match bytes where
the current page provides them, independently of character boundaries. Changed
bytes are reported as changed. Bytes outside that page's retained range remain
unverified, including a leading BOM omitted by the text projection. A verified
byte match is not presented as a decoded text highlight, and it does not prove
that neighboring bytes or the whole file are unchanged.

The C bridge passes binary buffers and lengths to the shared Rust matcher;
hexadecimal parsing is only native input framing. Raw responses require explicit
query, scope, count/window and original-byte witness evidence. Missing fields or
text-mode replies cannot silently replace an accepted byte query. Production
code and focused regression sources are included; executable Rust/Swift tests
and physical-Mac qualification remain pending.

## Searching the Reading Desk's open sources

The Reading Desk can search its open complete-source panes together. Choose
**Open sources** under **Find in**, keep the files you want to investigate in
the Desk, enter a query in **Find in open
sources**, and choose literal text, an expression, an identifier or **Regex**. The search
uses the exact captures already retained by the Desk, including captures from
different projects and restored checkpoints. It performs no source-path reads.

Duplicate panes share one searched source. Different captured revisions remain
separate even if they have the same label. The scope is frozen when a query is
accepted; changing panes later does not add sources to its remaining pages.
Start a new query to search the newly opened set. Captures retained only through
history or bookmarks, and the separate observed-passage collection, are outside
this open-source scope.

Literal and identifier matching offer case-sensitive or Unicode lowercase
comparison. Lowercase comparison does not normalize Unicode. Identifier
results are whole-token textual candidates, including comments and strings.
Expressions can combine a primary phrase with required and excluded terms;
those predicates apply within each source independently. Path and language
filters require repository metadata and are unavailable in this scope.

**Regex** uses the shared bounded first-party engine and is always
case-sensitive. Character classes, grouping, alternation, repetition and
whole-input anchors are available; lookaround, backreferences and patterns
that can match empty input receive an explicit error. Matches are leftmost,
longest and nonoverlapping. The controls show that fixed case policy while
preserving your case preference for the other modes. Older injected transports
that do not advertise Regex keep their existing mode choices.

Finite-width patterns such as `needle[0-9]{1,6}` search every complete capture
admitted by the Desk (up to **4 MiB per source**), using bounded decoder and
matcher windows. UTF-16 expansion beyond 1 MiB of decoded text remains
searchable. Unbounded repetitions such as `+`, `*` and `{m,}` retain the
**1 MiB original and decoded limit**. All sources share **67,108,864 matching
work units** per result window. The shared finite verifier's 32 MiB ceiling
does not change the Desk's separate capture-admission limit.

The source list explains size exclusions, malformed text, exhausted work and
unexamined sources; unbounded patterns can also reach the decoded-size limit. Incomplete sources contribute no tentative matches;
later healthy sources remain searchable after source-size or decoding
exclusions. The query can retain matches of up to **16 KiB in both original and
decoded form**. A larger retained match returns a specific error and preserves
the preceding accepted query; narrow the pattern to obtain navigable results.

The native decoder verifies the Regex syntax/matching policy, finite-width
proof and source ceiling, work limits, per-source coverage and transition totals
before enabling rows. Continuations must retain the same compiled-width policy. A result's
matched spelling can differ from its pattern: searching `a[0-9]+` can select
`a333` at its exact original UTF-8 or UTF-16 range. Existing frozen continuation,
lost-response reconciliation and capture-specific activation apply to Regex.

The native query retains up to 64 hits at a time and counts matches across the
frozen captures within a 32 MiB aggregate scan allowance. Its results distinguish
the number of matches from displayed rows and show whether coverage is complete.
Unsupported text in one source leaves other open sources searchable and makes
the coverage partial. **Next matches** replays the same captured bytes and query
options; it does not open a newer working-tree revision.

Selecting a result focuses an existing pane for that exact source revision and
selects the original byte range in its reader. If the original pane has closed,
another pane for the same capture can receive the selection. If every matching
pane has closed or changed source, the result cannot open a live path under its
old label. The Desk's normal history, copying, notes and full-reader actions
remain available after successful navigation.

Queries run on the Desk's serialized worker and support cancellation. A failed
replacement preserves earlier results when the engine confirms they are still
accepted. If a reply is lost after acceptance, state reconciliation checks which
query owns activation before enabling old rows again. Checkpoint replacement
clears the old query. Focused host, CLI, C bridge and native regression sources
cover these workflows; executable verification remains pending under the
repository's code-first worker rules.

## Searching the Reading Desk's kept passages

Choose **Kept passages** under **Find in** to search the saved selections in the
Desk's **Observed passages** collection. This includes excerpts from large-file
readers, immutable captured readers, streamed search and restored checkpoints.
The query searches retained selection bytes without opening their source paths.
Unselected decoding context, personal-note text and the unknown remainder of a
file are outside this scope.

**Text** finds literal text within saved text passages. **Match case** controls
exact comparison or Unicode lowercase comparison; lowercase does not perform
full case folding or normalization. Saved byte-only passages are explicitly
excluded from Text coverage, even if their bytes could decode as text.
**Hex bytes** searches every saved selection's original bytes. Enter hexadecimal
pairs, for example `00 ff 61`, to find binary data, BOMs, malformed text or partial
Unicode characters. Hex mode does not select a decoder or change a passage's
kind. Text and byte needles accept 1–1,024 bytes.

Each saved passage contributes its own occurrences, including overlapping
selections from the same source. The query freezes the passage order, selections,
notes and backing bytes. New passages do not join later pages. **Next matches**
uses that original scope and query even when the query field has been edited;
use **Find** again to search the current collection. Open-source Find and
kept-passage Find retain independent results.

The native query counts all admitted occurrences and retains up to 64 rows per
page. Its aggregate scan allowance is 32 MiB of decoded UTF-8 in Text mode or
original bytes in Hex mode. A whole selection must fit the remaining allowance;
an incomplete prefix cannot establish a match count. Unsupported text and
unexamined passages keep coverage partial. Counts, excluded passages, unavailable
passages and displayed rows are reported separately.

Selecting a Text result opens its saved passage with the exact match highlighted
and its absolute original-byte range shown. Hex results open a bounded byte
neighborhood with the original match selected, including for saved text passages.
The existing note editor and copy actions remain available. Reading a result
does not change the Desk's selection or reading history. The host checks the
saved record, note update sequence and retained observation before activation;
an edited, forgotten or checkpoint-replaced passage cannot be opened through an
old result. Already accepted query pages retain their frozen evidence.

Search, continuation, reads and clear use the Desk's serialized worker and its
cancel/drain lifetime. An uncertain reply is reconciled against the separately
accepted passage-query generation before old rows can activate. Checkpoint
replacement clears accepted queries while retaining the generation high-water.
Older embedded transports without this capability retain their existing Desk
behavior. Host, CLI, C boundary, registry and native regression sources cover the
workflow; executable and physical-Mac qualification remain pending.

## Pinning observed files in the workspace

Open an observed reader from the main project's source actions and choose
**Pin in workspace**. This moves the existing reader into the workspace while
preserving its opened file, accepted observations, selected text or original
bytes, Find state and Back/Forward history. Pinning does not reread the source,
allocate another reader owner, or describe unknown file ranges as captured.

The workspace admits **two observed pins**. One can sit beside the current source;
choose **Read both observed files** to display two observed readers together.
**Return to current source** restores the current-source arrangement. When
complete-capture pins also exist, the **Pinned readers** control switches between
the two sets. At most two reading surfaces are displayed together.

Each compact pane offers bounded previous/next ranges, retained Back/Forward,
Find, copying, and keeping selected passages in the Reading Desk. **Go to…**
opens the full byte/line controls; **Results…** opens Find controls and witnesses.
The actions menu includes Hex bytes, wrapping, visible whitespace, observing the
range again, reopening the current pathname and exporting a fresh byte range.
New reads remain independent observations. Returning to a retained observation
keeps its original bytes even if the current file has changed.

Same-folder discovery refresh preserves the pins and their file grants; selected
text can seed a fresh query in the refreshed project. Replacing the project or
its native grant closes the old pins. Closing one pin leaves other readers intact,
and an operation already in flight keeps its original access until it drains.
Standalone selected-file readers and readers nested inside Quick Open or streamed
search keep their existing ownership and do not yet expose this pin action.

Ownership and lifecycle regression sources cover zero-read transfer, exact text
and byte selections, source mutation, history, refused admission, the four-owner
limit, grant changes, draining and delayed callbacks from the former sheet.
The app build includes the pane, but these Swift/AppKit paths still require
executable and physical-Mac qualification.

## Comparing retained observed passages

With two observed files pinned in the workspace, open **Compare passages**.
Choose **Compare selections** when both readers have accepted text or original-byte
selections, or **Compare visible passages** to compare their current byte windows.
The first pin supplies Before and the second supplies After. The action freezes
both accepted observations and intervals before opening the comparison.

Each side admits up to **256 KiB of original bytes**, regardless of the full
file's size or the passage's absolute offset. The shared engine compares only
those delivered bytes. It preserves the original owner, observation ID,
requested and delivered ranges, extent SHA-256, encoding and consistency
evidence. Missing ranges and evicted observations are refused. There is no
source reopening, new observation, file metadata query or whole-file claim.

Use **Previous change**, **Next change** or **Inspect range** to examine paired
equal, changed and unresolved spans. **Show full passages** restores both full
inputs. Each side has an independent Hex view and exact byte copying. Text and
text copying are available only when the existing admitted text reproduces the
same original bytes; selections inside UTF-8 characters, UTF-16 code units,
BOMs or malformed input remain valid byte comparisons.

The default comparison has bounded work and edit allowances. **Refine** increases
those allowances while keeping both original observation IDs and ranges fixed.
If either old observation has been evicted or its owner has closed, further
comparison is refused and the last accepted report stays available. While the
comparison remains open, its frozen passages, span inspection and copy actions
survive original-page navigation, live-file changes and source-owner closure.
Removing the entire pinned/project presentation may dismiss its comparison sheet.

Pair operations reserve both readers while entered work drains; canceling or
closing either input prevents stale publication. Starting another comparison
sheet uses a fresh generation on the before reader. Neither comparing nor
inspecting a span replaces the original pins' selections, Find state or history.
The host/C and native regression sources cover these guarantees; executable
and physical-Mac verification remain pending.

## Keeping large-file passages in the Reading Desk

Select text in the **Observed Range Reader** and choose **Keep selected passage**.
The action retains the exact accepted observation and its original byte range;
it performs no additional source reads. Open **Reading desk…** and use the
**Observed passages** section to read the saved text, add a rationale, or copy
the text, text with location, or exact original bytes as hex. **Keep note in
desk** accepts the personal edit. The passage remains readable after the source
reader closes, the live file changes, or the Desk is recovered on a later launch.

In **Hex**, select a range and choose **Keep selected bytes**. This accepts
arbitrary original-byte boundaries, including individual BOM bytes, partial
UTF-8 scalars, UTF-16 code units and malformed input. The accepted byte window
and observation identify the selection; hidden decoder context is unavailable
to this action. Raw-byte Find excerpts can be kept by the same route. No source
read or decoding occurs during this handoff.

Saved byte passages open in the Desk's Hex view with absolute offsets and offer
exact Hex copy and Hex with provenance. They support the same notes, recovery,
and export as text passages. Their kind remains `original-bytes` even when their
bytes happen to decode successfully; they never claim Unicode text or a text
selection. Text passages keep their existing decoder-boundary validation.

**Keep in reading desk** also accepts selected passages from immutable reader
captures larger than 4 MiB, up to the reader's 32 MiB capture limit. It retains at
most 256 KiB of selected original bytes plus eight decoder-context bytes per
side, preserving original owner/file/revision, raw path, encoding and absolute
offsets. These items appear under **Observed passages** and support existing
personal notes, checkpoint/recovery and source-pack export. Their evidence is
labeled `host-supplied-sequence`: an immutable excerpt from retained bytes, with
no live reread or whole-file Desk claim. Complete-source Desk panes and comparison
retain their independent 4 MiB limits. Changed source/selection intent is refused;
an uncertain save is reconciled against accepted Desk state without automatically
importing again.

Keeping a Hex selection in an ordinary, pinned or comparison reader saves a
bounded original-byte passage at any supported capture size. It preserves up to
256 KiB of selected bytes plus the same bounded context, including selections
inside BOMs and Unicode characters. Readers reopened from the Desk and their
pinned readers expose this passage action too. Their separate header action
continues to update the original Desk pane's saved location, including point
locations and ranges larger than the passage budget. Older embedded hosts that
lack the byte-passage capability report it as unavailable.

This handoff is available from a selected file, project-file reading, Quick Open,
and streamed search context. They all use the same Reading Desk. Ordinary
retained readers opened through **Open…** also expose their existing Keep action.
Observed passages have their own collection; they do not become complete-file
panes. Their detail view shows absolute original offsets, retained context,
encoding, observed lengths, consistency evidence and an extent SHA-256. A
passage above 4 GiB keeps its actual position in the original file. Malformed
input retains its exact original bytes while replacement text is disclosed.

The Desk shares 32 retained-source slots, 32 personal-record slots and 32 MiB of
original bytes across complete captures, bookmarks and observed passages.
Text and byte selections from the same captured extent share its backing bytes. Different
excerpts from one source observation retain separate extents and personal
records; their metadata and overlapping original bytes must agree. Each new
extent and passage counts against the existing limits. Selected passages are
bounded to 256 KiB. Forgetting the last passage releases its observation;
forgetting one passage preserves any others that share it.

Observed passage details can find exact copies of the saved selection in another
retained Desk capture. Choose a destination pane, search its retained bytes,
and inspect the original-byte ranges and bounded text or hex previews. Search
pages contain at most four copies. A continuation or work cutoff remains
explicitly incomplete, even if the page contains only one match; further pages
use the returned cursor and the work budget can be increased when needed.

The read-only operation preserves the saved note, pane selections and navigation.
Dirty note text remains in its editor. Neither source path is reopened, and a
bounded old observation is never treated as a complete old file. The destination
retains the existing 4 MiB capture limit. Text candidates disclose incompatible
encoding or scalar/CRLF boundaries; binary passages retain their exact original
bytes without decoding. Old observation offsets can exceed 4 GiB, and the
preview uses those original coordinates. Finding equal bytes does not itself
move a note or prove which repeated occurrence is its intended destination.

After reviewing a compatible candidate, explicitly confirm it as the passage's
new location. Confirmation rechecks the saved note version, exact destination
capture and every selected original byte. It preserves the note's ID, kind,
label and body, increments its version, and retains fresh destination evidence
with up to eight context bytes on either side. Other passages keep their old
observations. Pane selection, focus and navigation history stay in place.
The retained destination label remains descriptive provenance, never a live
source grant or an inferred native pathname.

An unsaved note draft remains editable after the accepted move and is retargeted
to the new accepted passage. If delivery of a confirmation result is uncertain,
the editor retains the submitted intent and offers state reconciliation. Done,
forget, note save and another confirmation remain blocked until that outcome is
resolved. Reconciliation checks the submitted attempt, unchanged note contents,
incremented version and exact destination evidence; it never resubmits the move.
Confirmed evidence and notes are included in checkpoints and source-pack exports.

Explicit checkpoints and **Recovery… → Enable automatic recovery** include
observed context and accepted notes. A Desk containing original-byte observations
with no selected decoder writes **FCBK 1.4**. That version preserves the explicit
byte-passage kind and adds an unselected-encoding tag; decoded-text passages
cannot use it. Byte passages with a recorded UTF-8 or UTF-16 encoding continue
to write 1.3, observed-text-only desks write 1.2, and desks without observed
passages write 1.1. Existing 1.0–1.3 checkpoints remain readable. Older readers
reject the new version rather than reinterpret its bytes as text. Recovery
never reopens stored source paths. Unsaved note drafts retain the existing close
protection, and an unconfirmed Keep or note response is reconciled before another
copy can be submitted.

**Export source pack…** includes complete-source bookmarks and observed passages,
including a Desk containing observed passages only. The export preserves each
saved selection's exact original bytes, label, full note and observation evidence
without reopening a live path. An observed passage exports only its selected
range, with absolute original offsets and an explicit observed-extent identity;
it never claims a complete immutable file. Source and JSON limits apply to the
whole export. A selection that does not fit retains its metadata and note with
an omission reason. If all metadata cannot fit, no destination is created.

Each exported text selection also provides readable `selected_text` when exact
decoding and the remaining JSON byte and scalar budgets permit. This works for
retained UTF-8 and UTF-16 captures and for observed passages recovered offline,
using their saved encoding and absolute offsets. Original line endings remain
intact. `selected_text_status` explains a malformed, split or budget-limited
selection; the authoritative original hex is preserved. Initial BOM omission is
explicit, and optional text cannot consume space reserved for later original
selections or notes. `complete` continues to describe original-byte coverage.
Every observed entry records `passage_kind`. Original-byte passages export
`selected_text: null` with `selected_text_status: "original-bytes"`, retaining
their selected hex and full note without invoking the decoder. Whole-selection
source and output limits apply equally to text and byte passages; omitted
payloads retain their kind, location and personal metadata.

Complete-capture-only exports retain `fcb.desk-source-pack/1`. Exports with
observed passages use `fcb.desk-source-pack/2`, preserving bookmarks followed by
observed passages without deduplicating personal records. A source pack shares
selected evidence; a checkpoint preserves the entire recoverable Desk.

Core, host, actual C transport and native regression sources cover bounded
retention, full-width offsets, UTF-16, malformed bytes, source closure, stale note
versions, canceled/lost responses, byte-only and mixed checkpoint recovery,
unknown passage kinds, and exact original-byte source-pack budgets. The implementation
remains code-first; Rust/Swift execution and physical-Mac qualification are pending.

## Finding text in one large file

The **Observed Range Reader** can search a file without capturing its complete
contents. Open it from the current source or Quick Open, choose UTF-8, UTF-16 LE,
or UTF-16 BE, and select **Text**, **Expression**, **Occurrences**, or **Regex**. Text uses a
literal; **Match case** chooses exact spelling or Unicode scalar lowercase
matching. Occurrences uses one whole identifier with the same case control;
its complete transformed token must match, and the original spelling and byte
range remain available for copying and verified navigation. Search uses the same
opened file object as byte navigation, including after that pathname is replaced.
Reopen explicitly to observe the replacement file.

Each search starts at byte zero and reads through a 16 KiB streaming buffer.
The selected scan limit bounds source I/O; the default is 256 MiB and the maximum
is 4 GiB. At most 256 hits are retained. Text admits 4,096 UTF-8 query bytes;
Expression, Occurrences and Regex admit 1,024. Matches split across read buffers retain exact original byte ranges,
including UTF-16 surrogate pairs. Enable **Count all matches** to continue
counting after the retained-hit table fills without retaining more rows or source
bytes. A completed unchanged observation can then report an exhaustive count;
byte/read-call limits, decoding failures, source changes and cancellation keep
that count explicitly partial. Without the option, Text, Occurrences and Regex stop
after the first match beyond the retained result allowance. The result reports actual bytes scanned and
read, and distinguishes reaching the observed end from stopping at a byte,
read-call, result, or encoding limit. A completed scan is an observation of a
mutable file, never an atomic snapshot.

Choose **Expression** for required terms, quoted phrases and exclusions. For
example, `"retry request" timeout -deprecated` finds the primary phrase
`retry request` only when the same observed file also contains `timeout` and
does not contain `deprecated`. The first positive literal supplies the counts,
highlights and retained byte witnesses; **Match case** applies to every text
predicate. The shared parser admits at most 64 terms within the 1,024-byte query
limit. Choose the separate Regex mode for regular expressions. Path, language and type filters are
rejected because this reader searches one explicitly opened file.

Expression searches check all required and excluded terms through the end of
one continuous observation, including text beyond the retained-hit allowance.
**Count all matches** stays on in Expression mode; returning to another
mode restores the previous counting preference. A scan cut short by a byte or
read-call limit, cancellation or malformed text cannot establish the predicates
and cannot publish expression hits. A completed predicate rejection reports no
qualifying matches. Reaching the observed end can qualify an expression over
those bytes, while changed or unavailable final metadata still keeps the overall
coverage partial. This does not turn the observation into an atomic snapshot.
Each result-page rescan evaluates the complete expression again.

Selecting a result displays its retained match and a captured excerpt with the
match highlighted; it does not reread the file. Each hit retains up to 160 original
bytes before and after the match from the same scan. These bounded excerpts
survive live edits and remain separate from the reader's eight observation
pages. They have requested and actual ranges, an independent completeness flag,
original hex, and decoded text and match coordinates when scalar boundaries
permit. Byte, call and match limits never trigger extra reads to fill context.
Clipped excerpts expose original hex when decoded text is unavailable. **Copy
captured text** copies the lossless decoded excerpt; **Copy captured hex** copies
the original captured bytes, including when text is unavailable. Replacement
text is never offered as a lossless copy. Hosts with older witness-only receipts
continue to show their retained matches without claiming captured context.

**Open captured excerpt** opens those same search bytes in the main reader,
selects the exact match, and adds an independent page to the eight-page history.
It performs no source reads or metadata checks, even if the file has changed.
The page retains the original search observation, occurrence and context ranges;
its new page identity does not imply a fresh observation of the current file.
Select any complete character range in this page to copy its text, original hex,
or text with location and original-search provenance. Back/Forward and these
selection actions remain available after another Find replaces the original
query. History eviction still applies. Context without safe decoded boundaries
remains available through captured hex; older transports leave this action
unavailable. Canceled, stale or refused openings preserve the accepted page.
Independent history copies are accounted for separately from bytes read from
the source, within the existing bounded retention allowance.

Copies of the match preserve its original spelling. **Read current
context** performs a separate bounded read with a fresh observation identity and
highlights the match only after its retained bytes agree with the new source
bytes. If the file changed, the original match remains identifiable and the new
context is labeled separately. Search does not invent surrounding text for an
old match or treat unchecked source as a proven negative.

**Go to verified match** reads fresh context and asks the shared source adapter
to verify the retained match before accepting the page. It checks original bytes,
the decoded match and the exact source-to-text range together. A changed or
unavailable match leaves the accepted reader page intact. Verified selections
remain attached to retained pages, so Back/Forward can restore the same highlight
without source I/O even after another query replaces the active search. For an
Expression hit, this fresh context check verifies only the primary matched
bytes. The page retains the expression and its qualification from the original
search observation; it does not claim to recheck required or excluded terms
elsewhere in the current file. For a Regex hit, it verifies the original matched
bytes without rerunning anchors, word boundaries or longest-match selection;
the page labels those assertions as belonging to the original search observation. This
action also handles valid matches beside malformed neighboring text through the
shared decoder's source map. **Read current context** remains available when the
intent is to inspect what changed.

Focus the source text or its Find field to use **Command-F**, **Command-G**,
and **Shift-Command-G**. Command-F focuses this reader's query; Command-G and
Shift-Command-G select the next or previous retained match through the same
actions as **Next match** and **Previous match**. These commands stay with the
focused reader, including when navigation is unavailable or a lookup is pending.
They select retained results and their captured excerpts without rereading
source; choose the current-context action explicitly when a fresh observation
is wanted. A failed or canceled match lookup keeps the previously accepted
occurrence, source highlight, context and history; a successful retry advances
from that accepted occurrence. Closing the reader or presenting its Reading
Desk suspends its commands.
They wrap only when the completed observation's entire match set fits in the
current page. An incomplete scan or a page that omits earlier or later matches
does not turn its retained subset into a complete cycle, and keyboard navigation
does not start a result-page rescan.

Use **Rescan next matches** to reach occurrences beyond the 256 retained rows,
and **Rescan previous matches** to return to an earlier result page. These
actions scan the same opened file object again from byte zero, skipping the
requested number of occurrences before retaining a new bounded page. Skipped
matches still spend the selected scan and read-call limits. A limit can stop
the scan before the requested page; the result then reports incomplete coverage,
rather than claiming those matches are absent.

Each rescan creates a fresh observation and query identity. Live edits may
change occurrence positions and counts between pages, so the reader replaces
the result page instead of combining different observations into one snapshot.
Labels show the retained occurrence range and distinguish a completed count
from a lower bound. Copy and verified context navigation use the accepted
page's exact original-byte witnesses, including later-page UTF-16, overlapping
and lowercase matches. Hosts without the additive page API retain first-page
Find and cannot perform result-page rescans.

Restarting a valid Find revokes the previous result actions until a replacement
reply is accepted. If cancellation races with worker acceptance, the old report
stays readable and its controls remain disabled until another Find succeeds.

Editing the query or encoding revokes old targets, cancellation leaves the reader
usable, and stale worker replies cannot activate a different query. Searching
does not evict the reader's eight retained byte observations. The backend, C ABI,
and native model regression suites cover these contracts. The focus-scoped
commands and transactional match-selection regressions are code-first additions;
independent strict-RCH execution and physical-Mac qualification remain pending.

### Regex in the Observed Range Reader

Choose **Regex** to search a bounded observation of the opened file, including
files beyond the complete retained reader's 32 MiB limit. For example,
`\bTODO\b|FIXME[0-9]{0,3}` finds exact markers, and
`(?m)^ERROR[^\n]{0,80}` includes a bounded part of an error line. The pattern
must have a finite maximum match length. Use a bound such as `{1,80}` for a live
stream; unbounded `*`, `+` and `{m,}` return `REGEX_UNBOUNDED_MATCH`. The shared
compiler admits at most 1,024 UTF-8 pattern bytes and 256 engine states, which
limits a match to at most 255 decoded scalars. Complete-capture Regex retains
its existing support for unbounded repetition.

Regex is case sensitive and uses leftmost-longest, nonoverlapping matches.
The existing classes, alternatives, word boundaries, multiline/dot-all flags
and scoped flags work across read boundaries. Unlike literal Text mode, Regex
does not report overlapping occurrences. Absolute anchors and word boundaries
refer to the continuous decoded observation. A buffer edge, pause, byte limit,
decoding failure or work limit cannot become a false end of file. Only proven
prefix matches survive a cutoff; the remaining count stays partial.

The **Regex work** control offers 64 Mi, 256 Mi and 1 Gi transitions, independently
of **Scan up to** and the retained-row allowance. Its default is 64 Mi transitions.
The receipt reports the work used, and exhaustion reports `work-limit` with the
confirmed prefix still available. A larger source or pattern can require a
larger work allowance even when it fits the byte limit. **Count all matches**
and later result-page rescans follow the same policies as Text Find. Changing
the pattern, encoding or work allowance revokes old result actions until a new
Find is accepted; failed or canceled replacements preserve the previously
accepted evidence.

Each hit retains its own spelling, original bytes, digest and bounded excerpt,
including differing match lengths, UTF-16 and a NUL scalar matched by `\0`.
Selecting or opening the captured excerpt uses those retained bytes without
reading the file again. **Read current context** and **Go to verified match**
can establish that the original bytes still agree in a new observation. They
do not recheck Regex assertions against the changed source. This distinction
and the frozen pattern survive Back/Forward and replacement of the active query.

Rust hosts use `ObservedReaderSession::find_regex_page`; native transports use
the additive `fcb_observed_reader_find_regex_page` ABI. Existing numeric Find
modes keep their meanings, and hosts without this transport leave Regex unavailable.
Receipts identify `fcb-bounded-regex/1`, `leftmost-longest-nonoverlapping`, and
the original assertion scope. Host, C-boundary and Swift regression sources
cover large files, read boundaries, variable witnesses, work limits, later pages,
and retained history. They are code-first additions; independent strict-RCH
execution and physical-Mac qualification remain pending.

## Line navigation in large files

The **Observed Range Reader** also accepts a one-based **Line** and a **Lines**
count. Choose a scan allowance and use **Go to lines** to read a physical line
window even when the file exceeds the complete reader's 32 MiB capture limit.
The range allowance bounds the selected source bytes; the scan allowance
separately bounds the prefix that must be examined to find those lines.

The operation starts at byte zero of the same already-opened file descriptor,
using the selected UTF-8, UTF-16 LE, or UTF-16 BE decoding. It retains the target
bytes during that same forward scan. It does not locate a line and then reread
possibly changed bytes, or reuse an old line index against a mutable file.
CR, LF, and CRLF are physical line endings; a final terminator does not create
an extra line. Original terminators remain available through exact hex copy.

Successful pages carry their observed physical line numbers and retain that
provenance through Back/Forward without file I/O. If EOF occurs partway through
the requested line count, the available final lines are returned. An absent
first line, an exhausted prefix-scan allowance, an oversized selected window,
a read-call limit, cancellation, and a detected source change have distinct
outcomes. They preserve the accepted page; a limit never becomes a claim that
the requested line is missing. Reduce **Lines** or increase the relevant
allowance when a selected window does not fit. Use **Go to location** to reach
a column within a single line larger than the maximum retained window.

Each request admits at most 4,096 lines, 256 KiB of selected source plus bounded
decoding context, 4 GiB of scan input, and 1,048,576 read calls. The scan keeps a
16 KiB input buffer and bounded selected bytes, without a whole-file buffer or
one stored offset per line. Before/after metadata checks apply to the opened
descriptor, including after a pathname replacement; they do not establish an
atomic filesystem snapshot. **Reopen current file** explicitly follows the
current pathname.

Rust host, C-boundary, native transport, and reader-model regression cases
cover same-scan retention, UTF-16 and CRLF boundaries, large prefixes, retained
history, limits, stale replies, and cancellation. These are code-first changes;
executable Rust/Swift and physical-Mac qualification remain pending.

### Exact columns inside giant lines

Enter a **Line**, **Column** and **Count** unit, then choose **Go to location**.
The units are Unicode scalars, UTF-16 code units, or decoded UTF-8 bytes. Both
line and column start at one. A tab counts as one unit before visual expansion;
the source BOM and physical line terminator are excluded. The position at the
end of the line's content is valid. A column inside a UTF-8 scalar or UTF-16
surrogate pair is refused rather than moved to another character.

This action can reach a point deep inside a giant line without requiring that
whole line to fit the Range allowance. The line/column scanner and bounded
surrounding bytes come from the same forward read pass over the opened file.
The selected Range and Scan up to limits, cancellation and metadata checks
continue to apply. A scan cutoff does not establish that the line or column
is missing.

The accepted page shows the exact original byte offset and typed location.
A native caret is shown only when its position can be checked against the
retained original bytes and is a native composed-character boundary. Logical
points inside combining sequences and replacement-decoded text remain exact
without presenting a rounded caret. Back, Forward and Copy use the retained
observation without file I/O; **Observe again** repeats its original typed
request as a new observation. Editing any location request field revokes an
obsolete pending result.

Source, host, C-boundary, native transport and model regression cases cover
these routes. Executable and physical-Mac qualification remain pending.

## Reading the atlas overview

At overview scale, a folder can show its name and the number of files mapped
under it. The count follows the current atlas and file-type filter. Cold files
count as soon as their metadata has a parcel. Zoom in to see individual
filenames once their parcels have room. The renderer gives filenames priority
and admits up to 32 nonoverlapping folder labels within the outermost four
directory levels.

## Prepared viewport source cache

Visible source parcels now use the persistent prepared-text cache from the live
viewport worker. A reopened or evicted file first obtains the current validated
Rust source capture, then can restore its native glyph rows and fitted raster
pixels. A matching glyph archive avoids whole-document CoreText shaping; a
matching raster archive avoids drawing the fitted tiles again. Color-glyph lines
retain their existing bounded native reconstruction path.

Glyph keys include the exact project root and relative path, source content key,
prepared format and layout policy, operating system, and native font environment.
Restoration also compares the complete source text and lexical runs with the
current capture and validates the physical fonts. Fitted pixels have a separate
key for their row partition, dimensions and pixel allowance, so a changed parcel
can reuse glyphs while producing the appropriate new raster. Pixels are reused
only after the associated glyph archive has been accepted.

Cache reads, codec work and publication run on the existing serial viewport
worker, under the source/cache owner lease and bounded preparation allowance.
Each native artifact is limited to **16 MiB**; larger preparations bypass this
optional cache. Corrupt or unavailable artifacts, denied writes and cache quotas
fall back to source preparation. Cancellation and font-environment changes prevent
an obsolete candidate from publishing. The existing resident document, glyph,
run, tile, pixel and retirement limits still apply; the cache does not keep an
extra collection of evicted source documents in memory.

The shared source/native store reclaims recognized derived artifacts, oldest
modification first, when its default **4,096-entry / 512 MiB** bound would block
a new write. Active readers retain their immutable in-memory payloads. Unrelated
files and interrupted publication candidates are preserved, and an artifact
being repaired stays protected until its replacement publishes. Writes still
fall back to source preparation when no safe set of artifacts can free enough
space. Quota-boundary regression sources are included; executable verification
remains pending.

`swiftui/tests/test-viewport-residency.sh` includes real-codec worker scenarios
for warm restoration, identical-length source edits, source/key mismatches,
font changes, corrupt archives, refitted geometry, lower pixel budgets, denied
writes, cancellation and owner lifetime. These are code-first additions awaiting
strict-RCH execution and physical-Mac qualification; no measured startup or
frame-rate improvement is claimed here.

## Appearance

The **Appearance** menu offers **System**, **Light**, and **Dark**, plus an
**Increase Contrast** option. System follows the host window appearance; the
system's Increase Contrast setting is respected even when the app's additional
contrast option is off. These preferences persist across launches.

The atlas, City view, source readers, selection, and search colors use the same
resolved palette. Changing appearance retains captured source, lexical roles,
source selections, glyph positions, and camera geometry. Background-dependent
colored raster tiles are refreshed; old in-flight tiles cannot publish into the
new palette. Existing prepared-source archives keep their canonical color format.

This source addition includes regression cases for contrast, retained text,
selection, and native drawing. Executable and physical-Mac qualification remain
pending; it is not a claim about the already released binary.

## Styled Markdown preview

Press **Command-R**, or choose **Markdown preview** in the workspace toolbar,
to switch visible Markdown atlas parcels between source and rich preview.
The preference applies to `.md`, `.markdown` and `.mdown` files in this window.
With Source Reader hidden, the command leaves the atlas in view. Zooming into
a parcel prepares its preview on the existing bounded source worker; an overview
does not parse every Markdown file in the project.

Atlas previews use the exact accepted capture and FrankenMarkdown's shaped glyph
IDs, supplied font faces and display geometry. Headings, prose, lists, tables,
code fences and supported vector decorations keep that upstream layout.
Preview placement stays within each existing parcel, preserving neighboring
geometry and camera position. A source/preview/source toggle reuses the retained
source; a warm return to preview reuses the prepared display. Changing the file
scope refits those same immutable windows without moving an older frame's tiles.

The initial atlas rich-display allowance is **64 KiB for each of the original
source and decoded UTF-8 input**, at a fixed 640-point document width and at most
64 retained display windows. A limit,
unsupported layout, invalid source correspondence or unavailable display service
keeps the captured source readable and labels the fallback. Optional rich
content cannot displace a source preview that fits its budget. Image slots
show labeled placeholders in the atlas; opening the retained reader provides
the existing separately authorized image route.

Verified query matches use the original captured bytes and digest before mapping
to enclosing rendered blocks. Block highlights do not claim glyph-exact or
inline-exact source ranges; unmapped source stays available in the reader.
Appearance changes recolor accepted geometry without reparsing. Glyph-only
windows use the existing Metal glyph path; decorated windows retain their
complete native drawing and bounded raster/detail coverage.

While preview is enabled, an active visible retained reader can open its document
sheet, and newly opened Markdown captures prefer that preview. **Source**,
**Command-R** inside the preview, or **Done** returns to the same captured source
and turns off this window's preview preference. Returning resolves the selected
enclosing source block when it still belongs to the displayed page, or the first
mapped block in that page. This also follows heading navigation, rendered Find
and Text/Styled pagination, even without choosing **Show source** first. It uses
the original bytes of the retained capture; it does not reopen the live file or
claim the exact scrolled line, caret or glyph.

The preview stays visible while that return verifies its block and source
context. A failed, canceled or stale response cannot move the source reader.
After a failure, **Source** or **Done** can exit to the unchanged reader; the
same unchanged-source exit is available before a mapped preview is ready or
while another operation is running. Hidden history readers and pins do not
open previews. These return-navigation regressions await independent executable
and physical-Mac verification.

Reopening a prepared reader preview reuses its captured document and last preview
position. **Split preview** enables **Follow source** by default. Source paging,
line/column navigation, Find hits, outline selections and identifier occurrences
then move the preview to their verified original-byte anchor after the source
reader finishes. Turn off **Follow source** to navigate the panes independently;
**From source page** remains an explicit synchronization action in either mode.
Scrolling within a source or preview page remains independent. This is enclosing
Markdown-block navigation, not pixel scrolling or a glyph-exact correspondence.
Pending work is canceled when its presentation is withdrawn.
Canceled or stale atlas jobs cannot replace a newer project, layout or toggle
choice, and reader-handle retirement remains bounded even if a close is busy.

Native regression sources cover supplied glyph replay, complete continuation
pages, exact capture and source-map checks, decorated windows, query geometry,
warm toggles, visible-only demand, scope reuse, stale replies and retirement.
These code-first changes await independent strict-RCH executable verification
and physical-Mac visual, wheel and frame-cadence qualification.

Open a retained source file and choose **Markdown**, or **Split preview** to keep
the source alongside the document. The native reader prepares a **Styled**
view by default when the host supplies the rich-display capability. Both Styled
and selectable **Text** preview admit UTF-8 and BOM-marked UTF-16 captures up to
**512 KiB of original source and 512 KiB of decoded UTF-8**, checked separately.
Parser, layout and managed-memory limits still apply. A refused Styled request
keeps the accepted Text preview available with an explanation. The **Columns**
field and **Reflow** control change the width without reopening the file.

UTF-16LE and UTF-16BE previews use the shared source decoder before upstream
Markdown parsing. Heading links, source following, rendered Find, Styled source
regions and enclosing-Markdown copies retain coordinates in the original capture,
including its two-byte BOM and surrogate pairs. Rendered text uses its separate
UTF-8 coordinate domain. Text copy presents decoded content; original-source copy
keeps the exact encoded bytes. A malformed sequence, odd byte offset or position
inside a surrogate pair cannot become an approximate source selection. The same
rules apply to live projects, saved archives, Reading Desk and CLI document views.

In Text preview, the copy menu on a mapped row offers **Copy enclosing Markdown**.
In Styled preview, drag within one displayed text run to select reading text.
**Command-C** or **Copy selection → Copy selected reading text** copies those
exact rendered characters. **Shift-Left/Right** extends by the supplied shaping
clusters, **Command-A** selects the current run, and **Up/Down** moves focus to
another displayed run. Double-click selects the run. The context menu and
accessibility actions offer the same reading-text copy.

**Copy enclosing Markdown block** is a separate action. It copies the
engine-selected source block, including its markup and captured line endings,
even when the rendered selection is smaller. **Copy region → Markdown text**
and Text preview's **Copy rendered row** remain available. The separate hex
action preserves every original byte, including UTF-16 byte order.

Styled selection uses FrankenMarkdown's retained UTF-8/UTF-16 cluster ranges
and caret advances, rather than glyph ink bounds or a native reshaping pass.
It remains within one run: the display list records drawing order, so FCB does
not guess separators or reading order across style fragments and wrapped runs.
Rendered copy works even when the original source map is unqualified; source
copy requires a qualified enclosing block. Paging, reflow and capture retirement
invalidate old selection targets. Copy materialization runs on the reader worker
and validates the matching page, capture, generation, width, item and selected
ranges before publication. A newer clipboard change cancels that publication.

Styled pages draw FrankenMarkdown's shaped glyph IDs and positions using the
exact bundled font bytes supplied by the retained reader. Headings, prose,
lists, quotes, tables, code fences and supported vector decorations retain the
shared engine's layout and semantic color roles. Appearance changes recolor
the accepted display without reparsing or changing its source identity.

**Previous page** and **Next page** move through bounded display pages. Switching
between Styled and Text, or reflowing a mapped page, restores its enclosing
captured Markdown block. Headings, document links, flow-row jumps and source
following keep **Styled** selected and use the existing qualified display layout;
they do not reparse, reshape or reload bundled fonts. Only the latest source
anchor is queued while another operation is running. Source reads, selected-byte
mapping and pinning finish before automatic following can use the shared worker.
Preview-to-source actions consume their matching echo without a navigation loop.

The logical page and matching styled page publish together. If a remap fails or
is canceled after its submission, the previous pixels remain readable but their
old row actions are disabled. **From source page**, or the next source navigation
with Follow source enabled, can retry against the retained layout without reflow.
An unqualified styled source map keeps the accepted pages in place and explains
that Text is required for navigation. Closing or replacing the capture withdraws
pending anchors and old page authority. Use **Show source**, the context menu,
Return on a focused text run, or its accessibility action to inspect that block; split mode also navigates the
source pane. This correspondence is at block granularity. It does not claim
glyph-exact or inline-exact source spans. Text and source reader selection remain
available. The Styled selection regression sources cover cluster boundaries,
UTF-16, generated text, source-copy distinctions and stale-page refusal; executable
verification and physical-Mac keyboard, pointer and accessibility qualification are pending.

In the preview's **Links** list, **Open in browser** explicitly sends a verified
HTTP or HTTPS destination to your configured default browser. The row shows the
URL passed to the OS. This route accepts ASCII or punycode hosts, preserves
percent escapes, and refuses credentials, hidden controls, bidi formatting and
custom schemes. Loading a document or its links never launches a browser.
Canceling, reflowing, replacing or closing the preview withdraws a pending
handoff. URL-policy and stale-action regressions are included; executable and
physical-Mac browser-handoff verification remain pending.

The retained reader requests at most 16,384 logical flow rows, 16,384 flow items
and 8,192 blocks; each page requests at most 64 rows. Larger admitted documents
keep original-byte anchors, heading navigation, rendered-text copy and
enclosing-Markdown copy. Files above the 512 KiB document ceiling remain
available in the source reader. Link inventories retain their independent
**256 KiB** original-source and decoded-input ceilings. For a larger original
capture, **Load links** is disabled with an explanation; the preview and its
heading navigation remain available. Atlas parcels retain their 64 KiB profile.

Styled preparation selects its resource profile by the larger of original and
decoded source size. Documents through 128 KiB keep the existing 8,192 display
element and 131,072 glyph limits. Larger documents admit at most 16,384 elements
and 524,288 glyphs. Both profiles retain the 8 MiB bundled-font limit. A page
still admits at most 128 elements and 16,384 glyphs. Source, generation, layout
and page identities are checked before accepting asynchronous results or enabling source actions.
Cancellation, capture replacement and failed reflow cannot reactivate stale
pages. Each logical generation retains one rich width; reflow creates a fresh
generation. These are admission ceilings: parser complexity, layout, glyph and
managed-memory limits can still require Text or source fallback for a smaller
capture, including UTF-16 whose decoded form needs more workspace.

A retained reader shares a 768 MiB document admission ledger across accepted
logical and Styled layouts, replacement candidates and source qualification.
Its ordinary operations retain their separate 256 MiB ledger. Reflow can be
refused when the accepted layouts and replacement candidate exceed that shared
allowance together; the retained reader keeps the accepted document. The document
parser allows at most 256 MiB of conservatively charged workspace, while link
parsing keeps its existing 128 MiB limit. These per-reader ledgers now share a
**6 GiB application guard** with the other Rust host services, source-loading
scratch and native handle registries. Multiple readers cannot each consume
an independent application allowance. Pinned source backing counts once and
stays charged until its last owner releases it; old and candidate layouts count
together before publication. A shared-capacity refusal preserves the accepted
reader or document.

This guard covers Rust managed reservations. Swift/AppKit/Metal allocations,
allocator overhead and actual resident memory still require separate accounting
and physical-Mac pressure qualification. It is not an OS-enforced process-memory
limit.

Source qualification charges its complete syntax tree once and adds only the
currently inspected source slice's parser workspace. The host retires that
scratch before admitting the full rich-display parser, shaping and output
envelope. Heading jumps, source following and both copy domains reuse completed
qualification only while logical and Styled layouts name the same immutable
capture and generation. Successful reflow or clear retires the proof; an
unqualified or failed display cannot authorize source actions.

`tests/test-large-document-preview.sh` contains native boundary cases through
512 KiB, independent link admission, late source anchors, exact copy, Styled
remapping, reflow, cancellation and engine-error fallback.
`tests/test-document-display.sh` checks the larger inventory ceiling while
keeping per-page item and glyph limits unchanged.
Core and retained-reader regression sources cover larger document admission,
original versus decoded source bounds, parser and overlapping-layout budgets,
and exact retained-source navigation. These code-first additions await
independent executable and physical-Mac qualification.

`tests/test-document-preview.sh` and the selected-file reader cases in
`tests/test-native-open.sh` include authored source-follow coalescing, worker
arbitration, Styled navigation, failed/canceled remap recovery and stale-delivery
regressions. Independent strict-RCH execution and physical-Mac split-pane
interaction qualification remain pending.

The bundled upstream shaping profile does not cover every writing system or
combining sequence. Unsupported text leaves Text and the exact source readable.
Local PNG/JPEG images can now fill the upstream image slots in Styled mode.
Opening a current project file supplies its explicit folder access alongside the
reader's native lease. Before the first image read, Rust verifies that the
current Markdown still matches the retained capture exactly. Saved/offline
readers have no implicit local-image authority. Images are current local
observations, not historical assets reconstructed from the source capture.

The reader admits at most 4 MiB of encoded data per image, 8 MiB and 16 images
per document, and returns identity-checked chunks with an exact content digest.
The native worker verifies that digest, accepts a complete single-frame PNG or
JPEG with at most 8,192 pixels per side and 16,777,216 source pixels, and makes
a display-sized thumbnail of at most 1,024 pixels per side. A page retains at
most 16 MiB of decoded RGBA pixels; codec working memory is a separate bound.
Decode and final pixel retirement run off the interaction thread. Drawing only
aspect-fits the prepared pixels in FrankenMarkdown's existing rectangle.

Remote URLs, missing/currently changed sources, unavailable folder access,
unsupported formats and exceeded limits leave alt-text placeholders with
coverage information. No image request fetches the network. These additions
include real PNG/JPEG pixel, framing, resource, source-authority and cancellation
regressions; executable and physical-Mac qualification remain pending.
Math and diagrams may use the upstream textual fallback. If source provenance
cannot be qualified, the styled content can remain readable with source actions
unavailable. These additions have wire, lifecycle, adapter, host and C-ABI
regression cases, but executable and physical-Mac rendering qualification remain
pending. They do not update the already released application binary.

### Following links between captured files

A local destination in the preview's **Links** list can open another file under
the active project grant. The existing link operation validates the originating
capture before returning an independently retained target reader. The linked
source sheet now offers **Back** and **Forward** across the last three accepted
destinations. Moving through this trail reuses captured bytes and keeps each
reader's page, selection, search and preview state without reopening its path.
The same history is available when opening a file through **Project files**:
the originating source stays on the left, with linked destinations on the right.

The originating source stays available behind the sheet. **Return to source**
closes the trail and restores that reader. An unavailable destination or
canceled onward link leaves the accepted source and its Forward history intact.
Only a successfully accepted destination discards the old Forward branch.
At the three-destination limit, accepting another target releases the oldest
linked reader; the originating source remains available separately. Reader
capacity can still refuse an additional target without evicting the current one.

Refreshing the catalog under the same root and native grant keeps accepted
captures and cancels pending link work. New onward links revalidate their source
against the refreshed project. Replacing the root or its grant closes the trail.
Cancellation retains the single pending-operation slot until entered work
finishes, so repeated clicks cannot accumulate background link opens.

The history lifecycle suite covers retained positions and bytes, successful
branching, failed/canceled opens, bounded eviction, refresh, grant replacement,
dismissal and late replies. Executable verification and physical-Mac scrolling,
selection, focus and accessibility qualification remain pending.

## Finding text in a Markdown preview

Prepare **Markdown** or **Split preview**, enter text in the preview's **Find**
field and submit the query. Search uses FrankenMarkdown's retained logical
rendered text, so a phrase such as `bold phrase` can match `**bold** phrase` or
`[bold](guide.md) phrase`. Matching is literal and case-sensitive, preserves the
exact Unicode spelling, and includes overlapping occurrences. The response
counts every match in the accepted document; **Previous match** and **Next
match** navigate across bounded pages of results.

Finding text in **Styled** opens the enclosing Markdown block when the rendered
match and the retained shaped layout both identify the same original source
range. Margin marks identify that block. **Exact match in Text** shows the
selected occurrence highlighted and underlined, including its individual
segments on wrapped rows. **Read block in Styled** returns to the qualified
block. Styled **Back** returns to the location preceding the Find jump.

Matches spanning different blocks, synthetic separators, or the edge of the
accepted logical window open in **Text**. A failed shaped lookup also leaves
the exact Text result available. Text matching preserves UTF-8 spelling,
combining marks and non-BMP characters. Starting Find in Text keeps its exact
presentation.

Separators between displayed rows lead to the next available row;
trailing separators lead to the last row. A document that renders only
separators can have matches with an empty display context. Separators and
trimmed padding remain counted without highlighting adjacent text or a blank-row
placeholder. These locations are
rendered UTF-8 ranges. The existing **Show source** and copy actions continue
to use their qualified enclosing-source mapping.

The optional host capability accepts a query of 1–1,024 UTF-8 bytes and returns
at most 128 match records per page. Each page scans at most 16 MiB of retained
rendered text using the shared incremental matcher, with bounded cancellation
checks and no source reads, reparsing or full-document hit table. Native query,
job, document-generation and page identities fence asynchronous results.
Editing the query, reflowing, replacing the capture or closing the preview
withdraws stale Find actions and highlights. A failed or canceled search preserves the
accepted preview and source reader.

The public host method is `ReaderSession::find_document`; the C entrypoint is
`fcb_reader_document_find`. Rust host/registry/ABI and native decoder/model
regressions are included in source. Their execution and physical-Mac interaction
verification remain pending the independent strict-RCH campaign.

## Source reader display

The source reader's **Display** menu provides independent **Line numbers**,
**Visible whitespace**, and **Wrap lines** controls. Line numbers are on by default.
Wrapping changes visual rows; the gutter continues to identify physical source
lines, treating CR, LF, and CRLF as source line endings. Whitespace markers use
AppKit's display support without inserting characters into the captured text.

Retained byte, Find hit, position, outline and occurrence pages show absolute
physical line numbers, including pages beginning mid-line. The worker resolves
the first displayed byte against the immutable capture, reusing sparse line
checkpoints. An observed range or older engine without a verified starting
line uses page-relative labels (`+1`, `+2`, …) and **Page lines (+)**. Display
changes preserve source identity, manual selection, and the viewport anchor;
ordinary text copy and the separate original-byte hex actions keep their
existing semantics.

At the top or bottom of a retained source page, an outward vertical wheel or
trackpad gesture continues to the adjacent page of the same immutable capture.
**Page Up** and **Page Down** first scroll within the displayed page; a fresh
keypress at its edge continues to the previous or next page. The previous page
opens at its bottom, and the next page at its top. Unwrapped text keeps its
horizontal position within the new page's bounds. The native text view stays in
place, preserving keyboard focus without taking it back from another control.

Continuous paging admits one bounded read at a time and uses the existing
64 KiB page requests. Trackpad momentum and repeated key events cannot turn
additional pages; a phased gesture turns at most one page, including when the
whole page fits in the viewport. Horizontal gestures, selection drags and
modified keys keep their ordinary AppKit behavior. Find, pinning, document
preview and pending selection work take precedence over an edge turn.
Successful turns update the current history location without adding a step or
discarding Forward; **Previous** and **Next** buttons retain their ordinary
navigation-history behavior. A failed or canceled turn preserves the accepted
page and history. Main, pinned, saved-source and Reading Desk readers share
this path. Native model and AppKit regression sources cover these transitions;
strict-RCH execution and physical-Mac interaction verification remain pending.

Line navigation within a retained capture locates the requested first line,
then stops scanning once enough bytes are known for the page and decoding
context. A giant physical line can therefore return a small page without
locating its final terminator first. The coverage message labels the remaining
extent as unscanned, and **Next** continues from the visible original-byte end.
Coarse checkpoints also preserve progress when later lines are requested.
UTF-16 code units, source scalars and CRLF boundaries retain their existing
alignment rules; only actual EOF can resolve a shortened final line window.
This bounds line-location work, while optional syntax preparation retains its
existing separate admission limits.

Optional syntax coloring uses the shared FrankenMarkdown whole-source classifier;
both the original capture and its decoded UTF-8 text must fit the existing 4 MiB
limit. Temporary lexical spans are released after conversion, and the retained
lexical charge covers the coalesced native color runs and result overhead. If
resource pressure prevents coloring, the source remains readable and a later
page request retries preparation. Cancellation publishes no partial color
result. Span validation and UTF-16 conversion check cancellation in bounded
batches; the upstream whole-source classification call has no cancellation hook.

The additive `requested_range_complete` line-response field distinguishes a
fully located original range from a proven prefix. Older responses retain their
previous complete-range meaning. Rust retained-reader and native decoder
regressions cover giant-line prefixes, warm checkpoints, original-byte
continuity, true EOF and cancellation. Their execution remains pending the
independent verification lane.

These controls apply within the source reader's existing admission bounds,
including retained and pinned pages. Native layout, scrolling, and copy
regressions are included for the configured macOS verification lane;
physical-Mac execution remains pending.

## Finding text in a retained file

Choose **Text**, **Hex bytes**, **Expression** or **Regex** in the retained reader's Find controls. Text
uses a literal spelling. Expression uses the shared query language: for example,
`"request failed" timeout -deprecated` finds the quoted primary phrase only
when the same captured file also contains `timeout` and contains no
`deprecated`. Expressions accept at most 1,024 UTF-8 bytes and 64 terms;
literal Text retains its 4,096-byte allowance. Path, language and type filters
belong in project search and receive an explicit refusal here.

**Hex bytes** finds exact original bytes in the same retained capture. Enter
complete hexadecimal byte pairs, for example `00 ff 61` or `efbbbf`. It can find
binary data, malformed text, BOMs and fragments inside an encoded character.
Text case matching does not apply. Counts and later result pages use the
ordinary bounded Find workflow without reopening the live file.

Activating a raw hit keeps its original-byte range and exact hex witness
separate from decoded text. A range that splits a Unicode character does not
produce a fabricated text highlight. **Copy hit hex**, source-range export and
retaining the selected passage continue to use those exact captured bytes.
Readable surrounding text is context, not the authority for the raw match.

Expression mode always checks the complete retained capture and counts primary
occurrences, while retaining only the bounded navigation page. Its count
control stays checked; returning to Text restores the previous counting
preference. An incomplete or undecodable scan exposes no tentative expression
matches, and the summary distinguishes incomplete qualification from a complete
no-match result. Exact hit navigation and copying use the primary term's
original spelling and encoded bytes, never the expression syntax. The same
controls work in pinned readers, Reading Desk and saved-source readers.

The paged source reader's **Find** scans its complete retained capture, including
text outside the visible page. **Match case** starts enabled. Turn it off for the
same Unicode lowercase comparison as workspace search, including `k` matching
`K` and a lowercase expansion mapping back to the complete original character.
UTF-8, BOM-marked UTF-16, and original CR/LF/CRLF spellings keep their source-byte
coordinates. **Previous hit**, **Next hit**, and **Copy hit hex** use each hit's
original spelling and encoded bytes, even after the disk file changes.

Focus the source text or its Find field to use **⌘F**, **⌘G**, and **⇧⌘G**.
The commands belong to that reader, including independently pinned readers.
⌘F selects its query; ⌘G and ⇧⌘G move through its accepted matches. Empty or
pending reader searches keep those commands local.

**Next hit** continues beyond the retained row limit by loading another bounded
page; **Previous hit** returns through earlier pages. The position shows global
occurrence numbers, not a page-local index. Each page retains at most 4,096
rows, and long Unicode witnesses can lower that limit to bound the response.
Pages replay the same immutable capture from byte zero, skipping earlier
occurrences before retaining witnesses. They do not reread the live file.
Replay spends the ordinary scan and cancellation budgets, so later pages may
take longer even though retained result memory stays bounded.

In Text or Hex bytes mode, enable **Count all matches** to continue counting after a page
fills. The summary distinguishes the full observed count from the current page; byte
limits or unsupported text remain explicitly incomplete. Navigation wraps
between the first and last match only after a complete scan has established the
total. Before then, Previous at the first match stays there; Next continues
forward. A partial scan never presents its last retained row as the file's final
match. Literal queries admit at most 4,096 UTF-8 bytes; expressions admit 1,024.
Editing the query, mode or either option immediately revokes the old hit actions and cancels pending publication.
Canceling a page request preserves the readable source but revokes its old hit
actions; use Find to start again.

Opening a workspace text or expression result can also continue through these
pages to locate its exact original range when a long witness reduces the first
page's capacity. Automatic activation admits at most 64 pages and 64 MiB of
aggregate capture replay; reaching either limit reports that the selected hit
is unavailable. It never substitutes a nearby occurrence or opens the live file.

The additive `fcb_reader_find_page`, `fcb_reader_find_bytes_page` and
`fcb_reader_find_expression_page` ABIs use
global occurrence offsets and fresh query generations. Expression is a separate
entry point, preserving the original literal Find flags and older transports.
Hosts without expression support keep literal Find available. Source-selection
Find and automatic project-hit activation explicitly use literal spelling.
The byte entry point accepts a bounded pointer and byte length, including NUL;
it does not reinterpret a C string as a binary pattern. Raw hit replies carry a
separate original-byte selection instead of decoded selection coordinates.
Host, C-boundary, and native model/decoder regressions cover result-page
boundaries, UTF-16, overlapping matches, lowercase expansion witnesses, and
stale/canceled requests. The native suites are available through
`swiftui/tests/test-reader-search.sh` and `swiftui/tests/test-reader-commands.sh`;
independent strict-RCH execution and physical-Mac qualification remain pending.

### Regular expressions in retained readers

Choose **Regex** to search a complete retained source with patterns such as
`error[0-9]{1,6}`, `(send|receive)_request` or
`fn\s{1,8}[A-Za-z_][A-Za-z_0-9]{0,80}`.
The same Find controls work in pinned readers and retained readers opened from
saved sources. Search, later result pages and exact selection use the original
immutable capture after the live file changes; they do not reread its path.

Regex v1 matches Unicode scalar values case sensitively. It selects the
**earliest starting match, then the longest match at that position**, and
continues after that match. Results do not overlap. This differs from the
overlapping occurrence policy of literal Text Find. Both **Match case** and
**Count all matches** stay checked in Regex mode; switching back restores the
previous Text or Expression preferences. A successful regex request counts all
matches while retaining only a bounded navigation page. **Next hit** and
**Previous hit** reach later pages and wrap only using that exact total.

| Pattern form | Meaning |
|---|---|
| Literal Unicode text | Exact scalar spelling; no normalization or case folding |
| `.` | Any one scalar except LF by default; `s` includes LF |
| `[abc]`, `[a-z]`, `[^0-9]` | Character classes, inclusive scalar ranges and negation |
| `(first\|second)`, `(?:first\|second)` | Grouping and alternatives; no submatch captures |
| `*`, `+`, `?` | Repetition of the preceding atom or group |
| `{m}`, `{m,n}`, `{m,}` | Exact, bounded or open counts within the 256-state engine limit |
| `\d`, `\w`, `\s` | ASCII digit, word and whitespace classes; uppercase forms negate them |
| `^`, `$` | Complete-input boundaries by default; `m` also enables LF line boundaries |
| `\A`, `\z` | Strict boundaries of the complete decoded capture, regardless of flags or visible page |
| `\b`, `\B` | ASCII word boundary or its absence, using the same repertoire as `\w` |
| `(?m)`, `(?s)`, `(?ms)`, `(?-ms)` | Enable multiline/dot-all, or disable both, for following syntax in the enclosing group; repetitions are idempotent |
| `(?ms:...)`, `(?m-s:...)` | Enable/disable flags within this group and restore enclosing settings on exit |
| `\0` | A NUL scalar in the decoded source |

Grouping does not expose submatch captures. Patterns that can match empty text,
including `a*`, a bare anchor or an empty alternative, are refused. Repetition
of a nullable group is also refused. Lookaround, backreferences, flags other than `m`/`s`,
and lazy repetition receive an explicit syntax
error rather than another interpretation. The existing Expression mode keeps
its literal-term grammar; choose Regex explicitly.

Multiline boundaries use LF only. A CR in CRLF remains part of the source:
`(?m)^name$` matches an LF line, while `(?m)^name\r?$` accepts LF or CRLF.
Bare CR does not create a new line. Word boundaries are ASCII, so a non-ASCII
scalar next to an ASCII letter forms a boundary. Neither setting changes
source coverage or decoder boundaries. Flags take effect lexically, including
in later alternatives, and restore at ordinary, noncapturing and scoped group
ends. Repeated letters on one side of `-` are idempotent; a flag listed on both
sides is refused. Leading flag-only groups keep their zero AST/instruction cost.
Case-insensitive `(?i)` remains unsupported.

Finite-width patterns can search the **full 32 MiB retained capture** through
the shared streaming matcher, using only its immutable bytes. For example,
use `error[0-9]{1,6}` to find errors with one to six digits. Original byte
positions, UTF-16 surrogate pairs, NUL and interior BOM scalars remain exact
across decoder windows. UTF-16 text expanding beyond 1 MiB of decoded UTF-8
also uses this route without retaining a second complete decoded source.

Unbounded `*`, `+` and open upper counts such as `{1,}` remain available when
both the original source and its decoded UTF-8 fit **1 MiB**. Larger sources
require a proven finite maximum of at most **255 consumed Unicode scalars**;
bounded alternatives and repetition counts must also fit the existing
**256 engine states** and **1,024 UTF-8 pattern bytes**. Both routes retain the
same **64 Mi transition/probe work allowance**, so expensive patterns can still
reach their matching-work limit before a large capture is fully searched.

An admitted result row retains at most **16 KiB of decoded text and 16 KiB of
original bytes**. Each selected match uses its own exact text and original-byte
witness. Work exhaustion, malformed decoding or an oversized retained match
produces a clear error; no shortened match or tentative count is presented.
The current source page and previous accepted Find selection remain available
through failure or cancellation. Existing Text, Expression and Hex bytes
searches retain their separate limits.

The additive `fcb_reader_find_regex_page` ABI carries a pattern and an occurrence
offset. Its flags are reserved and must be zero; the receipt identifies
`fcb-bounded-regex/1` and `leftmost-longest-nonoverlapping`. Older native hosts
without that transport keep their supported Find modes and cannot silently
interpret a regex as literal text. The Observed Range Reader has a separate
[continuous finite-width Regex route](#regex-in-the-observed-range-reader).
Progressive project Regex continues to use complete captures and their per-file
limits.

Native regression sources exercise variable match lengths, UTF-16 and NUL
witnesses, exact selection, later pages, compatibility refusals and canceled
delivery through the production decoder and reader model. They are included in
`swiftui/tests/test-reader-search.sh`; executable and physical-Mac qualification
remain pending.

## Selected passages, copying, and notes

Drag or use the keyboard to select a passage in a retained source reader. The
reader resolves that page's native text selection through the Rust source map
and shows its exact original-byte range. Ordinary atlas file opening now uses
these reader tools for an already captured file without rereading its path.

For a range spanning several pages, use **Select source range** → **Select
entire captured file** or **Select original byte range…**. The range editor uses
zero-based original-byte offsets with an inclusive start and exclusive end.
Equal endpoints retain a point bookmark, including the end of the capture.
**Keep this text selection across pages** promotes a resolved native text
selection to the same retained byte-range state.

These selections store only range metadata. Selecting an entire capture does
not load or decode it, and ordinary page navigation preserves the range. Its
summary remains visible when its start is off-page; **Go to range start** returns
there without clipping its end. Pinning carries the range into the independent
reader, with complete-capture digest evidence required for off-page transfer.
A new text selection or accepted Find, Outline, Occurrences or comparison target
replaces the prior byte range. Replacing the capture never attaches an old range
to newly read bytes.

**Export bytes…** → **Selected original byte range…** exports the complete
selected range from the retained capture through the existing bounded writer.
Byte endpoints may split an encoded character; the selection does not invent a
native text highlight or authorize decoded text copying. Existing text-copy
actions continue to use their separately resolved native selection.

Use **Copy selection** to choose **Copy selected text**, **Copy text with
location**, or **Copy original selection as hex**. Logical text preserves its
Unicode spelling, source order and CR/LF/CRLF. Location copy adds the captured
source identity, reversible path, original-byte range, encoding and replacement
policy; it includes the retained capture digest when available. Hex preserves
the original encoded bytes, including malformed sequences. A decoded replacement
character is identified explicitly rather than being described as an original
source byte.

**Search selection** uses that resolved passage as an exact query. Choose **Find
text in this file**, **Find declaration candidates in this file**, or **Find
identifier occurrences in this file** to search the same retained capture. Text
Find accepts up to 4,096 UTF-8 bytes; exact declaration-name filtering accepts
256; occurrence queries accept 1,024 and are validated by the shared identifier
engine. Text Find switches to case-sensitive matching while preserving its
count-all option. Declaration candidates are heuristic; occurrences include
comments and string literals and do not establish compiler bindings.

Live-project readers, Project Files, Quick Open, and pinned readers also offer
these searches **in project scope**. They fill the search sidebar, preserve its
current location and file-type filters, and start a fresh query using at most
1,024 selected UTF-8 bytes. Declaration names use exact matching. Project Files
dismisses its reader sheet to reveal the results; an already mounted main or
pinned reader keeps its capture and position. The selected spelling comes from
the retained source, while project results belong to their own current or
indexed captures. Selection text is never interpreted as an expression.

Search actions preserve whitespace, CR/LF and Unicode spelling without trimming,
normalization or truncation. NUL-containing text and selections containing
decoding replacements cannot seed a text query. Changing selection, page,
capture, or reader operation revokes an older menu's receipt before dispatch.

**Keep selected text** or **Keep selected byte range** retains that exact passage in the Reading Desk, where
existing bookmark and personal-note actions use the saved range. Save a desk
checkpoint to preserve those notes and locations after closing the app. A
reader opened from the desk can also update its saved range from selected text.
Reopening a Desk pane restores both its saved position and selected range.
**Return to saved location** changes them together only after navigation
succeeds; failed or canceled reads preserve the current selection. Saved-trail
authoring also prefers the explicit byte range, keeping a frozen reference into
the verified archived member without applying the Desk's payload-copy limit.
Without an explicit byte range or native text selection, Keep uses the current
exact Find, Outline or Occurrences result when available, otherwise the current page.

Selection work is coalesced on the existing bounded worker. A pending or refused
selection disables exact Keep and Copy actions; it never silently becomes a
whole-page selection. Changing pages, replacing the capture, or closing the
reader revokes old selection replies. Failed navigation preserves the displayed
selection intent and resolves it again; **Retry selection** is available when
needed. A delayed desk transfer also checks that the original selection is still
current before importing it.

Native text selections are confined to one displayed page and whole composed characters;
disjoint native ranges cannot be saved as one enclosing passage. The resolver
admits at most 256 KiB of selected original bytes, with the existing 16-byte
allowance for adjusted page boundaries. Explicit byte ranges can span the entire
capture; materialization keeps its existing budgets. Reading Desk transfer
retains the complete source up to 4 MiB per capture; larger captures retain
selected passages up to 256 KiB with their original offsets. Each clipboard action
admits at most 1 MiB of UTF-8 payload under a 2 MiB aggregate staging charge.
Oversized payloads are refused intact. Payloads are staged before clipboard
publication, with an intervening ownership-change check; a native publication
failure is reported without claiming rollback.

The production Rust/C regression sources, portable native decoder/model tests,
AppKit selection tests, private-pasteboard tests, and desk transfer tests are
included. The native lanes are `swiftui/tests/test-reader-text-selection.sh`
and `swiftui/tests/test-desk-reader.sh`; the supplied-reader lane covers
transport capability preservation. These are code-first additions awaiting
independent strict-RCH execution and physical-Mac qualification.

## Going to a matching bracket

Select a single parenthesis, square bracket or brace in a retained source
reader, then choose **Brackets → Go to matching bracket** beside the selection.
The reader searches the complete retained capture, opens the matching page
and selects the corresponding bracket. The destination becomes an exact
selection for copying, keeping in the Reading Desk or jumping back to its mate.
Ordinary **Back** and **Forward** retain the visited source pages.

To select an expression or block, place the cursor inside it or select some
text. Choose **Select enclosing block** from **Brackets at cursor** or
**Brackets**. The reader verifies the opening and closing brackets, then
selects the smallest enclosing pair, including both brackets, even across
pages. Use **Expand to enclosing block** to grow the selection one level
at a time. A byte range or bookmark on a character boundary can also start
an expansion. Keep and Export use the selected original bytes. The operation
leaves the current page and navigation history in place.

Matching uses language tokens and skips comments, strings and template
contents. It reports lexical candidates rather than compiler-resolved
structure. Unmatched or inconsistent nesting has a distinct explanation.
The source is the same captured version even if the live file changes.
Canceled, refused and stale results preserve the current page, exact selection
and navigation history; the destination is checked against its retained bytes
before it replaces the page.

The current analysis admits complete captures up to **1 MiB** in both
original and decoded text, with at most **1,024** nested delimiters. UTF-8 and
BOM-marked UTF-16 preserve their original byte offsets. Supported filename
families are Rust, Python, JavaScript, TypeScript, JSX, TSX, Go, C/C++, Swift,
Java and C#. Angle brackets, replacement-decoded text, incomplete literals
and unqualified language contexts are refused explicitly. Swift code slashes
currently refuse analysis because the pinned highlighter cannot reliably
separate regex literals from division. Larger captures remain readable with
the existing reader tools; Observed Range Reader windows do not claim a
complete-source bracket match.

The production decoder/model regressions run through
`swiftui/tests/test-reader-text-selection.sh`; full-width C argument and
response-ownership cases extend `swiftui/tests/test-supplied-reader.sh`.
Rust, C-boundary and native tests are authored, with independent strict-RCH
execution and physical-Mac qualification still pending.

## Exporting original captured bytes

In a retained source reader, choose **Export bytes…** to save the entire capture,
the shown page, the selected original bytes, or the full compared range. The
export sheet also accepts an explicit zero-based start and exclusive end byte.
Ranges can cross reader pages and exceed the 2 MiB clipboard staging budget;
the complete retained reader capture can be up to **32 MiB**.

Export uses the accepted immutable capture, even if its original pathname has
changed. It preserves the exact encoding, BOM, line endings, NULs and malformed
bytes, without decoding, reopening source or constructing a second complete
payload. An empty range creates an empty file. For large live files, the separate
[fresh-range export](#exporting-a-fresh-range-from-a-large-file) reads a new
observed sequence from the already opened file.

Choose a new destination in the native Save panel. Existing destinations are
never replaced. If the reader, navigation or selected range changes while the
panel is open, the export must be chosen again from the current source. Once
writing starts, its captured source and destination access stay retained until
the operation returns, including after cancellation.

The result distinguishes no destination effect, a created but incomplete file,
all bytes written, file synchronization, and parent-directory synchronization.
Canceling can leave a partial or complete file; the displayed result preserves
the actual written-byte count and completed synchronization steps. A missing
receipt is reported as unverified, and the app never automatically repeats an
uncertain write. Inspect the named destination before choosing a new export.

Regression cases cover original encodings and ranges, exports larger than the
clipboard budget, existing destinations, changed live source, stale selections,
cancellation and retained-session lifetimes. These code-first additions await
independent strict-RCH executable and physical-Mac verification.

## Exporting a fresh range from a large file

In the **Observed Range Reader**, choose **Export byte range…**. The sheet seeds
the range from the current byte selection, resolved text selection or page, and
accepts an explicit zero-based start and exclusive end. Ranges may span many
reader windows and begin beyond 4 GiB; each export admits at most **4 GiB** of
original bytes. **Whole observed length** fills the endpoints when the last
observed length fits that allowance. The writer checks the current descriptor
length, so the old length is a hint rather than a limit on newly appended bytes.

This action makes a **new observation** by reading the already opened file
again. Earlier retained windows, Find witnesses and kept passages remain separate
evidence. Replacing the source pathname does not retarget its open descriptor;
explicitly reopen the current source to follow a replacement. The export keeps
exact BOM bytes, NULs, malformed input, partial Unicode units and line endings
without decoding. An empty range creates an empty file.

Choose a new destination in the native Save panel. Source and range intent are
revalidated after the panel returns. Existing destinations are preserved.
Navigation, search and selection operations pause while the writer owns the
reader; cancellation and close remain available. The complete source session
and destination grant stay alive until the worker returns its terminal result.

The result distinguishes no creation, an incomplete destination, all requested
bytes written, file synchronization and parent-directory synchronization. It
reports actual source bytes read, bytes written and read/write calls. The shown
SHA-256 identifies exactly the prefix successfully written, including partial
output. Fresh before/after metadata determines an explicit consistency result;
matching metadata is a non-atomic observation, not a snapshot guarantee. Changed
or unavailable metadata can be reported alongside a complete written file.

The host reserves a reusable **64 KiB** buffer and terminal-response capacity
before creating the destination, with independent **1,048,576-call** read and
write limits. Cancellation is checked between bounded operations; an active
filesystem syscall may still block. A canceled operation can leave partial or
complete output, and the result preserves those effects. Missing or malformed
delivery is uncertain and never triggers an automatic retry. Inspect the named
destination before explicitly choosing a new filename.

Host, registry, C and native regression sources cover full-width offsets,
cross-window ranges, source mutation, descriptor replacement, partial writes,
resource limits, no overwrite, cancellation, lost replies and grant lifetimes.
The native cases are wired through `swiftui/tests/test-observed-reader-export.sh`.
These additions remain code-first; executable and physical-Mac qualification are
pending.

## Exact source locations

The paged reader's **Line**, **Column**, and column-unit controls resolve a
one-based location in the retained source. Choose **Unicode scalar**,
**UTF-16 code unit**, or **Decoded UTF-8 byte**, then use **Go location**. These
are logical columns: tabs count as one unit, and columns do not describe visual
width or bidirectional display order. A leading encoding BOM and CR/LF/CRLF
terminators are excluded. The caret after the last content character is valid;
a trailing line terminator does not create another physical line.

The shared Rust decoder resolves the position in bounded chunks and returns a
small page around it, including columns far beyond the first 64 KiB of a giant
line. Invalid columns and offsets inside a UTF-8 scalar or UTF-16 surrogate pair
are rejected. Failed or canceled navigation preserves the accepted page. Back,
Forward, and pinning retain the exact location and capture identity; editing the
location during a pending request revokes that request.

The position label reports the requested coordinate unit and exact original
byte offset. When AppKit cannot represent an exact logical position, such as a
boundary inside a composed character, the reader retains the logical location
and reports that the native caret is unavailable. It does not round the target.
Source, bridge, and native regression cases are included; executable Rust/Swift
and physical-Mac qualification remain pending.

## Identifier occurrences in retained source

Open **Occurrences** in the paged source reader, enter an identifier and press
**Find**. You can also choose **Occurrences** beside an outline entry to use its
exact name. The list searches the entire retained file and lets you page through
its results. Select a row to highlight that exact original-byte range in the
source, then use ordinary native Copy for decoded text or **Copy occurrence hex**
for the original encoded bytes. Navigation uses the same capture even if the
working-tree file has changed or been renamed.

These are case-sensitive whole-token text matches, including declarations,
comments and string literals. They do not establish compiler bindings or
distinguish references to separate declarations with the same spelling. The
shared Rust token policy groups ASCII letters and digits, `_`, `$`, and
conservative non-ASCII runs; matching does not normalize Unicode spelling.
Occurrence line labels count LF boundaries, including CRLF. Original byte
ranges remain exact for CR-only source as well.

This service admits up to **32 MiB** of valid UTF-8 or BOM-marked UTF-16 source
and identifiers of at most **1,024 UTF-8 bytes**. The native reader counts all
whole-token occurrences and retains up to **4,096 per result window**. It returns
the first 64 rows and pages through the retained rows without rescanning.
**Next results** and **Previous results** retrieve another window from the same
capture; the exact total and global occurrence numbers stay separate from the
window-local IDs used to activate and copy rows. A new window replays the bounded
capture without allocating or retaining its skipped prefix. Legacy transports
retain their capped inventory and report a lower bound when it is incomplete.
Older receipts advertising a 512 KiB source limit remain usable for captures
within that declared limit; metadata pages must preserve the accepted limit.
Files outside the source/name bounds remain available through the ordinary reader.

Occurrence extraction decodes one bounded source window at a time and carries
only token positions between windows. Its temporary decoder reservation stops
growing after the first 4 KiB of input; retained result storage stays bounded by
the requested window. The complete captured file still has its own source
reservation. Malformed text anywhere in the file rejects the replacement query,
including a suffix after the visible results are full. The previously accepted
results remain available. The larger occurrence allowance does not increase the
separate declaration-outline or matching-bracket limits. Executable and native
verification of this source addition remain pending.

Opening an Occurrences result from workspace search can also reach matches past
the first 4,096. The handoff narrows the possible occurrence ranks using ordered,
validated original-byte ranges from counted windows, then selects only the exact
requested range. It inspects at most 64 rows per probe, with fixed page and replay
byte allowances; it does not re-open the live file or substitute a nearby match.
Editing the identifier or starting a replacement search revokes old row actions;
failed or canceled work preserves the displayed source and prior result rows,
but leaves those rows inactive until a new inventory is accepted. Find, outline
and occurrence queries have independent generations and selection identities.

The Rust host and C-boundary suites cover exact-byte navigation, changed files,
UTF-16, counted windows beyond 5,000 matches, limits and cancellation. Native
activation fixtures cover page/window boundaries, large occurrence totals,
changed receipts and superseded probes. The portable decoder and model suites are wired
through `swiftui/tests/test-reader-references.sh`; the supplied-reader suite also
covers native reference-call marshaling. These are code-first additions awaiting
the configured strict-RCH verification lane and physical-Mac qualification.

## Local test image

For a local drag-to-Applications test image:

```sh
./scripts/package_macos_dmg.sh --app "$APP" \
  --output "$PWD/dist/FrankenCodeBrowser-local-test.dmg" --local-test
```

The script refuses to replace an existing output. `--local-test` is not notarized and is not a public release. See the root [README](../../README.md) and [distribution status](../../DISTRIBUTION.md) for the supported build and release paths.

The `swiftui/` sources own the project picker, atlas, search, reader, prepared-text cache, and retained Metal presentation. `src/` owns typed Apple object and callback lifetimes for native consumers; it does not own source discovery, parsing, or search policy. The native sources were imported from the former local `franken_macos` checkout at commit `8ffd16f795e9064753d95d28988b7433c0132f8e`; that checkout is preserved as a history archive, not needed for this build.
