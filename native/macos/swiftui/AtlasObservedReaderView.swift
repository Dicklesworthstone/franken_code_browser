import SwiftUI
import AppKit

extension AtlasObservedReaderModel {
    func externalEditorSource() -> AtlasEditorSource? {
        guard let admitted = currentFileForExternalEditor(),
              let path = String(bytes: admitted.input.absolutePath, encoding: .utf8),
              path.utf8.elementsEqual(admitted.input.absolutePath) else { return nil }
        return try? AtlasEditorSource(path: path, accessLease: admitted.lease,
            isCurrent: { [weak self] in
                guard let current = self?.currentFileForExternalEditor() else { return false }
                return current.authority == admitted.authority && current.identity == admitted.identity
                    && current.input == admitted.input && current.lease === admitted.lease
            })
    }
}

/// A separate live-range surface. Opening it never replaces an exact retained
/// reader or imports an old search, bookmark, outline or saved-archive anchor.
@MainActor struct AtlasObservedReaderView: View {
    let presentation: AtlasObservedReaderPresentation
    let showsCloseButton: Bool
    let compact: Bool
    let canPin: Bool
    let pin: (() -> Void)?
    /// Supplied only by a host that owns the same current project authority.
    /// Standalone file and other range-only hosts keep this capability absent.
    let searchProject: ((AtlasObservedReaderSelectionQuery) -> Void)?
    let desk: AtlasReadingDeskModel?
    private var origin: AtlasObservedReaderSource { presentation.source }
    @State private var model: AtlasObservedReaderModel
    @State private var wrapsLines = false
    @State private var showsLineNumbers = true
    @State private var showsWhitespace = false
    @State private var showsIndentGuides = false
    @State private var showsHex = false
    @State private var readerPresentation = UUID()
    @State private var matchNumber = ""
    @State private var copyNotice = ""
    @State private var showsReadingDesk = false
    @State private var keptPassageRequested = false
    @State private var readerCommands = AtlasReaderCommands()
    @State private var paneReaderCommands = AtlasReaderCommands()
    @State private var showsNavigationDetails = false
    @State private var showsSearchDetails = false
    @State private var initialSelection: AtlasReaderSelection?
    @State private var exporter = AtlasObservedReaderExportModel(transport: .native)
    @State private var exportTarget: AtlasObservedReaderExportTarget?
    @Environment(\.dismiss) private var dismiss

    init(presentation: AtlasObservedReaderPresentation, showsCloseButton: Bool = true,
         desk: AtlasReadingDeskModel? = nil,
         compact: Bool = false, canPin: Bool = false, pin: (() -> Void)? = nil,
         searchProject: ((AtlasObservedReaderSelectionQuery) -> Void)? = nil) {
        self.presentation = presentation
        self.showsCloseButton = showsCloseButton
        self.compact = compact; self.canPin = canPin; self.pin = pin
        self.searchProject = searchProject
        self.desk = desk
        _model = State(initialValue: presentation.model)
        _showsHex = State(initialValue: presentation.initialOffset != nil
            || presentation.model.page?.isByteOnly == true || presentation.model.currentByteSelection != nil)
        _initialSelection = State(initialValue: presentation.model.source.flatMap { source in
            presentation.model.textSelection.map { AtlasReaderSelection(source: source, range: $0.nativeRange) }
        })
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if compact {
                compactControls
                compactSearch
            } else {
            HStack {
                Label("Observed Range Reader", systemImage: "doc.text.viewfinder").font(.headline)
                Spacer()
                Button("Export byte range…") { exportTarget = model.freshExportTarget() }
                    .disabled(model.freshExportTarget() == nil || exporter.busy)
                    .help("Read an explicit range up to 4 GiB from the opened file into a new destination, with a separate observation and write receipt.")
                if let desk {
                    Button("Reading desk…") { showsReadingDesk = true }.disabled(desk.closed)
                }
                if let pin {
                    Button("Pin in workspace") {
                        pin()
                        if presentation.isWorkspacePinned {
                            readerPresentation = UUID()
                            readerCommands.configure(active: false, canMove: { false }, move: { _ in })
                        }
                    }
                        .disabled(!canPin || !presentation.canPinToWorkspace)
                        .help("Move this open reader into the workspace with its observations, selected passage and history. No source bytes are reread.")
                }
                Button("Reopen current file", action: model.reopenCurrentFile).disabled(!model.canReopen)
                    .help("Open the current pathname as a new descriptor and observe its first range. Keep the accepted observation if opening fails.")
                if showsCloseButton {
                    Button("Done") { presentation.dismiss(); dismiss() }.keyboardShortcut(.cancelAction)
                }
            }
            Text(verbatim: model.info?.identity.displayPath ?? String(reflecting: origin.input.displayPath))
                .font(.system(.caption, design: .monospaced))
                .textSelection(.enabled).lineLimit(2)
            if origin.input.route == .selectedFile {
                Text("File access is limited to this selection. Each read retains a bounded observation; unread regions remain unknown.")
                    .font(.caption).foregroundStyle(.secondary)
            } else {
                Text(verbatim: "Project: " + String(reflecting: origin.input.root)).font(.caption).foregroundStyle(.secondary)
                    .textSelection(.enabled).lineLimit(1).truncationMode(.middle)
                Text("Observe part of a current file, including files larger than the complete reader's 32 MiB limit. Each read is independent; the original complete reader stays unchanged.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            if let match = origin.currentMatch {
                Text("Current context for retained match at original bytes \(match.range.start)..<\(match.range.end). This explicitly reopens the current pathname; the earlier search retained only literal bytes.")
                    .font(.caption).foregroundStyle(.secondary)
                if let verification = model.externalContext {
                    Text(verification.message).font(.caption).foregroundStyle(.secondary)
                }
            }
            HStack(spacing: 8) {
                AtlasEditorActionView(source: { model.externalEditorSource() })
                if model.currentFileForExternalEditor() != nil && model.externalEditorSource() == nil {
                    Text("This native filename cannot be passed safely and losslessly to an editor.")
                        .font(.caption).foregroundStyle(.secondary)
                }
            }
            controls.disabled(model.exporting || model.comparing)
            searchControls.disabled(model.exporting || model.comparing)
            }
            Divider()
            if let page = model.page {
                let observation = page.observation
                if let notice = model.verifiedPageNotice, !compact {
                    Text(notice).font(.caption).foregroundStyle(.secondary)
                }
                if compact {
                    Text("Observation \(observation.id) · bytes \(page.visibleRange.start)..<\(page.visibleRange.end) · other ranges remain unknown")
                        .font(.caption2).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
                        .help(model.coverage)
                } else {
                HStack(alignment: .firstTextBaseline) {
                    VStack(alignment: .leading, spacing: 3) {
                        let bytes = showsHex ? page.byteWindow : nil
                        Text("Observation \(observation.id) · original bytes \(bytes?.start ?? page.visibleRange.start)..<\(bytes?.end ?? page.visibleRange.end)")
                            .font(.system(.caption, design: .monospaced))
                        Text((observation.retainedSearchContext == nil ? "File length observed before read: " : "File length recorded by the original search: ")
                            + "\(observation.observedLength) bytes · \(observation.request.encoding.label)")
                            .font(.caption).foregroundStyle(.secondary)
                        if let lines = page.lineNavigation {
                            Text("Physical lines \(lines.firstLine)–\(lines.lastLine) · scanned \(lines.scannedInputBytes) bytes · retained \(observation.capturedRange.count) bytes including decoding context")
                                .font(.caption).foregroundStyle(.secondary)
                            if lines.lastLine - lines.firstLine + 1 < lines.requestedLines {
                                Text("The scan reached the end of the file before the full requested line count.")
                                    .font(.caption).foregroundStyle(.secondary)
                            }
                        }
                        if let position = page.positionNavigation {
                            Text("Line \(position.line), column \(position.column) (\(position.kind.label)) · original byte \(position.originalOffset) · scanned \(position.scannedInputBytes) bytes")
                                .font(.caption).foregroundStyle(.secondary)
                            if page.positionSelection == nil {
                                Text("The exact logical point is retained. A native caret is unavailable inside a composed character or replacement-decoded text.")
                                    .font(.caption).foregroundStyle(.secondary)
                            }
                        }
                        if let finalLength = observation.finalObservedLength, finalLength != observation.observedLength {
                            Text("Length after read: \(finalLength) bytes; the file changed during this observation.")
                                .font(.caption).foregroundStyle(.orange)
                        }
                    }
                    Spacer()
                    Button("Copy original hex", action: copyOriginalHex).disabled(!model.canCopy)
                        .help("Copy the exact original bytes of this retained observation, not a new file read or the decoded selection")
                }
                }
                if let selected = model.currentByteSelection {
                    if compact {
                        HStack {
                            Text(selected.summary).font(.caption2).lineLimit(1)
                            Spacer()
                            Menu("Selected bytes") {
                                if let desk {
                                    Button("Keep selected bytes") {
                                        if desk.keepObservedBytes(reader: model, selectionID: selected.id) {
                                            keptPassageRequested = true
                                        }
                                    }.disabled(!desk.canKeepObservedBytes(reader: model, selectionID: selected.id))
                                }
                                Button("Find selected bytes in file") { model.findSelectedBytes(selectionID: selected.id) }
                                    .disabled(!model.canFindSelectedBytes)
                                Button("Clear byte selection", action: model.clearOriginalByteSelection).disabled(model.busy)
                            }.fixedSize()
                        }.controlSize(.small)
                    } else {
                    HStack {
                        Text(selected.summary).font(.caption).textSelection(.enabled)
                        Spacer()
                        if let desk {
                            Button("Keep selected bytes") {
                                if desk.keepObservedBytes(reader: model, selectionID: selected.id) {
                                    keptPassageRequested = true
                                }
                            }.disabled(!desk.canKeepObservedBytes(reader: model, selectionID: selected.id))
                            .help("Keep these exact original bytes for personal notes, recovery and source-pack export, including bytes that have no decoded text.")
                        }
                        Button("Find selected bytes in file") {
                            model.findSelectedBytes(selectionID: selected.id)
                        }.disabled(!model.canFindSelectedBytes)
                        .help("Search the opened file from byte zero for these exact original bytes, up to the selected Find scan limit. Select 1–1024 bytes.")
                        Button("Clear byte selection", action: model.clearOriginalByteSelection)
                            .disabled(model.busy)
                    }.controlSize(.small)
                    }
                }
                if showsHex, let window = page.byteWindow {
                    let navigation = model.navigation
                    let presentation = readerPresentation
                    AtlasHexReaderView(window: window, selection: selectedHexRange,
                        isEnabled: model.canCopy,
                        onSelect: { start, end in
                            guard showsHex, readerPresentation == presentation,
                                  compact || !self.presentation.isWorkspacePinned else { return }
                            copyNotice = ""
                            model.selectOriginalBytes(start: start, end: end,
                                navigation: navigation, observation: observation)
                        }, onCopy: { start, end in
                            guard showsHex, readerPresentation == presentation,
                                  compact || !self.presentation.isWorkspacePinned,
                                  model.canCopy, model.navigation == navigation,
                                  model.page?.observation == observation,
                                  selectedHexRange == (start..<end),
                                  let hex = window.sliceHex(start: start, end: end) else { return }
                            publishHex(hex, count: end - start)
                        })
                        .id(AtlasReaderPresentationID(navigation: navigation, generation: presentation))
                } else if let source = model.source {
                    let presentation = readerPresentation
                    let navigation = model.navigation
                    if compact {
                        compactSelectionControls
                    } else {
                    HStack(spacing: 8) {
                        if model.resolvingTextSelection { ProgressView().controlSize(.small) }
                        Text(model.textSelectionNotice.isEmpty
                            ? "Select text to search its exact spelling or copy its observed-source location."
                            : model.textSelectionNotice)
                            .font(.caption).foregroundStyle(.secondary).lineLimit(2)
                        Spacer()
                        if let selected = model.textSelection {
                            Menu("Search selection") {
                                Button("Find text in this file") {
                                    model.findSelectedText(selectionID: selected.id)
                                }.disabled(!model.canFindSelectedText)
                                Button("Find identifier occurrences in this file") {
                                    model.findSelectedOccurrences(selectionID: selected.id)
                                }.disabled(!model.canFindSelectedOccurrences)
                                if let searchProject, origin.input.route == .project {
                                    Divider()
                                    Button("Find text in project scope") {
                                        if let query = model.selectionQuery(.text, selectionID: selected.id) { searchProject(query) }
                                    }.disabled(model.selectionQuery(.text, selectionID: selected.id) == nil)
                                    Button("Find declaration candidates in project scope") {
                                        if let query = model.selectionQuery(.symbols, selectionID: selected.id) { searchProject(query) }
                                    }.disabled(model.selectionQuery(.symbols, selectionID: selected.id) == nil)
                                    Button("Find identifier occurrences in project scope") {
                                        if let query = model.selectionQuery(.occurrences, selectionID: selected.id) { searchProject(query) }
                                    }.disabled(model.selectionQuery(.occurrences, selectionID: selected.id) == nil)
                                }
                            }
                            .accessibilityLabel("Search selected observed source text")
                            .help("Use the exact selected spelling. In-file Find starts a new bounded scan of the opened file using this observation's encoding. Project actions keep the current location and file-type scope. Occurrences require one identifier; text with decoding replacements cannot seed a query.")
                        }
                        Menu("Copy selection") {
                            Button("Copy selected text") { copySelected(.text) }
                            Button("Copy text with location") { copySelected(.withLocation) }
                            Button("Copy selected original hex") { copySelected(.originalHex) }
                        }
                        .disabled(!model.canCopySelection)
                        .help("Copy this exact retained observation; other file ranges remain unknown")
                        if let desk {
                            Button("Keep selected passage") {
                                if desk.keepObserved(reader: model) { keptPassageRequested = true }
                            }.disabled(!desk.canKeepObserved(reader: model))
                            .help("Keep this exact observed selection and its original offsets for notes and checkpoints. Unseen ranges are not captured.")
                        }
                        if model.hasTextSelectionIntent && model.textSelection == nil && !model.resolvingTextSelection {
                            Button("Retry selection", action: model.retryTextSelection).disabled(model.busy)
                        }
                    }.controlSize(.small)
                    }
                    AtlasSourceReader(source: source, navigation: navigation,
                        selection: model.currentByteSelection == nil
                            ? initialSelection ?? model.searchSelection.map { AtlasReaderSelection(source: source, range: $0) } : nil,
                        selectionReset: model.currentByteSelection?.id,
                        wrapsLines: wrapsLines, showsLineNumbers: showsLineNumbers,
                        showsWhitespace: showsWhitespace, showsIndentGuides: showsIndentGuides,
                        firstLineStartsHere: page.visibleRange.start == 0 || page.observation.requestedVisible.start == 0 || page.lineNavigation != nil,
                        firstPhysicalLine: page.firstPhysicalLine,
                        backgroundColor: Monokai.background, foregroundColor: Monokai.color("plain"),
                        readerCommands: compact ? paneReaderCommands : readerCommands,
                        canPagePrevious: model.canContinuePrevious, canPageNext: model.canContinueNext,
                        pageArrival: model.pageArrival,
                        onPageTurn: { source, navigation, direction in
                            guard !showsHex, readerPresentation == presentation,
                                  compact || !self.presentation.isWorkspacePinned else { return false }
                            return model.turnPage(direction, source: source, navigation: navigation)
                        },
                        onSelectionChange: { source, navigation, range in
                            guard !showsHex, readerPresentation == presentation,
                                  compact || !self.presentation.isWorkspacePinned else { return }
                            initialSelection = nil
                            model.updateTextSelection(source: source, navigation: navigation, range: range)
                        }) {
                            AtlasDocument.style(text: source.text, runs: [])
                        }
                        // Keep the native text view, focus and gesture gate
                        // while each accepted page receives its own observation.
                        .id(presentation)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            } else {
                ContentUnavailableView(model.busy ? "Observing the opened file…" : "No accepted observation",
                    systemImage: "doc.text.viewfinder",
                    description: Text("Opening reads metadata first. Only the requested range and bounded decoding context are loaded."))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            Divider()
            VStack(alignment: .leading, spacing: 4) {
                Text(model.notice).textSelection(.enabled).lineLimit(compact ? 2 : nil)
                if !copyNotice.isEmpty { Text(copyNotice).lineLimit(compact ? 2 : nil) }
                if keptPassageRequested, let desk {
                    Text(desk.notice)
                    Button("Read passage or add note in desk…") { showsReadingDesk = true }
                        .disabled(desk.closed || desk.busy)
                }
                if !compact {
                    Text(model.coverage)
                    Text("Copy selection preserves the displayed decoding, original selected bytes, or extent provenance. In Hex view, copying uses the exact byte window, including BOMs and partial characters. At most eight observations are retained; an evicted range is unavailable until you explicitly observe it again.")
                }
            }
            .font(.caption).foregroundStyle(.secondary)
        }
        .padding(compact ? 8 : 14)
        .frame(minWidth: compact ? 360 : 880, idealWidth: compact ? 480 : 1120,
            minHeight: compact ? 280 : 740, idealHeight: compact ? 400 : 900)
        .onAppear { presentation.start() }
        .onDisappear { readerPresentation = UUID(); exporter.cancel(); presentation.dismiss() }
        .sheet(isPresented: $showsReadingDesk) {
            if let desk { AtlasReadingDeskView(model: desk) }
        }
        .sheet(item: $exportTarget) { target in
            AtlasObservedReaderExportView(reader: model, exporter: exporter, target: target)
        }
        .onChange(of: model.navigation) { _, _ in copyNotice = ""; initialSelection = nil }
        .onChange(of: model.currentByteSelection?.id) { _, _ in copyNotice = "" }
        .onChange(of: model.page?.byteWindow != nil) { _, available in
            if !available { setShowsHex(false) }
        }
        .onChange(of: model.page?.isByteOnly, initial: true) { _, byteOnly in
            if byteOnly == true { setShowsHex(true) }
        }
        .onChange(of: model.searchText) { _, _ in copyNotice = "" }
        .onChange(of: model.searchMode) { _, _ in copyNotice = "" }
        .onChange(of: model.textSelection?.id) { _, _ in copyNotice = "" }
        .onChange(of: model.searchCaseSensitive) { _, _ in copyNotice = "" }
        .onChange(of: model.searchRegexWork) { _, _ in copyNotice = "" }
        .onChange(of: model.countAllSearchMatches) { _, _ in copyNotice = "" }
        .onChange(of: model.encoding) { _, _ in copyNotice = "" }
    }

    /// Pane chrome keeps source readable beside another reader. The complete
    /// range/line controls and Find receipts remain available in popovers.
    private var compactControls: some View {
        HStack(spacing: 7) {
            Button(action: model.back) { Image(systemName: "chevron.backward") }
                .disabled(!model.canBack).help("Back to a retained observation")
            Button(action: model.forward) { Image(systemName: "chevron.forward") }
                .disabled(!model.canForward).help("Forward to a retained observation")
            Button {
                if showsHex { model.previousBytePage() } else { model.previousRange() }
            } label: { Image(systemName: "arrow.up") }
                .disabled(showsHex ? !model.canPreviousBytePage : !model.canPrevious)
                .help("Observe previous bytes")
            Button {
                if showsHex { model.nextBytePage() } else { model.nextRange() }
            } label: { Image(systemName: "arrow.down") }
                .disabled(showsHex ? !model.canNextBytePage : !model.canNext)
                .help("Observe next bytes")
            Button("Go to…") { showsNavigationDetails = true }
                .popover(isPresented: $showsNavigationDetails) {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 10) {
                            Text(presentation.source.input.displayPath).font(.headline).textSelection(.enabled)
                            controls
                            Text(model.coverage).font(.caption).textSelection(.enabled)
                        }.padding(16)
                    }.frame(width: 900, height: 430)
                }
            Spacer(minLength: 0)
            Menu {
                Toggle("Hex bytes", isOn: Binding(get: { showsHex }, set: setShowsHex))
                    .disabled(model.page?.byteWindow == nil || model.page?.isByteOnly == true)
                Toggle("Line numbers", isOn: $showsLineNumbers)
                Toggle("Visible whitespace", isOn: $showsWhitespace)
                Toggle("Indent guides", isOn: $showsIndentGuides)
                Toggle("Wrap lines", isOn: $wrapsLines)
                Divider()
                Button("Observe this range again", action: model.observeAgain).disabled(model.page == nil || model.busy)
                Button("Read file end", action: model.observeTail).disabled(!model.canReadTail)
                Button("Reopen current file", action: model.reopenCurrentFile).disabled(!model.canReopen)
                Button("Copy observation original hex", action: copyOriginalHex).disabled(!model.canCopy)
                Button("Export byte range…") { exportTarget = model.freshExportTarget() }
                    .disabled(model.freshExportTarget() == nil || exporter.busy)
                if let desk {
                    Button("Reading desk…") { showsReadingDesk = true }.disabled(desk.closed)
                }
            } label: { Image(systemName: "ellipsis.circle") }
                .menuStyle(.borderlessButton).fixedSize().accessibilityLabel("Observed reader actions and display")
            if model.busy {
                ProgressView().controlSize(.small)
                Button("Cancel", action: model.cancel)
            }
        }.controlSize(.small).disabled(model.exporting || model.comparing)
    }

    private var compactSearch: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                AtlasReaderFindField(text: $model.searchText, commands: paneReaderCommands,
                    active: !model.closed && model.info != nil && !showsReadingDesk && !showsSearchDetails,
                    canMove: { [model] in model.canNextSearchHit || model.canPreviousSearchHit },
                    move: { [model] backwards in
                        if backwards { model.previousSearchHit() } else { model.nextSearchHit() }
                    }, submit: { model.find(); showsSearchDetails = true }, placeholder: model.searchMode.prompt)
                    .accessibilityLabel(model.searchMode.label + " query in pinned observed file")
                Button { model.find(); showsSearchDetails = true } label: { Image(systemName: "magnifyingglass") }
                    .disabled(!model.canSearch).help("Find in this opened file")
                Button(action: model.previousSearchHit) { Image(systemName: "chevron.up") }
                    .disabled(!model.canPreviousSearchHit).help("Previous match · Shift-Command-G")
                Button(action: model.nextSearchHit) { Image(systemName: "chevron.down") }
                    .disabled(!model.canNextSearchHit).help("Next match · Command-G")
                Button("Results…") { showsSearchDetails = true }
                    .popover(isPresented: $showsSearchDetails) {
                        ScrollView { searchControls.padding(16) }.frame(width: 980, height: 560)
                    }
            }.controlSize(.small)
            if let witness = model.selectedSearchWitness {
                HStack {
                    Text("Match at bytes \(witness.target.hit.range.start)..<\(witness.target.hit.range.end)")
                        .font(.caption2).lineLimit(1)
                    Spacer(minLength: 0)
                    Button("Go to match", action: model.goToVerifiedMatch).disabled(!model.canGoToVerifiedMatch)
                        .help("Read current context and move only if the retained original match bytes still agree")
                }.controlSize(.small)
            }
        }.disabled(model.exporting || model.comparing)
    }

    private var compactSelectionControls: some View {
        HStack(spacing: 6) {
            if model.resolvingTextSelection { ProgressView().controlSize(.small) }
            Text(model.textSelectionNotice.isEmpty ? "Select a passage to copy, search or keep." : model.textSelectionNotice)
                .font(.caption2).foregroundStyle(.secondary).lineLimit(1)
                .help(model.textSelectionNotice)
            Spacer(minLength: 0)
            Menu("Selection") {
                Button("Copy selected text") { copySelected(.text) }.disabled(!model.canCopySelection)
                Button("Copy text with location") { copySelected(.withLocation) }.disabled(!model.canCopySelection)
                Button("Copy selected original hex") { copySelected(.originalHex) }.disabled(!model.canCopySelection)
                if let selected = model.textSelection {
                    Divider()
                    Button("Find text in this file") {
                        model.findSelectedText(selectionID: selected.id); showsSearchDetails = true
                    }.disabled(!model.canFindSelectedText)
                    Button("Find identifier occurrences in this file") {
                        model.findSelectedOccurrences(selectionID: selected.id); showsSearchDetails = true
                    }.disabled(!model.canFindSelectedOccurrences)
                    if let searchProject, origin.input.route == .project {
                        Button("Find text in project scope") {
                            if let query = model.selectionQuery(.text, selectionID: selected.id) { searchProject(query) }
                        }.disabled(model.selectionQuery(.text, selectionID: selected.id) == nil)
                        Button("Find declaration candidates in project scope") {
                            if let query = model.selectionQuery(.symbols, selectionID: selected.id) { searchProject(query) }
                        }.disabled(model.selectionQuery(.symbols, selectionID: selected.id) == nil)
                        Button("Find identifier occurrences in project scope") {
                            if let query = model.selectionQuery(.occurrences, selectionID: selected.id) { searchProject(query) }
                        }.disabled(model.selectionQuery(.occurrences, selectionID: selected.id) == nil)
                    }
                }
                if let desk {
                    Divider()
                    Button("Keep selected passage") {
                        if desk.keepObserved(reader: model) { keptPassageRequested = true }
                    }.disabled(!desk.canKeepObserved(reader: model))
                }
                if model.hasTextSelectionIntent && model.textSelection == nil && !model.resolvingTextSelection {
                    Button("Retry selection", action: model.retryTextSelection).disabled(model.busy)
                }
            }.fixedSize().controlSize(.small)
        }
    }

    private var controls: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 7) {
                Button("Back", action: model.back).disabled(!model.canBack)
                    .help("Restore an earlier retained observation without rereading the file")
                Button("Forward", action: model.forward).disabled(!model.canForward)
                    .help("Restore a later retained observation without rereading the file")
                Divider().frame(height: 20)
                Button("Previous bytes") {
                    if showsHex { model.previousBytePage() } else { model.previousRange() }
                }.disabled(showsHex ? !model.canPreviousBytePage : !model.canPrevious)
                    .help("Read a new observation before this byte range")
                Button("Next bytes") {
                    if showsHex { model.nextBytePage() } else { model.nextRange() }
                }.disabled(showsHex ? !model.canNextBytePage : !model.canNext)
                    .help("Read a new observation after this byte range")
                Button("Read file end", action: model.observeTail).disabled(!model.canReadTail)
                    .help("Read the last range of the opened file at its current length, including newly appended bytes")
                Button("Observe again", action: model.observeAgain).disabled(model.page == nil || model.busy)
                    .help("Repeat this page’s byte, file-end, line or column request on the same open file")
                Spacer()
                Picker("Source view", selection: Binding(get: { showsHex }, set: setShowsHex)) {
                    Text("Text").tag(false).disabled(model.page?.isByteOnly == true)
                    Text("Hex").tag(true).disabled(model.page?.byteWindow == nil)
                }
                .pickerStyle(.segmented).frame(width: 110)
                .disabled(model.page == nil)
                .help(model.page?.isByteOnly == true
                    ? "This search result retains original bytes. Read an ordinary range to decode text with the selected encoding."
                    : "Hex shows exact original bytes from this accepted observation. Switching views never reads the file.")
                Menu("Display") {
                    Toggle("Line numbers", isOn: $showsLineNumbers)
                    Toggle("Visible whitespace", isOn: $showsWhitespace)
                    Toggle("Indent guides", isOn: $showsIndentGuides)
                        .help("Mark leading tabs and groups of four spaces on visible source lines.")
                    Toggle("Wrap lines", isOn: $wrapsLines)
                }
                .menuStyle(.borderlessButton).fixedSize().disabled(showsHex)
            }
            HStack(spacing: 7) {
                Text("Byte offset").font(.caption)
                TextField("0", text: $model.offsetInput).frame(width: 150)
                    .textFieldStyle(.roundedBorder).onSubmit(model.observeInput)
                    .accessibilityLabel("Absolute original-byte offset")
                Picker("Decode", selection: $model.encoding) {
                    ForEach(AtlasObservedReaderEncoding.allCases) { Text($0.label).tag($0) }
                }.frame(width: 165)
                Picker("Range", selection: $model.pageBytes) {
                    Text("16 KiB").tag(UInt64(16 * 1024))
                    Text("64 KiB").tag(UInt64(64 * 1024))
                    Text("256 KiB").tag(UInt64(256 * 1024))
                }.frame(width: 150)
                Button("Observe", action: model.observeInput).disabled(!model.canObserve)
                    .help("Read a new bounded observation. A newer request cancels an obsolete pending request.")
                Spacer()
                if model.busy {
                    ProgressView().controlSize(.small)
                    Button("Cancel", action: model.cancel)
                }
            }
            HStack(spacing: 7) {
                Text("Line").font(.caption)
                TextField("1", text: $model.lineInput).frame(width: 130)
                    .textFieldStyle(.roundedBorder).onSubmit(model.observeLineInput)
                    .accessibilityLabel("First physical line, starting at one")
                Text("Lines").font(.caption)
                TextField("20", text: $model.lineCountInput).frame(width: 60)
                    .textFieldStyle(.roundedBorder).onSubmit(model.observeLineInput)
                    .accessibilityLabel("Maximum complete lines to read, from one to 4096")
                Picker("Scan up to", selection: $model.lineScanBytes) {
                    Text("16 MiB").tag(UInt64(16 * 1024 * 1024))
                    Text("256 MiB").tag(AtlasObservedReaderLimits.lineScanBytes)
                    Text("1 GiB").tag(UInt64(1024 * 1024 * 1024))
                    Text("4 GiB").tag(AtlasObservedReaderLimits.maximumLineScanBytes)
                }.frame(width: 185)
                Button("Go to lines", action: model.observeLineInput).disabled(!model.canReadLines)
                    .help("Scan from the beginning of the opened file and retain the requested complete lines from that same scan. Range limits the selected bytes.")
                Spacer()
            }
            if model.supportsPosition {
                HStack(spacing: 7) {
                    Text("Column").font(.caption)
                    TextField("1", text: $model.columnInput).frame(width: 130)
                        .textFieldStyle(.roundedBorder).onSubmit(model.observePositionInput)
                        .accessibilityLabel("Column on the entered line, starting at one")
                    Picker("Count", selection: $model.columnKind) {
                        ForEach(AtlasObservedReaderColumnKind.allCases) { Text($0.label).tag($0) }
                    }.frame(width: 230)
                    Button("Go to location", action: model.observePositionInput).disabled(!model.canReadPosition)
                        .help("Reach the entered line and column even inside a line larger than Range. Scan up to bounds the work; Range bounds the retained context from that same scan.")
                    Spacer()
                }
                Text("Line and column start at one. Columns count decoded content before tab expansion; the BOM and line ending are excluded. A position inside a UTF-16 surrogate pair or UTF-8 scalar is refused.")
                    .font(.caption2).foregroundStyle(.secondary)
            }
            Text("Line and location navigation use the selected decoding and Range allowance. A scan limit preserves the accepted page; it does not mean the location is missing.")
                .font(.caption2).foregroundStyle(.secondary)
            Text("Decoding is explicit for the next observation. It does not determine the encoding of unknown file regions.")
                .font(.caption2).foregroundStyle(.secondary)
        }
    }

    private var searchControls: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 7) {
                AtlasReaderFindField(text: $model.searchText, commands: readerCommands,
                    active: !model.closed && model.info != nil && !showsReadingDesk
                        && (compact || !presentation.isWorkspacePinned),
                    canMove: { [model] in model.canNextSearchHit || model.canPreviousSearchHit },
                    move: { [model] backwards in
                        if backwards { model.previousSearchHit() } else { model.nextSearchHit() }
                    }, submit: model.find, placeholder: model.searchMode.prompt)
                    .accessibilityLabel(model.searchMode.label + " query in the opened file")
                    .help(model.searchMode.help)
                Picker("Scan up to", selection: $model.searchScanBytes) {
                    Text("16 MiB").tag(UInt64(16 * 1024 * 1024))
                    Text("256 MiB").tag(AtlasObservedReaderSearchLimits.scanBytes)
                    Text("1 GiB").tag(UInt64(1024 * 1024 * 1024))
                    Text("4 GiB").tag(AtlasObservedReaderSearchLimits.maximumScanBytes)
                }.frame(width: 185)
                Button(model.searching ? "Restart Find" : "Find", action: model.find).disabled(!model.canSearch)
                Button("Previous match", action: model.previousSearchHit).disabled(!model.canPreviousSearchHit)
                    .help("Shift-Command-G selects the previous match. Crossing a result page rescans the current file and selects the last match on the preceding page.")
                Button("Next match", action: model.nextSearchHit).disabled(!model.canNextSearchHit)
                    .help("Command-G selects the next match. When more matches are known, crossing a result page rescans the current file and selects its next match.")
            }
            HStack(spacing: 7) {
                Picker("Find mode", selection: $model.searchMode) {
                    ForEach(AtlasObservedReaderSearchMode.allCases) { mode in
                        Text(mode.label).tag(mode)
                            .disabled(mode == .hexBytes && !model.supportsRawByteSearch
                                || mode == .regex && !model.supportsRegexSearch)
                    }
                }.frame(width: 185)
                Toggle("Match case", isOn: Binding(get: { model.effectiveSearchCaseSensitive },
                    set: { model.searchCaseSensitive = $0 })).toggleStyle(.checkbox)
                    .disabled(model.searchMode == .hexBytes || model.searchMode == .regex)
                    .help(model.searchMode == .hexBytes ? "Original-byte matching is always exact."
                        : model.searchMode == .regex ? "Regex uses exact case-sensitive matching."
                        : "When off, use Unicode lowercase matching and retain the original spelling and byte ranges")
                Toggle("Count all matches", isOn: Binding(get: { model.effectiveSearchCountAllMatches },
                    set: { model.countAllSearchMatches = $0 })).toggleStyle(.checkbox)
                    .disabled(model.searchMode == .expression)
                    .help("Continue counting beyond this page’s 256 retained matches, within the selected scan, work and read-call limits")
                Text(model.searchMode == .expression
                    ? "Expression predicates require the complete bounded input. Counts and highlights use the first positive literal."
                    : model.effectiveSearchCountAllMatches
                    ? "Keep up to 256 matches on the requested page and continue counting. The count is exact only when the observation completes unchanged."
                    : "Find stops at the first match beyond the requested result page.")
                    .font(.caption2).foregroundStyle(.secondary)
            }
            if model.searchMode == .regex {
                HStack(spacing: 7) {
                    Picker("Regex work", selection: $model.searchRegexWork) {
                        Text("64 Mi transitions").tag(UInt64(64 * 1024 * 1024))
                        Text("256 Mi transitions").tag(UInt64(256 * 1024 * 1024))
                        Text("1 Gi transitions").tag(UInt64(1024 * 1024 * 1024))
                    }.frame(width: 265)
                    .help("Bound matcher work separately from source bytes. A higher allowance can finish larger or more complex scans; work exhaustion leaves partial results.")
                    Text("Matches require finite upper bounds. Confirmed matches remain available when a scan or work allowance is exhausted.")
                        .font(.caption2).foregroundStyle(.secondary)
                }
            }
            Text(model.searchMode == .hexBytes
                ? "Enter hexadecimal byte pairs, optionally separated by spaces, up to 1024 bytes. Find scans original bytes from offset 0, including BOMs, NUL and malformed text. The selected decoding does not change byte matching."
                : model.searchMode == .occurrences
                ? "Occurrences use shared whole-token rules and the selected case policy, including comments and literals. Compiler resolution is not claimed. Scanning starts at byte 0; at most 256 matches are retained."
                : model.searchMode == .expression
                ? "Use required terms, quoted phrases and -excluded terms, within 1024 UTF-8 bytes and 64 tokens. All predicates use the same observed stream. A scan cutoff leaves the expression undecided; primary matches alone are not published. Path/language/type filters and regex are unavailable here."
                : model.searchMode == .regex
                ? "Regex scans from byte 0 with case-sensitive, leftmost-longest nonoverlapping matches. Use groups, classes, finite counts such as {1,80}, ASCII word boundaries and m/s flags. Patterns are limited to 1024 UTF-8 bytes and 256 states; unbounded match widths are refused. Anchors use the continuous stream, including across read boundaries."
                : "Find starts at byte 0 using the selected decoding, with at most 256 retained matches. A scan limit or file change leaves the total count unknown.")
                .font(.caption2).foregroundStyle(.secondary)
            if let report = model.searchReport {
                if model.supportsSearchPages {
                    HStack(spacing: 7) {
                        Button("Rescan previous matches", action: model.previousSearchPage)
                            .disabled(!model.canPreviousSearchPage)
                        Button("Rescan next matches", action: model.nextSearchPage)
                            .disabled(!model.canNextSearchPage)
                        TextField("Match number", text: $matchNumber)
                            .frame(width: 100).disabled(model.busy)
                            .accessibilityLabel("One-based match number")
                            .onSubmit { model.goToSearchOccurrence(matchNumber) }
                        Button("Go to match") { model.goToSearchOccurrence(matchNumber) }
                            .disabled(!model.canGoToSearchOccurrence(matchNumber))
                            .help("Select this occurrence. A match outside this result page takes one bounded scan of the current file.")
                        Text("Each rescan reads current bytes from the beginning. Changes can shift occurrence numbers.")
                            .font(.caption2).foregroundStyle(.secondary)
                    }.controlSize(.small)
                }
                HStack(alignment: .top, spacing: 12) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(report.request.mode.label + " · " + report.countLabel).font(.caption.bold())
                        if let expression = report.expression {
                            Text(verbatim: "Primary literal: " + expression.primaryNeedle)
                                .font(.caption2.monospaced()).lineLimit(2).textSelection(.enabled)
                            Text(verbatim: "Expression: " + expression.query)
                                .font(.caption2).lineLimit(2).textSelection(.enabled)
                        }
                        if let regex = report.regex {
                            Text(verbatim: "Pattern: " + regex.pattern)
                                .font(.caption2.monospaced()).lineLimit(2).textSelection(.enabled)
                            if let work = regex.transitions, let allowance = regex.maximumWork {
                                Text("Regex work: \(work) / \(allowance) transitions")
                                    .font(.caption2).foregroundStyle(.secondary)
                            }
                        }
                        if !report.hits.isEmpty {
                            ScrollView {
                                LazyVStack(alignment: .leading, spacing: 2) {
                                    ForEach(report.hits) { hit in
                                        Button {
                                            model.selectSearchHit(report.target(for: hit))
                                        } label: {
                                            HStack {
                                                Image(systemName: model.selectedSearchWitness?.target == report.target(for: hit)
                                                    ? "checkmark.circle.fill" : "text.magnifyingglass")
                                                Text("\(hit.occurrence). bytes \(hit.range.start)..<\(hit.range.end)")
                                                    .font(.system(.caption, design: .monospaced))
                                            }
                                        }
                                        .buttonStyle(.plain).disabled(!model.canSelectSearchHit)
                                        .help("Show the match and any excerpt retained by this search, without reading the file again")
                                    }
                                }.frame(maxWidth: .infinity, alignment: .leading)
                            }.frame(minWidth: 230, maxHeight: 115)
                        }
                    }.frame(minWidth: 230, alignment: .leading)
                    if let witness = model.selectedSearchWitness {
                        VStack(alignment: .leading, spacing: 4) {
                            Text(witness.mode == .hexBytes
                                ? "Retained byte match · \(witness.target.hit.range.count) bytes"
                                : (witness.mode == .occurrences ? "Retained identifier"
                                    : witness.mode == .expression ? "Retained primary literal"
                                    : witness.mode == .regex ? "Retained Regex match" : "Verified retained literal")
                                    + " · \(witness.encoding.label)").font(.caption.bold())
                            if let text = witness.text {
                                ScrollView {
                                    Text(verbatim: text).font(.system(.caption, design: .monospaced))
                                        .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                                }.frame(maxHeight: 50)
                            }
                            Text(verbatim: "Original hex: " + witness.originalHex)
                                .font(.system(.caption2, design: .monospaced)).lineLimit(2).textSelection(.enabled)
                            if let context = witness.context {
                                retainedSearchContext(context, observation: witness.target.observation)
                            }
                            if witness.expression != nil {
                                Text("Required and excluded terms were checked in the original search observation. Reading current context rechecks only these primary literal bytes.")
                                    .font(.caption2).foregroundStyle(.secondary)
                            }
                            if witness.regex != nil {
                                Text("This match satisfied the pattern in the original search observation. Reading current context verifies the retained match bytes; it does not re-evaluate Regex anchors or neighboring conditions.")
                                    .font(.caption2).foregroundStyle(.secondary)
                            }
                            HStack {
                                if witness.text != nil {
                                    Button("Copy match") { copyWitness(witness, hex: false) }
                                        .disabled(!model.canCopySearchWitness)
                                }
                                Button("Copy match hex") { copyWitness(witness, hex: true) }
                                    .disabled(!model.canCopySearchWitness)
                                Button("Read current context", action: model.readSearchContext)
                                    .disabled(!model.canReadSearchContext)
                                    .help("Read a new observation around this result. Select the match only if its original bytes still agree.")
                                Button("Go to verified match", action: model.goToVerifiedMatch)
                                    .disabled(!model.canGoToVerifiedMatch)
                                    .help(witness.mode == .regex
                                        ? "Read fresh context and move only after the retained match bytes and decoded spelling agree. Regex conditions keep their original search observation; run Find again to re-evaluate the pattern."
                                        : "Read fresh context and move only after the shared engine verifies the retained match. A changed match leaves this page intact.")
                            }.controlSize(.small)
                        }.frame(maxWidth: .infinity, alignment: .leading)
                    } else {
                        Text(report.hits.isEmpty
                            ? (report.expression?.qualified == nil && report.expression != nil
                                ? "The bounded observation could not decide every expression predicate. Increase Scan up to and run Find again."
                                : report.expression?.qualified == false
                                ? "The completed observed input does not satisfy the expression. A primary literal alone does not qualify."
                                : report.request.pageStartAfter > 0
                                ? "No matches from the requested result page were retained. " + (report.matchCountComplete
                                    ? "This new observation counted \(report.matchesSeen) matches in total."
                                    : "A partial search cannot prove that the unsearched remainder has no matches.")
                                : report.searchComplete
                                ? "No matches in the observed input. Metadata checks did not detect a change; the scan is not an atomic snapshot."
                                : "A partial search cannot prove that the unsearched remainder has no matches.")
                            : "Select a result to read its retained match and any captured excerpt. Read current context is a separate explicit action.")
                            .font(.caption).foregroundStyle(.secondary)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
                Text(model.searchCoverage ?? report.coverage).font(.caption2).foregroundStyle(.secondary).textSelection(.enabled)
                if let context = model.searchContext {
                    Text(context.message).font(.caption).foregroundStyle(context.selection == nil ? .secondary : .primary)
                }
            }
        }
    }

    private enum SelectionCopyFormat { case text, withLocation, originalHex }
    private func copySelected(_ format: SelectionCopyFormat) {
        guard model.canCopySelection, let selection = model.textSelection else { return }
        let value: String
        switch format {
        case .text: value = selection.text
        case .withLocation: value = selection.withLocationText
        case .originalHex: value = selection.originalHex
        }
        let pasteboard = NSPasteboard.general, expected = NSPasteboard.general.changeCount
        guard model.canCopySelection, model.textSelection?.id == selection.id else { return }
        switch AtlasReaderSelectionClipboard.publish(value, to: pasteboard, expectedChangeCount: expected) {
        case .copied:
            copyNotice = "Copied the selected retained observation; no source bytes were reread."
        case .tooLarge:
            copyNotice = "The selection exceeds the 2 MiB clipboard staging budget. Select a smaller passage; nothing was copied."
        case .changed:
            copyNotice = "The clipboard changed before publication. Its newer contents were preserved; copy again to replace them."
        case .failed:
            copyNotice = "Clipboard publication failed. Its contents may have changed; no rollback was attempted."
        }
    }

    private func retainedSearchContext(_ context: AtlasRetainedSearchContext, observation: UInt64) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Captured excerpt · search observation \(observation)").font(.caption.bold())
            Text("Original bytes \(context.originalRange.start)..<\(context.originalRange.end) · "
                + (context.complete ? "requested excerpt complete" : "partial excerpt"))
                .font(.caption2).foregroundStyle(.secondary)
            ScrollView([.horizontal, .vertical]) {
                if let parts = context.parts {
                    (Text(verbatim: parts.before) + Text(verbatim: parts.match).bold().underline()
                        + Text(verbatim: parts.after))
                        .font(.system(.caption, design: .monospaced)).textSelection(.enabled)
                } else {
                    Text(verbatim: context.originalHex).font(.system(.caption2, design: .monospaced))
                        .textSelection(.enabled)
                }
            }.frame(maxHeight: 130)
            Text(context.unavailableReason == "raw-bytes"
                ? "This search retained exact original bytes. Open the captured excerpt in Hex without rereading the file."
                : context.displayText == nil
                ? "Lossless text is unavailable at these captured boundaries. Original bytes remain available as hex."
                : "Captured during the original scan. Live edits do not change this excerpt.")
                .font(.caption2).foregroundStyle(.secondary)
            if !context.complete {
                Text("Requested through byte \(context.requestedRange.end); the scan stopped before the full suffix was available.")
                    .font(.caption2).foregroundStyle(.secondary)
            }
            HStack {
                Button("Open captured excerpt", action: model.openSearchExcerpt)
                    .disabled(!model.canOpenSearchExcerpt)
                    .help("Open the original search bytes in the source reader and history, without reading the current file.")
                Button("Copy captured text") { copySearchContext(hex: false) }
                    .disabled(!model.canCopySearchWitness || context.displayText == nil)
                Button("Copy captured hex") { copySearchContext(hex: true) }
                    .disabled(!model.canCopySearchWitness)
            }.controlSize(.small)
        }
    }

    private func copySearchContext(hex: Bool) {
        guard let text = model.retainedSearchContextCopy(hex: hex) else { return }
        NSPasteboard.general.clearContents()
        copyNotice = NSPasteboard.general.setString(text, forType: .string)
            ? "Copied the captured excerpt\(hex ? " as original hexadecimal bytes" : ""); no file reread."
            : "Clipboard write failed."
    }

    private func copyWitness(_ witness: AtlasObservedReaderSearchWitness, hex: Bool) {
        guard model.canCopySearchWitness, model.selectedSearchWitness?.target == witness.target else { return }
        if hex {
            publishHex(witness.originalHex, count: witness.target.hit.range.count)
            return
        }
        guard let text = witness.text else { return }
        let pasteboard = NSPasteboard.general
        switch AtlasReaderSelectionClipboard.publish(text, to: pasteboard,
            expectedChangeCount: pasteboard.changeCount) {
        case .copied: copyNotice = "Copied the verified retained literal; no file reread."
        case .tooLarge: copyNotice = "This match exceeds the clipboard budget."
        case .changed: copyNotice = "The clipboard changed before publication. Copy again to replace it."
        case .failed: copyNotice = "Clipboard publication failed."
        }
    }

    /// A display switch retires callbacks even when the accepted page is unchanged.
    private func setShowsHex(_ hex: Bool) {
        guard showsHex != hex, !hex || model.page?.byteWindow != nil,
              hex || model.page?.isByteOnly != true else { return }
        readerPresentation = UUID()
        showsHex = hex
        copyNotice = ""
    }

    private var selectedHexRange: Range<UInt64>? {
        if let selected = model.currentByteSelection { return selected.start..<selected.end }
        if model.canCopySelection, let selected = model.textSelection {
            return selected.originalRange.start..<selected.originalRange.end
        }
        return nil
    }

    private func publishHex(_ hex: String, count: UInt64, expectedChangeCount: Int? = nil) {
        let pasteboard = NSPasteboard.general
        switch AtlasReaderSelectionClipboard.publish(hex, to: pasteboard,
            expectedChangeCount: expectedChangeCount ?? pasteboard.changeCount) {
        case .copied: copyNotice = "Copied \(count) original observed bytes as hexadecimal."
        case .tooLarge: copyNotice = "This hex selection exceeds the clipboard budget."
        case .changed: copyNotice = "The clipboard changed before publication. Copy again to replace it."
        case .failed: copyNotice = "Clipboard publication failed."
        }
    }

    private func copyOriginalHex() {
        if showsHex {
            guard model.canCopy, let window = model.page?.byteWindow else { return }
            publishHex(window.originalHex, count: window.end - window.start)
            return
        }
        let navigation = model.navigation
        let presentation = readerPresentation
        let expectedChange = NSPasteboard.general.changeCount
        copyNotice = ""
        Task {
            guard let hex = await model.copyOriginalHex(), !model.closed,
                  !showsHex, readerPresentation == presentation,
                  model.navigation == navigation else { return }
            publishHex(hex, count: UInt64(hex.utf8.count / 2), expectedChangeCount: expectedChange)
        }
    }
}
