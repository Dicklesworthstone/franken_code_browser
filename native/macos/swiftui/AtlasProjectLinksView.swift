import SwiftUI

/// The project owner revokes this surface before replacing its root or grant.
/// Its independent readers and pins retain the exact captures they opened.
@MainActor final class AtlasProjectLinksPresentation: Identifiable {
    let id = UUID()
    let root: String
    let workspaceIdentity: AtlasSnapshotExportSourceIdentity?
    let initialPath: [UInt8]?
    let model: AtlasProjectLinksModel
    init(root: String, initialPath: [UInt8]?, direction: AtlasProjectLinkDirection,
         projection: AtlasProjectRelationshipProjection = .documentation,
         scope: AtlasProjectLinksScope = .workspace, access: AnyObject?,
         workspaceIdentity: AtlasSnapshotExportSourceIdentity? = nil) {
        self.root = root; self.initialPath = initialPath; self.workspaceIdentity = workspaceIdentity
        model = AtlasProjectLinksModel(root: root, initialPath: initialPath,
            direction: direction, projection: projection, scope: scope, access: access, transport: .native)
    }
    func close() { model.close() }
}

@MainActor struct AtlasProjectLinksView: View {
    private enum CaptureLocation: String, CaseIterable, Identifiable {
        case workspace, folder, file
        var id: String { rawValue }
        var label: String { switch self { case .workspace: "Workspace"; case .folder: "Folder"; case .file: "Exact file" } }
        var catalogKind: AtlasSearchCatalogScope.Kind {
            switch self { case .workspace: .workspace; case .folder: .directory; case .file: .file }
        }
        init(_ kind: AtlasSearchCatalogScope.Kind) {
            switch kind { case .workspace: self = .workspace; case .directory: self = .folder; case .file: self = .file }
        }
    }
    let presentation: AtlasProjectLinksPresentation
    let desk: AtlasReadingDeskModel
    let openWorkspace: ((AtlasProjectLinkReaderCapture) -> Void)?
    @State private var model: AtlasProjectLinksModel
    @State private var pathInput: String
    @State private var captureLocation: CaptureLocation
    @State private var capturePathInput: String
    /// An undecodable Unix name stays bytes, never the displayed escape text.
    /// Editing the text field explicitly replaces this native path.
    @State private var captureRawPath: [UInt8]?
    @State private var includesExcluded: Bool
    @State private var history = AtlasDocumentLinkHistory<AtlasProjectLinkReaderCapture>(
        retire: { $0.reader.close() },
        failureMessage: { ($0 as? AtlasProjectLinksError)?.message ?? ($0 as? AtlasReaderError)?.message
            ?? "The linked capture could not be opened. Your retained reading position is unchanged." })
    @State private var readerNotice = ""
    @State private var workspaceTask: Task<Void, Never>?
    @State private var showsNeighborhood = true
    @State private var pins = AtlasPinnedReaders<AtlasPagedReaderModel>(
        canFork: { $0.canPin }, fork: { try await $0.fork() }, retire: { $0.close() },
        failureMessage: { ($0 as? AtlasReaderError)?.message ?? "The retained relationship source could not be pinned." })
    @Environment(\.dismiss) private var dismiss

    init(presentation: AtlasProjectLinksPresentation, desk: AtlasReadingDeskModel,
         openWorkspace: ((AtlasProjectLinkReaderCapture) -> Void)? = nil) {
        self.presentation = presentation; self.desk = desk
        self.openWorkspace = openWorkspace
        _model = State(initialValue: presentation.model)
        _pathInput = State(initialValue: presentation.initialPath.flatMap { String(bytes: $0, encoding: .utf8) } ?? "")
        let scope = presentation.model.scope
        _captureLocation = State(initialValue: CaptureLocation(scope.catalog.kind))
        _capturePathInput = State(initialValue: String(bytes: scope.catalog.rawPath, encoding: .utf8) ?? "")
        _captureRawPath = State(initialValue: scope.catalog.rawPath)
        _includesExcluded = State(initialValue: scope.policy.includesExcluded)
    }
    private var canOperate: Bool { model.canOperate && !history.busy && workspaceTask == nil }
    private var hasCaptureDraftChanges: Bool {
        let raw = captureLocation == .workspace ? [] : (captureRawPath ?? Array(capturePathInput.utf8))
        return captureLocation.catalogKind != model.scope.catalog.kind || raw != model.scope.catalog.rawPath
            || includesExcluded != model.scope.policy.includesExcluded
    }
    private var prepareTitle: String {
        if hasCaptureDraftChanges { return "Capture proposed scope" }
        return model.hasAcceptedProjection ? "Reload view" : (model.hasPreparedSources
            ? "Build \(model.projection.noun)" : "Capture and build \(model.projection.noun)")
    }
    private var reader: AtlasProjectLinkReaderCapture? { history.current }
    private var pinGroup: String { "project-links:\(presentation.id.uuidString)" }
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            header
            captureControls
            filters
            if let progress = model.captureProgress, model.busy {
                Text(progress.summary).font(.caption).foregroundStyle(.secondary)
            }
            if let progress = model.relationshipProgress, model.busy {
                Label("Preparing \(progress.projection.noun)…", systemImage: "doc.text.magnifyingglass")
                    .font(.caption.weight(.semibold))
                Text(progress.summary).font(.caption).foregroundStyle(.secondary)
            }
            if let page = model.page {
                Label(page.building ? "Building \(page.projection.noun)…"
                    : (page.complete ? "\(page.projection.label) inventory complete" : "Partial \(page.projection.label.lowercased()) coverage"),
                    systemImage: page.building ? "doc.text.magnifyingglass"
                        : (page.complete ? "checkmark.circle" : "exclamationmark.circle"))
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(page.complete ? Color.secondary : Color.orange)
                Text(page.summary).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                captureCoverage(page.basis)
            }
            Divider()
            HSplitView {
                results.frame(minWidth: 360, idealWidth: 440, maxWidth: .infinity, maxHeight: .infinity)
                readerPane.frame(minWidth: 440, idealWidth: 630, maxWidth: .infinity, maxHeight: .infinity)
            }
            Divider()
            HStack {
                if model.busy || history.busy || workspaceTask != nil {
                    ProgressView().controlSize(.small)
                    Button("Cancel") {
                        readerNotice = ""; workspaceTask?.cancel(); history.cancel(); model.cancel()
                    }
                }
                Text(readerNotice.isEmpty ? (history.notice.isEmpty ? model.notice : history.notice) : readerNotice)
                    .font(.caption).textSelection(.enabled)
                Spacer()
            }
            Text(model.projection.explanation)
                .font(.caption2).foregroundStyle(.secondary)
        }
        .padding(14).frame(minWidth: 1080, idealWidth: 1320, minHeight: 700, idealHeight: 840)
        .onAppear {
            pins.bind(root: pinGroup)
            history.bind(root: presentation.root, accessIdentity: ObjectIdentifier(presentation))
        }
        .onChange(of: model.selectedPath) { _, path in
            pathInput = path.flatMap { String(bytes: $0, encoding: .utf8) } ?? ""
        }
        .onChange(of: model.scope) { _, scope in setCaptureDraft(scope) }
        .onDisappear { close() }
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 7) {
            HStack {
                Label("Project relationships", systemImage: "link").font(.title2.weight(.semibold))
                Spacer()
                Button(prepareTitle) {
                    if hasCaptureDraftChanges { applyCaptureScope() }
                    else { readerNotice = ""; model.prepare() }
                }.disabled(!canOperate)
                    .help("Capture a proposed location or policy, build an unprepared inventory, or reload its accepted view from the same bytes. Refresh sources retains the accepted location and policy.")
                Button("Refresh sources") { readerNotice = ""; model.prepare(refresh: true) }
                    .disabled(!canOperate || !model.hasPreparedSources)
                    .help("Capture current project sources again. The current view stays available if refresh fails or is canceled. Opened readers and pins keep their previous captures.")
                Button("Done") { close(); dismiss() }.keyboardShortcut(.cancelAction)
            }
            Text(verbatim: presentation.root).font(.caption.monospaced()).lineLimit(2).textSelection(.enabled)
            Text("Capture a workspace, folder or exact file, then inspect documentation or imports within those retained bytes. Refresh sources keeps the accepted location and policy.")
                .font(.caption).foregroundStyle(.secondary)
        }
    }

    private var captureControls: some View {
        GroupBox("Capture scope") {
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Picker("Discover and capture", selection: $captureLocation) {
                        ForEach(CaptureLocation.allCases) { location in Text(location.label).tag(location) }
                    }.pickerStyle(.segmented).frame(width: 300)
                    if captureLocation != .workspace {
                        TextField("Exact project-relative \(captureLocation == .folder ? "folder" : "file")",
                            text: Binding(get: { capturePathInput }, set: { value in
                                capturePathInput = value; captureRawPath = nil
                            }))
                            .textFieldStyle(.roundedBorder)
                            .accessibilityLabel("Project-relative location to discover and capture")
                            .onSubmit { applyCaptureScope() }
                    }
                    Spacer(minLength: 0)
                    Button("Apply and capture", action: applyCaptureScope)
                        .disabled(!canOperate)
                }
                HStack {
                    Toggle("Include excluded files", isOn: $includesExcluded)
                        .toggleStyle(.checkbox)
                        .help("Discover regular files even when repository exclusions would omit them. Symlinks and special objects remain excluded.")
                    Button("Use selected file") { useCaptureSelection(folder: false) }
                        .disabled(selectedCapturePath == nil)
                    Button("Containing folder") { useCaptureSelection(folder: true) }
                        .disabled(selectedCapturePath == nil)
                    Spacer()
                    Text("Choose a location, then Apply and capture.")
                        .font(.caption2).foregroundStyle(.secondary)
                }
                if let raw = captureRawPath, !raw.isEmpty, String(bytes: raw, encoding: .utf8) == nil,
                   captureLocation != .workspace {
                    Text("Native filename bytes retained: " + raw.map { String(format: "%02x", $0) }.joined()
                        + ". Entering a path replaces those bytes.")
                        .font(.caption2.monospaced()).foregroundStyle(.secondary).textSelection(.enabled)
                }
            }.disabled(!canOperate)
            VStack(alignment: .leading, spacing: 4) {
                Text((model.hasPreparedSources ? "Accepted capture: " : "Initial capture: ") + model.scope.summary)
                    .font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                Text(model.scope.neighborhoodExplanation)
                    .font(.caption2).foregroundStyle(.secondary)
                if let pending = model.pendingScope, model.busy {
                    Text("Preparing: " + pending.summary + " The accepted view and opened readers remain available.")
                        .font(.caption2).foregroundStyle(.secondary)
                }
            }.frame(maxWidth: .infinity, alignment: .leading).padding(.top, 4)
        }
    }

    @ViewBuilder private func captureCoverage(_ basis: AtlasIndexedBasis) -> some View {
        Text("Source capture: \(basis.capturedFiles) of \(basis.files) catalogued files retained; "
            + "\(basis.unavailable) unavailable, \(basis.pending) pending and \(basis.captureScope.excludedFiles) outside capture. "
            + (basis.discoveryComplete ? "Discovery complete within this location." : "Discovery incomplete within this location."))
            .font(.caption2).foregroundStyle(.secondary).textSelection(.enabled)
        if let coverage = basis.catalogReceipt.discoveryCoverage {
            Text("Discovery: \(coverage.excludedEntries) excluded entries, \(coverage.unavailableEntries) unavailable entries, "
                + "\(coverage.symlinksNotFollowed) symlinks not followed and \(coverage.specialObjects) special objects.")
                .font(.caption2).foregroundStyle(.secondary).textSelection(.enabled)
        }
    }

    private var selectedCapturePath: [UInt8]? {
        model.selectedPath ?? (model.scope.catalog.kind == .file ? model.scope.catalog.rawPath : nil)
    }
    private func setCaptureDraft(_ scope: AtlasProjectLinksScope) {
        captureLocation = CaptureLocation(scope.catalog.kind)
        capturePathInput = String(bytes: scope.catalog.rawPath, encoding: .utf8) ?? ""
        captureRawPath = scope.catalog.rawPath
        includesExcluded = scope.policy.includesExcluded
    }
    private func useCaptureSelection(folder: Bool) {
        guard canOperate, let selected = selectedCapturePath else { return }
        let raw: [UInt8]
        if folder {
            raw = selected.lastIndex(of: 47).map { Array(selected.prefix($0)) } ?? []
            captureLocation = raw.isEmpty ? .workspace : .folder
        } else {
            raw = selected; captureLocation = .file
        }
        capturePathInput = String(bytes: raw, encoding: .utf8) ?? ""
        captureRawPath = raw
    }
    private func applyCaptureScope() {
        guard canOperate else { return }
        do {
            let raw = captureLocation == .workspace ? [] : (captureRawPath ?? Array(capturePathInput.utf8))
            let catalog = try AtlasSearchCatalogScope(kind: captureLocation.catalogKind, rawPath: raw)
            let scope = try AtlasProjectLinksScope(catalogScope: catalog,
                discoveryPolicy: includesExcluded ? .includeExcluded : .repositoryRules)
            let selected = catalog.kind == .file ? catalog.rawPath
                : model.selectedPath.flatMap { catalog.containsFile($0) ? $0 : nil }
            readerNotice = ""
            model.changeCaptureScope(scope, selectedPath: selected)
        } catch {
            readerNotice = (error as? AtlasSearchError)?.message ?? AtlasProjectLinksError.invalidInput.message
        }
    }

    private var filters: some View {
        VStack(alignment: .leading, spacing: 6) {
            Picker("Relationship evidence", selection: Binding(get: { model.projection }, set: { value in
                readerNotice = ""; model.selectProjection(value)
            })) {
                ForEach(model.availableProjections) { projection in
                    Text(projection.label).tag(projection)
                }
            }
            .pickerStyle(.segmented).frame(maxWidth: 400).disabled(!canOperate)
            HStack {
                Button {
                    readerNotice = ""; model.goBack()
                } label: { Label("Back", systemImage: "chevron.left") }
                    .accessibilityLabel("Back in relationship history")
                    .help("Return to the previous relationship filter and results page.")
                    .disabled(!canOperate || !model.canGoBack)
                Button {
                    readerNotice = ""; model.goForward()
                } label: { Label("Forward", systemImage: "chevron.right") }
                    .accessibilityLabel("Forward in relationship history")
                    .help("Revisit the next relationship filter and results page.")
                    .disabled(!canOperate || !model.canGoForward)
                TextField("Exact project-relative path, such as src/lib.rs", text: $pathInput)
                    .textFieldStyle(.roundedBorder)
                    .onSubmit { selectTypedPath() }
                    .accessibilityLabel("Exact project-relative path for relationships")
                Button("Use path", action: selectTypedPath)
                    .disabled(!canOperate || pathInput.isEmpty)
                Button("All in capture") { readerNotice = ""; model.selectPath(nil) }
                    .disabled(!canOperate || model.selectedPath == nil)
            }
            HStack {
                Picker("Relationship direction", selection: Binding(get: { model.direction }, set: { value in
                    readerNotice = ""; model.filter(direction: value)
                })) {
                    ForEach(model.availableDirections) { direction in
                        Text(model.projection.directionLabel(direction)).tag(direction)
                            .disabled(direction != .all && model.selectedPath == nil)
                    }
                }.pickerStyle(.menu).frame(maxWidth: 400).disabled(!canOperate)
                Spacer()
                Text(model.selectedPath == nil ? "All retained \(model.projection.noun)" : "Exact selected file")
                    .font(.caption).foregroundStyle(.secondary)
            }
            if let path = model.selectedPath, String(bytes: path, encoding: .utf8) == nil {
                Text("The selected filename contains non-UTF-8 bytes. Its original bytes remain the filter; entering a new path replaces it.")
                    .font(.caption2).foregroundStyle(.secondary)
            }
        }
    }

    @ViewBuilder private var results: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let path = model.importPath, model.importPathIsCurrent {
                importPathPanel(path)
            } else if model.importPathPending {
                ProgressView(model.projection == .documentation ? "Finding a shortest captured document-link path…" : "Finding a shortest captured import path…")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if let page = model.page {
                if let path = page.path {
                    Text(verbatim: path.display).font(.caption.monospaced()).lineLimit(2).textSelection(.enabled)
                }
                if !page.building, page.projection == model.projection, page.direction == model.direction,
                   page.path?.bytes == model.selectedPath, let neighborhood = page.neighborhood {
                    DisclosureGroup("Direct neighborhood", isExpanded: $showsNeighborhood) {
                        AtlasProjectLinksMapView(neighborhood: neighborhood, projection: page.projection) { path in
                            guard canOperate, model.page?.id == page.id else { return }
                            readerNotice = ""; model.selectPath(path, direction: .all)
                        }
                        .disabled(!canOperate)
                        .padding(.top, 6)
                    }
                    .font(.caption.weight(.semibold))
                }
                if page.building || page.projection != model.projection || page.direction != model.direction || page.path?.bytes != model.selectedPath {
                    ContentUnavailableView("Preparing \(model.projection.noun)…", systemImage: "doc.text.magnifyingglass",
                        description: Text("The captured project inventory is being built. This file and direction filter will be applied when it is ready."))
                } else if page.links.isEmpty {
                    ContentUnavailableView("No retained \(page.projection.noun) in this scope",
                        systemImage: "doc.text.magnifyingglass", description: Text(page.graph != nil
                            ? "No matching captured edges in this retained projection. Omitted or unparsed sources can change reachability and cycle results."
                            : page.complete
                            ? (page.projection == .documentation ? "No parsed Markdown links match this file and direction." : "No import statements in the supported lexical inventory match this file and direction.")
                            : "Coverage is partial. Uncaptured, unsupported, or unparsed sources may contain additional relationships."))
                } else {
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 8) {
                            ForEach(page.links) { link in linkRow(link, page: page) }
                        }
                    }
                }
                HStack {
                    Button("Previous") {
                        readerNotice = ""; if let previousPageStart = model.previousPageStart { model.loadPage(start: previousPageStart) }
                    }
                        .disabled(!canOperate || model.previousPageStart == nil)
                    Spacer()
                    Text("\(page.start + UInt64(page.links.isEmpty ? 0 : 1))–\(page.start + UInt64(page.links.count)) of \(page.total)")
                        .font(.caption).foregroundStyle(.secondary)
                    Spacer()
                    Button("Next") { readerNotice = ""; if let next = page.next { model.loadPage(start: next) } }
                        .disabled(!canOperate || page.next == nil)
                }.controlSize(.small)
            } else {
                VStack(alignment: .leading, spacing: 12) {
                    Text(model.busy ? "Capturing project sources…" : (model.projection == .imports
                        ? "Follow imports through the captured project" : "Find the documentation behind a source file"))
                        .font(.headline)
                    Text(model.projection == .documentation
                        ? "Build documentation links, then choose Backlinks for a source path or Outgoing for a Markdown document."
                        : "Build import candidates, then inspect direct imports, transitive dependencies and dependents, or the selected file's import cycle. Read each exact statement before following its target.")
                    Text(model.projection == .documentation
                        ? "Capture admits up to 4,096 files, 1 MiB per file and 32 MiB total. Link extraction reads retained Markdown up to 256 KiB per document and keeps at most 4,096 links. Omitted documents remain visible in coverage."
                        : "Follow captured Rust, JavaScript/TypeScript, Python, C/C++, Go and Java import evidence. Go uses captured go.mod metadata; Java uses conventional source paths. Build constraints, classpaths and compiler bindings are not established. Up to 1 MiB of original bytes per source and 4,096 occurrences are admitted. Targets remain catalog candidates, without package loading or compiler resolution.")
                        .font(.caption).foregroundStyle(.secondary)
                    Text("Capture scope independently discovers the selected location before spending capture limits. File filters below only filter the accepted relationship inventory; all file types within the capture location remain eligible.")
                        .font(.caption).foregroundStyle(.secondary)
                }.padding(.top, 12).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            }
        }.padding(.trailing, 8)
    }

    private func linkRow(_ link: AtlasProjectLink, page: AtlasProjectLinksPage) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(verbatim: link.source.path.display).font(.caption.weight(.semibold)).lineLimit(2)
            Text(verbatim: link.destination.isEmpty ? "(empty destination)" : link.destination)
                .font(.callout).lineLimit(4).textSelection(.enabled)
            Text(link.label).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
            if link.projection == .imports {
                Text(link.evidenceLabel).font(.caption2).foregroundStyle(.secondary).textSelection(.enabled)
            }
            if let depth = link.graphDepth {
                Text("\(depth) \(page.projection == .documentation ? "link" : "import") steps \(page.direction == .dependents ? "to" : "from") the selected file")
                    .font(.caption2).foregroundStyle(.secondary)
            }
            if let path = link.targetPath {
                Text(verbatim: path.display).font(.caption.monospaced()).lineLimit(2).textSelection(.enabled)
            }
            HStack {
                Button(link.projection == .imports ? "Read import evidence" : "Read source document") { open(link, page: page, side: .evidence) }
                Button(link.projection == .imports ? "Read target candidate" : "Read captured target") { open(link, page: page, side: .target) }
                    .disabled(!link.canOpenTarget)
            }
            if page.direction.isGraph, link.canOpenTarget, model.canExplainImports {
                Button(page.projection == .documentation ? "Explain link chain" : "Explain dependency") { readerNotice = ""; model.explainDependency(link, from: page) }
                    .help(page.direction == .dependents
                        ? "Show the shortest captured relationship path from this source to the selected file."
                        : "Show the shortest captured relationship path from the selected file to this target.")
            }
            HStack {
                Button(link.projection == .imports ? "Imports from source" : "Links from source") {
                    readerNotice = ""; model.selectPath(link.source.path.bytes, direction: .outgoing)
                }
                if let path = link.targetPath {
                    Button(link.projection == .imports ? "Imported by" : "Backlinks to target") {
                        readerNotice = ""; model.selectPath(path.bytes, direction: .incoming)
                    }
                }
            }
            .font(.caption)
        }
        .controlSize(.small).disabled(!canOperate || page.building)
        .padding(10).frame(maxWidth: .infinity, alignment: .leading)
        .background(Color.secondary.opacity(0.06), in: RoundedRectangle(cornerRadius: 7))
    }

    @ViewBuilder private var readerPane: some View {
        if let capture = reader {
            VStack(alignment: .leading, spacing: 7) {
                HStack {
                    Button { readerNotice = ""; history.back() } label: { Label("Back", systemImage: "chevron.left") }
                        .disabled(!history.canBack || !canOperate)
                    Button { readerNotice = ""; history.forward() } label: { Label("Forward", systemImage: "chevron.right") }
                        .disabled(!history.canForward || !canOperate)
                    Text(verbatim: capture.path.display).font(.headline).lineLimit(2).textSelection(.enabled)
                    Spacer()
                    if openWorkspace != nil {
                        Button("Read in workspace") { readInWorkspace(capture) }
                            .disabled(!canOperate || !capture.canReadInWorkspace)
                            .help("Continue with this captured source and selection in the main reader's Source Back/Forward history.")
                    }
                    if model.hasPreparedSources && model.availableProjections.contains(.imports) {
                        Button("Follow selected import") {
                            guard let selection = model.importSelection(from: capture) else { return }
                            readerNotice = ""
                            history.follow {
                                try await model.openSelectedImport(id: selection.id, from: capture,
                                    readerTransport: .native, search: .native, outline: .native, document: .native)
                            }
                        }
                        .disabled(!canOperate || model.importSelection(from: capture) == nil)
                        .help("Build Imports, then select a module name or path in the captured source to open its catalog candidate.")
                    }
                    Button("Close reader") {
                        readerNotice = ""; history.close()
                        history.bind(root: presentation.root, accessIdentity: ObjectIdentifier(presentation))
                    }.disabled(workspaceTask != nil)
                }.controlSize(.small)
                Text(capture.evidenceLabel).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                HSplitView {
                    AtlasPagedSourceView(model: capture.reader, canPin: pins.canAdd, pin: { source in
                        pins.pin(source, root: pinGroup, label: capture.path.display)
                    }, canKeep: desk.canOperate, keep: keep,
                        openLocalLink: localNavigation(from: capture))
                    .id(capture.id)
                    .frame(minWidth: 380, maxWidth: .infinity, maxHeight: .infinity)
                    if !pins.entries.isEmpty || pins.busy {
                        AtlasPinnedReadersView(readers: pins).frame(minWidth: 330, idealWidth: 430)
                    }
                }
            }.padding(.leading, 8)
        } else if !pins.entries.isEmpty || pins.busy {
            AtlasPinnedReadersView(readers: pins)
        } else {
            ContentUnavailableView("Read the captured evidence", systemImage: "doc.text",
                description: Text("Open a source statement, document, or captured target. Pin one side to keep its evidence beside the next source."))
        }
    }

    private func selectTypedPath() {
        guard canOperate, !pathInput.isEmpty else { return }
        readerNotice = ""; model.selectPath(Array(pathInput.utf8))
    }

    private func importPathPanel(_ path: AtlasProjectImportPath) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text(path.projection == .documentation ? "Document-link explanation" : "Dependency explanation").font(.headline)
                Spacer()
                Button(path.projection == .documentation ? "Back to documentation links" : "Back to imports") { model.dismissImportPath() }.disabled(!canOperate)
            }
            Text(verbatim: path.source.path.display + " → " + path.target.path.display)
                .font(.caption.monospaced()).textSelection(.enabled)
            Text(path.summary).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
            if path.links.isEmpty {
                ContentUnavailableView(path.found ? "Same captured file · zero hops" : "No captured candidate path",
                    systemImage: "point.topleft.down.to.point.bottomright.curvepath",
                    description: Text(path.found
                        ? "A file reaches itself without following a relationship. Use Cycle to inspect cycle evidence."
                        : "The retained projection has no route between these endpoints. Omitted captures or unparsed sources can change that result."))
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 10) {
                        ForEach(Array(path.links.enumerated()), id: \.element.id) { position, link in
                            VStack(alignment: .leading, spacing: 6) {
                                Text("Hop \(path.start + UInt64(position) + 1) of \(path.hops ?? 0)").font(.caption.weight(.semibold))
                                Text(verbatim: link.source.path.display + " → " + (link.targetPath?.display ?? ""))
                                    .font(.caption.monospaced()).textSelection(.enabled)
                                Text(verbatim: link.destination).font(.callout).textSelection(.enabled)
                                Text(link.evidenceLabel).font(.caption2).foregroundStyle(.secondary)
                                HStack {
                                    Button(path.projection == .documentation ? "Read source document" : "Read import evidence") { openPathStep(link, path: path, side: .evidence) }
                                    Button(path.projection == .documentation ? "Read captured target" : "Read target candidate") { openPathStep(link, path: path, side: .target) }
                                }.disabled(!canOperate)
                            }.padding(10).frame(maxWidth: .infinity, alignment: .leading)
                                .background(Color.primary.opacity(0.035), in: RoundedRectangle(cornerRadius: 8))
                        }
                    }
                }
            }
            HStack {
                Button("Previous steps") { if let start = model.previousImportPathStart { model.loadImportPathPage(start: start) } }
                    .disabled(!canOperate || model.previousImportPathStart == nil)
                Spacer()
                Text("\(path.start + UInt64(path.links.isEmpty ? 0 : 1))–\(path.start + UInt64(path.links.count)) of \(path.hops ?? 0)")
                    .font(.caption).foregroundStyle(.secondary)
                Spacer()
                Button("Next steps") { if let next = path.next { model.loadImportPathPage(start: next) } }
                    .disabled(!canOperate || path.next == nil)
            }.controlSize(.small)
        }
    }

    private func openPathStep(_ link: AtlasProjectLink, path: AtlasProjectImportPath, side: AtlasProjectLinkSide) {
        guard canOperate else { return }
        readerNotice = ""
        history.follow {
            try await model.openImportPathStep(link, from: path, side: side,
                readerTransport: .native, search: .native, outline: .native, document: .native)
        }
    }

    private func open(_ link: AtlasProjectLink, page: AtlasProjectLinksPage, side: AtlasProjectLinkSide) {
        guard canOperate, !page.building else { return }
        readerNotice = ""
        history.follow {
            try await model.open(link, from: page, side: side,
                readerTransport: .native, search: .native, outline: .native, document: .native)
        }
    }

    private func localNavigation(from source: AtlasProjectLinkReaderCapture) -> AtlasDocumentPreviewModel.LocalNavigation? {
        guard canOperate, reader?.id == source.id, model.canFollowDocumentLinks(from: source) else { return nil }
        return { target in
            guard canOperate, reader?.id == source.id, model.canFollowDocumentLinks(from: source) else { return }
            readerNotice = ""
            history.follow {
                try await model.openDocumentLink(target, from: source,
                    readerTransport: .native, search: .native, outline: .native, document: .native)
            }
        }
    }

    private func keep(_ source: AtlasPagedReaderModel) {
        guard desk.canOperate, source.canKeep, let domain = desk.readerDomain,
              source.retainedRegistryDomain == domain else { return }
        desk.keep(reader: source)
        readerNotice = "Keeping the exact selection or current source window in the Reading Desk."
    }
    private func readInWorkspace(_ capture: AtlasProjectLinkReaderCapture) {
        guard canOperate, reader?.id == capture.id, capture.canReadInWorkspace,
              let deliver = openWorkspace else { return }
        readerNotice = "Opening the retained relationship source in the workspace…"
        // Freeze the rendered host callback before suspending; a replacement
        // project or root grant cannot lend its authority to this old action.
        workspaceTask = Task { @MainActor in
            defer { workspaceTask = nil }
            do {
                let copy = try await capture.forkForWorkspace()
                guard !Task.isCancelled, !model.closed, reader?.id == capture.id else {
                    copy.reader.close()
                    throw AtlasReaderError.canceled
                }
                deliver(copy)
            } catch {
                readerNotice = (error as? AtlasReaderError)?.message
                    ?? "The captured relationship source could not be opened in the workspace."
            }
        }
    }

    private func close() {
        workspaceTask?.cancel()
        history.close(); pins.closeAll(); presentation.close()
    }
}
