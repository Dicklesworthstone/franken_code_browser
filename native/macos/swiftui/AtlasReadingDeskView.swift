import SwiftUI
import AppKit

/// Adopts the security-scoped access supplied by a successful native open/save
/// panel. The panel has already started this access; do not start it twice or
/// reject a new save destination based on another startAccessing call. The token
/// stops its adopted access once after every foreign read/write has drained.
private final class AtlasDeskFileAccess {
    let url: URL
    init?(selectedURL: URL) {
        guard selectedURL.isFileURL else { return nil }
        url = selectedURL
    }
    deinit { url.stopAccessingSecurityScopedResource() }
}

@MainActor struct AtlasReadingDeskView: View {
    @Bindable var model: AtlasReadingDeskModel
    var project: AtlasProjectBrowserModel? = nil
    @Environment(\.dismiss) private var dismiss
    @State private var confirmRestore = false
    @State private var showRecovery = false
    @State private var panelNotice = ""
    @State private var noteDraft: AtlasDeskNoteDraft?
    @State private var observedDraft: AtlasDeskObservedNoteDraft?
    @State private var reattachment: AtlasDeskReattachment?
    @State private var comparisonReview: AtlasDeskComparisonReview?
    @State private var readerCapture: AtlasDeskReaderCapture?
    @State private var readerTask: Task<Void, Never>?
    @State private var showSearchResults = false
    @State private var searchKeptPassages = false
    @State private var pins = AtlasPinnedReaders<AtlasPagedReaderModel>(
        canFork: { $0.canPin }, fork: { try await $0.fork() }, retire: { $0.close() },
        failureMessage: { ($0 as? AtlasReaderError)?.message ?? "The retained source could not be pinned." })

    var body: some View {
        VStack(spacing: 10) {
            HStack {
                Text("Reading desk").font(.title2.weight(.semibold))
                Spacer()
                Button("Capture file…", action: chooseSource).disabled(!model.canOperate)
                Button("Open checkpoint…") {
                    if model.hasUnsavedContents { confirmRestore = true } else { chooseCheckpoint() }
                }.disabled(!model.canOperate)
                Button("Save new checkpoint…", action: saveCheckpoint).disabled(!model.canSaveCheckpoint)
                Menu("Export source pack…") {
                    Button("Up to 64 KiB of selected source…") { exportSourcePack(sourceBytes: 64 * 1024) }
                    Button("Up to 1 MiB of selected source…") { exportSourcePack(sourceBytes: 1024 * 1024) }
                    Button("Up to 4 MiB of selected source…") { exportSourcePack(sourceBytes: 4 * 1024 * 1024) }
                }.disabled(!model.canOperate || (model.state?.annotationCount ?? 0) == 0)
                Button("Done") { readerTask?.cancel(); pins.closeAll(); dismiss() }.keyboardShortcut(.cancelAction)
            }
            searchControls
            HSplitView {
                sidebar.frame(minWidth: 240, idealWidth: 270, maxWidth: 360)
                reader.frame(minWidth: 460, maxWidth: .infinity, maxHeight: .infinity)
            }
            HStack {
                if model.busy { ProgressView().controlSize(.small); Button("Cancel", action: model.cancel) }
                Text(panelNotice.isEmpty ? model.notice : panelNotice)
                    .font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                Spacer()
                Button("Reload state", action: model.reload).disabled(!model.canOperate)
            }
            if model.supportsRecovery {
                HStack(alignment: .firstTextBaseline) {
                    Image(systemName: model.recoveryFailed ? "exclamationmark.triangle" : "clock.arrow.circlepath")
                    Text(model.recoveryNotice).font(.caption).textSelection(.enabled)
                    Spacer()
                    Button("Recovery…") { showRecovery = true }.disabled(model.closed)
                }.foregroundStyle(model.recoveryFailed ? Color.orange : Color.secondary)
            }
            Text("Checkpoints and local recovery copies contain retained source bytes, personal labels and full accepted note text, unencrypted. Unsubmitted editor drafts need separate attention before closing.")
                .font(.caption2).foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(16).frame(minWidth: 900, idealWidth: 1150, minHeight: 600, idealHeight: 740)
        .onAppear {
            if !model.supportsSearch && model.supportsPassageSearch { searchKeptPassages = true }
            model.start()
        }
        .sheet(item: $readerCapture) { capture in
            AtlasDeskReaderView(desk: model, capture: capture, pins: pins, project: project)
        }
        .sheet(item: $noteDraft) { draft in AtlasDeskNoteEditor(model: model, draft: draft) }
        .sheet(item: $observedDraft) { draft in AtlasDeskObservedPassageView(model: model, draft: draft) }
        .sheet(item: $comparisonReview) { review in AtlasDeskReattachmentReviewView(model: model, review: review) }
        .sheet(isPresented: $showRecovery) { AtlasDeskRecoveryView(model: model) }
        .onDisappear { reattachment = nil; comparisonReview = nil; readerTask?.cancel(); readerCapture?.reader.close(); pins.closeAll() }
        .alert("Reattach this saved note?", isPresented: Binding(
            get: { reattachment != nil }, set: { if !$0 { reattachment = nil } }), presenting: reattachment) { target in
            Button("Reattach note") { panelNotice = ""; model.reattachBookmark(target) }
                .disabled(!model.canOperate || !target.isCurrent(in: model.state))
            Button("Cancel", role: .cancel) { }
        } message: { target in
            Text("Move “\(target.bookmark.label)” from \(rangeDescription(target.bookmark.location)) to \(rangeDescription(target.pane.location)) in “\(target.pane.label)”? The original bytes must match exactly. Its label and note text will be preserved.")
        }
        .alert("Replace this reading desk?", isPresented: $confirmRestore) {
            Button("Choose checkpoint…", action: chooseCheckpoint)
            Button("Cancel", role: .cancel) { }
        } message: {
            Text("Opening a checkpoint replaces the current \(model.state?.panes.count ?? 0) panes, \(model.state?.bookmarks.count ?? 0) bookmarks and \(model.state?.observedPassages.count ?? 0) observed passages with their notes after validation. Save a new checkpoint first if you want to preserve their text and arrangement.")
        }
    }

    private var sidebar: some View {
        VStack(alignment: .leading, spacing: 8) {
            if model.supportsSearch || model.supportsPassageSearch {
                Picker("Desk sidebar", selection: $showSearchResults) {
                    Text("Sources and notes").tag(false)
                    Text("Find results").tag(true)
                }.pickerStyle(.segmented)
            }
            if showSearchResults && searchKeptPassages && model.supportsPassageSearch { passageSearchResults }
            else if showSearchResults && model.supportsSearch { searchResults }
            else { sourceSidebar }
        }
    }

    private var searchControls: some View {
        VStack(alignment: .leading, spacing: 6) {
            if model.supportsSearch || model.supportsPassageSearch {
                Picker("Find in", selection: $searchKeptPassages) {
                    if model.supportsSearch { Text("Open sources").tag(false) }
                    if model.supportsPassageSearch { Text("Kept passages").tag(true) }
                }.pickerStyle(.segmented).frame(maxWidth: 360)
                if searchKeptPassages { passageSearchControls } else { openSearchControls }
            }
        }
    }

    private var openSearchControls: some View {
        VStack(alignment: .leading, spacing: 5) {
            if model.supportsSearch {
                HStack {
                    Text("Find in open sources").font(.callout.weight(.semibold))
                    Picker("Find mode", selection: $model.searchMode) {
                        ForEach(model.searchModes) { mode in Text(mode.label).tag(mode) }
                    }.labelsHidden().frame(width: 125)
                    TextField("Search retained captures…", text: $model.searchQuery)
                        .textFieldStyle(.roundedBorder)
                        .onSubmit { showSearchResults = true; panelNotice = ""; model.findOpenSources() }
                        .accessibilityLabel("Find in open Desk sources, up to 1024 UTF-8 bytes")
                    if model.searchMode == .regex {
                        Text("Case-sensitive").font(.caption).foregroundStyle(.secondary)
                    } else {
                        Toggle("Match case", isOn: $model.searchCaseSensitive).toggleStyle(.checkbox)
                            .help("When off, matching uses Unicode lowercase. It does not normalize text or perform full case folding.")
                    }
                    Button("Find") { showSearchResults = true; panelNotice = ""; model.findOpenSources() }
                        .disabled(!model.canFindOpenSources)
                    Button("Clear") { model.clearSearch() }
                        .disabled(!model.canOperate || model.searchPage == nil)
                }.disabled(model.closed)
                Text(model.searchMode.explanation + " Counts cover the captured open-source scope; history-only sources and observed passages are outside it.")
                    .font(.caption2).foregroundStyle(.secondary)
            }
        }
    }

    private var passageSearchControls: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack {
                Text("Find in kept passages").font(.callout.weight(.semibold))
                Picker("Passage Find mode", selection: $model.passageSearchMode) {
                    ForEach(AtlasDeskPassageSearchMode.allCases) { mode in Text(mode.label).tag(mode) }
                }.labelsHidden().frame(width: 125)
                TextField(model.passageSearchMode == .bytes ? "00 ff 61" : "Search kept text…", text: $model.passageSearchQuery)
                    .textFieldStyle(.roundedBorder)
                    .onSubmit { showSearchResults = true; panelNotice = ""; model.findKeptPassages() }
                    .accessibilityLabel("Find within kept passage selections")
                if model.passageSearchMode == .text {
                    Toggle("Match case", isOn: $model.passageSearchCaseSensitive).toggleStyle(.checkbox)
                        .help("When off, matching uses Unicode lowercase without full case folding or normalization.")
                }
                Button("Find") { showSearchResults = true; panelNotice = ""; model.findKeptPassages() }
                    .disabled(!model.canFindKeptPassages)
                Button("Clear", action: model.clearPassageSearch)
                    .disabled(!model.canOperate || (model.passageSearchPage == nil && model.state?.acceptedPassageQueryGeneration == nil))
            }.disabled(model.closed)
            Text(model.passageSearchMode.explanation + " Counts cover saved selections; overlapping passages each retain their own occurrences.")
                .font(.caption2).foregroundStyle(.secondary)
        }
    }

    private var passageSearchResults: some View {
        VStack(alignment: .leading, spacing: 8) {
            if model.passageSearchInProgress {
                HStack { ProgressView().controlSize(.small); Text("Searching kept selections…").font(.caption) }
            }
            if let result = model.passageSearchPage {
                Text("\(result.mode.label) · kept selections").font(.caption.weight(.semibold))
                Text(verbatim: result.queryDescription).font(.caption.monospaced()).lineLimit(3).textSelection(.enabled)
                Text(result.summary).font(.caption).foregroundStyle(.secondary)
                if !model.passageSearchAuthorityVerified {
                    Label("Run Find again before opening these rows.", systemImage: "exclamationmark.triangle")
                        .font(.caption).foregroundStyle(.orange)
                } else if !result.matchesKeptPassages(in: model.state) {
                    Text("These results retain an earlier set of saved selections. Changed or forgotten passages cannot be opened from those rows. Run Find to include the current passages.")
                        .font(.caption).foregroundStyle(.orange)
                }
                if result.unavailablePassages > 0 || result.unexaminedPassages > 0 {
                    Text("\(result.unavailablePassages) passages unavailable · \(result.unexaminedPassages) unexamined")
                        .font(.caption).foregroundStyle(.orange)
                }
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 10) {
                        ForEach(result.entries) { entry in
                            let hits = result.hits.filter { $0.passage_index.value == entry.id }
                            if !hits.isEmpty || !entry.search_complete {
                                VStack(alignment: .leading, spacing: 5) {
                                    Text(verbatim: entry.passage.label).font(.caption.weight(.semibold)).lineLimit(2)
                                    Text(verbatim: entry.observation.path).font(.caption2).lineLimit(2).truncationMode(.middle)
                                    if !entry.search_complete { Text(passageSearchStatus(entry.state)).font(.caption2).foregroundStyle(.secondary) }
                                    ForEach(hits) { hit in
                                        Button { openPassageHit(result, hit) } label: {
                                            VStack(alignment: .leading, spacing: 3) {
                                                Text("Match \(hit.scope_occurrence_id.value) · passage occurrence \(hit.passage_occurrence_id.value)")
                                                    .font(.caption)
                                                Text("Bytes \(hit.original_range.start)..<\(hit.original_range.end)").font(.caption2.monospaced())
                                                Text(verbatim: String((hit.text ?? hit.original_hex).prefix(100)))
                                                    .font(.caption.monospaced()).lineLimit(2)
                                            }.frame(maxWidth: .infinity, alignment: .leading)
                                        }.disabled(!model.canReadPassageSearchHit(generation: result.generation, index: hit.id))
                                            .help("Read this exact saved passage with the matched original range, or edit its note.")
                                    }
                                }.padding(.vertical, 4)
                            }
                        }
                        if result.hits.isEmpty {
                            Text(result.complete ? "No matches in these kept selections." : "No retained rows. Passage coverage is incomplete.")
                                .font(.callout).foregroundStyle(.secondary)
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }
                Button("Next matches", action: model.findNextPassageWindow).disabled(!model.canFindNextPassageWindow)
                    .help("Continue within the same frozen saved selections. No source is reopened.")
            } else {
                Text("Find saved evidence from large-file readers, retained captures and streamed search, including passages recovered offline.")
                    .font(.callout).foregroundStyle(.secondary)
                Spacer()
            }
            Text(model.passageSearchNotice).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
        }.padding(.trailing, 12)
    }

    private func passageSearchStatus(_ state: String) -> String {
        switch state {
        case "excluded-byte-passage": return "Byte-only passage; use Hex bytes to search its original selection."
        case "unsupported-text": return "This text selection could not be decoded losslessly."
        case "scan-byte-limit": return "The scan allowance could not admit this whole selection."
        default: return "This selection was outside the remaining scan allowance."
        }
    }
    private func openPassageHit(_ result: AtlasDeskPassageSearchPage, _ hit: AtlasDeskPassageSearchPage.Hit) {
        guard readerTask == nil, model.canReadPassageSearchHit(generation: result.generation, index: hit.id) else { return }
        panelNotice = ""
        readerTask = Task {
            defer { readerTask = nil }
            do {
                let focus = try await model.readPassageSearchHit(generation: result.generation, index: hit.id)
                try Task.checkCancellation()
                observedDraft = AtlasDeskObservedNoteDraft(target: focus.page.target, searchFocus: focus)
            } catch {
                panelNotice = (error as? AtlasReadingDeskError)?.message ?? "The saved match could not be opened. Run Find again to use current passages."
            }
        }
    }

    private var searchResults: some View {
        VStack(alignment: .leading, spacing: 8) {
            if model.searchInProgress {
                HStack { ProgressView().controlSize(.small); Text("Searching retained sources…").font(.caption) }
            }
            if let result = model.searchPage {
                Text("\(result.mode.label) · \(result.caseSensitive ? "Match case" : "Unicode lowercase")")
                    .font(.caption.weight(.semibold))
                Text(verbatim: result.query).font(.caption.monospaced()).lineLimit(3).textSelection(.enabled)
                Text(result.summary).font(.caption).foregroundStyle(.secondary)
                if !model.searchAuthorityVerified {
                    Label("Result navigation needs a new Find.", systemImage: "exclamationmark.triangle")
                        .font(.caption).foregroundStyle(.orange)
                } else if !result.matchesOpenSources(in: model.state) {
                    Text("These results retain the earlier open-source scope. New or closed panes do not change its counts. Run Find to use the current open sources.")
                        .font(.caption).foregroundStyle(.orange)
                }
                if result.unavailableSources > 0 || result.unexaminedSources > 0 {
                    Text("\(result.unavailableSources) sources incomplete or unavailable · \(result.unexaminedSources) unexamined")
                        .font(.caption).foregroundStyle(.orange)
                }
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 10) {
                        ForEach(result.sources) { source in
                            let hits = result.hits.filter { $0.source_index.value == source.id }
                            if !hits.isEmpty || !source.search_complete {
                                VStack(alignment: .leading, spacing: 5) {
                                    Text(verbatim: source.label).font(.caption.weight(.semibold))
                                        .lineLimit(2).truncationMode(.middle).textSelection(.enabled)
                                    if !source.search_complete {
                                        Text(searchSourceStatus(source.state)).font(.caption2).foregroundStyle(.orange)
                                    }
                                    ForEach(hits) { hit in
                                        Button {
                                            panelNotice = ""
                                            model.activateSearchHit(generation: result.generation, index: hit.id)
                                        } label: {
                                            HStack(alignment: .top, spacing: 6) {
                                                Image(systemName: model.selectedSearchHit == hit.id ? "checkmark.circle.fill" : "text.magnifyingglass")
                                                VStack(alignment: .leading, spacing: 3) {
                                                    Text("Match \(hit.scope_occurrence_id.value) · source occurrence \(hit.source_occurrence_id.value)")
                                                        .font(.caption)
                                                    Text("Bytes \(hit.original_range.start)..<\(hit.original_range.end)")
                                                        .font(.caption2.monospaced())
                                                    Text(verbatim: String(hit.matched_text.prefix(100)))
                                                        .font(.caption.monospaced()).lineLimit(2)
                                                }
                                                Spacer(minLength: 0)
                                            }.frame(maxWidth: .infinity, alignment: .leading)
                                        }
                                        .disabled(!model.canActivateSearchHit(generation: result.generation, index: hit.id))
                                        .help(result.livePane(for: hit, in: model.state) == nil
                                            ? "No open pane retains this exact source. The captured search result remains visible."
                                            : "Focus an open pane of this exact retained capture and select the matched original bytes.")
                                    }
                                }.padding(.vertical, 4)
                            }
                        }
                        if result.hits.isEmpty {
                            Text(result.complete ? "No matches in these open captures." : "No retained rows in this window. Coverage is incomplete.")
                                .font(.callout).foregroundStyle(.secondary)
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }.frame(maxHeight: .infinity)
                Button("Next matches", action: model.findNextWindow).disabled(!model.canFindNextWindow)
                    .help("Search the next occurrence window in the same frozen captures, without reopening any files.")
            } else {
                Text("Find across the sources already open in this Desk, including captures restored from a checkpoint.")
                    .font(.callout).foregroundStyle(.secondary)
                Spacer()
            }
            Text(model.searchNotice).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
        }.padding(.trailing, 12)
    }

    private func searchSourceStatus(_ state: String) -> String {
        switch state {
        case "unsupported-text": return "Text decoding is unsupported or malformed; later sources were still considered."
        case "byte-limit": return "The captured-source scan byte allowance was reached."
        case "read-call-limit": return "The bounded read-call allowance was reached."
        case "short-read": return "The captured source was not fully read."
        case "regex-source-limit": return "This source exceeds the input limit for this Regex pattern. Use finite counts such as {1,6} to search larger retained captures."
        case "decoded-limit": return "Unbounded repetition exceeded 1 MiB of decoded text. Finite counts such as {1,6} can search this retained source with bounded windows."
        case "work-limit": return "The Regex work allowance was reached. No partial matches from this source were accepted."
        case "unexamined": return "This source was outside the remaining scan allowance."
        default: return "This source's search coverage is incomplete."
        }
    }

    private var sourceSidebar: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Button { model.apply(kind: 9) } label: { Label("Back", systemImage: "chevron.left") }
                    .disabled(!model.canOperate || model.state?.canBack != true)
                Button { model.apply(kind: 10) } label: { Label("Forward", systemImage: "chevron.right") }
                    .disabled(!model.canOperate || model.state?.canForward != true)
            }
            Text("Retained sources").font(.headline)
            if let state = model.state {
                Text("\(state.retainedSources) sources and observations · \(state.retainedBytes) original bytes")
                    .font(.caption).foregroundStyle(.secondary)
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 6) {
                        ForEach(state.panes) { pane in
                            VStack(alignment: .leading, spacing: 4) {
                                Button { model.apply(kind: 0, subject: pane.id) } label: {
                                    HStack {
                                        Image(systemName: pane.pinned ? "pin.fill" : "doc.text")
                                        Text(pane.label).lineLimit(2).truncationMode(.middle)
                                        Spacer()
                                        if pane.id == state.activePane { Image(systemName: "checkmark.circle.fill") }
                                    }.frame(maxWidth: .infinity, alignment: .leading)
                                }.disabled(!model.canOperate)
                                HStack {
                                    Button(pane.pinned ? "Unpin" : "Pin") { model.apply(kind: pane.pinned ? 7 : 6, subject: pane.id) }
                                    Button("Close pane") { model.apply(kind: 8, subject: pane.id) }
                                }.controlSize(.small).disabled(!model.canOperate)
                            }.padding(.vertical, 4)
                        }
                    }
                }.frame(minHeight: 100)
            }
            Divider()
            HStack {
                Text("Bookmarks and notes").font(.headline)
                Spacer()
                Text("\(model.state?.bookmarks.count ?? 0)").font(.caption).foregroundStyle(.secondary)
            }
            TextField("Why keep this location?", text: $model.bookmarkLabel)
                .onSubmit { model.bookmark() }.disabled(!model.canOperate || model.state?.active == nil)
            Button("Bookmark current range", action: model.bookmark)
                .disabled(!model.canOperate || model.state?.active == nil || model.bookmarkLabel.isEmpty
                    || model.bookmarkLabel.utf8.count > 256 || model.bookmarkLabel.utf8.contains(0)
                    || (model.state?.annotationCount ?? 32) >= 32)
            Button("Add note to current range…") {
                guard let state = model.state, let pane = state.active else { return }
                panelNotice = ""; noteDraft = AtlasDeskNoteDraft(state: state, pane: pane, label: model.bookmarkLabel)
            }.disabled(!model.canOperate || model.state?.active == nil || (model.state?.annotationCount ?? 32) >= 32)
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 8) {
                    ForEach(model.state?.bookmarks ?? []) { bookmark in
                        VStack(alignment: .leading, spacing: 4) {
                            HStack(alignment: .top) {
                                Button { model.apply(kind: 4, subject: bookmark.id) } label: {
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(bookmark.label).lineLimit(3)
                                        Text("Byte \(bookmark.location.offset)\(bookmark.body.isEmpty ? "" : " · note")")
                                            .font(.caption2).foregroundStyle(.secondary)
                                    }.frame(maxWidth: .infinity, alignment: .leading)
                                }
                                Button {
                                    guard let state = model.state else { return }
                                    panelNotice = ""; noteDraft = AtlasDeskNoteDraft(state: state, bookmark: bookmark)
                                } label: { Image(systemName: "square.and.pencil") }
                                .help("Edit this label and personal note without changing its source anchor")
                                Button { model.apply(kind: 5, subject: bookmark.id) } label: { Image(systemName: "bookmark.slash") }
                                    .help("Forget this bookmark and its note")
                            }
                            Button("Reattach to selected range…") {
                                panelNotice = ""; reattachment = reattachmentTarget(bookmark)
                            }
                            .font(.caption)
                            .disabled(reattachmentTarget(bookmark) == nil)
                            .help("Select a nonempty range of the same length in a retained source. Reattachment compares original bytes before moving the note.")
                            Button("Find range in another capture…") {
                                guard let state = model.state else { return }
                                panelNotice = ""; comparisonReview = AtlasDeskComparisonReview(state: state, bookmark: bookmark)
                            }
                            .font(.caption)
                            .disabled((bookmark.location.selection.map { $0.start >= $0.end } ?? true)
                                || bookmark.updateSequence == UInt64.max || model.state?.panes.isEmpty != false)
                            .help("Compare the note’s exact saved source with a retained capture, review a verified matching range, then confirm reattachment.")
                            if !bookmark.body.isEmpty {
                                Text(String(bookmark.body.prefix(200))).font(.caption).foregroundStyle(.secondary)
                                    .lineLimit(3).textSelection(.enabled)
                            }
                        }.disabled(!model.canOperate)
                    }
                }
            }.frame(minHeight: 100)
            Divider()
            HStack {
                Text("Observed passages").font(.headline)
                Spacer()
                Text("\(model.state?.observedPassages.count ?? 0)").font(.caption).foregroundStyle(.secondary)
            }
            Text("\(model.state?.annotationCount ?? 0) / 32 bookmarks and passages in this desk")
                .font(.caption2).foregroundStyle(.secondary)
            if model.state?.observedPassages.isEmpty != false {
                Text("In an Observed Range Reader, select text and Keep selected passage, or select Hex bytes and Keep selected bytes. Checkpoints retain the exact original bytes and personal note.")
                    .font(.caption).foregroundStyle(.secondary)
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 8) {
                        ForEach(model.state?.observedPassages ?? []) { passage in
                            Button {
                                guard let state = model.state,
                                      let target = AtlasDeskObservedTarget(state: state, passage: passage) else { return }
                                panelNotice = ""; observedDraft = AtlasDeskObservedNoteDraft(target: target)
                            } label: {
                                VStack(alignment: .leading, spacing: 3) {
                                    Label(passage.label, systemImage: passage.id == model.lastKeptObservedPassage
                                        ? "text.badge.checkmark" : "text.quote").lineLimit(2)
                                    Text("\(passage.kind == .bytes ? "Hex bytes" : "Text selection") · original bytes \(passage.selection.start)..<\(passage.selection.end)")
                                        .font(.caption2).foregroundStyle(.secondary)
                                    if !passage.body.isEmpty {
                                        Text(String(passage.body.prefix(160))).font(.caption).lineLimit(3)
                                    }
                                }.frame(maxWidth: .infinity, alignment: .leading)
                            }.disabled(!model.canOperate || !model.supportsObservedPassages)
                            .help("Read exact retained source, copy its original bytes, or edit the personal note")
                        }
                    }
                }.frame(minHeight: 90, idealHeight: 150)
            }
        }.padding(.trailing, 12)
    }

    private var reader: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let pane = model.state?.active {
                HStack {
                    Text(pane.label).font(.headline).lineLimit(2).textSelection(.enabled)
                    Spacer()
                    Button("Open full reader") { openReader(pane.id) }
                        .disabled(!model.canOperate || readerTask != nil || model.readerDomain == nil)
                        .help("Read this exact retained capture with Find, Outline, Markdown, Split preview, copying, pinning and comparison. Saved labels never reopen disk files.")
                }
                HStack {
                    Text("Start byte").font(.caption)
                    TextField("0", text: $model.offsetInput).frame(width: 95).onSubmit { model.goToOffset() }
                    Button("Go") { model.goToOffset() }
                    Text("End byte").font(.caption)
                    TextField("0", text: $model.selectionEndInput).frame(width: 95)
                    Button("Select range") { model.goToOffset(select: true) }
                    Spacer()
                    Button("Next page", action: model.nextPage).disabled(model.page?.nextOffset == nil)
                }.disabled(!model.canOperate)
                if let selected = pane.location.selection {
                    Text("Exact selected source range: \(selected.start)..<\(selected.end)")
                        .font(.caption).foregroundStyle(.secondary)
                }
                if let page = model.page {
                    Text("Page \(page.range.start)..<\(page.range.end)\(page.firstLine.map { " · from line \($0)" } ?? "")\(page.reachesEnd ? " · end of capture" : "")")
                        .font(.caption).foregroundStyle(.secondary)
                    ScrollView([.horizontal, .vertical]) {
                        Text(page.text).font(.system(size: 12, design: .monospaced))
                            .textSelection(.enabled).fixedSize(horizontal: true, vertical: true)
                            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).padding(10)
                    }.background(Color(nsColor: .textBackgroundColor))
                    if page.hasReplacements {
                        Text("This logical text page contains decoding replacements. Original bytes remain retained in the checkpoint.")
                            .font(.caption2).foregroundStyle(.secondary)
                    }
                } else {
                    Text(model.busy ? "Reading retained source…" : "This retained source has no accepted page. Reload its state to retry.")
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            } else {
                ContentUnavailableView(model.state?.observedPassages.isEmpty == false ? "Your observed passages are retained" : "Keep a source to begin",
                    systemImage: "books.vertical",
                    description: Text(model.state?.observedPassages.isEmpty == false
                        ? "Choose an Observed passage on the left to read its exact source and add a personal note. Save a checkpoint to preserve this desk."
                        : "Use Keep in reading desk from a retained reader, keep selected text or Hex bytes from an Observed Range Reader, capture a file explicitly, or open a checkpoint."))
            }
        }.padding(.leading, 12)
    }
    private func reattachmentTarget(_ bookmark: AtlasDeskBookmark) -> AtlasDeskReattachment? {
        guard let state = model.state, let pane = state.active else { return nil }
        return AtlasDeskReattachment(state: state, bookmark: bookmark, pane: pane)
    }
    private func rangeDescription(_ location: AtlasDeskLocation) -> String {
        let range = location.selection.map { "bytes \($0.start)..<\($0.end)" } ?? "byte \(location.offset)"
        return "\(range) (capture \(location.file), revision \(location.revision))"
    }
    private func openReader(_ pane: UInt64) {
        guard model.canOperate, readerTask == nil else { return }
        panelNotice = ""
        readerTask = Task {
            do {
                let opened = try await model.openReader(pane: pane, transport: .native,
                    search: .native, outline: .native, document: .native)
                if Task.isCancelled { opened.reader.close() }
                else { readerCapture = opened }
            } catch {
                if !Task.isCancelled {
                    panelNotice = (error as? AtlasReaderError)?.message
                        ?? (error as? AtlasReadingDeskError)?.message ?? "The retained source could not be opened."
                }
            }
            readerTask = nil
        }
    }
    private func chooseSource() {
        let panel = NSOpenPanel()
        panel.title = "Capture a source file in the reading desk"
        panel.message = "Capture up to 4 MiB of current file bytes. Later reads, bookmarks, notes and saved checkpoints retain this exact capture."
        panel.canChooseFiles = true; panel.canChooseDirectories = false; panel.allowsMultipleSelection = false
        guard model.withAutomaticRecoveryDeferred({ panel.runModal() }) == .OK, let url = panel.url else { return }
        guard let access = AtlasDeskFileAccess(selectedURL: url) else { panelNotice = "The selected file did not grant current read access."; return }
        panelNotice = ""; model.capture(path: url.path, accessLease: access)
    }
    private func chooseCheckpoint() {
        let panel = NSOpenPanel()
        panel.title = "Open a saved reading desk"
        panel.message = "Restore exact saved source bytes, bookmarks, personal notes and history. Source labels in the checkpoint never grant access to working-tree files."
        panel.canChooseFiles = true; panel.canChooseDirectories = false; panel.allowsMultipleSelection = false
        guard model.withAutomaticRecoveryDeferred({ panel.runModal() }) == .OK, let url = panel.url else { return }
        guard let access = AtlasDeskFileAccess(selectedURL: url) else { panelNotice = "The selected checkpoint did not grant current read access."; return }
        panelNotice = ""; model.restore(path: url.path, accessLease: access)
    }
    private func saveCheckpoint() {
        let panel = NSSavePanel()
        panel.title = "Save a new reading desk checkpoint"
        panel.nameFieldStringValue = "Reading-desk.fcbdesk"
        panel.message = "Includes all \(model.state?.retainedBytes ?? 0) retained source bytes, personal labels and full note text, unencrypted. Choose a new filename; existing checkpoints are preserved."
        panel.canCreateDirectories = true
        guard model.withAutomaticRecoveryDeferred({ panel.runModal() }) == .OK, let url = panel.url else { return }
        guard let access = AtlasDeskFileAccess(selectedURL: url) else { panelNotice = "The selected destination did not grant current write access."; return }
        panelNotice = ""; model.save(path: url.path, accessLease: access)
    }
    private func exportSourcePack(sourceBytes: UInt64) {
        guard model.canOperate, let state = model.state, state.annotationCount > 0 else { return }
        let target = AtlasDeskSourcePackTarget(state: state)
        let limits = AtlasDeskSourcePackLimits(sourceBytes: sourceBytes)
        let panel = NSSavePanel()
        panel.title = "Export retained source and notes"
        panel.prompt = "Export"
        panel.nameFieldStringValue = "Reading-desk-source.json"
        panel.message = "Includes all labels and full personal notes from \(state.bookmarks.count) bookmarks and \(state.observedPassages.count) observed passages, plus up to \(sourceBytes) original bytes from \(target.selectionCount) saved selections, unredacted and unencrypted. Readable text accompanies saved text selections when decoding and space permit. Hex byte selections preserve exact original-byte hex without text decoding; each entry names its selection kind. Observed passages retain original byte locations and observation evidence; only their selected bytes are exported. Whole selections that exceed the shared budget are listed as omitted with their notes intact. JSON is limited to 16 MiB. Provenance may contain private paths. Review your notes before sharing. Choose a new filename; existing files are preserved."
        panel.canCreateDirectories = true
        guard model.withAutomaticRecoveryDeferred({ panel.runModal() }) == .OK, let url = panel.url else { return }
        guard let access = AtlasDeskFileAccess(selectedURL: url) else { panelNotice = "The selected destination did not grant current write access."; return }
        panelNotice = ""
        model.exportSourcePack(target, limits: limits, path: url.path, accessLease: access)
    }
}

private struct AtlasDeskRecoveryReview {
    let entry: AtlasDeskRecoveryEntry
    let desk: AtlasDeskCloseSnapshot
}

/// Recovery remains an explicit local disclosure and restore workflow. Opening
/// this sheet lists metadata; it does not open a saved source or enable writes.
@MainActor private struct AtlasDeskRecoveryView: View {
    @Bindable var model: AtlasReadingDeskModel
    @Environment(\.dismiss) private var dismiss
    @State private var restoreReview: AtlasDeskRecoveryReview?
    @State private var deleteReview: AtlasDeskRecoveryEntry?
    @State private var needsRefresh = true

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("Local reading desk recovery").font(.title2.weight(.semibold))
                Spacer()
                Button("Done") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            Text("Automatic recovery keeps this desk's captured source bytes, bookmarks, reading locations and accepted notes in the app's private data folder on this Mac. The copies are unencrypted. Text still in a note editor is not included.")
                .font(.callout)
            Text("The two latest confirmed copies per desk are kept; interrupted saves may also appear. Storage is limited to eight desks and 256 MiB. Other desks are kept until you delete their copies. Recovery is enabled separately for each open desk.")
                .font(.caption).foregroundStyle(.secondary)
            HStack {
                if model.recoveryEnabled {
                    Button("Pause automatic recovery", action: model.disableRecovery).disabled(model.closed)
                    Button(model.recoveryFailed ? "Retry recovery save" : "Save recovery copy now", action: model.saveRecoveryNow)
                        .disabled(!model.canSaveRecovery)
                } else {
                    Button("Enable automatic recovery", action: model.enableRecovery)
                        .buttonStyle(.borderedProminent).disabled(!model.canOperate)
                }
                Spacer()
                Button("Refresh copies", action: model.refreshRecoveryCopies).disabled(!model.canOperate)
            }
            HStack {
                if model.busy { ProgressView().controlSize(.small); Button("Cancel request", action: model.cancel) }
                Text(model.recoveryNotice).font(.caption).textSelection(.enabled)
            }.foregroundStyle(model.recoveryFailed ? Color.orange : Color.secondary)
            Divider()
            Text("Saved recovery copies").font(.headline)
            if model.recoveryEntries.isEmpty {
                ContentUnavailableView(model.recoveryListing ? "Looking for saved copies…" : "No recovery copies listed",
                    systemImage: "clock.arrow.circlepath",
                    description: Text("Enable automatic recovery for this desk, or refresh to look for copies from an earlier session."))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 10) {
                        ForEach(model.recoveryEntries) { entry in
                            HStack {
                                VStack(alignment: .leading, spacing: 3) {
                                    HStack {
                                        if !entry.confirmed { Text("Unconfirmed recovery · updated").foregroundStyle(.orange) }
                                        Text(entry.savedAt, style: .date)
                                        Text(entry.savedAt, style: .time)
                                        if model.lastRecovery?.id == entry.id {
                                            Text(entry.confirmed ? "This desk's saved copy" : "Recovered into this desk")
                                                .font(.caption).foregroundStyle(.secondary)
                                        }
                                    }
                                    if entry.confirmed {
                                        Text("\(entry.sourceBytes) retained source bytes · \(entry.checkpointBytes) checkpoint bytes")
                                            .font(.caption).foregroundStyle(.secondary)
                                    } else {
                                        Text(entry.canRestore
                                            ? "Contents require validation · \(entry.checkpointBytes) checkpoint bytes"
                                            : "No readable checkpoint within the size limit · delete to free storage")
                                            .font(.caption).foregroundStyle(.secondary)
                                    }
                                }
                                Spacer()
                                Button("Open copy…") { reviewRestore(entry) }
                                    .disabled(!model.canOperate || model.hasOpenNoteEditor || !entry.canRestore)
                                Button("Delete…", role: .destructive) { deleteReview = entry }
                                    .disabled(!model.canOperate)
                            }.padding(.vertical, 5)
                        }
                    }
                }.frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            if model.hasOpenNoteEditor {
                Text("Finish or dismiss the open note editor before replacing this desk. Its unsubmitted draft is not in a recovery copy.")
                    .font(.caption).foregroundStyle(.orange)
            }
            Text(model.notice).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
            Text("Opening a copy restores its saved bytes after validation. It never reopens saved source paths or grants access to a working tree. A failed or unconfirmed save does not replace your last confirmed copy.")
                .font(.caption).foregroundStyle(.secondary)
        }
        .padding(20).frame(minWidth: 760, idealWidth: 860, minHeight: 540, idealHeight: 640)
        .onAppear { refreshWhenReady() }
        .onChange(of: model.lastRecovery?.id) { _, _ in needsRefresh = true; refreshWhenReady() }
        .onChange(of: model.busy) { _, _ in refreshWhenReady() }
        .alert("Replace this desk with the selected recovery copy?", isPresented: Binding(
            get: { restoreReview != nil }, set: { if !$0 { restoreReview = nil } }), presenting: restoreReview) { review in
            Button("Open recovery copy") { model.restoreRecovery(review.entry, replacing: review.desk) }
                .disabled(!model.canOperate || model.hasOpenNoteEditor)
            Button("Cancel", role: .cancel) { }
        } message: { review in
            Text("The selected copy will replace this desk's current panes, bookmarks, accepted notes and reading locations after validation. Save a new checkpoint first if you need to preserve the current arrangement. Later changes that are absent from the selected copy will not be restored."
                + (review.entry.confirmed ? "" : " This interrupted save was not confirmed. If it passes validation, save a new recovery copy or checkpoint before closing."))
        }
        .alert("Delete this local recovery copy?", isPresented: Binding(
            get: { deleteReview != nil }, set: { if !$0 { deleteReview = nil } }), presenting: deleteReview) { entry in
            Button("Delete recovery copy", role: .destructive) { model.removeRecovery(entry) }
                .disabled(!model.canOperate)
            Button("Cancel", role: .cancel) { }
        } message: { _ in
            Text("The selected saved copy will be permanently removed. Other recovery copies, manually saved checkpoints and the current open desk are kept. If this is the current desk's only saved copy, save a new checkpoint before closing.")
        }
    }

    private func reviewRestore(_ entry: AtlasDeskRecoveryEntry) {
        guard model.canOperate, !model.hasOpenNoteEditor, entry.canRestore else { return }
        let snapshot = model.closeSnapshot
        if model.hasCheckpointContents || snapshot.requiresReview || !entry.confirmed {
            restoreReview = AtlasDeskRecoveryReview(entry: entry, desk: snapshot)
        } else { model.restoreRecovery(entry, replacing: snapshot) }
    }
    private func refreshWhenReady() {
        guard needsRefresh, model.canOperate else { return }
        needsRefresh = false; model.refreshRecoveryCopies()
    }
}


private struct AtlasDeskComparisonReview: Identifiable {
    let id = UUID()
    let state: AtlasDeskState
    let bookmark: AtlasDeskBookmark
}

/// Comparison is read-only. The single prominent confirmation submits an
/// atomic source-bound note command; it never changes a pane as an intermediate
/// step. Dismissing the preview cancels only unfinished comparison work.
@MainActor private struct AtlasDeskReattachmentReviewView: View {
    @Bindable var model: AtlasReadingDeskModel
    let review: AtlasDeskComparisonReview
    @Environment(\.dismiss) private var dismiss
    @State private var paneID: UInt64
    @State private var proposal: AtlasDeskReattachmentProposal?
    @State private var copyPage: AtlasDeskBookmarkCopies?
    @State private var pickedCopy: UInt64?
    @State private var priorCopyStarts: [UInt64] = []
    @State private var task: Task<Void, Never>?
    @State private var notice = ""

    init(model: AtlasReadingDeskModel, review: AtlasDeskComparisonReview) {
        self.model = model; self.review = review
        let candidate = review.state.panes.first { $0.location.file != review.bookmark.location.file
            || $0.location.revision != review.bookmark.location.revision }
        _paneID = State(initialValue: candidate?.id ?? review.state.activePane ?? review.state.panes.first?.id ?? 0)
    }
    private var target: AtlasDeskComparisonTarget? {
        guard let pane = review.state.panes.first(where: { $0.id == paneID }) else { return nil }
        return AtlasDeskComparisonTarget(state: review.state, bookmark: review.bookmark, pane: pane)
    }
    private var confirmation: AtlasDeskReattachment? {
        if let page = copyPage {
            guard page.target.pane.id == paneID, page.target.isCurrent(in: model.state),
                  let copy = page.copies.first(where: { $0.range.start == pickedCopy }) else { return nil }
            return AtlasDeskReattachment(page: page, range: copy.range)
        }
        guard let proposal, proposal.target.pane.id == paneID, proposal.target.isCurrent(in: model.state) else { return nil }
        return AtlasDeskReattachment(proposal: proposal)
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Recover a saved source range").font(.title2.weight(.semibold))
                Spacer()
                Button("Done") { task?.cancel(); dismiss() }.keyboardShortcut(.cancelAction)
            }
            Text(review.bookmark.label).font(.headline).textSelection(.enabled)
            if !review.bookmark.body.isEmpty {
                Text(String(review.bookmark.body.prefix(512))).font(.callout).lineLimit(5).textSelection(.enabled)
            }
            Text("The note stays attached to its original capture until you confirm a destination. Capture the updated file in the reading desk first, then choose that retained source below.")
                .font(.callout).foregroundStyle(.secondary)
            Picker("Compare with", selection: $paneID) {
                ForEach(review.state.panes) { pane in
                    Text("\(pane.label) · capture \(pane.location.file), revision \(pane.location.revision)").tag(pane.id)
                }
            }.disabled(task != nil)
            HStack {
                Button("Compare captured sources") { compare(expanded: false) }
                    .disabled(!model.canOperate || target?.isCurrent(in: model.state) != true || task != nil)
                if let proposal, proposal.canExpandBudget {
                    Button("Compare with larger budget") { compare(expanded: true) }
                        .disabled(!model.canOperate || target?.isCurrent(in: model.state) != true || task != nil)
                }
                if let target, copyPage == nil {
                    Button("Browse exact copies") { loadCopies(target, start: 0) }
                        .disabled(!model.canOperate || !target.isCurrent(in: model.state) || task != nil)
                }
                if task != nil { ProgressView().controlSize(.small); Button("Cancel") { task?.cancel() } }
            }
            if target?.isCurrent(in: model.state) != true {
                Text("The desk or saved note changed. Close this review and open it again from the current note.")
                    .foregroundStyle(.orange)
            }
            if let page = copyPage, page.target.pane.id == paneID {
                copies(page)
            } else if let proposal, proposal.target.pane.id == paneID {
                result(proposal)
            } else if notice.isEmpty {
                Text("Compare the captures or browse exact copies of the saved passage.")
                    .foregroundStyle(.secondary).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            }
            if !notice.isEmpty { Text(notice).font(.caption).foregroundStyle(.secondary) }
            HStack {
                Text("The note’s label and text are preserved. Save a new checkpoint after reattaching.")
                    .font(.caption).foregroundStyle(.secondary)
                Spacer()
                Button("Reattach note to this range") {
                    guard let confirmation, confirmation.isCurrent(in: model.state), model.canOperate else { return }
                    model.reattachBookmark(confirmation); dismiss()
                }.buttonStyle(.borderedProminent).disabled(confirmation == nil || !model.canOperate || task != nil)
            }
        }
        .padding(20).frame(minWidth: 820, idealWidth: 1000, minHeight: 600, idealHeight: 720)
        .onChange(of: paneID) { _, _ in proposal = nil; copyPage = nil; pickedCopy = nil; notice = "" }
        .onDisappear { task?.cancel() }
    }

    @ViewBuilder private func result(_ value: AtlasDeskReattachmentProposal) -> some View {
        switch value.outcome {
        case .mapped:
            Text("The saved selection has an exact byte match in this alignment.").font(.headline)
            Text("Review both captures before confirming. Repeated text can have several possible alignments; equal bytes alone do not establish that the files are versions of one another.")
                .font(.caption).foregroundStyle(.secondary)
        case .relocated:
            Text("The saved passage occurs once in the target capture.").font(.headline)
            Text("Review the original passage and its new location before moving this note.")
                .font(.caption).foregroundStyle(.secondary)
        case .ambiguous:
            Text("The target contains multiple exact copies of this passage.").font(.headline)
            Text("Browse exact copies to review their locations and choose which one should keep this note.")
                .font(.caption).foregroundStyle(.secondary)
        case .unchanged:
            Text("This is already the same saved source range.").font(.headline)
        case .changed:
            Text("No unchanged span contains the whole saved selection.").font(.headline)
            Text("The selection crosses changed text. Keep the original evidence, or select a byte-identical range manually in the destination pane.")
                .font(.caption).foregroundStyle(.secondary)
        case .unresolved:
            Text("This range could not be mapped within the comparison budget.").font(.headline)
            Text("Try the larger budget, or review the source and select a byte-identical destination range manually.")
                .font(.caption).foregroundStyle(.secondary)
        }
        if value.passageSearchLimited {
            Text("The passage search reached its work limit before it could verify a unique location.")
                .font(.caption).foregroundStyle(.secondary)
        }
        if !value.complete {
            Text("The full comparison stopped at the \(value.quality == "work-limit" ? "work" : "edit-distance") limit. Any proposed range shown here was verified byte for byte.")
                .font(.caption).foregroundStyle(.secondary)
        }
        HStack(alignment: .top, spacing: 12) {
            preview(value.beforePreview, source: value.beforeSource, selected: review.bookmark.location.selection!, title: "Saved source")
            if let after = value.afterPreview, let selected = value.targetRange {
                preview(after, source: value.afterSource, selected: selected, title: "Proposed destination")
            }
        }.frame(maxHeight: .infinity)
        Text("\(value.workUnits) / \(value.target.maxWork) comparison work units · no source file reopened")
            .font(.caption2).foregroundStyle(.secondary)
    }

    private func preview(_ value: AtlasDeskReattachmentPreview, source: AtlasDeskComparisonSource,
        selected: AtlasDeskRange, title: String) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            Text(title).font(.headline)
            Text(source.label).font(.caption).lineLimit(2).textSelection(.enabled)
            Text("Capture \(source.file_id.value), revision \(source.source_revision.value) · bytes \(selected.start)..<\(selected.end)")
                .font(.caption2).foregroundStyle(.secondary)
            ScrollView([.horizontal, .vertical]) {
                Text(markedPreview(value)).font(.system(size: 12, design: .monospaced)).textSelection(.enabled)
                    .fixedSize(horizontal: true, vertical: true).frame(maxWidth: .infinity, alignment: .topLeading).padding(8)
            }.background(Color(nsColor: .textBackgroundColor))
            Text("Preview bytes \(value.original_range.start)..<\(value.original_range.end)\(value.has_replacements ? " · decoding replacements" : "")")
                .font(.caption2).foregroundStyle(.secondary)
            if value.selectionRange == nil {
                Text("The full selected range is not representable inside this bounded text preview. Its original byte range remains unchanged.")
                    .font(.caption2).foregroundStyle(.secondary)
            }
        }.frame(maxWidth: .infinity, maxHeight: .infinity)
    }
    private func markedPreview(_ value: AtlasDeskReattachmentPreview) -> AttributedString {
        guard let range = value.selectionRange, range.start < range.end else { return AttributedString(value.text) }
        // The wire decoder verified both offsets as UTF-8 scalar boundaries.
        let bytes = Array(value.text.utf8), start = Int(range.start), end = Int(range.end)
        var result = AttributedString(String(decoding: bytes[..<start], as: UTF8.self))
        var selected = AttributedString(String(decoding: bytes[start..<end], as: UTF8.self))
        selected.backgroundColor = Color.accentColor.opacity(0.3)
        result.append(selected)
        result.append(AttributedString(String(decoding: bytes[end...], as: UTF8.self)))
        return result
    }
    @ViewBuilder private func copies(_ page: AtlasDeskBookmarkCopies) -> some View {
        Text("Exact copies in \(page.afterSource.label)").font(.headline)
        Text("Choose a byte range to review before reattaching the note.").font(.caption).foregroundStyle(.secondary)
        ForEach(page.copies, id: \.range.start) { copy in
            Button {
                pickedCopy = copy.range.start
            } label: {
                Label("Bytes \(copy.range.start)..<\(copy.range.end)",
                    systemImage: pickedCopy == copy.range.start ? "checkmark.circle.fill" : "circle")
            }
        }
        if page.copies.isEmpty {
            Text(page.next == nil ? "No further exact copies." : "No copy found in this part of the capture.")
        }
        if page.limited { Text("The search reached its work limit.").font(.caption) }
        HStack {
            if page.start > 0 {
                Button("First copies") { loadCopies(page.target, start: 0) }
                if let previous = priorCopyStarts.last, previous != 0 {
                    Button("Previous copies") {
                        loadCopies(page.target, start: previous, history: Array(priorCopyStarts.dropLast()))
                    }
                }
            }
            if let next = page.next {
                Button(page.limited ? "Continue search" : "More copies") {
                    let history = next == page.start ? priorCopyStarts : Array((priorCopyStarts + [page.start]).suffix(32))
                    loadCopies(page.target, start: next, expanded: page.limited, history: history)
                }
            }
            if proposal != nil {
                Button("Back to comparison") { pickedCopy = nil; copyPage = nil; notice = "" }
            }
        }.disabled(task != nil)
        HStack(alignment: .top, spacing: 12) {
            preview(page.beforePreview, source: page.beforeSource,
                selected: page.target.bookmark.location.selection!, title: "Saved source")
            if let copy = page.copies.first(where: { $0.range.start == pickedCopy }) {
                preview(copy.preview, source: page.afterSource, selected: copy.range, title: "Selected destination")
            }
        }.frame(maxHeight: .infinity)
    }
    private func loadCopies(_ target: AtlasDeskComparisonTarget, start: UInt64, expanded: Bool = false, history: [UInt64] = []) {
        guard task == nil, model.canOperate, target.isCurrent(in: model.state),
              let request = AtlasDeskComparisonTarget(state: target.state, bookmark: target.bookmark, pane: target.pane,
                maxWork: expanded ? 64 * 1024 * 1024 : target.maxWork, maxEdits: target.maxEdits) else { return }
        notice = ""
        task = Task {
            do {
                let page = try await model.bookmarkCopies(request, start: start)
                copyPage = page; pickedCopy = nil; priorCopyStarts = history
            } catch { notice = (error as? AtlasReadingDeskError)?.message ?? "The copy search was interrupted." }
            task = nil
        }
    }

    private func compare(expanded: Bool) {
        guard let target, model.canOperate, task == nil,
              let request = AtlasDeskComparisonTarget(state: target.state, bookmark: target.bookmark, pane: target.pane,
                maxWork: expanded ? 64 * 1024 * 1024 : 8 * 1024 * 1024, maxEdits: expanded ? 512 : 256) else { return }
        proposal = nil; copyPage = nil; pickedCopy = nil; notice = "Comparing the retained captures…"
        task = Task {
            do { proposal = try await model.suggestReattachment(request); notice = "" }
            catch { notice = (error as? AtlasReadingDeskError)?.message ?? "The comparison was canceled or could not finish." }
            task = nil
        }
    }
}
