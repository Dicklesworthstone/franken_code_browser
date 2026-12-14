import SwiftUI
import AppKit

/// Editing range metadata never materializes the selected bytes. Freeze the
/// capture identity when the sheet opens; a refreshed reader cannot inherit
/// offsets entered for its predecessor.
@MainActor private struct AtlasReaderByteSelectionView: View {
    @Bindable var reader: AtlasPagedReaderModel
    let target: AtlasReaderByteSelection
    @Environment(\.dismiss) private var dismiss
    @State private var startInput: String
    @State private var endInput: String

    init(reader: AtlasPagedReaderModel, target: AtlasReaderByteSelection) {
        self.reader = reader; self.target = target
        _startInput = State(initialValue: String(target.start))
        _endInput = State(initialValue: String(target.end))
    }

    private var currentCapture: Bool { reader.page?.identity.matches(target.identity) == true }
    private var selected: AtlasReaderByteSelection? {
        guard currentCapture, let start = number(startInput), let end = number(endInput) else { return nil }
        return try? AtlasReaderByteSelection(identity: target.identity, start: start, end: end)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Select original source bytes").font(.title2)
            Text(verbatim: target.identity.displayPath).font(.headline).textSelection(.enabled).lineLimit(3)
            Text("Retained capture · \(target.identity.capturedBytes) bytes")
                .font(.caption).foregroundStyle(.secondary)
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                VStack(alignment: .leading) {
                    Text("Start byte, inclusive").font(.caption)
                    TextField("0", text: $startInput).textFieldStyle(.roundedBorder)
                        .accessibilityLabel("Selection original start byte, inclusive, zero based")
                }
                VStack(alignment: .leading) {
                    Text("End byte, exclusive").font(.caption)
                    TextField(String(target.identity.capturedBytes), text: $endInput).textFieldStyle(.roundedBorder)
                        .accessibilityLabel("Selection original end byte, exclusive")
                }
                Button("Whole capture") { startInput = "0"; endInput = String(target.identity.capturedBytes) }
            }
            if let selected {
                Text(selected.summary).font(.callout)
            } else {
                Text(currentCapture ? "Enter whole byte offsets with 0 ≤ start ≤ end ≤ \(target.identity.capturedBytes)."
                    : "The retained capture changed. Close this panel and choose the range again.")
                    .font(.callout).foregroundStyle(.orange)
            }
            Text("The selection can cross reader pages and includes original encoding bytes and line endings. Keep saves a nonempty selection up to 256 KiB as an original-byte passage; Export can use wider ranges. Equal endpoints select a location that can update an existing Desk pane. Selecting does not copy text or load the range.")
                .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            HStack {
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Spacer()
                Button("Select range") {
                    guard let selected, reader.selectOriginalBytes(start: selected.start, end: selected.end) else { return }
                    dismiss()
                }.keyboardShortcut(.defaultAction).buttonStyle(.borderedProminent)
                    .disabled(selected == nil || !reader.canSelectOriginalBytes)
            }
        }.padding(20).frame(minWidth: 560, idealWidth: 640)
    }

    private func number(_ input: String) -> UInt64? {
        let text = input.trimmingCharacters(in: .whitespacesAndNewlines)
        guard text.utf8.count <= 20, let value = UInt64(text), String(value) == text else { return nil }
        return value
    }
}

/// Nonspatial reading of the shared engine's retained byte/line windows. The
/// enclosing app gives each file activation a fresh view identity and revokes
/// it when project/search origin changes. Native selections are resolved through
/// the retained Rust source map before exact copying or Reading Desk actions.
@MainActor struct AtlasPagedSourceView: View {
    let root: String
    let path: String
    let accessLease: AnyObject?
    private let initialLine: UInt64?
    private let initialLineConsumed: (() -> Void)?
    private let ownsModel: Bool
    private let pin: ((AtlasPagedReaderModel) -> Void)?
    private let canPin: Bool
    private let keep: ((AtlasPagedReaderModel) -> Void)?
    private let canKeep: Bool
    private let openLocalLink: AtlasDocumentPreviewModel.LocalNavigation?
    private let project: AtlasProjectBrowserModel?
    private let searchProject: ((AtlasReaderSelectionQuery) -> Void)?
    private let findDeclarations: ((AtlasPagedReaderModel, AtlasReaderSelectionQuery) -> Void)?
    private let searchScopeName: String
    private let preferredPreviewRequest: UUID?
    private let returnedToSource: (() -> Void)?
    @State private var model: AtlasPagedReaderModel
    @State private var didConsumeInitialLine = false
    @State private var readerCommands = AtlasReaderCommands()
    @State private var matchNumber = ""
    @State private var copyNotice = ""
    @State private var exporter = AtlasReaderExportModel(transport: .native)
    @State private var showsExport = false
    @State private var exportTarget: AtlasReaderExportTarget?
    @State private var showsByteSelection = false
    @State private var byteSelectionTarget: AtlasReaderByteSelection?
    @State private var showsOutline = false
    @State private var showsReferences = false
    @State private var showsDocument = false
    @State private var presentingPreferredPreview = false
    @State private var showsSplitPreview = false
    @State private var followsSource = true
    @State private var wrapsLines = false
    @State private var showsLineNumbers = true
    @State private var showsWhitespace = false
    @State private var showsIndentGuides = false
    @State private var showsHex = false
    @State private var readerPresentation = UUID()
    @State private var linkHistory = AtlasDocumentLinkHistory<AtlasProjectBrowserCapture>(
        retire: { $0.reader.close() },
        failureMessage: { ($0 as? AtlasProjectBrowserError)?.message
            ?? ($0 as? AtlasReaderError)?.message ?? "The linked file could not be opened." })
    @State private var showsLinked = false
    @State private var currentComparison = AtlasReaderCurrentComparisonModel()
    @State private var showsCurrentComparison = false

    init(root: String, path: String, accessLease: AnyObject?, captured: AtlasSearchCapturedHit? = nil,
         supplied: AtlasSuppliedReaderSource? = nil, initialLine: UInt64? = nil,
         initialLineConsumed: (() -> Void)? = nil,
         canPin: Bool = false, pin: ((AtlasPagedReaderModel) -> Void)? = nil,
         canKeep: Bool = false, keep: ((AtlasPagedReaderModel) -> Void)? = nil,
         openLocalLink: AtlasDocumentPreviewModel.LocalNavigation? = nil,
         project: AtlasProjectBrowserModel? = nil,
         searchProject: ((AtlasReaderSelectionQuery) -> Void)? = nil,
         findDeclarations: ((AtlasPagedReaderModel, AtlasReaderSelectionQuery) -> Void)? = nil,
         searchScopeName: String = "project",
         preferredPreviewRequest: UUID? = nil, returnedToSource: (() -> Void)? = nil) {
        self.root = root
        self.path = path
        self.accessLease = accessLease
        self.initialLine = initialLine
        self.initialLineConsumed = initialLineConsumed
        ownsModel = true
        self.canPin = canPin
        self.pin = pin
        self.canKeep = canKeep
        self.keep = keep
        self.openLocalLink = openLocalLink
        self.project = project
        self.searchProject = searchProject
        self.findDeclarations = findDeclarations
        self.searchScopeName = searchScopeName
        self.preferredPreviewRequest = preferredPreviewRequest
        self.returnedToSource = returnedToSource
        let transport = AtlasReaderTransport.scopedProjectFile(root: root,
            relativePath: captured == nil ? path : captured?.livePath)
        _model = State(initialValue: AtlasPagedReaderModel(transport: transport, search: .native,
            outline: .native, document: .native, captured: captured, supplied: supplied))
    }

    /// A pin is already open and owned by the enclosing native workspace.
    /// Temporary tab/view disappearance neither reopens nor closes its capture.
    init(model: AtlasPagedReaderModel, canPin: Bool = false, pin: ((AtlasPagedReaderModel) -> Void)? = nil,
         canKeep: Bool = false,
         keep: ((AtlasPagedReaderModel) -> Void)? = nil,
         openLocalLink: AtlasDocumentPreviewModel.LocalNavigation? = nil,
         project: AtlasProjectBrowserModel? = nil,
         searchProject: ((AtlasReaderSelectionQuery) -> Void)? = nil,
         findDeclarations: ((AtlasPagedReaderModel, AtlasReaderSelectionQuery) -> Void)? = nil,
         searchScopeName: String = "project",
         preferredPreviewRequest: UUID? = nil, returnedToSource: (() -> Void)? = nil) {
        root = ""; path = ""; accessLease = nil; initialLine = nil; initialLineConsumed = nil
        ownsModel = false; self.canPin = canPin; self.pin = pin
        self.canKeep = canKeep; self.keep = keep
        self.openLocalLink = openLocalLink
        self.project = project
        self.searchProject = searchProject
        self.findDeclarations = findDeclarations
        self.searchScopeName = searchScopeName
        self.preferredPreviewRequest = preferredPreviewRequest
        self.returnedToSource = returnedToSource
        _model = State(initialValue: model)
    }

    var body: some View {
        VStack(spacing: 4) {
            controls
            findControls
            if !linkHistory.notice.isEmpty {
                HStack {
                    Text(linkHistory.notice).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                    Spacer()
                    if linkHistory.busy {
                        ProgressView().controlSize(.small)
                        Button("Cancel link", action: cancelLink)
                    }
                }.padding(.horizontal, 10)
            }
            HSplitView {
                // This child retains its structural identity when the preview
                // is inserted or removed: toggling does not reopen the source.
                sourcePane.frame(minWidth: 380, maxWidth: .infinity, maxHeight: .infinity)
                if showsSplitPreview {
                    AtlasDocumentPreviewView(model: model.documentPreview, embedded: true,
                        followsSource: $followsSource,
                        openSource: openPreviewSource, openLocalLink: localNavigation, closePreview: { showsSplitPreview = false })
                }
            }
        }
        .sheet(isPresented: $showsDocument, onDismiss: finishPreferredPreview) {
            AtlasDocumentPreviewView(model: model.documentPreview, openSource: openPreviewSource,
                openLocalLink: modalLocalNavigation, returnToSource: returnFromPreview)
        }
        .sheet(isPresented: $showsLinked, onDismiss: closeLinked) { linkedReader }
        .sheet(isPresented: $showsCurrentComparison, onDismiss: { currentComparison.close() }) {
            currentComparisonView
        }
        .sheet(isPresented: $showsExport) {
            if let exportTarget {
                AtlasReaderExportView(reader: model, exporter: exporter, target: exportTarget)
            }
        }
        .sheet(isPresented: $showsByteSelection) {
            if let byteSelectionTarget {
                AtlasReaderByteSelectionView(reader: model, target: byteSelectionTarget)
            }
        }
        .onAppear {
            if ownsModel { open() }
            updateSourceFollowing()
        }
        .onDisappear {
            readerPresentation = UUID()
            if let source = model.source {
                model.updateCaret(source: source, navigation: model.navigation, location: nil)
            }
            model.setPreviewSourceFollowing(false)
            withdrawPreferredPreview()
            exporter.cancel()
            currentComparison.close()
            closeLinked(); if ownsModel { model.close() }; copyNotice = ""
        }
        .onChange(of: preferredPreviewRequest, initial: true) { _, _ in updatePreferredPreview() }
        .onChange(of: preferredPreviewReady) { _, _ in updatePreferredPreview() }
        .onChange(of: showsSplitPreview) { _, _ in updateSourceFollowing() }
        .onChange(of: followsSource) { _, _ in updateSourceFollowing() }
        .onChange(of: project?.info?.owner) { _, _ in projectChanged() }
        .onChange(of: project?.rootAccessIdentity) { _, _ in projectChanged() }
        .onChange(of: project?.closed) { _, _ in projectChanged() }
        .onChange(of: linkHistory.current?.id) { _, current in
            if current != nil { showsLinked = true }
        }
        .onChange(of: model.navigation) { _, _ in copyNotice = "" }
        .onChange(of: model.page?.byteWindow != nil) { _, available in
            if !available { setShowsHex(false) }
        }
        .onChange(of: model.textSelection?.id) { _, _ in copyNotice = "" }
        .onChange(of: model.currentByteSelection?.id) { _, _ in copyNotice = "" }
        .onChange(of: Array(model.fileQuery.utf8)) { _, _ in copyNotice = "" }
        .onChange(of: model.findOptions) { _, _ in copyNotice = "" }
        .onChange(of: Array(model.referenceName.utf8)) { _, _ in copyNotice = "" }
    }

    private var modalLocalNavigation: AtlasDocumentPreviewModel.LocalNavigation? {
        guard let openLocalLink = localNavigation else { return nil }
        return { target in
            // The preview invokes this after its worker drains. Dismiss the
            // overlay so the project host's linked reader/progress is visible;
            // accepted preview state stays available in the originating reader.
            showsDocument = false
            openLocalLink(target)
        }
    }

    private var localNavigation: AtlasDocumentPreviewModel.LocalNavigation? {
        openLocalLink ?? verifiedNavigation(from: model)
    }

    private func verifiedNavigation(from source: AtlasPagedReaderModel) -> AtlasDocumentPreviewModel.LocalNavigation? {
        guard project?.canOpenVerifiedDocumentLinks == true, !linkHistory.busy else { return nil }
        return { target in openLink(target, from: source) }
    }

    private func capturedNavigation(from source: AtlasProjectBrowserCapture) -> AtlasDocumentPreviewModel.LocalNavigation? {
        guard let project, project.canOperate, !linkHistory.busy,
              source.catalogOwner == project.info?.owner || project.canOpenVerifiedDocumentLinks else { return nil }
        return { target in openLink(target, from: source.reader, capture: source) }
    }

    /// Keep the bounded history's reader views mounted as well as their
    /// captures. This preserves native scroll/selection and preview state when
    /// Back/Forward changes the active file, without rebuilding its source.
    private var linkedReader: some View {
        VStack(spacing: 8) {
            HStack {
                Label("Linked source", systemImage: "link").font(.headline)
                Button("Back", action: linkHistory.back).disabled(!linkHistory.canBack)
                    .help("Return to the previous retained linked source without reading the file again")
                Button("Forward", action: linkHistory.forward).disabled(!linkHistory.canForward)
                    .help("Return to the next retained linked source without reading the file again")
                if linkHistory.current != nil {
                    Text("\(linkHistory.position + 1) of \(linkHistory.captures.count)")
                        .font(.caption).foregroundStyle(.secondary)
                }
                Spacer()
                if linkHistory.busy {
                    ProgressView().controlSize(.small)
                    Button("Cancel link", action: cancelLink).disabled(linkHistory.canceling)
                }
                Button("Return to source", action: closeLinked)
                    .help("Close this link history and return to the originating source")
            }
            ZStack(alignment: .topLeading) {
                ForEach(linkHistory.captures) { capture in
                    linkedDestination(capture)
                        .opacity(linkHistory.current === capture ? 1 : 0)
                        .allowsHitTesting(linkHistory.current === capture)
                        .disabled(linkHistory.current !== capture)
                        .accessibilityHidden(linkHistory.current !== capture)
                }
            }
            Text("Back and Forward keep your place in up to three linked sources. Return to source restores the originating reader.")
                .font(.caption2).foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
            if !linkHistory.notice.isEmpty {
                Text(linkHistory.notice).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }.padding(14).frame(minWidth: 850, idealWidth: 1100, minHeight: 600, idealHeight: 760)
        .background(AtlasDocumentLinkFocus(capture: linkHistory.current?.id)
            .allowsHitTesting(false).accessibilityHidden(true))
    }

    private func linkedDestination(_ capture: AtlasProjectBrowserCapture) -> some View {
        VStack(spacing: 8) {
            Text(verbatim: capture.file.display).font(.caption).textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
            if capture.fragment.status != .none {
                Text(verbatim: capture.fragment.navigationDescription).font(.caption)
                    .foregroundStyle(capture.fragment.isFallback ? Color.orange : Color.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            AtlasPagedSourceView(model: capture.reader, canKeep: canKeep, keep: keep,
                openLocalLink: capturedNavigation(from: capture), searchProject: linkedProjectSearch,
                searchScopeName: searchScopeName)
        }
    }

    private var linkedProjectSearch: ((AtlasReaderSelectionQuery) -> Void)? {
        guard let searchProject else { return nil }
        return { query in
            showsLinked = false
            searchProject(query)
        }
    }

    private func openLink(_ target: AtlasReaderDocumentLinkTarget, from source: AtlasPagedReaderModel,
                          capture: AtlasProjectBrowserCapture? = nil) {
        guard let project, !linkHistory.busy, project.canOperate,
              capture?.catalogOwner == project.info?.owner || project.canOpenVerifiedDocumentLinks else { return }
        // An action retained by an older, hidden destination cannot branch the
        // currently displayed source. The engine separately verifies the exact
        // link/capture identities before returning a new reader.
        if let capture, linkHistory.current !== capture { return }
        linkHistory.bind(root: project.root, accessIdentity: project.rootAccessIdentity)
        linkHistory.follow {
            if let capture {
                return try await project.openRetainedDocumentLink(target, from: capture,
                    readerTransport: .native, search: .native, outline: .native, document: .native)
            }
            return try await project.openVerifiedDocumentLink(target, from: source,
                readerTransport: .native, search: .native, outline: .native, document: .native)
        }
    }

    private func cancelLink() { linkHistory.cancel() }

    private func closeLinked() {
        showsLinked = false
        linkHistory.close()
    }

    private func projectChanged() {
        // Catalog refresh withdraws only its pending link operation. Exact
        // captured history survives if raw root bytes and the actual native
        // grant are unchanged. Root/grant revocation closes the whole trail.
        guard let project, !project.closed, project.info != nil else {
            closeLinked()
            return
        }
        if linkHistory.bind(root: project.root, accessIdentity: project.rootAccessIdentity) {
            linkHistory.catalogRefreshed()
        } else {
            showsLinked = false
        }
    }

    private var sourcePane: some View {
        VStack(spacing: 4) {
            if let selection = model.currentComparisonSelection {
                HStack(spacing: 8) {
                    Text(selection.summary).font(.caption2).foregroundStyle(.secondary)
                        .lineLimit(3).textSelection(.enabled)
                    Spacer(minLength: 4)
                    if !selection.showsWholeRange {
                        Menu("Range") {
                            Button("Show range start") {
                                model.goToComparedRange(selection.range, identity: selection.identity)
                            }
                            Button("Show range end") {
                                model.goToComparedRange(selection.range, identity: selection.identity, atEnd: true)
                            }
                        }.disabled(model.busy)
                    }
                    Menu("Copy range") {
                        Button("Copy shown text") { copyComparison(.shownText, selectionID: selection.id) }
                            .disabled(selection.shownText?.isEmpty != false)
                        Button("Copy shown original bytes as hex") { copyComparison(.shownHex, selectionID: selection.id) }
                            .disabled(selection.shownHex?.isEmpty != false)
                        Button("Copy full range location") { copyComparison(.location, selectionID: selection.id) }
                    }
                    .disabled(model.busy)
                    .help("Text and hex include only the exact compared bytes displayed on this page. The location describes the full compared range, including point anchors.")
                }.padding(.horizontal, 10).controlSize(.small)
            }
            if let label = model.referenceSelectionLabel {
                HStack {
                    Text(label).font(.caption2).foregroundStyle(.secondary)
                    Spacer()
                    Button("Copy occurrence hex") {
                        guard let hex = model.referenceHex else { return }
                        NSPasteboard.general.clearContents()
                        copyNotice = NSPasteboard.general.setString(hex, forType: .string)
                            ? "Copied the occurrence's exact original bytes as hex." : "Clipboard write failed."
                    }
                    .help("Copy the selected occurrence's captured bytes, including its original encoding")
                }.padding(.horizontal, 10)
            }
            if let label = model.symbolSelectionLabel {
                HStack {
                    Text(label).font(.caption2).foregroundStyle(.secondary)
                    Spacer()
                    Button("Copy symbol hex") {
                        guard let hex = model.symbolHex else { return }
                        NSPasteboard.general.clearContents()
                        copyNotice = NSPasteboard.general.setString(hex, forType: .string)
                            ? "Copied the selected candidate's original bytes as hex." : "Clipboard write failed."
                    }
                }.padding(.horizontal, 10)
            }
            if model.findIsCurrent, let report = model.findReport {
                Text(report.summary).font(.caption2).foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 10)
            }
            if let page = model.page {
                HStack {
                    let bytes = showsHex ? page.byteWindow : nil
                    Text("Bytes \(bytes?.start ?? page.start)..<\(bytes?.end ?? page.end) / \(page.identity.capturedBytes) · \(showsHex ? "original bytes" : page.identity.encoding)")
                        .font(.system(size: 10.5, design: .monospaced))
                    if !showsHex, let line = physicalLineBase(page) {
                        Text("from line \(line)").font(.caption)
                    } else if !showsHex && showsLineNumbers && !page.text.isEmpty {
                        Text("Page lines (+)").font(.caption)
                            .help("The gutter counts lines within this page. Use Go line to request a known physical file line.")
                    }
                    Spacer()
                    Button("Copy original hex") { copyHex() }
                        .help("Copy this page's original captured bytes as lossless hexadecimal, not decoded text or a search selection")
                        .accessibilityLabel("Copy original page bytes as hexadecimal")
                }
                .padding(.horizontal, 10)
                if let position = page.position {
                    Text(position.summary)
                        .font(.caption).foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 10)
                        .accessibilityLabel("Exact logical source position: " + position.summary)
                }
            }
            if let selected = model.currentByteSelection {
                HStack(spacing: 10) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(selected.summary).font(.caption).textSelection(.enabled)
                        if let hit = model.rawHitEvidence {
                            Text("Matched original hex: \(hit.originalHex)")
                                .font(.system(size: 10.5, design: .monospaced))
                                .lineLimit(2).textSelection(.enabled)
                                .help("Exact byte witness. The contextual text may replace invalid characters or omit a BOM; it does not define this byte selection.")
                        }
                        Text("Keep and Export use this range across pages. Select text or clear the range to replace it.")
                            .font(.caption2).foregroundStyle(.secondary)
                    }
                    Spacer(minLength: 4)
                    Button("Expand to enclosing block") { model.selectEnclosingBlock(id: selected.id) }
                        .disabled(model.enclosingSelectionID != selected.id)
                        .help("Grow this original-byte range to the next larger pair of code brackets across pages. Repeat to select an outer block.")
                    Button("Go to range start") {
                        model.offsetInput = String(selected.start)
                        model.goToByte()
                    }.disabled(model.busy)
                    Button("Clear range", action: model.clearOriginalByteSelection)
                        .disabled(model.busy)
                }.padding(.horizontal, 10).controlSize(.small)
            }
            if !showsHex && model.hasTextSelectionIntent {
                HStack(spacing: 10) {
                    if model.resolvingTextSelection { ProgressView().controlSize(.small) }
                    Text(model.textSelectionNotice)
                        .font(.caption2).foregroundStyle(.secondary)
                        .lineLimit(3).textSelection(.enabled)
                    Spacer(minLength: 4)
                    if let selected = model.textSelection {
                        Menu("Brackets") {
                            Button("Select enclosing block") { model.selectEnclosingBlock(id: selected.id) }
                                .disabled(model.enclosingSelectionID != selected.id)
                            Button("Go to matching bracket") { model.goToMatchingBracket(selectionID: selected.id) }
                                .disabled(!model.canGoToMatchingBracket)
                            Button("Select matched block") { model.useMatchingBracket(.selectBlock, selectionID: selected.id) }
                                .disabled(!model.canGoToMatchingBracket)
                        }
                        .help("Select the smallest code bracket pair around this selection. Select a single bracket to jump to its mate or select the matched block. Brackets inside comments and strings are ignored.")
                        Menu("Search selection") {
                            Button("Find text in this file") { model.findSelectedText(selectionID: selected.id) }
                                .disabled(!model.canFindSelectedText)
                            Button("Find declaration candidates in this file") {
                                if model.findSelectedDeclarations(selectionID: selected.id) { showsOutline = true }
                            }.disabled(!model.canFindSelectedDeclarations)
                            Button("Find identifier occurrences in this file") {
                                if model.findSelectedOccurrences(selectionID: selected.id) { showsReferences = true }
                            }.disabled(!model.canFindSelectedOccurrences)
                            if let findDeclarations {
                                Button("Browse declaration candidates in \(searchScopeName)…") {
                                    if let query = model.selectionQuery(.symbols, selectionID: selected.id) {
                                        findDeclarations(model, query)
                                    }
                                }
                                .disabled(model.selectionQuery(.symbols, selectionID: selected.id) == nil)
                            }
                            if let searchProject {
                                Divider()
                                Button("Find text in \(searchScopeName) scope") {
                                    if let query = model.selectionQuery(.text, selectionID: selected.id) { searchProject(query) }
                                }.disabled(model.selectionQuery(.text, selectionID: selected.id) == nil)
                                Button("Find declaration candidates in \(searchScopeName) scope") {
                                    if let query = model.selectionQuery(.symbols, selectionID: selected.id) { searchProject(query) }
                                }.disabled(model.selectionQuery(.symbols, selectionID: selected.id) == nil)
                                Button("Find identifier occurrences in \(searchScopeName) scope") {
                                    if let query = model.selectionQuery(.occurrences, selectionID: selected.id) { searchProject(query) }
                                }.disabled(model.selectionQuery(.occurrences, selectionID: selected.id) == nil)
                            }
                        }
                        .help("Use the exact selected spelling. Declaration candidates use exact names; occurrence search requires one identifier and includes comments and literals. The scoped Find actions keep the current search location and file-type filters. Browse declaration candidates opens the declaration browser. Text with decoding replacements cannot seed a text query.")
                        .accessibilityLabel("Search selected source text")
                        Menu("Copy selection") {
                            Button("Copy selected text") { copySelected(.text) }
                            Button("Copy text with location") { copySelected(.withLocation) }
                            Button("Copy original selection as hex") { copySelected(.originalHex) }
                        }
                        .disabled(model.busy || model.resolvingTextSelection)
                        .help("Copy this exact selected passage as logical text, text with capture provenance, or lossless original-byte hex. Line endings are preserved.")
                    } else if !model.resolvingTextSelection {
                        Button("Retry selection") { model.retryTextSelection() }
                            .disabled(model.busy)
                    }
                }.padding(.horizontal, 10).controlSize(.small)
            }
            if showsHex, let page = model.page, let window = page.byteWindow {
                let navigation = model.navigation
                let presentation = readerPresentation
                AtlasHexReaderView(window: window, selection: selectedHexRange,
                    isEnabled: !model.busy && model.canSelectOriginalBytes,
                    onSelect: { start, end in
                        guard showsHex, readerPresentation == presentation else { return }
                        copyNotice = ""
                        model.selectOriginalBytes(start: start, end: end,
                            navigation: navigation, identity: page.identity)
                    }, onCopy: { start, end in
                        guard showsHex, readerPresentation == presentation,
                              !model.busy, model.navigation == navigation,
                              model.page?.identity.matches(page.identity) == true,
                              selectedHexRange == (start..<end),
                              let hex = window.sliceHex(start: start, end: end) else { return }
                        publishHex(hex, count: end - start)
                    })
                    .id(AtlasReaderPresentationID(navigation: navigation, generation: presentation))
            } else if let source = model.source {
                // Equal page text can have different lexical context. Retain
                // the accepted page/source pair for this presentation update.
                let page = model.page
                let presentation = readerPresentation
                let navigation = model.navigation
                AtlasSourceReader(source: source, navigation: navigation,
                    selection: model.nativeSelectionRange.map { AtlasReaderSelection(source: source, range: $0) },
                    selectionReset: model.currentByteSelection?.id,
                    wrapsLines: wrapsLines, showsLineNumbers: showsLineNumbers,
                    showsWhitespace: showsWhitespace, showsIndentGuides: showsIndentGuides,
                    firstLineStartsHere: page?.start == 0 || page?.firstLineStartsHere == true,
                    firstPhysicalLine: physicalLineBase(page),
                    usesSyntaxPalette: true, readerCommands: readerCommands,
                    canPagePrevious: model.canContinuePrevious, canPageNext: model.canContinueNext,
                    pageArrival: model.pageArrival,
                    onPageTurn: { source, navigation, direction in
                        guard !showsHex, readerPresentation == presentation else { return false }
                        return model.turnPage(direction, source: source, navigation: navigation)
                    },
                    onSelectionChange: { source, navigation, range in
                        guard !showsHex, readerPresentation == presentation else { return }
                        copyNotice = ""
                        model.updateTextSelection(source: source, navigation: navigation, range: range)
                    }, onCaretChange: { source, navigation, location in
                        guard !showsHex, readerPresentation == presentation else { return }
                        model.updateCaret(source: source, navigation: navigation, location: location)
                    }) {
                    if let page, page.text.utf8.elementsEqual(source.text.utf8),
                       let highlight = page.highlight {
                        return AtlasDocument.style(text: source.text,
                            runs: highlight.runs.map { ($0.range, $0.role.rawValue) })
                    }
                    return AtlasDocument.style(text: source.text, runs: [])
                }
                // Retain AppKit's first responder and wheel-gesture gate across
                // accepted pages. Leaving this presentation still revokes both.
                .id(presentation)
            } else {
                VStack(spacing: 8) {
                    Text(model.busy ? "Opening retained source…" : "Retained source unavailable")
                    if !model.busy && ownsModel { Button("Retry opening", action: open) }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            VStack(alignment: .leading, spacing: 2) {
                if !model.notice.isEmpty { Text(model.notice) }
                if !copyNotice.isEmpty { Text(copyNotice) }
                Text(model.coverage)
            }
            .font(.caption2).foregroundStyle(.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 10).padding(.bottom, 4)
        }
    }

    private func beginExport(_ origin: AtlasReaderExportTarget.Origin) {
        guard !exporter.busy, exporter.domain != nil, exporter.domain == model.retainedRegistryDomain,
              let target = model.originalExportTarget(origin) else { return }
        exportTarget = target
        showsExport = true
    }

    @ViewBuilder private var currentComparisonView: some View {
        if let pair = currentComparison.pair {
            AtlasReaderComparisonView(beforeLabel: "Retained · " + (pair.before.page?.identity.displayPath ?? ""),
                afterLabel: "Current file · " + (pair.after.page?.identity.displayPath ?? ""),
                before: pair.before, after: pair.after,
                initialInput: pair.input, title: currentComparison.scope.title,
                roleExplanation: currentComparison.scope.explanation,
                canKeep: { canKeep && $0.canKeep }, keep: keep)
        } else {
            VStack(alignment: .leading, spacing: 14) {
                Text(currentComparison.scope.title).font(.headline)
                Text(currentComparison.notice).textSelection(.enabled)
                Text(currentComparison.scope.preparationExplanation)
                    .font(.caption).foregroundStyle(.secondary)
                HStack {
                    if currentComparison.busy {
                        ProgressView().controlSize(.small)
                        Button("Cancel", action: currentComparison.cancel).disabled(currentComparison.canceling)
                    } else {
                        Button("Try again") { currentComparison.prepare(from: model, scope: currentComparison.scope) }
                            .disabled(!currentComparison.scope.isAvailable(from: model))
                    }
                    Spacer()
                    Button("Done") { currentComparison.close(); showsCurrentComparison = false }
                        .keyboardShortcut(.cancelAction)
                }
            }.padding(20).frame(minWidth: 480, idealWidth: 600)
        }
    }

    private func physicalLineBase(_ page: AtlasReaderPage?) -> UInt64? {
        guard let page, !page.text.isEmpty else { return nil }
        if let line = page.firstPhysicalLine, line > 0 { return line }
        return page.start == 0 ? 1 : nil
    }

    private var controls: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 6) {
                if let pin {
                    Button { pin(model) } label: { Label("Pin source", systemImage: "pin") }
                        .disabled(!canPin || !model.canPin)
                        .keyboardShortcut("p", modifiers: [.command, .shift])
                        .help("Keep this exact retained source beside other files (⇧⌘P); pinning never rereads the disk file")
                }
                if let keep {
                    Button { keep(model) } label: {
                        Label(model.currentByteSelection != nil ? "Keep selected byte range" : model.hasTextSelectionIntent ? "Keep selected text"
                            : (model.currentComparisonSelection != nil ? "Keep compared range" : "Keep in reading desk"), systemImage: "books.vertical")
                    }
                        .disabled(!canKeep || !model.canKeep)
                        .help("An original-byte selection becomes a passage up to 256 KiB, at any source size, with exact bytes, offsets and personal notes. Without an original-byte selection, sources up to 4 MiB become complete Desk panes; larger captures keep text passages up to 256 KiB. A selected range preserves its full target even when only part is displayed.")
                }
                Menu("Select source range") {
                    Button("Select entire captured file") { model.selectAllOriginalBytes() }
                    Button("Select original byte range…") {
                        guard let page = model.page,
                              let target = model.currentByteSelection
                                ?? (try? AtlasReaderByteSelection(identity: page.identity, start: page.start, end: page.end)) else { return }
                        byteSelectionTarget = target
                        showsByteSelection = true
                    }
                    if let selected = model.textSelection {
                        Button("Keep this text selection across pages") {
                            guard model.textSelection?.id == selected.id else { return }
                            model.selectOriginalBytes(start: selected.originalStart, end: selected.originalEnd)
                        }
                    }
                }
                .disabled(!model.canSelectOriginalBytes)
                .help("Retain a checked original-byte range without loading or copying it. It survives page navigation and pinning; Keep and Export use its full extent.")
                Menu("Export bytes…") {
                    Button("Entire retained file…") { beginExport(.wholeCapture) }
                    Button("Shown original page…") { beginExport(.page) }
                    Button("Original byte range…") { beginExport(.page) }
                    if let selected = model.textSelection {
                        Button("Selected original bytes…") { beginExport(.textSelection(selected.id)) }
                    }
                    if let selected = model.currentByteSelection {
                        Button("Selected original byte range…") { beginExport(.byteSelection(selected.id)) }
                    }
                    if let selected = model.currentComparisonSelection {
                        Button("Full compared range…") { beginExport(.comparison(selected.id)) }
                    }
                }
                .disabled(exporter.busy || exporter.domain == nil || exporter.domain != model.retainedRegistryDomain
                    || model.originalExportTarget(.wholeCapture) == nil)
                .help("Write exact captured bytes to a new file, including ranges larger than a reader page or clipboard budget. The source is never reopened.")
                Button("Back", action: model.back).disabled(!model.canGoBack)
                    .help("Return to the previous retained byte window")
                Button("Forward", action: model.forward).disabled(!model.canGoForward)
                    .help("Revisit the retained window left by Back; this does not restore an expired search selection")
                Button("Previous page") {
                    if showsHex { model.previousBytePage() } else { model.previousPage() }
                }.disabled(showsHex ? !model.canPreviousBytePage : !model.canGoPrevious)
                    .help("Read the source immediately before this page from the same capture")
                Button("Next page") {
                    if showsHex { model.nextBytePage() } else { model.next() }
                }.disabled(showsHex ? !model.canNextBytePage : !model.canGoNext)
                    .help("Continue after this page without reopening the file; distinct from navigation history")
                TextField("Byte offset", text: $model.offsetInput)
                    .frame(width: 88).textFieldStyle(.roundedBorder)
                    .accessibilityLabel("Original byte offset, zero based")
                    .onSubmit(model.goToByte)
                Button("Go byte", action: model.goToByte).disabled(model.page == nil)
                TextField("Line", text: $model.lineInput)
                    .frame(width: 64).textFieldStyle(.roundedBorder)
                    .accessibilityLabel("Physical source line, one based")
                    .onSubmit(model.goToLine)
                Button("Go line", action: model.goToLine).disabled(model.page == nil)
                TextField("Column", text: $model.columnInput)
                    .frame(width: 68).textFieldStyle(.roundedBorder)
                    .accessibilityLabel("Logical source column, one based")
                    .onSubmit(model.goToPosition)
                    .disabled(!model.canGoToPosition)
                Picker("Column unit", selection: $model.columnKind) {
                    ForEach(AtlasReaderColumnKind.allCases) { Text($0.label).tag($0) }
                }
                .labelsHidden().frame(width: 170)
                .accessibilityLabel("Logical column unit")
                .disabled(!model.canGoToPosition)
                Button("Go location", action: model.goToPosition)
                    .disabled(!model.canGoToPosition)
                    .help("Jump to the one-based line and column in this retained source. Columns use the selected logical unit; tabs are not expanded and visual order is not inferred.")
                Picker("Source view", selection: Binding(get: { showsHex }, set: setShowsHex)) {
                    Text("Text").tag(false)
                    Text("Hex").tag(true).disabled(model.page?.byteWindow == nil)
                }
                .pickerStyle(.segmented).frame(width: 110)
                .disabled(model.page == nil)
                .help("Hex shows exact original bytes, including BOMs and malformed text, from this retained capture.")
                Menu("Display") {
                    Toggle("Line numbers", isOn: $showsLineNumbers)
                    Toggle("Visible whitespace", isOn: $showsWhitespace)
                    Toggle("Indent guides", isOn: $showsIndentGuides)
                        .help("Mark leading tabs and groups of four spaces on visible source lines.")
                    Toggle("Wrap lines", isOn: $wrapsLines)
                }
                .disabled(model.source == nil || showsHex)
                .help("Show line numbers or whitespace, or wrap long lines. These display choices preserve the captured source and selection.")
                Spacer()
                AtlasEditorActionView(source: { model.externalEditorSource() })
                Button("Refresh from disk", action: model.refreshFromDisk)
                    .disabled(!model.canRefresh)
                    .help("Explicitly recapture this project file. Success starts a new capture at the first page and clears old exact targets/history; failure keeps the retained source.")
                    .accessibilityLabel("Refresh retained source from the current disk file")
                Button("Compare with current file") {
                    currentComparison.prepare(from: model)
                    showsCurrentComparison = true
                }
                .disabled(!model.canCompareCurrentFile || currentComparison.busy)
                .help("Compare this retained source with a new capture of its authorized current file. The original selection, Find results and reader history stay available. Each source is limited to 4 MiB.")
                Button("Compare current page") {
                    currentComparison.prepare(from: model, scope: .currentPage)
                    showsCurrentComparison = true
                }
                .disabled(!model.canCompareCurrentPage || currentComparison.busy)
                .help("Compare the page you are reading with a bounded passage at the same byte offset in a new capture of the current file, up to 32 MiB. Text boundaries may adjust; an offset at or past the current file's end gives an empty passage. The original reader, selection, Find and history stay available.")
                if model.busy {
                    ProgressView().controlSize(.small)
                        .accessibilityLabel(model.isRefreshing ? "Refreshing source capture" : "Reading source page")
                    Button("Cancel", action: model.cancel)
                }
            }
            .controlSize(.small)
            .padding(.horizontal, 10).padding(.top, 4)
        }.frame(height: 36)
    }

    private var findControls: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 6) {
                Picker("Find mode", selection: $model.findOptions.mode) {
                    ForEach(AtlasReaderFindMode.allCases) { mode in
                        Text(mode.rawValue).tag(mode)
                            .disabled((mode == .expression && !model.canFindExpression)
                                || (mode == .regex && !model.canFindRegex)
                                || (mode == .hexBytes && !model.canFindBytes))
                    }
                }
                .frame(width: 126)
                .help(model.findOptions.mode.help)
                .accessibilityLabel("Retained file search mode")
                AtlasReaderFindField(text: $model.fileQuery, commands: readerCommands,
                    active: !showsOutline && !showsReferences && !showsDocument && !showsLinked,
                    canMove: { [model] in model.canMoveHit },
                    move: { [model] in model.moveHit(backwards: $0) }, submit: model.find,
                    placeholder: model.findOptions.mode.placeholder)
                    .frame(width: 190)
                    .help(model.findOptions.mode.help)
                Button("Find", action: model.find).disabled(!model.canFind || model.fileQuery.isEmpty)
                Toggle("Match case", isOn: Binding(
                    get: { model.findOptions.effective.caseSensitive },
                    set: { model.findOptions.caseSensitive = $0 }))
                    .disabled(!model.canConfigureFind || model.findOptions.mode == .hexBytes || model.findOptions.mode == .regex)
                    .help(model.findOptions.mode == .regex
                        ? "Regex Find is case sensitive. Your Text and Expression preference is preserved when switching modes."
                        : "When off, compare Unicode lowercase spellings. Original source characters and bytes remain unchanged.")
                Toggle("Count all matches", isOn: Binding(
                    get: { model.findOptions.mode == .expression || model.findOptions.effective.countAllMatches },
                    set: { model.findOptions.countAllMatches = $0 }))
                    .disabled(!model.canConfigureFind || model.findOptions.mode == .expression || model.findOptions.mode == .regex)
                    .help(model.findOptions.mode == .regex
                        ? "Regex Find counts every nonoverlapping match in the complete admitted capture, retaining a bounded navigation page. Sources or work beyond its limits are reported explicitly."
                        : model.findOptions.mode == .expression
                        ? "Expressions always scan the entire admitted capture to check required and excluded terms; all primary-term matches are counted."
                        : "Continue scanning the retained file after navigation rows fill; completeness and retained rows are reported separately.")
                Button("Outline") { showsOutline = true }
                    .disabled(!model.canBuildOutline)
                    .popover(isPresented: $showsOutline) {
                        AtlasOutlineBrowser(model: model, findOccurrences: { target in
                            model.findReferences(for: target)
                            showsOutline = false
                            showsReferences = true
                        })
                    }
                if !showsHex {
                    let caretID = model.bracketCaretID
                    let enclosingID = model.enclosingCaretID
                    Menu("Brackets at cursor") {
                        if let enclosingID {
                            Button("Select enclosing block") { model.selectEnclosingBlock(id: enclosingID) }
                        }
                        if let caretID {
                            Button("Go to matching bracket") { model.useMatchingBracket(.jump, caretID: caretID) }
                            Button("Select matched block") { model.useMatchingBracket(.selectBlock, caretID: caretID) }
                        }
                    }
                    .disabled(caretID == nil && enclosingID == nil)
                    .help("Select the smallest block around the cursor. Beside a bracket you can also jump to its mate or select that pair. When two brackets touch, the bracket after the cursor takes priority.")
                }
                if findDeclarations != nil || searchProject != nil {
                    Menu("Search at cursor") {
                        if let findDeclarations {
                            Button("Browse declaration candidates in \(searchScopeName)…") {
                                model.queryIdentifierAtCaret(.symbols) { findDeclarations(model, $0) }
                            }
                        }
                        if let searchProject {
                            Button("Find declaration candidates in \(searchScopeName) scope") {
                                model.queryIdentifierAtCaret(.symbols, deliver: searchProject)
                            }
                            Button("Find identifier occurrences in \(searchScopeName) scope") {
                                model.queryIdentifierAtCaret(.occurrences, deliver: searchProject)
                            }
                        }
                    }
                    .disabled(!model.canQueryIdentifierAtCaret)
                    .help("Place the cursor within or immediately after an identifier. Uses its complete captured spelling, including across page edges, and searches for its exact spelling. The scoped Find actions keep the current location and file-type filters. Occurrences include comments and literals; declaration results are candidates.")
                }
                Button("Occurrences") { showsReferences = true }
                    .disabled(model.page == nil)
                    .help("Find whole-identifier text occurrences in the retained source, including comments and literals")
                    .popover(isPresented: $showsReferences) {
                        AtlasReferenceBrowser(model: model, openOccurrence: { showsReferences = false })
                    }
                Button("Markdown") {
                    showsDocument = true
                    preparePreview()
                }
                .disabled(model.page == nil || model.busy || showsSplitPreview)
                .help("Preview the same retained capture with headings and source mapping; Text up to 256 KiB, Styled up to 128 KiB of original source and decoded UTF-8")
                Button(showsSplitPreview ? "Hide preview" : "Split preview") {
                    showsSplitPreview.toggle()
                    if showsSplitPreview { preparePreview() }
                    else { model.documentPreview.cancel(silent: true) }
                }
                .disabled(model.page == nil || model.busy || showsDocument)
                .help("Read source and Markdown side by side; Follow source tracks page, line and search navigation through enclosing Markdown blocks")
                Button("Previous hit") { model.moveHit(backwards: true) }.disabled(!model.canMoveHit)
                Button("Next hit") { model.moveHit(backwards: false) }.disabled(!model.canMoveHit)
                if model.findIsCurrent {
                    TextField("Match number", text: $matchNumber)
                        .frame(width: 90).disabled(model.busy)
                        .accessibilityLabel("One-based match number")
                        .onSubmit { model.goToFindOccurrence(matchNumber) }
                    Button("Go to match") { model.goToFindOccurrence(matchNumber) }
                        .disabled(!model.canGoToFindOccurrence(matchNumber))
                        .help("Open this occurrence in the retained file. A distant match uses one bounded rescan.")
                }
                if let position = model.findPositionLabel {
                    Text(position).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                        .accessibilityLabel(position)
                }
                if model.matchHex != nil {
                    Button("Copy hit hex") {
                        guard let hex = model.matchHex else { return }
                        NSPasteboard.general.clearContents()
                        copyNotice = NSPasteboard.general.setString(hex, forType: .string)
                            ? "Copied the matched original bytes as hex." : "Clipboard write failed."
                    }
                    .help("Copy the verified retained hit's original bytes, independently of native glyph selection")
                }
            }
            .controlSize(.small).padding(.horizontal, 10)
        }.frame(height: 32)
    }

    private var preferredPreviewReady: Bool {
        model.page != nil && !model.busy && !showsDocument && !showsSplitPreview
            && !showsLinked && !showsOutline && !showsReferences && !showsExport && !showsByteSelection
    }
    private func updateSourceFollowing() {
        model.setPreviewSourceFollowing(showsSplitPreview && followsSource)
    }

    private func updatePreferredPreview() {
        guard let request = preferredPreviewRequest else {
            withdrawPreferredPreview()
            return
        }
        if showsDocument || showsSplitPreview {
            _ = model.documentPreview.presentPreferred(request, alreadyPresented: true)
            return
        }
        guard preferredPreviewReady, model.documentPreview.presentPreferred(request) else { return }
        presentingPreferredPreview = true
        showsDocument = true
    }

    /// Losing the active workspace visit withdraws only this presentation.
    /// Its accepted document remains cached with the independent reader.
    private func withdrawPreferredPreview() {
        guard presentingPreferredPreview else { return }
        presentingPreferredPreview = false
        model.documentPreview.cancel(silent: true)
        showsDocument = false
    }

    private func finishPreferredPreview() {
        guard presentingPreferredPreview else { return }
        presentingPreferredPreview = false
        model.documentPreview.cancel(silent: true)
        returnedToSource?()
    }

    private func returnFromPreview() {
        // Keep the preview visible until its current mapped block has a verified
        // source receipt. The callback uses the same retained reader and closes
        // the sheet only after the preview worker has drained.
        if model.documentPreview.returnToSource(navigate: openPreviewSource) { return }
        // No prepared/mapped page, or work is still running: preserve the source
        // reader's existing page and selection while honoring the explicit exit.
        model.documentPreview.cancel(silent: true)
        showsDocument = false
        finishPreferredPreview()
    }

    private func preparePreview() {
        // A deliberate sheet/split choice also consumes this visit's default;
        // closing that choice must not immediately open another preview.
        if let request = preferredPreviewRequest, model.documentPreview.presentPreferred(request) { return }
        if !model.documentPreview.authorized { model.documentPreview.prepare() }
    }
    private func openPreviewSource(_ target: AtlasReaderDocumentTarget) {
        // Resolve against both current models at activation, not a captured
        // filename or cached byte offset. The existing reader history/worker
        // owns the transaction, cancellation and source admission.
        guard !model.busy, let identity = model.page?.identity,
              let offset = model.documentPreview.sourceOffset(for: target, reader: identity) else { return }
        model.offsetInput = String(offset)
        model.goToByte()
        showsDocument = false
        finishPreferredPreview()
    }
    private func open() {
        copyNotice = ""
        let line = didConsumeInitialLine ? nil : initialLine
        didConsumeInitialLine = true
        model.open(root: root, path: path, accessLease: accessLease, initialLine: line)
        // Reappearance may reopen the view's source, but it is not another CLI
        // navigation. The parent also clears its request before a later remount.
        if line != nil { initialLineConsumed?() }
    }
    private enum SelectionCopyFormat { case text, withLocation, originalHex }

    private func copyComparison(_ format: AtlasReaderComparisonSelection.CopyFormat, selectionID: UUID) {
        guard let value = model.comparisonCopy(format, selectionID: selectionID) else { return }
        let pasteboard = NSPasteboard.general
        switch AtlasReaderSelectionClipboard.publish(value, to: pasteboard, expectedChangeCount: pasteboard.changeCount) {
        case .copied:
            switch format {
            case .shownText: copyNotice = "Copied the compared text shown on this page."
            case .shownHex: copyNotice = "Copied the compared original bytes shown on this page as hex."
            case .location: copyNotice = "Copied the full compared byte range with its retained capture identity."
            }
        case .tooLarge: copyNotice = "This range exceeds the clipboard staging budget. Use Export bytes to save its original range to a file; nothing was copied."
        case .changed: copyNotice = "The clipboard changed before publication. Copy again to replace its newer contents."
        case .failed: copyNotice = "Clipboard publication failed."
        }
    }

    private func copySelected(_ format: SelectionCopyFormat) {
        guard !model.busy, !model.resolvingTextSelection,
              let selected = model.textSelection else { return }
        let pasteboard = NSPasteboard.general
        let expectedChange = pasteboard.changeCount
        let value: String
        let success: String
        switch format {
        case .text:
            value = selected.text
            success = selected.containsReplacements
                ? "Copied selected logical text with replacement characters; original line endings are preserved."
                : "Copied selected logical text with original line endings."
        case .withLocation:
            value = selected.withLocationText
            success = "Copied selected logical text with its captured source identity, original byte range and decoding policy."
        case .originalHex:
            value = selected.originalHex
            success = "Copied the selection's exact original bytes as lossless hexadecimal."
        }
        // Resolution is already complete. No async source work or native
        // clipboard mutation occurs while waiting for a source-map response.
        guard model.textSelection?.id == selected.id else { return }
        switch AtlasReaderSelectionClipboard.publish(value, to: pasteboard, expectedChangeCount: expectedChange) {
        case .copied: copyNotice = success
        case .tooLarge:
            copyNotice = "The selection exceeds the 2 MiB clipboard staging budget. Use Export bytes to save its original range to a file; nothing was copied."
        case .changed:
            copyNotice = "The clipboard changed before publication. Its newer contents were preserved; copy again to replace them."
        case .failed:
            copyNotice = "Clipboard publication failed. Its contents may have changed; no rollback was attempted."
        }
    }

    /// A display switch retires callbacks even when the accepted page is unchanged.
    private func setShowsHex(_ hex: Bool) {
        guard showsHex != hex, !hex || model.page?.byteWindow != nil else { return }
        readerPresentation = UUID()
        showsHex = hex
        copyNotice = ""
        if hex, let source = model.source {
            model.updateCaret(source: source, navigation: model.navigation, location: nil)
        }
    }

    private var selectedHexRange: Range<UInt64>? {
        guard let selected = model.selectedOriginalRange else { return nil }
        return selected.start..<selected.end
    }

    private func copyHex() {
        guard let page = model.page else { return }
        if showsHex, let window = page.byteWindow {
            publishHex(window.originalHex, count: window.end - window.start)
        } else {
            publishHex(page.originalHex, count: page.end - page.start)
        }
    }

    private func publishHex(_ hex: String, count: UInt64) {
        let pasteboard = NSPasteboard.general
        switch AtlasReaderSelectionClipboard.publish(hex, to: pasteboard,
            expectedChangeCount: pasteboard.changeCount) {
        case .copied: copyNotice = "Copied \(count) original bytes as hexadecimal."
        case .tooLarge: copyNotice = "This hex selection exceeds the clipboard budget. Use Export bytes."
        case .changed: copyNotice = "The clipboard changed before publication. Copy again to replace it."
        case .failed: copyNotice = "Clipboard publication failed."
        }
    }
}

/// Retained invisible text views must not keep the native first responder:
/// otherwise Copy or typing could target an older source after Back/Forward.
/// Resolve this sheet's own window, never an application-global key window.
@MainActor struct AtlasDocumentLinkFocus: NSViewRepresentable {
    let capture: UUID?
    final class Coordinator { var capture: UUID? }
    func makeCoordinator() -> Coordinator { Coordinator() }
    func makeNSView(context: Context) -> NSView { NSView() }
    func updateNSView(_ view: NSView, context: Context) {
        guard context.coordinator.capture != capture else { return }
        context.coordinator.capture = capture
        view.window?.makeFirstResponder(nil)
    }
}
