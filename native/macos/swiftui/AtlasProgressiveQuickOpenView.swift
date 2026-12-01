import SwiftUI

@MainActor struct AtlasProgressiveQuickOpenView: View {
    let root: String
    let project: UUID
    let accessLease: AnyObject?
    let desk: AtlasReadingDeskModel
    let canObserveCurrentProject: @MainActor () -> Bool
    let open: @MainActor (AtlasProgressiveFileCapture) -> Void
    @State private var model = AtlasProgressiveQuickOpenModel(transport: .native)
    @State private var observedReader: AtlasObservedReaderPresentation?
    @FocusState private var queryFocused: Bool
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Label("Quick Open", systemImage: "doc.text.magnifyingglass").font(.headline)
                Spacer()
                Button("Restart search") { model.submit() }.disabled(model.text.isEmpty)
                    .help("Start a fresh filename search in the selected scope")
                Button("Done") { model.close(); dismiss() }.keyboardShortcut(.cancelAction)
            }
            Text(verbatim: root).font(.caption).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
            if model.supportsScope {
                HStack {
                    Picker("Search in", selection: $model.area) {
                        ForEach(AtlasQuickOpenSearchArea.allCases, id: \.self) { Text($0.rawValue).tag($0) }
                    }.pickerStyle(.segmented).frame(width: 340)
                    if model.area == .folder {
                        TextField("Project-relative folder", text: $model.folder)
                            .textFieldStyle(.roundedBorder).accessibilityLabel("Folder to search within this project")
                    }
                }
            }
            HStack {
                TextField(model.area == .file ? "Exact project path, optionally with line and column…" : "Filename, path, or path:line:column…", text: $model.text)
                    .textFieldStyle(.roundedBorder).focused($queryFocused)
                    .accessibilityLabel("Filename or path to find in the project")
                    .onSubmit { if model.canOpen { activate() } else if !model.busy && !model.destination.invalidPosition { model.submit() } }
                    .onKeyPress(.downArrow) { model.move(backwards: false); return .handled }
                    .onKeyPress(.upArrow) { model.move(backwards: true); return .handled }
                Button("Find") { model.submit() }.disabled(model.text.isEmpty)
                if model.busy {
                    ProgressView().controlSize(.small).accessibilityLabel(model.opening ? "Capturing selected file" : "Finding project files")
                    Button(model.opening ? "Cancel opening" : "Stop", action: model.stop)
                }
            }
            if model.targetsExactFile {
                Text("Matching the exact project-relative path").font(.caption).foregroundStyle(.secondary)
            } else {
                HStack {
                    Picker("Match", selection: $model.mode) {
                        ForEach(AtlasFileFindMode.allCases, id: \.self) { Text($0.label).tag($0) }
                    }
                    .pickerStyle(.segmented).frame(width: 240)
                    Toggle("Match case", isOn: $model.matchCase).toggleStyle(.checkbox)
                        .help("When off, uses Unicode lowercase mapping")
                }
            }
            HStack {
                Toggle("Literal filename", isOn: $model.literalFilename).toggleStyle(.checkbox)
                    .help("Search the entire input as a filename, including colons and numbers")
                if model.destination.invalidPosition {
                    Text("Enter a positive line and column, or choose Literal filename.").font(.caption)
                } else if let position = model.destination.position {
                    Text("Open at line \(position.line), column \(position.column) · Unicode scalars").font(.caption)
                }
            }
            if model.supportsDiscoveryPolicy {
                Toggle("Include ignored files", isOn: Binding(
                    get: { model.discoveryPolicy.includesExcluded },
                    set: { model.discoveryPolicy = $0 ? .includeExcluded : .repositoryRules }))
                    .toggleStyle(.checkbox)
                    .help("Search filenames in ignored and generated directories as well. This starts a new filename search; the atlas and other search scopes are unchanged.")
            }
            if let report = model.report, model.isCurrent {
                List(selection: $model.selected) {
                    ForEach(report.rows) { row in
                        HStack(alignment: .firstTextBaseline, spacing: 10) {
                            Image(systemName: "doc.text").foregroundStyle(.secondary)
                            Text(verbatim: row.display).font(.system(size: 12, design: .monospaced))
                                .lineLimit(2).frame(maxWidth: .infinity, alignment: .leading)
                            Text(row.explanation).font(.caption).foregroundStyle(.secondary)
                        }
                        .contentShape(Rectangle())
                        .tag(report.selection(row.id))
                        .onTapGesture(count: 2) {
                            model.selected = report.selection(row.id)
                            activate()
                        }
                    }
                }
                .onSubmit(activate)
                .overlay {
                    if report.rows.isEmpty {
                        Text(report.more ? (model.busy ? "Searching more filenames…" : "No matches yet. Continue searching.")
                            : (report.complete ? "No matching filenames" : "No matches in the searched files; coverage is incomplete."))
                            .foregroundStyle(.secondary)
                    }
                }
                HStack {
                    Text("\(report.catalogued) filenames discovered · \(report.searched) searched")
                        .font(.caption).foregroundStyle(.secondary)
                    Spacer()
                    if report.more {
                        Button("Continue", action: model.continueSearch).disabled(!model.canContinue)
                            .help("Search another bounded group of files and update the retained best matches")
                        if !model.busy, !report.paused { Button("Stop", action: model.stop) }
                    }
                }
            } else {
                ContentUnavailableView(model.busy ? "Finding files…" : "Find a project file",
                    systemImage: "doc.text.magnifyingglass",
                    description: Text("Search continues until useful results appear. Continue explores further; changing the query starts a fresh search."))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            HStack(alignment: .bottom) {
                VStack(alignment: .leading, spacing: 4) {
                    Text(model.notice).textSelection(.enabled)
                    Text("Open file captures the current contents. Large files open in current on-disk ranges.")
                }
                .font(.caption).foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading)
                Button("Reload results", action: model.reload).disabled(!model.canReload)
                    .help("Recover the accepted result snapshot without advancing discovery")
                Button(model.destination.position == nil ? "Read current ranges" : "Read ranges at location", action: observeSelected)
                    .disabled(!model.canOpen || !canObserveCurrentProject())
                    .help("Open the selected current file in bounded ranges without requiring a complete source capture")
                Button("Open file", action: activate).disabled(!model.canOpen)
            }
        }
        .padding(16).frame(minWidth: 740, idealWidth: 860, minHeight: 480, idealHeight: 580)
        .onAppear { model.bind(root: root, accessLease: accessLease); queryFocused = true }
        .onDisappear { closeObservedReader(); model.close() }
        .onChange(of: project) { _, _ in closeObservedReader(); model.close(); dismiss() }
        .onChange(of: Array(root.utf8)) { _, _ in closeObservedReader(); model.close(); dismiss() }
        .onChange(of: accessLease.map(ObjectIdentifier.init)) { _, _ in
            closeObservedReader(); model.close(); dismiss()
        }
        .onChange(of: canObserveCurrentProject()) { _, allowed in
            if !allowed { closeObservedReader() }
        }
        .sheet(item: $observedReader) { presentation in
            AtlasObservedReaderView(presentation: presentation, desk: desk).id(presentation.id)
        }
    }
    private func activate() {
        model.openSelected(readerTransport: .native, search: .native, outline: .native, document: .native,
            openRanges: presentRanges, deliver: open)
    }
    private func observeSelected() {
        guard model.canOpen, let selected = model.selected, let row = model.report?.row(selected) else { return }
        _ = presentRanges(row, model.destination.position)
    }
    private func presentRanges(_ row: AtlasProgressiveFileRow, _ position: AtlasQuickOpenInput.Position?) -> Bool {
        guard canObserveCurrentProject(), model.root.utf8.elementsEqual(root.utf8),
              let input = try? AtlasObservedReaderInput(root: root, relativePath: row.rawPath) else { return false }
        // A current filename result and the host's current project grant
        // authorize a new observation, never an exact old content anchor.
        closeObservedReader()
        let source = AtlasObservedReaderSource(input: input, project: project, access: accessLease)
        let location = position.map { (line: $0.line, column: $0.column) }
        observedReader = AtlasObservedReaderPresentation(source: source, transport: .native, initialLocation: location)
        return true
    }
    private func closeObservedReader() { observedReader?.close(); observedReader = nil }
}
