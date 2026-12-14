import SwiftUI
import AppKit

/// A successful native open/save panel supplies selected-file access. Adopt it
/// once, and release it only after the writer or archive descriptor drains.
final class AtlasSavedFileAccess {
    let url: URL
    private let accessing: Bool
    init(selectedURL: URL) {
        url = selectedURL
        accessing = selectedURL.startAccessingSecurityScopedResource()
    }
    var nativePath: String? {
        guard url.isFileURL else { return nil }
        return url.withUnsafeFileSystemRepresentation { pointer in
            guard let pointer else { return nil }
            var bytes: [UInt8] = []
            for index in 0...16_384 {
                let byte = UInt8(bitPattern: pointer[index])
                if byte == 0 {
                    guard bytes.first == 47 else { return nil }
                    return String(bytes: bytes, encoding: .utf8)
                }
                guard index < 16_384 else { return nil }
                bytes.append(byte)
            }
            return nil
        }
    }
    deinit { if accessing { url.stopAccessingSecurityScopedResource() } }
}

/// One worker lease retains every explicitly selected supplemental archive
/// grant until the foreign export call drains, including cancellation/close.
private final class AtlasSavedTrailArchiveAccess {
    let files: [AtlasSavedFileAccess]
    init(_ files: [AtlasSavedFileAccess]) { self.files = files }
}

/// Prior inputs are held only for the entered refresh worker. The destination
/// has a separate lease retained for optional attachment after publication.
private final class AtlasSavedIndexRefreshAccess {
    let archive, index: AtlasSavedFileAccess
    init(archive: AtlasSavedFileAccess, index: AtlasSavedFileAccess) {
        self.archive = archive; self.index = index
    }
}

/// The panel grants exactly one chosen archive; the expected digest identifies
/// its required saved contents and never substitutes for the native grant.
@MainActor private func chooseSavedTrailArchive(for entry: AtlasSavedTrailEntry) -> AtlasSavedFileAccess? {
    let panel = NSOpenPanel()
    panel.title = "Open a saved archive for this trail item"
    panel.prompt = "Open source"
    panel.message = "Choose the saved FCB archive with digest \(entry.archiveDigest). Its exact captured source opens in an independent reader after validation, within a 256 MiB archive-read limit."
    panel.canChooseFiles = true; panel.canChooseDirectories = false; panel.allowsMultipleSelection = false
    guard panel.runModal() == .OK, let url = panel.url else { return nil }
    return AtlasSavedFileAccess(selectedURL: url)
}

/// A selected FCBS archive is a complete independent browsing entry point. The
/// list owns only bounded metadata pages; source reads happen through verified
/// empty-reader handoffs on the worker, never through displayed member names.
@MainActor struct AtlasSavedRepositoryView: View {
    @Bindable var model: AtlasSavedRepositoryModel
    @Bindable var desk: AtlasReadingDeskModel
    @Bindable var exporter: AtlasSnapshotExportModel
    var currentSource: @MainActor () -> AtlasSnapshotExportSource? = { nil }
    @Environment(\.dismiss) private var dismiss
    @State private var panelNotice = ""
    @State private var priorIndexPinInput = ""
    @State private var exportProfile: AtlasSnapshotExportProfile = .standard
    @State private var section: Section = .text
    private enum Section: String, CaseIterable, Identifiable {
        case text = "Search", links = "Documentation links", imports = "Imports", trail = "Reading trail"
        var id: String { rawValue }
    }
    @State private var readerCapture: AtlasSavedReaderCapture?
    @State private var trailEditDraft: AtlasSavedTrailEditDraft?
    @State private var readerTask: Task<Void, Never>?
    @State private var showsComparison = false
    @State private var pins = AtlasPinnedReaders<AtlasPagedReaderModel>(
        canFork: { $0.canPin }, fork: { try await $0.fork() }, retire: { $0.close() },
        failureMessage: { ($0 as? AtlasReaderError)?.message ?? "The saved capture could not be pinned." })

    var body: some View {
        VStack(spacing: 10) {
            header
            exportPane
            catalogPane
            if let info = model.info {
                HStack {
                    Text(info.path.display).lineLimit(1).truncationMode(.middle).textSelection(.enabled)
                    Spacer()
                    Text("\(info.identity.captured) / \(info.identity.members) members captured")
                    Text(info.identity.discoveryComplete ? "Discovery complete" : "Discovery incomplete")
                        .foregroundStyle(info.identity.discoveryComplete ? Color.secondary : Color.orange)
                }.font(.caption)
                HSplitView {
                    membersPane.frame(minWidth: 270, idealWidth: 320, maxWidth: 430)
                    VStack(alignment: .leading, spacing: 12) {
                        Picker("Saved repository activity", selection: $section) {
                            ForEach(Section.allCases) { Text($0.rawValue).tag($0) }
                        }.pickerStyle(.segmented).padding(.leading, 8)
                        if section == .text { searchPane }
                        else if section == .imports { importsPane }
                        else if section == .trail { trailPane }
                        else { relationshipsPane }
                    }.frame(minWidth: 620, maxWidth: .infinity, maxHeight: .infinity)
                        .onChange(of: section) { _, next in
                            if next == .imports, model.imports == nil { model.loadImports(direction: model.importDirection) }
                            if next == .links, model.relationships == nil { model.loadRelationships(direction: model.direction) }
                        }
                }
            } else {
                VStack(spacing: 14) {
                    Image(systemName: "archivebox").font(.system(size: 42)).foregroundStyle(.secondary)
                    Text("Save and read a repository").font(.title2.weight(.semibold))
                    Text("Choose an FCBS archive to search captured text, symbols, headings and identifier occurrences, read source and Markdown, and follow documentation links or source imports.")
                        .multilineTextAlignment(.center).frame(maxWidth: 540)
                    Button("Open saved repository…", action: chooseArchive).disabled(!model.canOperate)
                    Text("The archive is read only. Unavailable members remain visible, with their omission reason.")
                        .font(.caption).foregroundStyle(.secondary)
                }.frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            footer
        }
        .padding(16).frame(minWidth: 1020, idealWidth: 1320, minHeight: 660, idealHeight: 800)
        .sheet(item: $readerCapture) { capture in
            AtlasSavedReaderView(capture: capture, archive: model, desk: desk, pins: pins)
        }
        .sheet(isPresented: $showsComparison) { AtlasSnapshotComparisonView(desk: desk) }
        .sheet(item: $trailEditDraft) { draft in AtlasSavedTrailEditView(model: model, desk: desk, draft: draft) }
        .onDisappear {
            readerTask?.cancel(); readerCapture?.reader.close(); pins.closeAll()
            model.cancel(); exporter.cancel()
        }
    }

    private var header: some View {
        HStack {
            Label("Saved repository", systemImage: "archivebox").font(.title2.weight(.semibold))
            Spacer()
            Button("Open archive…", action: chooseArchive).disabled(!model.canOperate || readerTask != nil)
            Button("Close archive", action: model.closeArchive).disabled(!model.canOperate || model.info == nil)
            Button("Compare captures…") { showsComparison = true }.disabled(!model.canOperate || readerTask != nil)
            Button("Done") {
                readerTask?.cancel(); model.cancel(); exporter.cancel(); dismiss()
            }.keyboardShortcut(.cancelAction)
        }
    }
    private var catalogPane: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack {
                TextField("Trusted full FCBC catalog SHA-256", text: $model.catalogPinInput)
                    .font(.caption.monospaced()).textFieldStyle(.roundedBorder)
                    .accessibilityLabel("Trusted SHA-256 of the complete opening catalog")
                Button("Open archive with catalog…", action: chooseCatalogArchive)
                    .disabled(!model.canOperate || readerTask != nil || !AtlasSavedWire.digest(model.catalogPinInput))
                    .help("Choose an FCBS archive and its FCBC catalog, verified against a full catalog pin retained separately in trusted state")
                Button("Save opening catalog…", action: saveCatalog)
                    .disabled(!model.canWriteCatalog || readerTask != nil)
                    .help("Save source metadata from the fully validated held archive to a new FCBC file")
            }.controlSize(.small)
            if let info = model.info {
                if let opening = info.opening {
                    if opening.bodyVerified {
                        Text("Archive body verified on open · \(opening.archiveBytes) archive bytes read. A saved catalog can avoid that full scan on later opens.")
                            .font(.caption2).foregroundStyle(.secondary)
                    } else {
                        Text("Trusted catalog open · \(opening.catalogBytes) catalog bytes and \(opening.archiveBytes) archive boundary bytes read. The archive body was not rescanned; every selected member is digest-verified before use.")
                            .font(.caption2).foregroundStyle(.secondary)
                        Text("Open this archive normally to create a new opening catalog.")
                            .font(.caption2).foregroundStyle(.secondary)
                    }
                } else {
                    Text("This service did not report opening-verification details. Catalog creation requires a normal open with a service that verifies the archive body.")
                        .font(.caption2).foregroundStyle(.secondary)
                }
            } else {
                Text("Use a full catalog SHA-256 from a trusted save receipt, retained separately from the catalog. The chosen archive and catalog are checked together; catalog failure preserves the current browser.")
                    .font(.caption2).foregroundStyle(.secondary)
            }
            if let request = model.catalogWriteRequest {
                HStack {
                    Text("Catalog: \(String(reflecting: request.destination))").lineLimit(1).truncationMode(.middle)
                    Spacer()
                    if model.catalogWriteInProgress {
                        ProgressView().controlSize(.small)
                        Button("Cancel catalog save", action: model.cancel).disabled(model.catalogWriteCancellationRequested)
                    } else {
                        Button("Reload catalog receipt", action: model.reloadCatalogWriteReceipt).disabled(!model.canOperate)
                    }
                }.font(.caption).controlSize(.small)
                Text(model.catalogWriteNotice)
                    .font(.caption).foregroundStyle(model.catalogWriteOutcomeKnown ? Color.secondary : Color.orange)
                    .textSelection(.enabled)
                if let receipt = model.catalogWriteReceipt, receipt.openEligible, let digest = receipt.digest {
                    Text("Full catalog SHA-256: \(digest)").font(.caption2.monospaced()).textSelection(.enabled)
                    Text("\(receipt.bytesWritten) catalog bytes written. Retain this pin separately in trusted state; it authenticates the complete FCBC artifact.")
                        .font(.caption2).foregroundStyle(.secondary)
                }
            }
        }
    }
    private var exportPane: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Button { saveCurrentProject() } label: {
                    Label("Save current project…", systemImage: "square.and.arrow.down")
                }
                .disabled(exporter.busy || currentSource() == nil)
                .help("Capture current files under the project's read grant into a new source-containing FCBS archive")
                Picker("Capture limits", selection: $exportProfile) {
                    ForEach(AtlasSnapshotExportProfile.allCases) { Text($0.label).tag($0) }
                }.frame(maxWidth: 240).disabled(exporter.busy)
                if exporter.busy {
                    ProgressView().controlSize(.small)
                    Text(exporter.cancellationRequested ? "Waiting for save outcome…" : "Capturing and saving…")
                        .font(.caption)
                    Button("Cancel save", action: exporter.cancel).disabled(exporter.cancellationRequested)
                }
                Spacer()
                if exporter.canOpenSavedArchive {
                    Button("Open saved archive") {
                        panelNotice = ""
                        exporter.openSavedArchive { path, digest, access in
                            model.open(path: path, accessLease: access, expectedDigest: digest)
                        }
                    }.disabled(!model.canOperate || readerTask != nil)
                }
            }
            if let request = exporter.request {
                Text("Source: \(String(reflecting: request.root))")
                    .font(.caption).lineLimit(2).textSelection(.enabled)
                Text("Destination: \(String(reflecting: request.destination))")
                    .font(.caption).lineLimit(2).textSelection(.enabled)
            }
            Text(exporter.notice).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
            Text("Captures current on-disk observations using repository ignore rules: up to \(exportProfile.summary). Source and filenames are stored as plaintext. The archive may be partial; existing files are never overwritten.")
                .font(.caption2).foregroundStyle(.secondary)
            if currentSource() == nil {
                Text("Open a project to enable Save current project. Existing archives can be opened independently.")
                    .font(.caption2).foregroundStyle(.secondary)
            }
        }.padding(10).background(Color.secondary.opacity(0.08), in: RoundedRectangle(cornerRadius: 8))
    }
    private var footer: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack {
                if model.busy {
                    ProgressView().controlSize(.small)
                    Button("Cancel") { readerTask?.cancel(); model.cancel() }
                }
                Text(panelNotice.isEmpty ? model.notice : panelNotice)
                    .font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                Spacer()
            }
            Text(section == .text
                ? (model.searchMode == .regex ? "Regex searches verified decoded member text. Each result opens its complete original byte range from this archive."
                    : model.searchMode == .hexBytes
                    ? "Hex bytes searches exact original capture bytes, including NUL, malformed text and encoding markers. It does not decode, normalize or change case. Matches identify byte ranges; a decoded context page may adjust character boundaries."
                    : model.searchMode == .literal
                    ? "Match case compares literal text exactly. Turn it off to compare Unicode lowercase text; neither mode normalizes Unicode or interprets query syntax. Member names never open working-tree paths."
                    : (model.searchMode == .expression
                        ? "Match case applies to every expression term; turn it off for Unicode lowercase matching without normalization. Required/excluded terms apply across each complete captured member; results identify primary-term occurrences. Path and language filters keep their declared matching rules."
                        : "Structural results retain the shared extractor's evidence level and original source coordinates. All searches use this saved archive; member names never open working-tree paths."))
                : "Documentation evidence is the original captured document. Qualified Markdown headings and source-line fragments open their captured byte range; unresolved destinations show why. Member names never open working-tree paths.")
                .font(.caption2).foregroundStyle(.secondary)
        }.frame(maxWidth: .infinity, alignment: .leading)
    }
    private var membersPane: some View {
        VStack(alignment: .leading, spacing: 9) {
            Text("Saved members").font(.headline)
            HStack {
                TextField("Find filename or path", text: $model.pathInput).onSubmit { model.searchPaths() }
                Button("Find", action: model.searchPaths).disabled(!model.validPathInput)
            }.disabled(!model.canOperate)
            Picker("Filename matching", selection: $model.pathMode) {
                ForEach(AtlasSavedPathMode.allCases) { Text($0.label).tag($0) }
            }.pickerStyle(.segmented).disabled(!model.canOperate)
            HStack {
                Toggle("Match case", isOn: $model.pathCaseSensitive).toggleStyle(.checkbox)
                Spacer()
                Button("Reload names", action: model.reloadPaths)
            }.controlSize(.small).disabled(!model.canOperate)
            if let page = model.pathPage { pathResults(page) }
            else if let page = model.members {
                Text("Members \(page.start)..<\(page.start + UInt64(page.items.count)) · metadata only")
                    .font(.caption).foregroundStyle(.secondary)
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 4) {
                        ForEach(page.items) { member in memberRow(member, in: page) }
                    }
                }.frame(maxHeight: .infinity)
                HStack {
                    Button("Previous") { model.loadMembers(start: page.start >= 64 ? page.start - 64 : 0) }
                        .disabled(!model.canOperate || page.start == 0)
                    Spacer()
                    Button("Next") { if let next = page.next { model.loadMembers(start: next) } }
                        .disabled(!model.canOperate || page.next == nil)
                }.controlSize(.small)
                HStack {
                    TextField("Member ordinal", text: $model.memberOffsetInput)
                        .onSubmit { model.goToMemberPage() }
                    Button("Go", action: model.goToMemberPage)
                }.controlSize(.small).disabled(!model.canOperate)
            }
            Divider()
            if let member = model.selectedMember, let identity = model.info?.identity {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Selected member").font(.caption.weight(.semibold))
                    Text(member.path.display).font(.callout).lineLimit(3).textSelection(.enabled)
                    Text(member.captured
                        ? (member.observedBytes == 0 ? "Captured empty file" : "\(member.observedBytes) original bytes captured")
                        : "Source unavailable: \(member.reason ?? "UNKNOWN")")
                        .font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                    Button {
                        openMember(member, from: identity)
                    } label: { Label("Read captured member", systemImage: "doc.text") }
                    .disabled(!model.canOperate || !member.captured || readerTask != nil)
                    if !member.captured {
                        Text("Recorded size: \(member.observedBytes) bytes. This archive contains no readable source for the member.")
                            .font(.caption2).foregroundStyle(.secondary)
                    }
                }
            }
        }.padding(.trailing, 8)
    }
    private func pathResults(_ page: AtlasSavedPaths) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("Filename results").font(.caption.weight(.semibold))
                Spacer()
                Button("Clear") { model.pathInput = ""; model.clearPaths() }.disabled(!model.canOperate)
            }.controlSize(.small)
            Text(verbatim: "Query: " + (String(bytes: page.query, encoding: .utf8) ?? "native filename bytes"))
                .font(.caption).lineLimit(2).textSelection(.enabled)
            if !model.pathSearchIsCurrent {
                Text("Matching options changed. Find again to use results for this query.")
                    .font(.caption).foregroundStyle(.orange)
                if let query = String(bytes: page.query, encoding: .utf8) {
                    Button("Use accepted query") {
                        model.pathInput = query; model.pathMode = page.mode; model.pathCaseSensitive = page.caseSensitive
                    }.controlSize(.small).disabled(!model.canOperate)
                }
            }
            Text(page.complete ? "\(page.seen) matching names in the saved manifest · \(page.retained) retained"
                : "Partial filename results · \(page.filesExamined) of \(page.identity.members) members examined")
                .font(.caption).foregroundStyle(page.complete ? Color.secondary : Color.orange)
            if page.workLimited {
                HStack(alignment: .top) {
                    Text(page.canSearchMore ? "Search more to inspect additional candidates, or narrow the filename."
                        : "The filename search reached its limit. Narrow the query to inspect the remaining names.")
                        .font(.caption).foregroundStyle(.secondary)
                    if page.canSearchMore {
                        Button("Search more", action: model.searchMorePaths)
                            .disabled(!model.canOperate || !model.pathSearchIsCurrent)
                    }
                }.controlSize(.small)
            } else if page.truncated {
                Text("Showing the highest-ranked \(page.retained) names. Narrow the query to reach other matches.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            if page.hits.isEmpty {
                Text(page.complete ? "No matching saved filenames." : "No names retained in the examined portion of the manifest.")
                    .font(.callout).foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 6) {
                        ForEach(page.hits) { hit in pathHitRow(hit, from: page) }
                    }
                }.frame(maxHeight: .infinity)
            }
            HStack {
                Button("Previous names") { model.loadPaths(start: page.start >= 64 ? page.start - 64 : 0) }
                    .disabled(page.start == 0)
                Spacer()
                Text("\(page.start + UInt64(page.hits.count)) / \(page.retained)").font(.caption)
                Spacer()
                Button("Next names") { if let next = page.next { model.loadPaths(start: next) } }.disabled(page.next == nil)
            }.controlSize(.small).disabled(!model.canOperate || !model.pathSearchIsCurrent)
            Text("All recorded filenames participate, including unavailable source. Filename searches read metadata only.")
                .font(.caption2).foregroundStyle(.secondary)
            if !page.identity.discoveryComplete {
                Text("The archive was saved with incomplete project discovery. Names outside its manifest are unknown.")
                    .font(.caption2).foregroundStyle(.orange)
            }
        }
    }
    private func pathHitRow(_ hit: AtlasSavedPathHit, from page: AtlasSavedPaths) -> some View {
        HStack(alignment: .top, spacing: 6) {
            Button { model.selectPathHit(hit, from: page, forImports: section == .imports) } label: {
                HStack(alignment: .top, spacing: 6) {
                    Image(systemName: hit.member.captured ? "doc.text" : "doc.badge.ellipsis").foregroundStyle(.secondary)
                    VStack(alignment: .leading, spacing: 3) {
                        Text(verbatim: hit.member.path.display).lineLimit(3).truncationMode(.middle)
                        Text(hit.member.captured ? "\(hit.member.observedBytes) captured bytes" : "Unavailable · \(hit.member.reason ?? "UNKNOWN")")
                            .font(.caption2).foregroundStyle(.secondary)
                    }.frame(maxWidth: .infinity, alignment: .leading)
                    if model.selectedMember?.id == hit.member.id { Image(systemName: "checkmark.circle.fill").foregroundStyle(Color.accentColor) }
                }.contentShape(Rectangle())
            }.buttonStyle(.plain)
            Button("Read") { openPathHit(hit, from: page) }.controlSize(.small)
                .disabled(!hit.member.captured || readerTask != nil)
        }.padding(6).background(model.selectedMember?.id == hit.member.id ? Color.accentColor.opacity(0.09) : Color.clear)
            .clipShape(RoundedRectangle(cornerRadius: 6)).disabled(!model.canOperate || !model.pathSearchIsCurrent)
    }
    private func memberRow(_ member: AtlasSavedMember, in page: AtlasSavedMembers) -> some View {
        Button {
            panelNotice = ""; model.selectMember(member, from: page.identity, forImports: section == .imports)
        } label: {
            HStack(alignment: .top, spacing: 7) {
                Image(systemName: member.captured ? "doc.text" : "doc.badge.ellipsis")
                    .foregroundStyle(member.captured ? Color.primary : Color.secondary)
                VStack(alignment: .leading, spacing: 2) {
                    Text(member.path.display).lineLimit(2).truncationMode(.middle)
                    Text(member.captured ? "\(member.observedBytes) captured bytes" : "Unavailable · \(member.reason ?? "UNKNOWN")")
                        .font(.caption2).foregroundStyle(.secondary)
                }
                Spacer(minLength: 2)
                if model.selectedMember?.id == member.id {
                    Image(systemName: "checkmark.circle.fill").foregroundStyle(Color.accentColor)
                }
            }.frame(maxWidth: .infinity, alignment: .leading).padding(6)
                .background(model.selectedMember?.id == member.id ? Color.accentColor.opacity(0.09) : Color.clear)
                .clipShape(RoundedRectangle(cornerRadius: 6))
        }.buttonStyle(.plain).disabled(!model.canOperate)
        .accessibilityLabel("\(member.path.display), \(member.captured ? "captured" : "unavailable")")
    }
    private var trailPane: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("Reading trail").font(.headline)
                Spacer()
                Menu("Export source pack…") {
                    Button("Up to 64 KiB of selected source…") { exportTrail(selectedBytes: 64 * 1024) }
                    Button("Up to 1 MiB of selected source…") { exportTrail(selectedBytes: 1024 * 1024) }
                    Button("Up to 4 MiB of selected source…") { exportTrail(selectedBytes: 4 * 1024 * 1024) }
                    Divider()
                    Menu("Include other saved archives…") {
                        Button("Up to 64 KiB of selected source…") { exportTrail(selectedBytes: 64 * 1024, includeArchives: true) }
                        Button("Up to 1 MiB of selected source…") { exportTrail(selectedBytes: 1024 * 1024, includeArchives: true) }
                        Button("Up to 4 MiB of selected source…") { exportTrail(selectedBytes: 4 * 1024 * 1024, includeArchives: true) }
                    }.disabled(!model.canExportTrailWithArchives)
                }.disabled(!model.canExportTrail || readerTask != nil)
                Button("Open reading trail…", action: chooseTrail).disabled(!model.canOpenTrail || readerTask != nil)
                Button("Reload state", action: model.reloadTrail).disabled(!model.canOperate || readerTask != nil)
                Button("Close trail", action: model.detachTrail)
                    .disabled(!model.canOpenTrail || model.trailGeneration == nil || readerTask != nil)
            }.controlSize(.small)
            if let request = model.trailWriteRequest {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Last saved destination: \(String(reflecting: request.destination))")
                        .font(.caption).lineLimit(2).textSelection(.enabled)
                    Text(verbatim: model.trailWriteNotice).font(.caption)
                        .foregroundStyle(model.trailWriteOutcomeKnown ? Color.secondary : Color.orange).textSelection(.enabled)
                    Button("Reload write receipt", action: model.reloadTrailWriteReceipt)
                        .controlSize(.small).disabled(!model.canOperate)
                }
            }
            if !model.trailStateKnown {
                Text("The accepted attachment is unknown. These previously verified notes are read only until Reload state succeeds.")
                    .font(.caption).foregroundStyle(.orange).textSelection(.enabled)
            }
            if let request = model.trailExportRequest {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Source-pack destination: \(String(reflecting: request.destination))")
                        .font(.caption).lineLimit(2).textSelection(.enabled)
                    if !request.additionalArchives.isEmpty {
                        Text("Sources: opened archive and \(request.additionalArchives.count) explicitly selected saved archives.")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    Text(verbatim: model.trailExportNotice).font(.caption)
                        .foregroundStyle(model.trailExportOutcomeKnown ? Color.secondary : Color.orange).textSelection(.enabled)
                    if let digest = model.trailExportReceipt?.digest {
                        Text("Pack digest: \(digest)").font(.caption2.monospaced()).textSelection(.enabled)
                    }
                    Button("Reload export receipt", action: model.reloadTrailExportReceipt)
                        .controlSize(.small).disabled(!model.canOperate)
                }
            }
            if let request = model.trailEditRequest {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Edited trail destination: \(String(reflecting: request.destination))")
                        .font(.caption).lineLimit(2).textSelection(.enabled)
                    Text(verbatim: model.trailWriteNotice).font(.caption)
                        .foregroundStyle(model.trailWriteOutcomeKnown ? Color.secondary : Color.orange).textSelection(.enabled)
                    if let digest = model.trailEditReceipt?.digest {
                        Text("Trail digest: \(digest)").font(.caption2.monospaced()).textSelection(.enabled)
                    }
                    Button("Reload write receipt", action: model.reloadTrailWriteReceipt)
                        .controlSize(.small).disabled(!model.canOperate)
                }
            }
            if let request = model.trailContextWriteRequest {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Contextual trail destination: \(String(reflecting: request.destination))")
                        .font(.caption).lineLimit(2).textSelection(.enabled)
                    Text("\(request.selected.count) reviewed visits · \(request.addedReferenceBytes) reference bytes added")
                        .font(.caption2).foregroundStyle(.secondary)
                    Text(verbatim: model.trailWriteNotice).font(.caption)
                        .foregroundStyle(model.trailWriteOutcomeKnown ? Color.secondary : Color.orange).textSelection(.enabled)
                    if let digest = model.trailContextWriteReceipt?.digest {
                        Text("Trail digest: \(digest)").font(.caption2.monospaced()).textSelection(.enabled)
                    }
                    Button("Reload write receipt", action: model.reloadTrailWriteReceipt)
                        .controlSize(.small).disabled(!model.canOperate)
                }
            }
            if let page = model.trailPage {
                VStack(alignment: .leading, spacing: 3) {
                    HStack {
                        Text(verbatim: page.title.isEmpty ? "Untitled trail" : page.title).font(.title3.weight(.semibold))
                        Spacer()
                        Button("Rename trail…") { beginTrailEdit(.rename) }
                            .controlSize(.small).disabled(!model.canEditTrail || readerTask != nil)
                    }
                    Text(verbatim: page.path.display).font(.caption).lineLimit(2).textSelection(.enabled)
                    Text("\(page.total) ordered items · \(page.ready) ready in this archive · \(page.unavailable) unavailable here")
                        .font(.caption)
                    Text("Readiness checks saved manifest metadata. Opening an item verifies its exact captured source. All notes and repeated visits retain their saved order.")
                        .font(.caption).foregroundStyle(.secondary)
                    if let parent = page.parentDigest {
                        Text("Parent trail digest: \(parent)").font(.caption2.monospaced()).textSelection(.enabled)
                    }
                }
                HStack {
                    Button("Previous item") {
                        if let item = model.selectedTrailItem, item > 0 { model.selectTrailItem(item - 1) }
                    }.disabled(model.selectedTrailItem == nil || model.selectedTrailItem == 0)
                    Button("Next item") {
                        if let item = model.selectedTrailItem, item + 1 < page.total { model.selectTrailItem(item + 1) }
                    }.disabled(model.selectedTrailItem == nil || (model.selectedTrailItem ?? 0) + 1 >= page.total)
                    Spacer()
                    if let entry = model.selectedTrailEntry {
                        Button(entry.readiness == .otherArchive ? "Choose archive and open…" : "Open selected source") {
                            openTrail(entry, from: page)
                        }.disabled(entry.readiness == .otherArchive ? !model.canOpenTrailArchive(entry, from: page) : !entry.canOpen)
                    }
                }.controlSize(.small).disabled(!model.canOperate || !model.trailIsCurrent || readerTask != nil)
                if page.items.isEmpty {
                    Text("This trail contains no items.").foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    ScrollViewReader { scroll in
                        ScrollView {
                            LazyVStack(alignment: .leading, spacing: 8) {
                                ForEach(page.items) { entry in trailRow(entry, page: page).id(entry.id) }
                            }
                        }.onChange(of: model.selectedTrailItem) { _, item in
                            if let item { scroll.scrollTo(item, anchor: .center) }
                        }
                    }.frame(maxHeight: .infinity)
                }
                HStack {
                    Button("Previous page") { model.loadTrailPage(start: page.start >= 32 ? page.start - 32 : 0) }
                        .disabled(page.start == 0)
                    Text("Items \(page.start)..<\(page.start + UInt64(page.items.count)) of \(page.total)")
                        .font(.caption).foregroundStyle(.secondary)
                    Button("Next page") { if let next = page.next { model.loadTrailPage(start: next) } }
                        .disabled(page.next == nil)
                    Spacer()
                    Text("\(page.retainedBytes) retained trail bytes").font(.caption2).foregroundStyle(.secondary)
                }.controlSize(.small).disabled(!model.canOperate || !model.trailIsCurrent || readerTask != nil)
            } else {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Follow a saved sequence of exact source ranges and notes.").font(.title3)
                    Text("Choose an FCBT reading trail for the opened saved repository. Items for other archives, uncaptured members or changed sources stay visible with their notes. Select those archives explicitly to read their matching entries.")
                    Text("The trail contains references and rationale. Sources come from the opened archive or another saved archive you explicitly choose for an item.")
                        .font(.caption).foregroundStyle(.secondary)
                    Text("Open a captured source and choose Add to reading trail to create a new trail or append a reviewed range and rationale to the attached trail as a new file.")
                        .font(.caption).foregroundStyle(.secondary)
                }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            }
        }.padding(.leading, 8)
    }
    private func trailRow(_ entry: AtlasSavedTrailEntry, page: AtlasSavedTrailPage) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(alignment: .top) {
                Button { model.selectTrailItem(entry.id) } label: {
                    HStack(alignment: .top) {
                        Text("\(entry.id + 1).").monospacedDigit()
                        Text(verbatim: entry.path.display).multilineTextAlignment(.leading)
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }.buttonStyle(.plain).disabled(!model.canOperate || !model.trailIsCurrent || readerTask != nil)
                Menu("Edit visit") {
                    Button("Edit rationale…") { beginTrailEdit(.rationale, entry: entry) }
                    Button("Move visit…") { beginTrailEdit(.move, entry: entry) }
                    Button("Remove visit…") { beginTrailEdit(.remove, entry: entry) }
                }.disabled(!model.canEditTrail || readerTask != nil)
                .accessibilityLabel("Edit trail visit \(entry.id + 1)")
                Button(entry.readiness == .otherArchive ? "Choose archive and open…" : "Open source") { openTrail(entry, from: page) }
                    .disabled(readerTask != nil || (entry.readiness == .otherArchive
                        ? !model.canOpenTrailArchive(entry, from: page) : !entry.canOpen || !model.canOperate || !model.trailIsCurrent))
            }
            Text(entry.range.label).font(.caption.monospaced()).textSelection(.enabled)
            Text(entry.readiness.label).font(.caption.weight(.medium))
                .foregroundStyle(entry.canOpen ? Color.secondary : Color.orange)
            if !entry.rationale.isEmpty { Text(verbatim: entry.rationale).font(.callout).textSelection(.enabled) }
            if entry.readiness == .otherArchive {
                Text("Archive digest: \(entry.archiveDigest)").font(.caption2.monospaced()).textSelection(.enabled)
            }
        }.controlSize(.small).padding(10).frame(maxWidth: .infinity, alignment: .leading)
        .background(model.selectedTrailItem == entry.id ? Color.accentColor.opacity(0.12) : Color.primary.opacity(0.035))
        .clipShape(RoundedRectangle(cornerRadius: 7))
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Trail item \(entry.id + 1), \(entry.path.display), \(entry.readiness.label)")
    }

    private func beginTrailEdit(_ kind: AtlasSavedTrailEditKind, entry: AtlasSavedTrailEntry? = nil) {
        do { trailEditDraft = try model.trailEditDraft(kind: kind, entry: entry); panelNotice = "" }
        catch { panelNotice = "The attached trail changed or is busy. Reload it before editing this visit." }
    }

    private var searchPane: some View {
        VStack(alignment: .leading, spacing: 10) {
            Picker("Saved search mode", selection: $model.searchMode) {
                ForEach(AtlasSavedSearchMode.allCases) { mode in Text(mode.label).tag(mode) }
            }.pickerStyle(.segmented).disabled(!model.canOperate).padding(.leading, 8)
            savedSearchScopeControl
            if model.searchMode.structure == nil { indexPane }
            if model.searchMode == .literal || model.searchMode == .hexBytes { literalSearchPane }
            else if model.searchMode == .regex { regexSearchPane }
            else if model.searchMode == .expression { expressionSearchPane }
            else { structureSearchPane }
        }
    }
    private var regexSearchPane: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                TextField("Regex pattern", text: $model.searchInput)
                    .textFieldStyle(.roundedBorder)
                    .onSubmit { if model.validSearchInput { model.search() } }
                Button("Search") { panelNotice = ""; model.search() }
                    .disabled(!model.canSearch || !model.validSearchInput)
                Button("Clear") { panelNotice = ""; model.clearSearch() }
                    .disabled(!model.canOperate || (model.regexPage == nil && model.searchInput.isEmpty))
            }
            AtlasSavedRegexResultsView(archive: model, available: true, navigating: readerTask != nil) { hit, page in
                launchReader {
                    try await model.openRegexHit(hit, from: page, readerTransport: .native,
                        search: .native, outline: .native, document: .native)
                }
            }
        }.padding(.leading, 8)
    }

    private var savedSearchScopeControl: some View {
        Menu {
            Button("Whole archive") { model.structureScope = .archive }
            if let member = model.selectedMember {
                Button("Selected file") { model.structureScope = .member(member.path.bytes) }
                if let slash = member.path.bytes.lastIndex(of: 47) {
                    Button("Selected file’s folder") { model.structureScope = .directory(Array(member.path.bytes[..<slash])) }
                }
            }
        } label: { Label(model.structureScope.label, systemImage: "scope").lineLimit(1) }
            .disabled(!model.canOperate).accessibilityLabel("Search scope, " + model.structureScope.label)
            .help("Choose a member in Files to search that exact file or its folder. This scope applies to every search mode.")
            .padding(.leading, 8)
    }
    private var literalSearchPane: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                TextField(model.searchMode == .hexBytes ? "Hex byte pairs, for example 00 ff 61" : "Literal text in selected saved scope", text: $model.searchInput)
                    .textFieldStyle(.roundedBorder)
                    .onSubmit { panelNotice = ""; model.search() }
                    .accessibilityLabel(model.searchMode == .hexBytes
                        ? "Original byte search as hexadecimal in the selected saved scope" : "Literal search in the selected saved scope")
                Button { panelNotice = ""; model.search() } label: { Label("Search", systemImage: "magnifyingglass") }
                    .disabled(!model.canSearch || !model.validSearchInput)
                Button("Clear") { panelNotice = ""; model.clearSearch() }
                    .disabled(!model.canOperate || (model.searchPage == nil && model.searchInput.isEmpty))
            }
            HStack {
                if model.searchMode != .hexBytes {
                    Toggle("Match case", isOn: $model.searchCaseSensitive)
                        .toggleStyle(.checkbox).disabled(!model.canOperate)
                        .help("Turn off to compare Unicode lowercase text. This does not use full case folding or Unicode normalization.")
                }
                Toggle("Count all matches", isOn: $model.countAllMatches)
                    .toggleStyle(.checkbox).disabled(!model.canOperate)
                Text("Up to 4,096 matches per window")
                    .font(.caption).foregroundStyle(.secondary)
                Spacer()
                Button("Reload results") { panelNotice = ""; model.reloadSearchResults() }
                    .controlSize(.small).disabled(!model.canOperate)
            }
            if !model.searchInput.isEmpty && !model.validSearchInput {
                Text(model.searchMode == .hexBytes
                    ? "Enter 1–1024 bytes as hexadecimal pairs. Spaces, tabs and line breaks may separate complete pairs."
                    : "The literal must contain 1–1024 UTF-8 bytes and no NUL character.")
                    .font(.caption).foregroundStyle(.orange)
            }
            if let page = model.searchPage {
                VStack(alignment: .leading, spacing: 5) {
                    Text(page.isRaw ? "Accepted byte query (hex)" : "Accepted text query")
                        .font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                    Text(page.needle).font(.body.monospaced()).lineLimit(3).textSelection(.enabled)
                    Text(page.matchingDescription).font(.caption).foregroundStyle(.secondary)
                    if !model.searchIsCurrent {
                        HStack {
                            Text("The draft differs from these results. Submit it or restore the accepted query before opening a match.")
                                .font(.caption).foregroundStyle(.orange)
                            Spacer()
                            Button("Use accepted query") {
                                model.searchInput = page.needle; model.countAllMatches = page.counting.all
                                model.searchMode = page.searchMode
                                if !page.isRaw { model.searchCaseSensitive = page.caseSensitive }
                                model.structureScope = page.scope.scope; panelNotice = ""
                            }
                                .controlSize(.small).disabled(!model.canOperate)
                        }
                    }
                }
                searchCoverage(page)
                Divider()
                if page.hits.isEmpty {
                    VStack(alignment: .leading, spacing: 8) {
                        Text(page.isRaw ? "No retained byte matches." : "No retained text matches.").font(.headline)
                        Text(page.window.offset > 0 ? "This window retained no later matches. Use Earlier or First to return to previous results; partial coverage can leave later matches unknown."
                            : page.seen > 0 ? "Matches were counted without retaining rows. Search again with a positive retained-match limit to open them."
                            : page.complete ? "The accepted query has no matches in the complete selected saved scope."
                            : "Coverage is partial. An empty result cannot establish that the query is absent from the repository.")
                            .foregroundStyle(.secondary)
                    }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).padding(.top, 10)
                } else {
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 8) {
                            ForEach(page.hits) { hit in searchHitRow(hit, in: page) }
                        }
                    }.id("saved-query:\(page.identity.owner):\(page.generation)").frame(maxHeight: .infinity)
                }
                HStack {
                    Button("Previous page") {
                        model.loadSearchResults(start: page.start >= 64 ? page.start - 64 : 0, from: page)
                    }.disabled(!model.canOperate || !model.searchIsCurrent || page.start == 0)
                    Spacer()
                    Text("\(page.start)..<\(page.start + UInt64(page.hits.count)) of \(page.retained) retained")
                        .font(.caption).foregroundStyle(.secondary)
                    Spacer()
                    Button("Next page") {
                        if let next = page.next { model.loadSearchResults(start: next, from: page) }
                    }.disabled(!model.canOperate || !model.searchIsCurrent || page.next == nil)
                }.controlSize(.small)
                resultWindowControls(page.window, retained: page.retained,
                    enabled: model.canSearch && model.searchIsCurrent && page.counting.maximum > 0) {
                    model.loadSearchWindow(offset: $0, from: page)
                }
            } else {
                VStack(alignment: .leading, spacing: 10) {
                    Text(model.busy ? "Waiting for saved archive work…" : model.searchMode == .hexBytes
                        ? "Find original bytes across your saved repository." : "Find text across your saved repository.")
                        .font(.headline)
                    Text(model.searchMode == .hexBytes
                        ? "Enter hexadecimal pairs such as 00 ff 61. Search compares those bytes exactly, including binary content, malformed text, BOMs and partial encoded characters."
                        : "Enter an identifier, message or phrase and choose Search. Results name exact captured byte ranges, including supported UTF-16 source.")
                    Text(model.searchMode == .hexBytes
                        ? "Open a result to inspect captured context and copy or keep its exact original bytes. Byte matches do not establish a decoded text selection."
                        : "Search reads saved source on a worker. Unavailable files, unsupported decoding and a retained-match limit are reported explicitly.")
                        .font(.caption).foregroundStyle(.secondary)
                }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).padding(.top, 12)
            }
        }.padding(.leading, 8)
    }
    private var indexPane: some View {
        DisclosureGroup("Saved search index") {
            VStack(alignment: .leading, spacing: 6) {
                indexBuildPane
                Divider()
                if !model.indexStateKnown {
                    Text("Index acceptance is unconfirmed. Reload status before changing the index or starting a new literal, byte or expression search.")
                        .font(.caption).foregroundStyle(.orange)
                }
                if let index = model.index {
                    Text("\(index.indexed) indexed members · \(index.uncovered) uncovered · \(index.unavailable) unavailable")
                        .font(.caption.weight(.semibold))
                    if let path = model.indexPath {
                        Text(path).font(.caption).lineLimit(2).truncationMode(.middle).textSelection(.enabled)
                    }
                    Text("Last checked: \(index.pageBytes) posting bytes read · \(index.pageLoads) page loads · \(index.cacheHits) cache hits · 64 KiB page cache")
                        .font(.caption2).foregroundStyle(.secondary)
                    Text("Trusted page-manifest SHA-256: \(index.pin)")
                        .font(.caption2.monospaced()).textSelection(.enabled)
                } else if model.indexStateKnown {
                    Text("No index attached. Literal, byte and expression searches scan captured source directly.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                TextField("Trusted page-manifest SHA-256 from the index build receipt", text: $model.indexPinInput)
                    .textFieldStyle(.roundedBorder).font(.caption.monospaced())
                    .disabled(!model.canChangeIndex)
                    .accessibilityLabel("Trusted index page-manifest SHA-256 from its build receipt")
                HStack {
                    Button("Choose FCBD index…", action: chooseIndex)
                        .disabled(!model.canChangeIndex || !AtlasSavedWire.digest(model.indexPinInput) || readerTask != nil)
                    Button("Detach index") { panelNotice = ""; model.detachIndex() }
                        .disabled(!model.canChangeIndex || model.index == nil)
                    Spacer()
                    Button("Reload index status") { panelNotice = ""; model.reloadIndex() }
                        .disabled(!model.canOperate)
                }.controlSize(.small)
                Text("Use the digest from a trusted index build receipt, not a whole-file checksum. Posting pages are checked when read; source verification and direct scans cover candidates, uncovered members and short needles. Hex bytes uses exact original-byte postings. Unicode lowercase searches use compatible ASCII case-variant postings with source fallback. Expressions use a necessary positive term to narrow candidates; required and excluded terms are verified across the same captured member.")
                    .font(.caption2).foregroundStyle(.secondary)
            }.padding(.top, 5)
        }.font(.callout)
    }
    private var indexBuildPane: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Button("Build and save index…", action: buildIndex)
                    .disabled(!model.canBuildIndex || readerTask != nil)
                    .help("Build bounded postings from this opened archive and create a new FCBD file")
                if model.indexBuildInProgress {
                    ProgressView().controlSize(.small)
                    Text(model.indexBuildCancellationRequested ? "Waiting for write outcome…" : "Building index…")
                        .font(.caption)
                }
                Spacer()
                if model.canAttachBuiltIndex {
                    Button("Attach built index") { panelNotice = ""; model.attachBuiltIndex() }
                        .disabled(readerTask != nil)
                }
                if model.indexBuildRequest != nil {
                    Button("Reload write receipt") { panelNotice = ""; model.reloadIndexBuildReceipt() }
                        .disabled(!model.canOperate)
                }
            }.controlSize(.small)
            HStack {
                TextField("Trusted SHA-256 from the prior index receipt", text: $priorIndexPinInput)
                    .font(.caption.monospaced()).textFieldStyle(.roundedBorder)
                    .accessibilityLabel("Prior index trusted page-manifest SHA-256")
                Button("Refresh from prior index…", action: refreshIndex)
                    .disabled(!model.canBuildIndex || readerTask != nil || !AtlasSavedWire.digest(priorIndexPinInput))
                    .help("Choose the prior archive and its index, reuse verified unchanged members, and save a new index for this archive")
            }.controlSize(.small)
            Text("Refresh verifies the entire prior archive and index before reuse. It can reuse unchanged members even after a move; changed or incompatible members are rebuilt within the limits.")
                .font(.caption2).foregroundStyle(.secondary)
            if model.info?.indexBuildStateKnown == false {
                Text("This saved-repository service does not expose index publication. Existing trusted indexes can still be attached below.")
                    .font(.caption2).foregroundStyle(.secondary)
            }
            Text("Creates an unencrypted source-derived search file. Up to 256 KiB per member, 64 MiB of captured source and 2,097,152 posting pairs are admitted. Uncovered members keep exact source scanning.")
                .font(.caption2).foregroundStyle(.secondary)
            if let request = model.indexBuildRequest {
                Text("Destination: \(String(reflecting: request.destination))")
                    .font(.caption).lineLimit(2).textSelection(.enabled)
                Text(model.indexBuildNotice)
                    .font(.caption).foregroundStyle(model.indexBuildOutcomeKnown ? Color.secondary : Color.orange)
                    .textSelection(.enabled)
            }
            if let receipt = model.indexBuildReceipt {
                if let refresh = receipt.refresh, let reuse = refresh.reuse {
                    Text("\(reuse.files) reused · \(reuse.rebuiltFiles) rebuilt · \(reuse.sourceBytes) source bytes reused · \(reuse.loadedSourceBytes) new source bytes loaded")
                        .font(.caption2).foregroundStyle(.secondary)
                    if let archiveBytes = refresh.archiveValidationBytes, let pageBytes = refresh.verifiedPageBytes {
                        Text("Prior input verification read \(archiveBytes) archive bytes and \(pageBytes) posting-page bytes.")
                            .font(.caption2).foregroundStyle(.secondary)
                    }
                }
                if let coverage = receipt.coverage {
                    Text("\(coverage.indexed) indexed · \(coverage.uncovered) uncovered · \(coverage.unavailable) unavailable · \(receipt.bytesWritten) bytes written")
                        .font(.caption2).foregroundStyle(.secondary)
                    if !receipt.identity.discoveryComplete {
                        Text("Project discovery was incomplete when this archive was saved. The index describes its recorded manifest.")
                            .font(.caption2).foregroundStyle(.orange)
                    }
                }
                if receipt.attachEligible, let pin = receipt.pin {
                    Text("Build receipt SHA-256: \(pin)").font(.caption2.monospaced()).textSelection(.enabled)
                    Text("Keep this page-manifest pin with the index to attach it in a later session. Attach verifies the selected file against the pin and this archive.")
                        .font(.caption2).foregroundStyle(.secondary)
                }
            }
        }
    }
    private var expressionSearchPane: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                TextField("\"exact phrase\" required -excluded path:src/ lang:rust", text: $model.searchInput)
                    .textFieldStyle(.roundedBorder)
                    .onSubmit { panelNotice = ""; model.search() }
                    .accessibilityLabel("Expression search with required terms, exclusions, path and language filters")
                Button { panelNotice = ""; model.search() } label: { Label("Search archive", systemImage: "magnifyingglass") }
                    .disabled(!model.canSearch || !model.validSearchInput)
                Button("Clear") { panelNotice = ""; model.clearSearch() }
                    .disabled(!model.canOperate || (model.expressionPage == nil && model.searchInput.isEmpty))
            }
            Text("The first positive term names matches. Other terms must appear in the same captured member; -terms must be absent. Quote phrases and paths containing spaces. Use path:, -path:, lang: or -lang: to filter members.")
                .font(.caption).foregroundStyle(.secondary)
            HStack {
                Toggle("Match case", isOn: $model.searchCaseSensitive)
                    .toggleStyle(.checkbox).disabled(!model.canOperate)
                Toggle("Count all matches", isOn: $model.countAllMatches)
                    .toggleStyle(.checkbox).disabled(!model.canOperate)
                Text("64 terms and filters maximum · 4,096 rows per window · 64 MiB matching-work budget")
                    .font(.caption2).foregroundStyle(.secondary)
                Spacer()
                Button("Reload results") { panelNotice = ""; model.reloadSearchResults() }
                    .controlSize(.small).disabled(!model.canOperate)
            }
            if !model.searchInput.isEmpty && !model.validSearchInput {
                Text("The expression must contain 1–1024 UTF-8 bytes and no NUL character.")
                    .font(.caption).foregroundStyle(.orange)
            }
            if let page = model.expressionPage {
                VStack(alignment: .leading, spacing: 5) {
                    Text("Accepted expression").font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                    Text(page.expression).font(.body.monospaced()).lineLimit(3).textSelection(.enabled)
                    Text(page.matchingDescription).font(.caption).foregroundStyle(.secondary)
                    Text("Primary occurrence: \(page.primaryNeedle) · \(page.required) required · \(page.excluded) excluded terms")
                        .font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                    if !model.expressionIsCurrent {
                        HStack {
                            Text("The draft differs from these results. Submit it or restore the accepted expression before opening a match.")
                                .font(.caption).foregroundStyle(.orange)
                            Spacer()
                            Button("Use accepted expression") {
                                model.searchInput = page.expression; model.countAllMatches = page.counting.all
                                model.searchCaseSensitive = page.caseSensitive; model.structureScope = page.scope.scope; panelNotice = ""
                            }
                                .controlSize(.small).disabled(!model.canOperate)
                        }
                    }
                }
                expressionCoverage(page)
                Divider()
                if page.hits.isEmpty {
                    VStack(alignment: .leading, spacing: 8) {
                        Text("No retained expression matches.").font(.headline)
                        Text(page.window.offset > 0 ? "This window retained no later primary matches. Use Earlier or First to return; partial coverage can leave later matches unknown."
                            : page.seen > 0 ? "Matches were counted without retaining rows. Search again with a positive retained-match limit to open them."
                            : page.complete ? "The accepted expression has no matches in the complete captured scope."
                            : "Coverage is partial. An empty result does not establish that the expression has no matches.")
                            .foregroundStyle(.secondary)
                    }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).padding(.top, 10)
                } else {
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 8) {
                            ForEach(page.hits) { hit in
                                HStack(alignment: .top, spacing: 10) {
                                    VStack(alignment: .leading, spacing: 4) {
                                        Text(hit.path.display).font(.callout.weight(.semibold)).lineLimit(2).textSelection(.enabled)
                                        Text("Occurrence \(page.window.skipped + hit.id) · original bytes \(hit.start)..<\(hit.end)")
                                            .font(.caption).foregroundStyle(.secondary)
                                    }
                                    Spacer()
                                    Button("Read match") { openExpressionHit(hit, from: page) }
                                        .disabled(!model.canOperate || !model.expressionIsCurrent || readerTask != nil)
                                }.padding(10).frame(maxWidth: .infinity, alignment: .leading)
                                    .background(Color.primary.opacity(0.035)).clipShape(RoundedRectangle(cornerRadius: 7))
                            }
                        }
                    }.id("saved-expression:\(page.identity.owner):\(page.generation)").frame(maxHeight: .infinity)
                }
                HStack {
                    Button("Previous page") {
                        model.loadExpressionResults(start: page.start >= 64 ? page.start - 64 : 0, from: page)
                    }.disabled(!model.canOperate || !model.expressionIsCurrent || page.start == 0)
                    Spacer()
                    Text("\(page.start)..<\(page.start + UInt64(page.hits.count)) of \(page.retained) retained")
                        .font(.caption).foregroundStyle(.secondary)
                    Spacer()
                    Button("Next page") {
                        if let next = page.next { model.loadExpressionResults(start: next, from: page) }
                    }.disabled(!model.canOperate || !model.expressionIsCurrent || page.next == nil)
                }.controlSize(.small)
                resultWindowControls(page.window, retained: page.retained,
                    enabled: model.canSearch && model.expressionIsCurrent && page.counting.maximum > 0) {
                    model.loadExpressionWindow(offset: $0, from: page)
                }
            } else {
                VStack(alignment: .leading, spacing: 10) {
                    Text(model.busy ? "Waiting for saved archive work…" : "Combine source terms with member filters.").font(.headline)
                    Text("Example: \"pub fn\" Result -unsafe path:src/ lang:rust").font(.callout.monospaced()).textSelection(.enabled)
                    Text("Finds each ‘pub fn’ occurrence in Rust members under src/ that also contain ‘Result’ and do not contain ‘unsafe’. Literal mode treats the entire input as one exact phrase.")
                        .font(.caption).foregroundStyle(.secondary)
                }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).padding(.top, 12)
            }
        }.padding(.leading, 8)
    }
    private var structureSearchPane: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                TextField(model.searchMode == .headings ? "Heading title in captured Markdown" : "Name in captured source",
                    text: $model.searchInput)
                    .textFieldStyle(.roundedBorder).onSubmit { panelNotice = ""; model.search() }
                    .accessibilityLabel("\(model.searchMode.label) search in the selected saved scope")
                Button { panelNotice = ""; model.search() } label: { Label("Search archive", systemImage: "magnifyingglass") }
                    .disabled(!model.canOperate || !model.validSearchInput)
                Button("Clear") { panelNotice = ""; model.clearSearch() }
                    .disabled(!model.canOperate || (model.structurePage == nil && model.searchInput.isEmpty))
            }
            HStack {
                if model.searchMode.supportsNameMatching {
                    Picker("Name matching", selection: $model.searchNameMode) {
                        ForEach(AtlasSearchNameMode.allCases) { Text($0.label).tag($0) }
                    }.frame(maxWidth: 270).disabled(!model.canOperate)
                } else { Text("One whole identifier token").font(.caption) }
                Toggle("Match case", isOn: $model.searchCaseSensitive).toggleStyle(.checkbox)
                    .disabled(!model.canOperate)
                    .help("When off, compare Unicode lowercase names while preserving original spelling and byte ranges.")
                Toggle("Count all matches", isOn: $model.countAllMatches).toggleStyle(.checkbox)
                    .disabled(!model.canOperate)
                    .help("Continue counting after the retained result window fills, within the source limits.")
                Spacer()
                Button("Reload results") { panelNotice = ""; model.reloadSearchResults() }
                    .controlSize(.small).disabled(!model.canOperate)
            }
            Text(structureExplanation).font(.caption).foregroundStyle(.secondary)
            if !model.searchInput.isEmpty && !model.validSearchInput {
                Text("Enter 1–1024 UTF-8 bytes without NUL. Occurrences require one identifier token.")
                    .font(.caption).foregroundStyle(.orange)
            }
            if let page = model.structurePage {
                VStack(alignment: .leading, spacing: 5) {
                    Text("Accepted \(page.mode.label.lowercased()) query · \(page.nameMode.label.lowercased()) · \(page.policy.caseSensitive ? "match case" : "ignore case")")
                        .font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                    Text(page.needle).font(.body.monospaced()).lineLimit(3).textSelection(.enabled)
                    if !model.structureIsCurrent {
                        HStack {
                            Text("The draft query or search options differ from these results. Submit it or restore the accepted query to open a result.")
                                .font(.caption).foregroundStyle(.orange)
                            Spacer()
                            Button("Use accepted query") {
                                model.searchMode = page.mode; model.searchNameMode = page.nameMode
                                model.structureScope = page.policy.scope
                                model.searchCaseSensitive = page.policy.caseSensitive
                                model.countAllMatches = page.policy.countAllMatches
                                model.searchInput = page.needle; panelNotice = ""
                            }.controlSize(.small).disabled(!model.canOperate)
                        }
                    }
                }
                structureCoverage(page)
                Divider()
                if page.hits.isEmpty {
                    VStack(alignment: .leading, spacing: 8) {
                        Text("No retained \(page.mode.structure?.resultLabel ?? "results").").font(.headline)
                        Text(page.window.offset > 0 ? "No results were retained after this window's skipped prefix. Use Earlier or First; partial extraction can leave later results unknown."
                            : page.complete ? "The accepted extractor found no matching results at its stated evidence level."
                            : "Coverage is partial. Empty results do not establish that the name is absent from the repository.")
                            .foregroundStyle(.secondary)
                    }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).padding(.top, 10)
                } else {
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 8) {
                            ForEach(page.hits) { item in
                                HStack(alignment: .top, spacing: 10) {
                                    VStack(alignment: .leading, spacing: 4) {
                                        Text(item.structure.displayName).font(.callout.monospaced().weight(.semibold))
                                            .lineLimit(2).textSelection(.enabled)
                                        Text(item.hit.path.display).font(.caption).lineLimit(2).textSelection(.enabled)
                                        Text(item.structure.label).font(.caption).foregroundStyle(.secondary)
                                        Text("Original bytes \(item.hit.start)..<\(item.hit.end)")
                                            .font(.caption2).foregroundStyle(.secondary)
                                    }
                                    Spacer()
                                    Button("Read source") { openStructureHit(item, from: page) }
                                        .disabled(!model.canOperate || !model.structureIsCurrent || readerTask != nil)
                                }.padding(10).frame(maxWidth: .infinity, alignment: .leading)
                                    .background(Color.primary.opacity(0.035)).clipShape(RoundedRectangle(cornerRadius: 7))
                            }
                        }
                    }.id("saved-structure:\(page.identity.owner):\(page.generation)").frame(maxHeight: .infinity)
                }
                HStack {
                    Button("Previous page") { model.loadStructureResults(start: page.start >= 64 ? page.start - 64 : 0, from: page) }
                        .disabled(!model.canOperate || !model.structureIsCurrent || page.start == 0)
                    Spacer()
                    Text("\(page.start)..<\(page.start + UInt64(page.hits.count)) of \(page.retained) retained")
                        .font(.caption).foregroundStyle(.secondary)
                    Spacer()
                    Button("Next page") { if let next = page.next { model.loadStructureResults(start: next, from: page) } }
                        .disabled(!model.canOperate || !model.structureIsCurrent || page.next == nil)
                }.controlSize(.small)
                resultWindowControls(page.window, retained: page.retained,
                    enabled: model.canOperate && model.structureIsCurrent) {
                    model.loadStructureWindow(offset: $0, from: page)
                }
            } else {
                VStack(alignment: .leading, spacing: 10) {
                    Text(model.busy ? "Waiting for saved archive work…" : "Navigate the structure of your saved repository.").font(.headline)
                    Text("Search symbols, Markdown heading titles or whole identifier tokens. Open a result to read its verified captured source; that reader remains available after the archive closes.")
                    Text("Each window retains up to 4,096 results within 64 MiB of source reads. Symbols admit 1 MiB per file, headings 512 KiB and occurrences 32 MiB. Coverage counts show omitted and unsupported files.")
                        .font(.caption).foregroundStyle(.secondary)
                }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).padding(.top, 12)
            }
        }.padding(.leading, 8)
    }
    private var structureExplanation: String {
        switch model.searchMode {
        case .symbols:
            return "Heuristic declarations from Rust, Python, JavaScript, TypeScript, Go, C/C++ and Swift. Qualified names use the shared outline engine; results do not claim compiler resolution."
        case .headings:
            return "Markdown titles and duplicate-aware slugs come from FrankenMarkdown. Only qualified original source ranges can open a result."
        case .occurrences:
            return "Whole-token text occurrences include comments and string literals. Turn Match case off for Unicode lowercase comparison; original source spelling and byte ranges are preserved. These are spelling matches; they do not establish a semantic reference or call graph."
        case .literal, .hexBytes, .expression, .regex: return ""
        }
    }
    private func resultWindowControls(_ window: AtlasSavedResultWindow, retained: UInt64,
        enabled: Bool, select: @escaping (UInt64) -> Void) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Button("First matches") { select(0) }
                    .disabled(!enabled || window.offset == 0)
                Button("Earlier matches") { if let earlier = window.earlier { select(earlier) } }
                    .disabled(!enabled || window.earlier == nil)
                    .help("Repeat the accepted search up to 4,096 qualified matches earlier.")
                Spacer()
                Button("Later matches") { if let next = window.next { select(next) } }
                    .disabled(!enabled || window.next == nil || window.next == window.offset)
                    .help("Search the saved archive again and retain the next bounded window of qualified matches.")
            }.controlSize(.small)
            Text(window.summary(retained: retained)).font(.caption).foregroundStyle(.secondary)
            if window.offset > 0 || window.hasMore {
                Text("Each window repeats the accepted search with the same source limits. Existing readers remain available.")
                    .font(.caption2).foregroundStyle(.secondary)
            }
        }
    }
    private func structureCoverage(_ page: AtlasSavedStructurePage) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Label(page.complete ? "Complete extraction processing" : "Partial extraction coverage",
                systemImage: page.complete ? "checkmark.circle" : "exclamationmark.circle")
                .font(.caption.weight(.semibold)).foregroundStyle(page.complete ? Color.secondary : Color.orange)
            Text("\(page.matchesSeenExact ? "" : "At least ")\(page.seen) matches · \(page.retained) retained")
                .font(.caption)
            Text(page.policy.scope.label).font(.caption).textSelection(.enabled)
            Text("\(page.visited) / \(page.scopeMembers) members visited · \(page.searched) extracted")
                .font(.caption)
            Text("Unavailable: \(page.unavailable) · Unsupported language or decoding: \(page.unsupported) · Source size limit: \(page.sourceLimited)")
                .font(.caption).foregroundStyle(.secondary)
            Text("Extractor limits: \(page.extractionLimited) · Metadata omitted: \(page.metadataOmitted) · \(page.sourceBytes) / \(page.sourceLimit) source bytes read")
                .font(.caption).foregroundStyle(.secondary)
            if page.state == "work-limit" {
                Text("The aggregate source budget stopped extraction. Earlier results remain valid; later members were not examined.")
                    .font(.caption).foregroundStyle(.orange)
            } else if page.state == "truncated" {
                Text("Extraction stopped at the result limit. Enable Count all matches to continue counting.")
                    .font(.caption).foregroundStyle(.orange)
            }
            if !page.identity.discoveryComplete {
                Text("Archive discovery was incomplete. Files outside its manifest have no search coverage.")
                    .font(.caption).foregroundStyle(.orange)
            }
        }
    }
    private func expressionCoverage(_ page: AtlasSavedExpressionPage) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Label(page.complete ? "Complete expression coverage" : "Partial expression coverage",
                systemImage: page.complete ? "checkmark.circle" : "exclamationmark.circle")
                .font(.caption.weight(.semibold)).foregroundStyle(page.complete ? Color.secondary : Color.orange)
            Text(page.counting.summary(seen: page.seen, retained: page.retained, skipped: page.window.skipped))
                .font(.caption)
            Text(page.scope.scope.label).font(.caption.weight(.semibold))
            Text("\(page.scope.members) recorded scope members · \(page.scopeFiles) eligible · \(page.filteredFiles) filtered by path/language")
                .font(.caption)
            Text("Unavailable: \(page.unavailable) · Unsupported decoding: \(page.unsupported) · Predicate rejections: \(page.predicateRejections)")
                .font(.caption).foregroundStyle(.secondary)
            Text("\(page.sourceBytes) source bytes read · \(page.scannedBytes) / \(page.scanLimit) matching bytes processed")
                .font(.caption).foregroundStyle(.secondary)
            if let generation = page.index.generation {
                Text("Query used index generation \(generation): \(page.index.eliminatedFiles) eligible members eliminated · \(page.index.candidates) posting candidates · \(page.index.fallbackFiles) direct-scan fallbacks")
                    .font(.caption2).foregroundStyle(.secondary)
                Text("\(page.index.postingEntriesVisited) postings visited. Required and excluded terms were verified across each admitted captured member.")
                    .font(.caption2).foregroundStyle(.secondary)
            } else {
                Text("This expression scanned captured source without an index.").font(.caption2).foregroundStyle(.secondary)
            }
            if page.state == "work-limit" {
                Text("The matching-work budget was exhausted. Earlier matches remain valid; more may exist. Narrow path or language filters and search again.")
                    .font(.caption).foregroundStyle(.orange)
            } else if page.window.hasMore && !page.counting.all {
                Text("At least \(page.seen) matches were seen. The retained-match limit stopped the search.")
                    .font(.caption).foregroundStyle(.orange)
            }
            if !page.identity.discoveryComplete {
                Text("Archive discovery was incomplete; files outside the saved manifest remain unknown.")
                    .font(.caption).foregroundStyle(.orange)
            }
        }.textSelection(.enabled)
    }
    private func searchCoverage(_ page: AtlasSavedSearchPage) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Label(page.isRaw ? (page.complete ? "Complete byte-search coverage" : "Partial byte-search coverage")
                    : (page.complete ? "Complete text-search coverage" : "Partial text-search coverage"),
                    systemImage: page.complete ? "checkmark.circle" : "exclamationmark.circle")
                    .foregroundStyle(page.complete ? Color.secondary : Color.orange)
                Spacer()
                Text("Query generation \(page.generation)").foregroundStyle(.secondary)
            }.font(.caption.weight(.semibold))
            Text(page.counting.summary(seen: page.seen, retained: page.retained, skipped: page.window.skipped))
                .font(.caption)
            Text(page.scope.scope.label + " · \(page.scope.captured) captured / \(page.scope.members) recorded members")
                .font(.caption)
            Text(page.isRaw ? "Unavailable members: \(page.unavailable) · \(page.sourceBytes) original source bytes read"
                : "Unavailable members: \(page.unavailable) · Unsupported decoding: \(page.unsupported) · \(page.sourceBytes) source bytes read")
                .font(.caption).foregroundStyle(.secondary)
            if let generation = page.indexGeneration {
                Text("Query used index generation \(generation): \(page.indexEliminatedFiles) members eliminated · \(page.fallbackFiles) direct-scan fallbacks · \(page.postingEntriesVisited) postings visited")
                    .font(.caption2).foregroundStyle(.secondary)
            } else {
                Text("This query scanned saved source without an index.").font(.caption2).foregroundStyle(.secondary)
            }
            if page.window.hasMore && !page.counting.all {
                Text("The retained-match limit stopped the search. More matches may exist, and the seen count is a lower bound.")
                    .font(.caption).foregroundStyle(.orange)
            }
            if !page.identity.discoveryComplete {
                Text("Archive discovery was incomplete; files outside the saved manifest remain unknown.")
                    .font(.caption).foregroundStyle(.orange)
            }
        }.textSelection(.enabled)
    }
    private func searchHitRow(_ hit: AtlasSavedHit, in page: AtlasSavedSearchPage) -> some View {
        HStack(alignment: .top, spacing: 10) {
            VStack(alignment: .leading, spacing: 4) {
                Text(hit.path.display).font(.callout.weight(.semibold)).lineLimit(2).textSelection(.enabled)
                Text("Occurrence \(page.window.skipped + hit.id) · original bytes \(hit.start)..<\(hit.end) · \(hit.end - hit.start) source bytes")
                    .font(.caption).foregroundStyle(.secondary)
            }
            Spacer()
            Button("Read match") { openHit(hit, from: page) }
                .disabled(!model.canOperate || !model.searchIsCurrent || readerTask != nil)
        }.padding(10).frame(maxWidth: .infinity, alignment: .leading)
        .background(Color.primary.opacity(0.035)).clipShape(RoundedRectangle(cornerRadius: 7))
    }
    private var importsPane: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("Source imports").font(.headline)
                Spacer()
                Button(model.importGeneration == nil ? "Build imports" : "Rebuild imports") {
                    panelNotice = ""; model.prepareImports()
                }
                Button("Reload", action: model.reloadImports)
                Button("Clear", action: model.clearImports).disabled(model.importGeneration == nil)
            }.disabled(!model.canOperate)
            Picker("Import direction", selection: Binding(get: { model.importDirection }, set: { model.loadImports(direction: $0) })) {
                ForEach(AtlasSavedImportDirection.allCases) { direction in
                    Text(direction.label).tag(direction).disabled(direction != .all && model.selectedMember == nil)
                }
            }.pickerStyle(.menu).disabled(!model.canOperate || model.importGeneration == nil)
            if model.importDirection != .all, let member = model.selectedMember {
                Text("\(model.importDirection.selectionLabel) \(member.path.display)")
                    .font(.caption).lineLimit(2).textSelection(.enabled)
            }
            Text("Source imports in Rust, JavaScript/TypeScript/JSX/TSX, Python, C/C++, Go and Java. Captured go.mod metadata can identify a representative local Go package file; Java uses conventional source paths. Targets remain saved-manifest candidates; compiler binding, classpaths and build constraints are not established.")
                .font(.caption).foregroundStyle(.secondary)
            if let path = model.importPath, model.importPathIsCurrent {
                importPathPanel(path)
            } else if model.importPathPending {
                ProgressView("Finding a shortest saved import path…").frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if let page = model.imports, model.importsAreCurrent {
                importCoverage(page)
                Divider()
                if page.links.isEmpty {
                    Text(page.graph != nil ? "No matching captured candidate edges in this retained projection."
                        : page.complete ? "No matching lexical imports in the parsed saved members."
                        : "No matching retained imports. Partial coverage cannot establish that this member has no imports or incoming dependencies.")
                        .foregroundStyle(.secondary).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                } else {
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 10) {
                            ForEach(page.links) { link in importRow(link, in: page) }
                        }
                    }.frame(maxHeight: .infinity)
                }
                HStack {
                    Button("Previous imports") { model.loadImports(direction: page.direction, start: page.start >= 64 ? page.start - 64 : 0) }
                        .disabled(!model.canOperate || page.start == 0)
                    Spacer()
                    Text("\(page.start)..<\(page.start + UInt64(page.links.count)) of \(page.matching)").font(.caption)
                    Spacer()
                    Button("Next imports") { if let next = page.next { model.loadImports(direction: page.direction, start: next) } }
                        .disabled(!model.canOperate || page.next == nil)
                }.controlSize(.small)
            } else {
                VStack(alignment: .leading, spacing: 10) {
                    Text(model.busy ? "Preparing saved import metadata…" : "Build imports to inspect source dependencies.").font(.headline)
                    Text("Select a saved member to inspect direct imports, transitive dependencies and dependents, or its import cycle. Read the exact statement or open a captured target without a working-tree checkout.")
                    Text("Each build admits up to 4,096 statements and 32 MiB of source, with a 1 MiB original-byte limit per source member. Unavailable, unsupported and limited sources remain visible in coverage.")
                        .font(.caption).foregroundStyle(.secondary)
                }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).padding(.top, 12)
            }
        }.padding(.leading, 8)
    }
    private func importCoverage(_ page: AtlasSavedImports, showGraph: Bool = true) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(page.complete ? "Lexical coverage complete within the saved manifest" : "Partial lexical import coverage")
                .font(.caption.weight(.semibold)).foregroundStyle(page.complete ? Color.secondary : Color.orange)
            Text("\(page.scanned) / \(page.sources) eligible members parsed · \(page.retained) imports retained · \(page.sourceBytes) source bytes read")
                .font(.caption)
            if showGraph, let graph = page.graph {
                Text("\(graph.reachable) reachable captured files · \(graph.edges) distinct candidate edges in inventory · \(graph.omitted) omitted import occurrences")
                    .font(.caption)
                Text("Traversal follows retained captured target candidates. Omitted or unparsed imports can change dependency and cycle results.")
                    .font(.caption).foregroundStyle(.secondary)
                if page.direction == .cycle {
                    Text(graph.hasCycle ? "The selected file belongs to this captured candidate cycle."
                        : "No cycle containing the selected file was found in this captured candidate projection.")
                        .font(.caption).foregroundStyle(.secondary)
                }
            }
            if !page.complete {
                Text("Unavailable: \(page.unavailable) · Unsupported: \(page.unsupported) · Source limit: \(page.sourceLimited) · Diagnostics: \(page.diagnostics)")
                    .font(.caption).foregroundStyle(.secondary)
                if page.truncated { Text("Import retention was truncated; additional relationships may be omitted.").font(.caption).foregroundStyle(.orange) }
                if !page.identity.discoveryComplete { Text("Archive discovery was incomplete; files outside its manifest are unknown.").font(.caption).foregroundStyle(.orange) }
            }
        }.textSelection(.enabled)
    }
    private func importRow(_ link: AtlasSavedImport, in page: AtlasSavedImports) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(verbatim: link.sourcePath.display).font(.caption.weight(.semibold)).lineLimit(2)
            Text(verbatim: link.destination.debugDescription).font(.callout).lineLimit(4).textSelection(.enabled)
            Text("\(link.label) · original bytes \(link.evidence.start)..<\(link.evidence.end)").font(.caption).foregroundStyle(.secondary)
            if let depth = link.graphDepth {
                Text("\(depth) import steps \(page.direction == .dependents ? "to" : "from") the selected file")
                    .font(.caption).foregroundStyle(.secondary)
            }
            Text(verbatim: link.resolutionLabel).font(.caption).foregroundStyle(.secondary)
            if let target = link.targetPath { Text(verbatim: target.display).font(.caption).lineLimit(2).textSelection(.enabled) }
            if page.direction.isGraph, link.canOpenTarget {
                Button("Explain dependency") { panelNotice = ""; model.explainDependency(link, from: page) }
                    .disabled(!model.canOperate || readerTask != nil)
            }
            HStack {
                Text(verbatim: link.resolutionBasis).font(.caption2).foregroundStyle(.secondary)
                Spacer()
                Button("Read statement") { openImport(link, from: page, side: .evidence) }
                Button("Open target candidate") { openImport(link, from: page, side: .target) }.disabled(!link.canOpenTarget)
            }.controlSize(.small).disabled(!model.canOperate || readerTask != nil)
        }.padding(10).frame(maxWidth: .infinity, alignment: .leading)
            .background(Color.primary.opacity(0.035)).clipShape(RoundedRectangle(cornerRadius: 7))
    }
    private var relationshipsPane: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("Documentation links").font(.headline)
                Spacer()
                Button(model.relationshipGeneration == nil ? "Build links and backlinks" : "Rebuild links") {
                    panelNotice = ""; model.prepareRelationships()
                }.disabled(!model.canOperate)
                Button("Reload links") { panelNotice = ""; model.reloadRelationships() }
                    .disabled(!model.canOperate)
            }
            Picker("Link direction", selection: Binding(get: { model.direction }, set: { next in
                panelNotice = ""; model.loadRelationships(direction: next)
            })) {
                ForEach(AtlasSavedDirection.allCases) { direction in
                    Text(direction.label).tag(direction)
                        .disabled((direction != .all && model.selectedMember == nil)
                            || (direction.isGraph && (!model.documentationGraphAvailable || model.selectedMember?.captured != true)))
                }
            }.pickerStyle(.segmented).disabled(!model.canOperate || model.relationshipGeneration == nil)
            if model.direction != .all, let member = model.selectedMember {
                Text("\(model.direction.selectionLabel) \(member.path.display)")
                    .font(.caption).lineLimit(2).textSelection(.enabled)
            }
            if let path = model.documentationPath, model.documentationPathIsCurrent {
                documentationPathPanel(path)
            } else if model.documentationPathPending {
                ProgressView("Finding a captured documentation path…").frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if let page = model.relationships {
                coverage(page)
                Divider()
                if page.links.isEmpty {
                    VStack(alignment: .leading, spacing: 8) {
                        Text("No matching retained links.").font(.headline)
                        Text(page.direction.isGraph
                            ? "No matching captured links occur in this projection. Unavailable destinations and unparsed documents can contain additional routes."
                            : (page.complete
                                ? "No matching destinations were found in the Markdown documents parsed from this saved manifest."
                                : "Coverage is partial. An empty result cannot establish that a member has no links or backlinks."))
                            .font(.callout).foregroundStyle(.secondary)
                    }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).padding(.top, 10)
                } else {
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 10) {
                            ForEach(page.links) { link in linkRow(link, in: page) }
                        }
                    }.frame(maxHeight: .infinity)
                }
                HStack {
                    Button("Previous links") {
                        if let previous = model.previousRelationshipStart { model.loadRelationships(direction: page.direction, start: previous) }
                    }.disabled(!model.canOperate || model.previousRelationshipStart == nil)
                    Spacer()
                    Text("\(page.start)..<\(page.start + UInt64(page.links.count)) of \(page.matching)")
                        .font(.caption).foregroundStyle(.secondary)
                    Spacer()
                    Button("Next links") {
                        if let next = page.next { model.loadRelationships(direction: page.direction, start: next) }
                    }.disabled(!model.canOperate || page.next == nil)
                }.controlSize(.small)
            } else {
                VStack(alignment: .leading, spacing: 10) {
                    Text(model.busy ? "Preparing saved relationship metadata…" : "Build documentation links to follow this saved repository.")
                        .font(.headline)
                    Text("The build reads captured Markdown and resolves exact saved member names. Select a member to view outgoing links and backlinks, or a captured member to follow linked descendants, link ancestors and cycles.")
                    Text("Each build admits up to 4,096 links and 32 MiB of Markdown source, with a 256 KiB limit per document. Omitted and unavailable documents are reported.")
                        .font(.caption).foregroundStyle(.secondary)
                }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).padding(.top, 12)
            }
        }.padding(.leading, 8)
    }
    private func coverage(_ page: AtlasSavedRelationships, showGraph: Bool = true) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Label(page.complete ? "Complete for the parsed saved manifest" : "Partial documentation coverage",
                    systemImage: page.complete ? "checkmark.circle" : "exclamationmark.circle")
                    .foregroundStyle(page.complete ? Color.secondary : Color.orange)
                Spacer()
                Text("Generation \(page.generation)").foregroundStyle(.secondary)
            }.font(.caption.weight(.semibold))
            Text("\(page.scanned) / \(page.markdown) Markdown members parsed · \(page.retained) links retained · \(page.sourceBytes) source bytes read")
                .font(.caption)
            if !page.complete {
                Text("Unavailable: \(page.unavailable) · Unsupported: \(page.unsupported) · Source limit: \(page.sourceLimited) · Parser diagnostics: \(page.diagnostics)")
                    .font(.caption).foregroundStyle(.secondary)
                if page.truncated {
                    Text("Link retention was truncated (\(page.seen) links seen). Additional links may be omitted.")
                        .font(.caption).foregroundStyle(.orange)
                }
                if !page.identity.discoveryComplete {
                    Text("Archive discovery was incomplete; files outside its saved manifest are unknown.")
                        .font(.caption).foregroundStyle(.orange)
                }
            }
            if showGraph, let graph = page.graph {
                Text("\(graph.reachable) other captured files · \(graph.edges) distinct captured edges · \(graph.omitted) retained links without captured destinations")
                    .font(.caption)
                Text(graph.hasCycle ? "The selected file belongs to a captured documentation cycle."
                    : "No captured documentation cycle contains the selected file.")
                    .font(.caption).foregroundStyle(.secondary)
                Text("Markdown navigation only. Source-code imports are shown separately; omitted or unparsed documentation may change reachability.")
                    .font(.caption).foregroundStyle(.secondary)
            }
        }.textSelection(.enabled)
    }
    private func linkRow(_ link: AtlasSavedLink, in page: AtlasSavedRelationships) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(link.sourcePath.display).font(.caption.weight(.semibold)).lineLimit(2)
            Text(link.destination.isEmpty ? "(empty link destination)" : link.destination)
                .font(.callout).lineLimit(4).textSelection(.enabled)
            HStack(alignment: .top) {
                Text(resolutionLabel(link)).font(.caption).foregroundStyle(.secondary)
                if let target = link.targetPath {
                    Text(target.display).font(.caption).lineLimit(2).textSelection(.enabled)
                }
            }
            if link.fragmentResolution != .none {
                Text(link.targetNavigationDescription)
                    .font(.caption).foregroundStyle(.secondary)
            }
            if let depth = link.graphDepth {
                Text("Source document depth: \(depth) \(depth == 1 ? "hop" : "hops") \(page.direction == .dependents ? "to" : "from") the selected file")
                    .font(.caption2).foregroundStyle(.secondary)
            }
            HStack {
                Text("Captured document evidence").font(.caption2).foregroundStyle(.secondary)
                Spacer()
                if page.direction.isGraph {
                    Button("Explain path") { model.explainDocumentationLink(link, from: page) }
                        .disabled(!model.relationshipsAreCurrent || !link.canOpenTarget)
                }
                Button("Read source document") { openLink(link, from: page, side: .evidence) }
                Button(link.targetActionLabel) { openLink(link, from: page, side: .target) }
                    .disabled(!link.canOpenTarget)
            }.controlSize(.small).disabled(!model.canOperate || readerTask != nil)
        }.padding(10).frame(maxWidth: .infinity, alignment: .leading)
        .background(Color.primary.opacity(0.035)).clipShape(RoundedRectangle(cornerRadius: 7))
    }
    private func resolutionLabel(_ link: AtlasSavedLink) -> String {
        switch link.resolution {
        case "captured": return "Captured target"
        case "unavailable": return "Target recorded without source bytes"
        case "missing": return "Target absent from the saved manifest"
        case "external": return "External destination retained as text"
        default: return "Unresolved destination"
        }
    }

    private func saveCurrentProject() {
        guard !exporter.busy, let source = currentSource() else { return }
        let profile = exportProfile
        let panel = NSSavePanel()
        panel.title = "Save the current project as an FCBS archive"
        panel.prompt = "Save archive"
        panel.nameFieldStringValue = "Repository.fcbs"
        panel.message = "Captures current files from \(String(reflecting: source.root)), including plaintext source and filenames. Repository ignore rules are respected. \(profile.label) limits: \(profile.summary). Omitted or unavailable files remain explicit; discovery may be incomplete. Choose a new filename."
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let url = panel.url else { return }
        let access = AtlasSavedFileAccess(selectedURL: url)
        guard currentSource()?.identity == source.identity else {
            panelNotice = "The project or its read grant changed while choosing a destination. Review the current project and choose Save again. No export was started."
            return
        }
        guard let path = access.nativePath else {
            panelNotice = "The selected destination cannot be represented exactly by the native save interface. No export was started."
            return
        }
        panelNotice = ""
        exporter.save(source: source, destination: path, destinationAccess: access, limits: profile.limits)
    }
    private func chooseArchive() {
        guard model.canOperate, readerTask == nil else { return }
        let panel = NSOpenPanel()
        panel.title = "Open an FCBS saved repository"
        panel.message = "Read captured members and documentation links from the selected archive. Saved member names never grant access to working-tree files."
        panel.canChooseFiles = true; panel.canChooseDirectories = false; panel.allowsMultipleSelection = false
        guard panel.runModal() == .OK, let url = panel.url else { return }
        let access = AtlasSavedFileAccess(selectedURL: url)
        guard let path = access.nativePath else {
            panelNotice = "The selected archive filename cannot be represented exactly by the native open interface."; return
        }
        panelNotice = ""; model.open(path: path, accessLease: access)
    }
    private func chooseCatalogArchive() {
        guard model.canOperate, readerTask == nil, AtlasSavedWire.digest(model.catalogPinInput) else { return }
        let pin = model.catalogPinInput, previous = model.info?.identity
        func stillCurrent() -> Bool {
            guard model.canOperate, readerTask == nil, model.info?.identity == previous else {
                panelNotice = "The opened archive changed while choosing catalog inputs. Review it and choose Open archive with catalog again."
                return false
            }
            return true
        }
        let archivePanel = NSOpenPanel()
        archivePanel.title = "Choose the saved archive for the opening catalog"
        archivePanel.prompt = "Choose archive"
        archivePanel.message = "Select the FCBS archive authenticated by the catalog you will choose next. The catalog must match your separately retained trusted full-artifact SHA-256."
        archivePanel.canChooseFiles = true; archivePanel.canChooseDirectories = false
        archivePanel.allowsMultipleSelection = false
        guard archivePanel.runModal() == .OK, let archiveURL = archivePanel.url, stillCurrent() else { return }
        let archive = AtlasSavedFileAccess(selectedURL: archiveURL)
        let catalogPanel = NSOpenPanel()
        catalogPanel.title = "Choose the trusted opening catalog"
        catalogPanel.prompt = "Open with catalog"
        catalogPanel.message = "Select the FCBC catalog for the chosen archive. Its complete bytes are verified against the SHA-256 you entered. The archive body is not rescanned; selected members are verified when read."
        catalogPanel.canChooseFiles = true; catalogPanel.canChooseDirectories = false
        catalogPanel.allowsMultipleSelection = false
        guard catalogPanel.runModal() == .OK, let catalogURL = catalogPanel.url, stillCurrent() else { return }
        let catalog = AtlasSavedFileAccess(selectedURL: catalogURL)
        guard let archivePath = archive.nativePath, let catalogPath = catalog.nativePath else {
            panelNotice = "The chosen archive or catalog filename cannot be represented exactly by the native interface."; return
        }
        let request = AtlasSavedCatalogOpenRequest(archive: archivePath, catalog: catalogPath, pin: pin)
        guard request.isValid else {
            panelNotice = "Choose distinct archive and catalog files and a valid trusted full catalog SHA-256."; return
        }
        panelNotice = ""
        model.openWithCatalog(request: request, archiveAccessLease: archive, catalogAccessLease: catalog)
    }
    private func saveCatalog() {
        guard model.canWriteCatalog, readerTask == nil, let identity = model.info?.identity else { return }
        let panel = NSSavePanel()
        panel.title = "Save an opening catalog for this archive"
        panel.prompt = "Save catalog"
        panel.nameFieldStringValue = "Repository.fcbc"
        panel.message = "Creates a new unencrypted FCBC file containing source filenames, lengths and digests from the fully validated held archive. Source payloads are omitted. Retain the resulting full catalog SHA-256 separately in trusted state. Existing files are never overwritten."
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let url = panel.url else { return }
        let access = AtlasSavedFileAccess(selectedURL: url)
        guard model.canWriteCatalog, readerTask == nil, model.info?.identity == identity else {
            panelNotice = "The opened archive changed while choosing a destination. Review it and choose Save opening catalog again."; return
        }
        guard let destination = access.nativePath else {
            panelNotice = "The selected catalog destination cannot be represented exactly by the native interface."; return
        }
        panelNotice = ""; model.writeCatalog(destination: destination, accessLease: access)
    }
    private func exportTrail(selectedBytes: UInt64, includeArchives: Bool = false) {
        guard model.canExportTrail, !includeArchives || model.canExportTrailWithArchives,
              readerTask == nil, let page = model.trailPage else { return }
        let parent = AtlasSavedTrailParent(page)
        let limits = AtlasSavedTrailExportLimits(selectedBytes: selectedBytes)
        var additionalArchives: [String] = []
        var archiveAccess: AtlasSavedTrailArchiveAccess?
        if includeArchives {
            let sources = NSOpenPanel()
            sources.title = "Include saved archives in this source pack"
            sources.prompt = "Include archives"
            sources.message = "The currently opened archive is already included. Select up to seven other saved FCB archives for this export. Sources are matched by their saved content identity. Missing selections retain their notes and reasons."
            sources.canChooseFiles = true; sources.canChooseDirectories = false; sources.allowsMultipleSelection = true
            guard sources.runModal() == .OK else { return }
            guard (1...AtlasSavedTrailExportRequest.maximumAdditionalArchives).contains(sources.urls.count) else {
                panelNotice = "Choose between one and seven additional saved archives. No export was started."; return
            }
            let files = sources.urls.map { AtlasSavedFileAccess(selectedURL: $0) }
            additionalArchives = files.compactMap(\.nativePath)
            guard additionalArchives.count == files.count,
                  additionalArchives.allSatisfy(AtlasSavedIndexBuildRequest.validDestination) else {
                panelNotice = "A selected archive filename cannot be represented exactly by the native export interface."; return
            }
            archiveAccess = AtlasSavedTrailArchiveAccess(files)
            guard model.canExportTrailWithArchives, readerTask == nil,
                  let current = model.trailPage, parent.matches(current) else {
                panelNotice = "The archive or trail changed while choosing source archives. Review the current trail and choose Export again."; return
            }
        }
        let panel = NSSavePanel()
        panel.title = "Export a new trail source pack"
        let sources = additionalArchives.isEmpty
            ? "this opened archive"
            : "this opened archive and \(additionalArchives.count) selected saved archives"
        let validation = additionalArchives.isEmpty ? "" :
            " The selected archives are fully validated before export, within a 256 MiB total archive-read limit."
        panel.message = "Exports ordered notes, paths and up to \(selectedBytes) original source bytes from \(sources) as JSON. Text selections include readable UTF-8 or UTF-16 text when decoding and output limits permit; exact original bytes remain available as hex. Unavailable selections retain their notes and reasons.\(validation) Source and notes may contain secrets; nothing is redacted or encrypted. Choose a new filename; existing files are never overwritten."
        panel.nameFieldStringValue = "ReadingTrail.source-pack.json"
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let url = panel.url else { return }
        let access = AtlasSavedFileAccess(selectedURL: url)
        guard model.canExportTrail, !includeArchives || model.canExportTrailWithArchives,
              readerTask == nil, let current = model.trailPage, parent.matches(current) else {
            panelNotice = "The archive or trail changed while choosing a destination. Review the current trail and choose Export again."; return
        }
        guard let path = access.nativePath else {
            panelNotice = "The destination cannot be represented exactly by the native export interface."; return
        }
        panelNotice = ""
        _ = model.exportTrail(parent, destination: path, limits: limits, accessLease: access,
            additionalArchives: additionalArchives, archiveAccessLease: archiveAccess)
    }
    private func chooseTrail() {
        guard model.canOpenTrail, readerTask == nil, let identity = model.info?.identity else { return }
        let panel = NSOpenPanel()
        panel.title = "Open an FCBT reading trail"
        panel.message = "Read ordered source anchors and notes. Only entries matching the currently opened saved archive can open source."
        panel.canChooseFiles = true; panel.canChooseDirectories = false; panel.allowsMultipleSelection = false
        guard panel.runModal() == .OK, let url = panel.url else { return }
        let access = AtlasSavedFileAccess(selectedURL: url)
        guard model.canOpenTrail, model.info?.identity == identity, readerTask == nil else {
            panelNotice = "The saved archive changed while choosing a trail. Choose the trail again for the current archive."; return
        }
        guard let path = access.nativePath else {
            panelNotice = "The selected trail filename cannot be represented exactly by the native open interface."; return
        }
        panelNotice = ""; section = .trail; model.attachTrail(path: path, accessLease: access)
    }
    private func chooseIndex() {
        guard model.canChangeIndex, AtlasSavedWire.digest(model.indexPinInput), readerTask == nil else { return }
        let pin = model.indexPinInput
        let panel = NSOpenPanel()
        panel.title = "Attach an FCBD saved search index"
        panel.message = "Select the demand-paged index built for this exact saved archive. Its page-manifest digest must match the trusted build receipt entered above."
        panel.canChooseFiles = true; panel.canChooseDirectories = false; panel.allowsMultipleSelection = false
        guard panel.runModal() == .OK, let url = panel.url else { return }
        let access = AtlasSavedFileAccess(selectedURL: url)
        guard let path = access.nativePath else {
            panelNotice = "The selected index filename cannot be represented exactly by the native open interface."; return
        }
        panelNotice = ""; model.attachIndex(path: path, pin: pin, accessLease: access)
    }
    private func buildIndex() {
        guard model.canBuildIndex, readerTask == nil, let identity = model.info?.identity else { return }
        let panel = NSSavePanel()
        panel.title = "Build a search index for the opened saved repository"
        panel.prompt = "Build and save"
        panel.nameFieldStringValue = "Repository.fcbd"
        panel.message = "Creates an unencrypted file containing source-derived search data from this opened archive. Limits: 256 KiB per member, 64 MiB source, 2,097,152 posting pairs. Uncovered files remain searchable by direct scanning. Choose a new filename; existing files are never overwritten. Attachment is a separate action."
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let url = panel.url else { return }
        let access = AtlasSavedFileAccess(selectedURL: url)
        guard model.canBuildIndex, model.info?.identity == identity, readerTask == nil else {
            panelNotice = "The opened archive changed while choosing a destination. Review the current archive and choose Build again. No index build was started."
            return
        }
        guard let path = access.nativePath else {
            panelNotice = "The selected destination cannot be represented exactly by the native save interface. No index build was started."
            return
        }
        panelNotice = ""; model.buildIndex(destination: path, accessLease: access)
    }
    private func refreshIndex() {
        guard model.canBuildIndex, readerTask == nil, let identity = model.info?.identity,
              AtlasSavedWire.digest(priorIndexPinInput) else { return }
        let pin = priorIndexPinInput
        func stillCurrent() -> Bool {
            guard model.canBuildIndex, readerTask == nil, model.info?.identity == identity else {
                panelNotice = "The opened archive changed while choosing refresh inputs. Review it and choose Refresh again."
                return false
            }
            return true
        }
        let archivePanel = NSOpenPanel()
        archivePanel.title = "Choose the prior saved archive"
        archivePanel.prompt = "Choose archive"
        archivePanel.message = "Select the FCBS archive that the prior index was built from. Its complete contents will be verified before unchanged member postings are reused for the currently opened archive."
        archivePanel.canChooseFiles = true; archivePanel.canChooseDirectories = false
        archivePanel.allowsMultipleSelection = false
        guard archivePanel.runModal() == .OK, let archiveURL = archivePanel.url, stillCurrent() else { return }
        let archive = AtlasSavedFileAccess(selectedURL: archiveURL)
        let indexPanel = NSOpenPanel()
        indexPanel.title = "Choose the prior search index"
        indexPanel.prompt = "Choose index"
        indexPanel.message = "Select the FCBD index for that prior archive. Its manifest must match the trusted SHA-256 you entered, and every posting page will be verified."
        indexPanel.canChooseFiles = true; indexPanel.canChooseDirectories = false
        indexPanel.allowsMultipleSelection = false
        guard indexPanel.runModal() == .OK, let indexURL = indexPanel.url, stillCurrent() else { return }
        let index = AtlasSavedFileAccess(selectedURL: indexURL)
        guard let archivePath = archive.nativePath, let indexPath = index.nativePath else {
            panelNotice = "The prior input filenames cannot be represented exactly by the native open interface."; return
        }
        let base = AtlasSavedIndexRefreshBase(archive: archivePath, index: indexPath, pin: pin)
        guard base.isValid else {
            panelNotice = "Choose distinct prior archive and index files and a valid trusted index SHA-256."; return
        }
        let panel = NSSavePanel()
        panel.title = "Save the refreshed search index"
        panel.prompt = "Refresh and save"
        panel.nameFieldStringValue = "Repository-refreshed.fcbd"
        panel.message = "Creates a new unencrypted FCBD file for the currently opened archive. Verified unchanged members may reuse postings. Choose a new filename; existing files are never overwritten. Attach the new index when ready."
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let url = panel.url, stillCurrent() else { return }
        let output = AtlasSavedFileAccess(selectedURL: url)
        guard let destination = output.nativePath else {
            panelNotice = "The selected destination cannot be represented exactly by the native save interface."; return
        }
        panelNotice = ""
        model.refreshIndex(base: base, destination: destination, accessLease: output,
            baseAccessLease: AtlasSavedIndexRefreshAccess(archive: archive, index: index))
    }
    private func openTrail(_ entry: AtlasSavedTrailEntry, from page: AtlasSavedTrailPage) {
        if entry.readiness == .otherArchive {
            guard readerTask == nil, model.canOpenTrailArchive(entry, from: page),
                  let access = chooseSavedTrailArchive(for: entry) else { return }
            guard readerTask == nil, model.canOpenTrailArchive(entry, from: page) else {
                panelNotice = "The archive or trail changed while choosing a source. Select the current item again."; return
            }
            guard let path = access.nativePath, AtlasSavedIndexBuildRequest.validDestination(path) else {
                panelNotice = "The selected archive filename cannot be represented exactly by the native open interface."; return
            }
            launchReader {
                try await model.openTrailArchive(entry, from: page, path: path, accessLease: access,
                    readerTransport: .native, search: .native, outline: .native, document: .native)
            }
            return
        }
        launchReader {
            try await model.openTrailItem(entry, from: page, readerTransport: .native,
                search: .native, outline: .native, document: .native)
        }
    }
    private func openMember(_ member: AtlasSavedMember, from identity: AtlasSavedIdentity) {
        launchReader {
            try await model.openMember(member, from: identity, readerTransport: .native,
                search: .native, outline: .native, document: .native)
        }
    }
    private func openLink(_ link: AtlasSavedLink, from page: AtlasSavedRelationships, side: AtlasSavedLinkSide) {
        launchReader {
            try await model.openLink(link, from: page, side: side, readerTransport: .native,
                search: .native, outline: .native, document: .native)
        }
    }

    private func documentationPathPanel(_ path: AtlasSavedDocumentPath) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("Documentation path").font(.headline)
                Spacer()
                Button("Back to links", action: model.dismissDocumentationPath)
                    .disabled(!model.canOperate || readerTask != nil)
            }
            Text(verbatim: path.source.path.display + " → " + path.target.path.display)
                .font(.caption.monospaced()).textSelection(.enabled)
            coverage(path.parent, showGraph: false)
            Text(path.summary).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
            if path.links.isEmpty {
                ContentUnavailableView(path.found ? "Same captured file · zero hops" : "No captured documentation path",
                    systemImage: "point.topleft.down.to.point.bottomright.curvepath",
                    description: Text(path.found
                        ? "A file reaches itself without following a link. Use Link cycle to inspect cycle evidence."
                        : "No route connects these endpoints in the retained captured links. Unavailable destinations and unparsed documents can contain additional routes."))
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 10) {
                        ForEach(Array(path.links.enumerated()), id: \.element.id) { position, link in
                            VStack(alignment: .leading, spacing: 6) {
                                Text("Hop \(path.start + UInt64(position) + 1) of \(path.hops ?? 0)").font(.caption.weight(.semibold))
                                Text(verbatim: link.sourcePath.display + " → " + (link.targetPath?.display ?? ""))
                                    .font(.caption.monospaced()).textSelection(.enabled)
                                Text(verbatim: link.destination).font(.callout).textSelection(.enabled)
                                Text("Captured document evidence · original bytes 0..<\(link.evidenceEnd)")
                                    .font(.caption2).foregroundStyle(.secondary)
                                if link.fragmentResolution != .none {
                                    Text(link.targetNavigationDescription).font(.caption).foregroundStyle(.secondary)
                                }
                                HStack {
                                    Button("Read source document") { openDocumentationPathStep(link, path: path, side: .evidence) }
                                    Button(link.targetActionLabel) { openDocumentationPathStep(link, path: path, side: .target) }
                                }.disabled(!model.canOperate || readerTask != nil)
                            }.padding(10).frame(maxWidth: .infinity, alignment: .leading)
                                .background(Color.primary.opacity(0.035)).clipShape(RoundedRectangle(cornerRadius: 7))
                        }
                    }
                }.frame(maxHeight: .infinity)
            }
            HStack {
                Button("Previous steps") {
                    if let start = model.previousDocumentationPathStart { model.loadDocumentationPathPage(start: start) }
                }.disabled(!model.canOperate || readerTask != nil || model.previousDocumentationPathStart == nil)
                Spacer()
                Text("\(path.start + UInt64(path.links.isEmpty ? 0 : 1))–\(path.start + UInt64(path.links.count)) of \(path.hops ?? 0)")
                    .font(.caption)
                Spacer()
                Button("Next steps") { if let next = path.next { model.loadDocumentationPathPage(start: next) } }
                    .disabled(!model.canOperate || readerTask != nil || path.next == nil)
            }.controlSize(.small)
        }
    }
    private func openDocumentationPathStep(_ link: AtlasSavedLink, path: AtlasSavedDocumentPath, side: AtlasSavedLinkSide) {
        launchReader {
            try await model.openDocumentationPathStep(link, from: path, side: side, readerTransport: .native,
                search: .native, outline: .native, document: .native)
        }
    }

    private func importPathPanel(_ path: AtlasSavedImportPath) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("Dependency explanation").font(.headline)
                Spacer()
                Button("Back to imports", action: model.dismissImportPath).disabled(!model.canOperate || readerTask != nil)
            }
            Text(verbatim: path.source.path.display + " → " + path.target.path.display)
                .font(.caption.monospaced()).textSelection(.enabled)
            importCoverage(path.parent, showGraph: false)
            Text(path.summary).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
            if path.links.isEmpty {
                ContentUnavailableView(path.found ? "Same captured file · zero hops" : "No captured candidate path",
                    systemImage: "point.topleft.down.to.point.bottomright.curvepath",
                    description: Text(path.found
                        ? "A file reaches itself without following an import. Use Cycle to inspect cycle evidence."
                        : "No route connects these endpoints in the saved candidate projection. Omitted or unparsed imports may contain additional dependencies."))
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 10) {
                        ForEach(Array(path.links.enumerated()), id: \.element.id) { position, link in
                            VStack(alignment: .leading, spacing: 6) {
                                Text("Hop \(path.start + UInt64(position) + 1) of \(path.hops ?? 0)").font(.caption.weight(.semibold))
                                Text(verbatim: link.sourcePath.display + " → " + (link.targetPath?.display ?? ""))
                                    .font(.caption.monospaced()).textSelection(.enabled)
                                Text(verbatim: link.destination).font(.callout).textSelection(.enabled)
                                Text("\(link.label) · original bytes \(link.evidence.start)..<\(link.evidence.end)")
                                    .font(.caption2).foregroundStyle(.secondary)
                                HStack {
                                    Button("Read statement") { openImportPathStep(link, path: path, side: .evidence) }
                                    Button("Open target candidate") { openImportPathStep(link, path: path, side: .target) }
                                }.disabled(!model.canOperate || readerTask != nil)
                            }.padding(10).frame(maxWidth: .infinity, alignment: .leading)
                                .background(Color.primary.opacity(0.035)).clipShape(RoundedRectangle(cornerRadius: 7))
                        }
                    }
                }.frame(maxHeight: .infinity)
            }
            HStack {
                Button("Previous steps") { if let start = model.previousImportPathStart { model.loadImportPathPage(start: start) } }
                    .disabled(!model.canOperate || readerTask != nil || model.previousImportPathStart == nil)
                Spacer()
                Text("\(path.start + UInt64(path.links.isEmpty ? 0 : 1))–\(path.start + UInt64(path.links.count)) of \(path.hops ?? 0)").font(.caption)
                Spacer()
                Button("Next steps") { if let next = path.next { model.loadImportPathPage(start: next) } }
                    .disabled(!model.canOperate || readerTask != nil || path.next == nil)
            }.controlSize(.small)
        }
    }
    private func openImportPathStep(_ link: AtlasSavedImport, path: AtlasSavedImportPath, side: AtlasSavedLinkSide) {
        launchReader {
            try await model.openImportPathStep(link, from: path, side: side, readerTransport: .native,
                search: .native, outline: .native, document: .native)
        }
    }

    private func openImport(_ link: AtlasSavedImport, from page: AtlasSavedImports, side: AtlasSavedLinkSide) {
        launchReader {
            try await model.openImport(link, from: page, side: side, readerTransport: .native,
                search: .native, outline: .native, document: .native)
        }
    }
    private func openPathHit(_ hit: AtlasSavedPathHit, from page: AtlasSavedPaths) {
        launchReader {
            try await model.openPathHit(hit, from: page, readerTransport: .native,
                search: .native, outline: .native, document: .native)
        }
    }
    private func openHit(_ hit: AtlasSavedHit, from page: AtlasSavedSearchPage) {
        launchReader {
            try await model.openHit(hit, from: page, readerTransport: .native,
                search: .native, outline: .native, document: .native)
        }
    }
    private func openStructureHit(_ item: AtlasSavedStructureHit, from page: AtlasSavedStructurePage) {
        launchReader {
            try await model.openStructureHit(item, from: page, readerTransport: .native,
                search: .native, outline: .native, document: .native)
        }
    }
    private func openExpressionHit(_ hit: AtlasSavedHit, from page: AtlasSavedExpressionPage) {
        launchReader {
            try await model.openExpressionHit(hit, from: page, readerTransport: .native,
                search: .native, outline: .native, document: .native)
        }
    }
    private func launchReader(_ open: @escaping @MainActor () async throws -> AtlasSavedReaderCapture) {
        guard model.canOperate, readerTask == nil else { return }
        panelNotice = ""
        readerTask = Task {
            do {
                let capture = try await open()
                if Task.isCancelled { capture.reader.close() }
                else { readerCapture = capture }
            } catch {
                if !Task.isCancelled {
                    panelNotice = (error as? AtlasSavedError)?.message
                        ?? (error as? AtlasReaderError)?.message ?? "The captured member could not be opened."
                }
            }
            readerTask = nil
        }
    }
}

/// Both the archive browser and its independent reader navigate one accepted
/// regex window. Other windows replay the frozen search on the opened archive.
@MainActor private struct AtlasSavedRegexResultsView: View {
    @Bindable var archive: AtlasSavedRepositoryModel
    let available: Bool
    let navigating: Bool
    let open: (AtlasSavedRegexHit, AtlasSavedRegexPage) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Case-sensitive regex · counts all verified matches · up to 128 rows per window")
                .font(.caption).foregroundStyle(.secondary)
                .help("Finite-width patterns search saved files up to 32 MiB using bounded source buffers. Patterns with unbounded repetition require files that fit 1 MiB in both original and decoded form. Coverage remains partial when a file cannot be searched.")
            if let page = archive.regexPage {
                Text(verbatim: "Accepted regex: " + page.request.pattern)
                    .font(.callout.monospaced()).textSelection(.enabled)
                Text(page.request.scope.label + " · \(page.scopeReceipt.captured) captured of \(page.scopeReceipt.members) known members")
                    .font(.caption)
                if !archive.regexIsCurrent {
                    Button("Use accepted query") {
                        archive.searchInput = page.request.pattern; archive.structureScope = page.request.scope
                    }.disabled(!available || !archive.canOperate || navigating)
                }
                Text("\(page.complete ? "" : "At least ")\(page.matchesSeen) matches · \(page.filesSearched) files searched")
                    .font(.caption.weight(.semibold))
                if page.index.generation != nil {
                    Text("The saved index ruled out \(page.index.excluded) files without reading their source. \(page.index.fallback) files require direct checks.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                if !page.index.matchesSubmittedIndex(generation: archive.index?.generation, pin: archive.index?.pin) {
                    Text("The attached index changed. Search again before requesting another window. These matches remain available.")
                        .font(.caption).foregroundStyle(.orange)
                }
                Text("Verified member bytes: \(page.verifiedBytes) · scanned input bytes: \(page.scannedBytes) · regex transitions: \(page.transitions)")
                    .font(.caption2).foregroundStyle(.secondary)
                if !page.complete {
                    Text("Partial coverage · unavailable members: \(page.scopeReceipt.members - page.scopeReceipt.captured) · byte limit: \(page.byteLimited) · decoder limit: \(page.decodedLimited) · work limit: \(page.workLimited) · unsupported text: \(page.unsupported)")
                        .font(.caption).foregroundStyle(.orange)
                }
                if page.hits.isEmpty {
                    Text(page.complete ? "No matches in this window." : "No retained matches in the searched portion.")
                        .foregroundStyle(.secondary)
                }
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 5) {
                        ForEach(page.hits, id: \.scopeOccurrence) { hit in
                            Button {
                                open(hit, page)
                            } label: {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(verbatim: hit.path.display).lineLimit(2)
                                    Text("Match \(hit.scopeOccurrence) · original bytes \(hit.start)..<\(hit.end)")
                                        .font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                                }.frame(maxWidth: .infinity, alignment: .leading)
                            }.buttonStyle(.bordered)
                            .disabled(!archive.regexIsCurrent || !available || !archive.canOperate || navigating)
                        }
                    }
                }.id(page.request.generation)
                HStack {
                    Button("First") { archive.loadRegexWindow(offset: 0, from: page) }
                        .disabled(page.request.offset == 0)
                    Button("Earlier") {
                        archive.loadRegexWindow(offset: page.request.offset - min(page.request.offset, page.request.matches), from: page)
                    }.disabled(page.request.offset == 0)
                    Spacer()
                    Button("Later") {
                        if let next = page.nextOffset { archive.loadRegexWindow(offset: next, from: page) }
                    }.disabled(page.nextOffset == nil)
                }.controlSize(.small)
                .disabled(!archive.canContinueRegexSearch || !available || navigating)
            } else {
                Text("Enter a pattern to search captured members. Opening a match selects its original bytes, including UTF-16 text and matches longer than a page.")
                    .font(.callout).foregroundStyle(.secondary)
            }
        }
    }
}

/// A bounded result pane alongside retained saved source. It shares the archive's
/// accepted-query model; editing a draft never grants authority to stale rows.
@MainActor private struct AtlasSavedReaderSearchView: View {
    @Bindable var archive: AtlasSavedRepositoryModel
    let sourceCurrent: Bool
    let available: Bool
    let navigating: Bool
    let openLiteral: (AtlasSavedHit, AtlasSavedSearchPage) -> Void
    let openRegex: (AtlasSavedRegexHit, AtlasSavedRegexPage) -> Void
    let openStructure: (AtlasSavedStructureHit, AtlasSavedStructurePage) -> Void
    let close: () -> Void
    private var enabled: Bool { available && !navigating }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("Search saved source").font(.headline)
                Spacer()
                Button("Hide", action: close).controlSize(.small)
            }
            TextField(archive.searchMode == .regex ? "Regex pattern" : "Text or identifier", text: $archive.searchInput)
                .textFieldStyle(.roundedBorder).disabled(!enabled)
                .onSubmit { if enabled && archive.canSearch && archive.validSearchInput { archive.search() } }
            HStack {
                Picker("Search mode", selection: $archive.searchMode) {
                    Text("Text").tag(AtlasSavedSearchMode.literal)
                    Text("Regex").tag(AtlasSavedSearchMode.regex)
                    Text("Declarations").tag(AtlasSavedSearchMode.symbols)
                    Text("Occurrences").tag(AtlasSavedSearchMode.occurrences)
                }.labelsHidden().disabled(!enabled)
                Button("Search") { archive.search() }
                    .disabled(!enabled || !archive.canSearch || !archive.validSearchInput)
                if archive.busy && sourceCurrent {
                    ProgressView().controlSize(.small)
                    Button("Cancel") { archive.cancel() }
                }
            }.controlSize(.small)
            if archive.searchMode != .regex {
                HStack {
                    Toggle("Match case", isOn: $archive.searchCaseSensitive)
                    Toggle("Count all matches", isOn: $archive.countAllMatches)
                }.toggleStyle(.checkbox).font(.caption).disabled(!enabled)
            }
            if archive.searchMode == .symbols {
                Picker("Declaration names", selection: $archive.searchNameMode) {
                    ForEach(AtlasSearchNameMode.allCases) { Text($0.label).tag($0) }
                }.controlSize(.small).disabled(!enabled)
            }
            HStack {
                Text(archive.structureScope.label).font(.caption).textSelection(.enabled)
                Spacer()
                if archive.structureScope != .archive {
                    Button("Whole archive") { archive.structureScope = .archive }
                        .controlSize(.small).disabled(!enabled)
                }
            }
            Text(archive.searchMode == .symbols
                ? "Declaration candidates use captured source; compiler binding is not established."
                : archive.searchMode == .regex ? "Regex matches retain their exact original byte ranges."
                : archive.searchMode == .occurrences
                    ? "Whole identifier spellings include comments and literals; they are not semantic references."
                    : "Literal text is verified against saved source bytes.")
                .font(.caption).foregroundStyle(.secondary)
            if sourceCurrent && !archive.notice.isEmpty {
                Text(verbatim: archive.notice).font(.caption).foregroundStyle(.secondary)
                    .lineLimit(4).textSelection(.enabled)
            }
            Divider()
            if !sourceCurrent {
                Text("The originating archive is closed, replaced, or available only for this retained trail item. This reader remains available; new archive searches are disabled.")
                    .font(.callout).foregroundStyle(.secondary)
                Spacer()
            } else if archive.searchMode == .regex {
                AtlasSavedRegexResultsView(archive: archive, available: sourceCurrent, navigating: navigating, open: openRegex)
            } else if archive.searchMode == .literal, let page = archive.searchPage, !page.isRaw {
                literalResults(page)
            } else if archive.searchMode == .symbols || archive.searchMode == .occurrences,
                      let page = archive.structurePage,
                      page.mode == .symbols || page.mode == .occurrences {
                structureResults(page)
            } else {
                Text(archive.busy ? "Searching the saved scope…" : "Select text or use the cursor menu in the reader, or enter a query above.")
                    .font(.callout).foregroundStyle(.secondary)
                Spacer()
            }
        }.padding(12)
    }

    private func acceptedQuery(_ needle: String, current: Bool, restore: @escaping () -> Void) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Accepted query").font(.caption.weight(.semibold)).foregroundStyle(.secondary)
            Text(verbatim: needle).font(.callout.monospaced()).lineLimit(3).textSelection(.enabled)
            if !current {
                Text("The draft or options differ from these results. Search again or restore the accepted query to open a row.")
                    .font(.caption).foregroundStyle(.orange)
                Button("Use accepted query", action: restore).controlSize(.small).disabled(!enabled)
            }
        }
    }

    private func literalResults(_ page: AtlasSavedSearchPage) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            acceptedQuery(page.needle, current: archive.searchIsCurrent) {
                archive.searchInput = page.needle; archive.searchMode = .literal
                archive.searchCaseSensitive = page.caseSensitive
                archive.countAllMatches = page.counting.all; archive.structureScope = page.scope.scope
            }
            Text(page.complete ? "Complete text-search coverage" : "Partial text-search coverage")
                .font(.caption.weight(.semibold)).foregroundStyle(page.complete ? Color.secondary : Color.orange)
            Text(page.counting.summary(seen: page.seen, retained: page.retained, skipped: page.window.skipped))
                .font(.caption)
            Text(page.scope.scope.label).font(.caption)
            Text("Unavailable: \(page.unavailable) · Unsupported decoding: \(page.unsupported) · \(page.sourceBytes) source bytes read")
                .font(.caption).foregroundStyle(.secondary)
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 8) {
                    if page.hits.isEmpty { emptyResults(complete: page.complete) }
                    ForEach(page.hits) { hit in
                        resultRow(hit, label: "Original bytes \(hit.start)..<\(hit.end)",
                            enabled: enabled && archive.searchIsCurrent) { openLiteral(hit, page) }
                    }
                }
            }.id("reader-search:\(page.identity.owner):\(page.generation):\(page.start)")
            pages(start: page.start, next: page.next, enabled: enabled && archive.searchIsCurrent) {
                archive.loadSearchResults(start: $0, from: page)
            }
            windows(page.window, retained: page.retained, enabled: enabled && archive.searchIsCurrent) {
                archive.loadSearchWindow(offset: $0, from: page)
            }
        }
    }

    private func structureResults(_ page: AtlasSavedStructurePage) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            acceptedQuery(page.needle, current: archive.structureIsCurrent) {
                archive.searchInput = page.needle; archive.searchMode = page.mode
                archive.searchNameMode = page.nameMode; archive.structureScope = page.policy.scope
                archive.searchCaseSensitive = page.policy.caseSensitive
                archive.countAllMatches = page.policy.countAllMatches
            }
            Text(page.complete ? "Complete extraction processing" : "Partial extraction coverage")
                .font(.caption.weight(.semibold)).foregroundStyle(page.complete ? Color.secondary : Color.orange)
            Text("\(page.matchesSeenExact ? "" : "At least ")\(page.seen) matches · \(page.retained) retained")
                .font(.caption)
            Text(page.policy.scope.label).font(.caption)
            Text("Unavailable: \(page.unavailable) · Unsupported: \(page.unsupported) · Source limits: \(page.sourceLimited) · Extraction limits: \(page.extractionLimited) · Metadata omitted: \(page.metadataOmitted)")
                .font(.caption).foregroundStyle(.secondary)
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 8) {
                    if page.hits.isEmpty { emptyResults(complete: page.complete) }
                    ForEach(page.hits) { item in
                        resultRow(item.hit, label: item.structure.displayName + " · " + item.structure.label,
                            enabled: enabled && archive.structureIsCurrent) { openStructure(item, page) }
                    }
                }
            }.id("reader-structure:\(page.identity.owner):\(page.generation):\(page.start)")
            pages(start: page.start, next: page.next, enabled: enabled && archive.structureIsCurrent) {
                archive.loadStructureResults(start: $0, from: page)
            }
            windows(page.window, retained: page.retained, enabled: enabled && archive.structureIsCurrent) {
                archive.loadStructureWindow(offset: $0, from: page)
            }
        }
    }

    private func emptyResults(complete: Bool) -> some View {
        Text(complete ? "No results in this retained window."
            : "No retained results. Partial coverage does not establish absence.")
            .font(.callout).foregroundStyle(.secondary).padding(.vertical, 8)
    }
    private func resultRow(_ hit: AtlasSavedHit, label: String, enabled: Bool, open: @escaping () -> Void) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(verbatim: hit.path.display).font(.callout.weight(.semibold)).lineLimit(2).textSelection(.enabled)
            Text(verbatim: label).font(.caption).foregroundStyle(.secondary).lineLimit(3)
            Button("Read source", action: open).controlSize(.small).disabled(!enabled)
        }.padding(8).frame(maxWidth: .infinity, alignment: .leading)
            .background(Color.primary.opacity(0.035)).clipShape(RoundedRectangle(cornerRadius: 7))
    }
    private func pages(start: UInt64, next: UInt64?, enabled: Bool, select: @escaping (UInt64) -> Void) -> some View {
        HStack {
            Button("Previous page") { select(start >= 64 ? start - 64 : 0) }.disabled(!enabled || start == 0)
            Spacer()
            Button("Next page") { if let next { select(next) } }.disabled(!enabled || next == nil)
        }.controlSize(.small)
    }
    private func windows(_ window: AtlasSavedResultWindow, retained: UInt64,
        enabled: Bool, select: @escaping (UInt64) -> Void) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Button("First matches") { select(0) }.disabled(!enabled || window.offset == 0)
                Button("Earlier") { if let earlier = window.earlier { select(earlier) } }
                    .disabled(!enabled || window.earlier == nil)
                Spacer()
                Button("Later") { if let next = window.next { select(next) } }
                    .disabled(!enabled || window.next == nil || window.next == window.offset)
            }.controlSize(.small)
            Text(window.summary(retained: retained)).font(.caption).foregroundStyle(.secondary)
        }
    }
}

@MainActor private struct AtlasSavedReaderView: View {
    @Bindable var archive: AtlasSavedRepositoryModel
    @Bindable var desk: AtlasReadingDeskModel
    @Bindable var pins: AtlasPinnedReaders<AtlasPagedReaderModel>
    @Environment(\.dismiss) private var dismiss
    @State private var showsDesk = false
    @State private var showsSavedSearch = false
    @State private var matchNotice = ""
    @State private var history: AtlasSavedReaderHistory
    @State private var linkTask: Task<Void, Never>?
    @State private var linkOperation = UUID()
    @State private var linkNotice = ""
    @State private var trailDraft: AtlasSavedTrailDraft?
    @State private var trailContextDraft: AtlasSavedTrailContextDraft?

    init(capture: AtlasSavedReaderCapture, archive: AtlasSavedRepositoryModel, desk: AtlasReadingDeskModel,
         pins: AtlasPinnedReaders<AtlasPagedReaderModel>) {
        self.archive = archive; self.desk = desk; self.pins = pins
        _history = State(initialValue: AtlasSavedReaderHistory(capture))
    }
    private var capture: AtlasSavedReaderCapture { history.current }
    private var pinGroup: String { "saved-repository:\(capture.owner)" }
    private var canKeep: Bool {
        desk.canOperate && desk.readerDomain != nil && capture.reader.retainedRegistryDomain == desk.readerDomain
    }

    var body: some View {
        VStack(spacing: 8) {
            HStack(alignment: .top) {
                VStack(alignment: .leading, spacing: 3) {
                    Text(capture.member.path.display).font(.headline).lineLimit(2).textSelection(.enabled)
                    Text(capture.evidenceLabel).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                    if let source = capture.supplementalTrailSource {
                        Text("Selected archive: \(String(reflecting: source.path))")
                            .font(.caption).foregroundStyle(.secondary).lineLimit(2).textSelection(.enabled)
                    }
                }
                Spacer()
                Menu("Reading trail") {
                    Button("Add exact source range…") {
                        do { trailDraft = try archive.trailDraft(from: capture) }
                        catch { linkNotice = (error as? AtlasSavedError)?.message ?? "This source cannot be added to a trail right now." }
                    }.disabled(!archive.canAuthorTrail(from: capture))
                    Button("Build contextual trail…") {
                        do { trailContextDraft = try archive.trailContextDraft(from: capture) }
                        catch { linkNotice = (error as? AtlasSavedError)?.message ?? "Contextual trail preparation is unavailable." }
                    }.disabled(!archive.canPrepareTrailContext(from: capture))
                }.disabled(linkTask != nil)
                Button(showsSavedSearch ? "Hide search" : "Search archive", action: toggleSavedSearch)
                    .disabled(!showsSavedSearch && (linkTask != nil || !archive.canSearchFromReader(capture)))
                Button("Reading Desk") { showsDesk = true }
                Button("Done") { dismiss() }.keyboardShortcut(.cancelAction)
            }.controlSize(.small).padding(.horizontal, 12).padding(.top, 12)
            HStack {
                Button { history.back(); syncTrailCursor(); matchNotice = ""; linkNotice = "" } label: {
                    Label("Back", systemImage: "chevron.left")
                }.disabled(!history.canBack || linkTask != nil)
                Button { history.forward(); syncTrailCursor(); matchNotice = ""; linkNotice = "" } label: {
                    Label("Forward", systemImage: "chevron.right")
                }.disabled(!history.canForward || linkTask != nil)
                Text("Saved reader \(history.position + 1) of \(history.entries.count)")
                    .font(.caption).foregroundStyle(.secondary)
                Spacer()
                if linkTask != nil {
                    ProgressView().controlSize(.small)
                    Button("Cancel navigation") { linkTask?.cancel(); linkNotice = "Cancel requested; waiting for entered archive work." }
                }
            }.controlSize(.small).padding(.horizontal, 12)
            if !linkNotice.isEmpty {
                Text(verbatim: linkNotice).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 12)
            }
            if case .trail(_, _, let entry) = capture.origin { savedTrailActions(entry) }
            else if let match = capture.match { savedMatchActions(match) }
            else if case .importLink(_, let link, .evidence) = capture.origin {
                HStack {
                    Text("Exact lexical statement in this captured source. Use the reader selection tools to inspect its original bytes.")
                        .font(.caption).foregroundStyle(.secondary)
                    Spacer()
                    Button("Return to statement") {
                        capture.reader.offsetInput = String(link.evidence.contextStart)
                        capture.reader.goToByte()
                    }.disabled(!capture.reader.canPin)
                }.controlSize(.small).padding(.horizontal, 12)
            }
            else if case .regexHit(let request, let hit) = capture.origin {
                HStack {
                    Text(verbatim: "Regex: " + request.pattern).font(.caption.monospaced()).textSelection(.enabled)
                    Spacer()
                    Button("Return to regex match") {
                        if let identity = capture.reader.page?.identity {
                            _ = capture.reader.restoreOriginalLocation(identity: identity, offset: hit.start,
                                selection: (hit.start, hit.end))
                        }
                    }.disabled(!capture.reader.canSelectOriginalBytes)
                }.controlSize(.small).padding(.horizontal, 12)
            }
            else if case .structureHit(_, _, _, _, let item, _) = capture.origin {
                HStack {
                    Text("This result spans more than the bounded selection witness. The reader starts near its original source range.")
                        .font(.caption).foregroundStyle(.secondary)
                    Spacer()
                    Button("Return to result") {
                        capture.reader.offsetInput = String(item.hit.start > 132 ? item.hit.start - 132 : 0)
                        capture.reader.goToByte()
                    }.disabled(!capture.reader.canPin)
                }.controlSize(.small).padding(.horizontal, 12)
            }
            HSplitView {
                AtlasPagedSourceView(model: capture.reader, canPin: pins.canAdd, pin: { reader in
                    pins.pin(reader, root: pinGroup, label: capture.member.path.display)
                }, canKeep: canKeep, keep: keep, openLocalLink: localNavigation,
                    searchProject: savedSearch, searchScopeName: "saved")
                .id(capture.id)
                .frame(minWidth: 420, maxWidth: .infinity, maxHeight: .infinity)
                if showsSavedSearch {
                    AtlasSavedReaderSearchView(archive: archive,
                        sourceCurrent: capture.archiveIdentity != nil && capture.supplementalTrailSource == nil
                            && archive.info?.identity == capture.archiveIdentity,
                        available: archive.canSearchFromReader(capture), navigating: linkTask != nil,
                        openLiteral: { hit, page in
                            openSearchResult {
                                try await archive.openHit(hit, from: page,
                                    readerTransport: .native, search: .native, outline: .native, document: .native)
                            }
                        }, openRegex: { hit, page in
                            openSearchResult {
                                try await archive.openRegexHit(hit, from: page,
                                    readerTransport: .native, search: .native, outline: .native, document: .native)
                            }
                        }, openStructure: { item, page in
                            openSearchResult {
                                try await archive.openStructureHit(item, from: page,
                                    readerTransport: .native, search: .native, outline: .native, document: .native)
                            }
                        }, close: { showsSavedSearch = false })
                        .frame(minWidth: 360, idealWidth: 430, maxWidth: 560, maxHeight: .infinity)
                }
                if !pins.entries.isEmpty || pins.busy {
                    AtlasPinnedReadersView(readers: pins, canKeep: canKeep, keep: keep)
                        .frame(minWidth: 350, idealWidth: 480)
                }
            }
            Text(capture.archiveIdentity != nil && archive.info?.identity == capture.archiveIdentity
                ? "Markdown local links follow captured members in this archive. The first link may prepare its bounded link inventory. Back and Forward retain up to four readers; pin a source or keep it in the Desk to preserve it longer."
                : "The originating archive is closed or replaced. Retained readers, Back, Forward, pinning and the Desk remain available; new archive searches and local-link navigation are disabled.")
                .font(.caption).foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 12)
            Text(capture.match == nil
                ? "Keep in Desk preserves the selected original bytes or the current page. Add bookmarks or notes there and save a checkpoint to retain your reading work."
                : "Keep saved match preserves the exact range above. The reader toolbar's Keep in Desk preserves the current page. Add a note or bookmark and save a checkpoint in the Desk.")
                .font(.caption).foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 12).padding(.bottom, 8)
        }
        .frame(minWidth: 980, idealWidth: 1280, minHeight: 680, idealHeight: 820)
        .onAppear { pins.bind(root: pinGroup) }
        .sheet(isPresented: $showsDesk) { AtlasReadingDeskView(model: desk) }
        .sheet(item: $trailDraft) { draft in AtlasSavedTrailAuthoringView(model: archive, desk: desk, draft: draft) }
        .sheet(item: $trailContextDraft) { draft in AtlasSavedTrailContextView(model: archive, desk: desk, draft: draft) }
        .onDisappear {
            linkOperation = UUID(); linkTask?.cancel(); linkTask = nil
            history.close()
        }
    }
    private func toggleSavedSearch() {
        if showsSavedSearch { showsSavedSearch = false; return }
        guard linkTask == nil, archive.canSearchFromReader(capture) else { return }
        if archive.searchMode != .literal && archive.searchMode != .regex && archive.searchMode != .symbols && archive.searchMode != .occurrences {
            archive.searchMode = .literal
            archive.searchInput = ""
        }
        showsSavedSearch = true
    }
    private var savedSearch: ((AtlasReaderSelectionQuery) -> Void)? {
        guard linkTask == nil, archive.canSearchFromReader(capture) else { return nil }
        let source = capture
        return { query in
            guard linkTask == nil, history.current.id == source.id,
                  archive.searchFromReader(query, source: source) else { return }
            showsSavedSearch = true
        }
    }
    private func openSearchResult(_ open: @escaping @MainActor () async throws -> AtlasSavedReaderCapture) {
        let source = capture
        guard linkTask == nil, archive.canSearchFromReader(source) else { return }
        let ticket = UUID(); linkOperation = ticket
        linkNotice = "Opening the verified saved search result…"
        linkTask = Task {
            defer { if linkOperation == ticket { linkTask = nil } }
            do {
                let candidate = try await open()
                guard linkOperation == ticket, !Task.isCancelled, history.current.id == source.id,
                      archive.canSearchFromReader(source), candidate.archiveIdentity == source.archiveIdentity,
                      history.accept(candidate) else {
                    candidate.reader.close(); return
                }
                matchNotice = ""
                linkNotice = "Opened saved search result. Back restores the previous reader."
            } catch {
                guard linkOperation == ticket else { return }
                linkNotice = Task.isCancelled ? "Search navigation canceled. The current reader remains available."
                    : ((error as? AtlasSavedError)?.message ?? (error as? AtlasReaderError)?.message
                        ?? "The saved result could not be opened. The current reader remains available.")
            }
        }
    }
    private var localNavigation: AtlasDocumentPreviewModel.LocalNavigation? {
        guard linkTask == nil, archive.canFollowDocumentLinks(from: capture) else { return nil }
        let source = capture
        return { target in openLink(target, from: source) }
    }
    private func syncTrailCursor() {
        if archive.canNavigateTrail(from: capture), case .trail(_, _, let entry) = capture.origin {
            archive.selectTrailItem(entry.id)
        }
    }
    private func savedTrailActions(_ entry: AtlasSavedTrailEntry) -> some View {
        let active = archive.canNavigateTrail(from: capture)
        let cursor = active ? archive.selectedTrailItem ?? entry.id : entry.id
        let selected = active ? archive.selectedTrailEntry : nil
        return VStack(alignment: .leading, spacing: 5) {
            if !entry.rationale.isEmpty {
                Text(verbatim: entry.rationale).font(.callout).lineLimit(5).textSelection(.enabled)
            }
            HStack {
                Button("Previous trail item") { if cursor > 0 { openTrailItem(cursor - 1) } }
                    .disabled(!active || cursor == 0 || linkTask != nil)
                Button("Next trail item") { openTrailItem(cursor + 1) }
                    .disabled(!active || cursor + 1 >= (archive.trailPage?.total ?? 0) || linkTask != nil)
                Spacer()
                Button("Return to trail range") {
                    capture.reader.offsetInput = String(entry.range.contextStart); capture.reader.goToByte()
                }.disabled(!capture.canUseTrailRange)
                Button("Keep trail range in Desk") {
                    keepTrailRange()
                }.disabled(!canKeep || !capture.canUseTrailRange)
            }.controlSize(.small)
            if let selected, selected.id != entry.id, !selected.canOpen {
                VStack(alignment: .leading, spacing: 3) {
                    Text("Trail item \(selected.id + 1): \(selected.path.display) · \(selected.readiness.label)")
                        .font(.caption.weight(.semibold)).foregroundStyle(.orange)
                    Text(selected.range.label).font(.caption.monospaced())
                    if !selected.rationale.isEmpty {
                        Text(verbatim: selected.rationale).font(.caption).textSelection(.enabled)
                    }
                    if selected.readiness == .otherArchive, let page = archive.trailPage {
                        Button("Choose archive and open…") { openTrailArchive(selected, from: page) }
                            .disabled(linkTask != nil || !archive.canOpenTrailArchive(selected, from: page))
                    }
                    Text("This reader still shows item \(entry.id + 1). Previous and Next continue from item \(selected.id + 1).")
                        .font(.caption).foregroundStyle(.secondary)
                }
            }
            Text("The full original range stays anchored even when it spans several pages. Keep trail range preserves that exact range, including point bookmarks.")
                .font(.caption).foregroundStyle(.secondary)
        }.padding(.horizontal, 12)
    }
    private func openTrailItem(_ item: UInt64) {
        let source = capture
        guard linkTask == nil, archive.canNavigateTrail(from: source) else { return }
        let ticket = UUID(); linkOperation = ticket
        linkNotice = "Opening trail item \(item + 1) from its verified saved capture…"
        linkTask = Task {
            defer { if linkOperation == ticket { linkTask = nil } }
            do {
                let candidate = try await archive.openTrailItem(at: item, from: source,
                    readerTransport: .native, search: .native, outline: .native, document: .native)
                guard linkOperation == ticket, !Task.isCancelled, history.current.id == source.id,
                      archive.canNavigateTrail(from: source), history.accept(candidate) else {
                    candidate.reader.close(); return
                }
                matchNotice = ""; linkNotice = "Opened the exact saved trail range. Back restores the previous reader."
            } catch {
                guard linkOperation == ticket else { return }
                linkNotice = Task.isCancelled ? "Trail navigation canceled. The current captured reader remains available."
                    : ((error as? AtlasSavedError)?.message ?? (error as? AtlasReaderError)?.message
                        ?? "The trail item could not be opened. The current reader remains available.")
            }
        }
    }
    private func openTrailArchive(_ entry: AtlasSavedTrailEntry, from page: AtlasSavedTrailPage) {
        let source = capture
        guard linkTask == nil, archive.canNavigateTrail(from: source), archive.canOpenTrailArchive(entry, from: page),
              let access = chooseSavedTrailArchive(for: entry) else { return }
        guard linkTask == nil, history.current.id == source.id, archive.canNavigateTrail(from: source),
              archive.canOpenTrailArchive(entry, from: page) else {
            linkNotice = "The current reader or trail changed while choosing a source. Select the current item again."; return
        }
        guard let path = access.nativePath, AtlasSavedIndexBuildRequest.validDestination(path) else {
            linkNotice = "The selected archive filename cannot be represented exactly by the native open interface."; return
        }
        let ticket = UUID(); linkOperation = ticket
        linkNotice = "Validating the selected archive and opening trail item \(entry.id + 1)…"
        linkTask = Task {
            defer { if linkOperation == ticket { linkTask = nil } }
            do {
                let candidate = try await archive.openTrailArchive(entry, from: page, path: path, accessLease: access,
                    readerTransport: .native, search: .native, outline: .native, document: .native)
                guard linkOperation == ticket, !Task.isCancelled, history.current.id == source.id,
                      archive.canNavigateTrail(from: source), history.accept(candidate) else {
                    candidate.reader.close(); return
                }
                matchNotice = ""; linkNotice = "Opened the exact range from the selected archive. Back restores the previous reader."
            } catch {
                guard linkOperation == ticket else { return }
                linkNotice = Task.isCancelled ? "Trail navigation canceled. The current captured reader remains available."
                    : ((error as? AtlasSavedError)?.message ?? (error as? AtlasReaderError)?.message
                        ?? "The selected archive could not provide this exact source. The current reader remains available.")
            }
        }
    }
    private func keepTrailRange() {
        let source = capture
        guard canKeep, source.canUseTrailRange, case .trail(_, _, let entry) = source.origin,
              let domain = source.reader.retainedRegistryDomain, domain == desk.readerDomain else { return }
        desk.keepCapture(start: entry.range.start, end: entry.range.end, sourceDomain: domain) { work in
            try await source.withTrailReader(work)
        }
        showsDesk = true
    }
    private func openLink(_ target: AtlasReaderDocumentLinkTarget, from source: AtlasSavedReaderCapture) {
        guard linkTask == nil, history.current.id == source.id,
              archive.canFollowDocumentLinks(from: source) else { return }
        let ticket = UUID(); linkOperation = ticket
        linkNotice = "Resolving this captured occurrence within the saved archive…"
        linkTask = Task {
            defer { if linkOperation == ticket { linkTask = nil } }
            do {
                let candidate = try await archive.openDocumentLink(target, from: source,
                    readerTransport: .native, search: .native, outline: .native, document: .native)
                guard linkOperation == ticket, !Task.isCancelled, history.current.id == source.id,
                      archive.canFollowDocumentLinks(from: source), history.accept(candidate) else {
                    candidate.reader.close(); return
                }
                matchNotice = ""
                linkNotice = "Opened captured source. Back restores the previous reader and its source page."
            } catch {
                guard linkOperation == ticket else { return }
                linkNotice = Task.isCancelled ? "Link navigation canceled. The originating captured reader remains available."
                    : ((error as? AtlasSavedError)?.message ?? (error as? AtlasReaderError)?.message
                        ?? "The saved link could not be opened. The originating reader remains available.")
            }
        }
    }
    private func savedMatchActions(_ match: AtlasSavedMatchEvidence) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            if case .rawHit(_, let needle, _, let scope, let generation, _) = capture.origin {
                Text("Saved byte query (hex): \(needle)").font(.callout.monospaced()).lineLimit(2).textSelection(.enabled)
                Text(scope.label).font(.caption).foregroundStyle(.secondary)
                Text("Exact original bytes. The context page is decoded independently; character boundaries and encoding markers may fall outside its visible text.")
                    .font(.caption).foregroundStyle(.secondary)
                if let generation {
                    Text("Accepted byte query used index generation \(generation); this occurrence is verified against retained source.")
                        .font(.caption2).foregroundStyle(.secondary)
                }
            } else if case .hit(_, let needle, _, let caseSensitive, let scope) = capture.origin {
                Text("Saved literal: \(needle)").font(.callout.monospaced()).lineLimit(2).textSelection(.enabled)
                Text(scope.label).font(.caption).foregroundStyle(.secondary)
                Text(caseSensitive ? "Match case" : "Unicode lowercase matching").font(.caption).foregroundStyle(.secondary)
            } else if case .expressionHit(_, let expression, let primary, _, let caseSensitive, let scope, let index) = capture.origin {
                Text("Saved expression: \(expression)").font(.callout.monospaced()).lineLimit(2).textSelection(.enabled)
                Text(scope.label).font(.caption).foregroundStyle(.secondary)
                Text(caseSensitive ? "Match case" : "Unicode lowercase matching").font(.caption).foregroundStyle(.secondary)
                Text("Primary occurrence: \(primary)").font(.caption.monospaced()).lineLimit(2).textSelection(.enabled)
                if let generation = index.generation {
                    Text("Accepted expression used index generation \(generation); this selection is verified against saved source.")
                        .font(.caption2).foregroundStyle(.secondary)
                }
            } else if case .structureHit(_, _, _, _, let item, _) = capture.origin {
                Text(item.structure.displayName).font(.callout.monospaced()).lineLimit(2).textSelection(.enabled)
                Text(item.structure.label).font(.caption).foregroundStyle(.secondary)
            }
            HStack {
                Text("Exact saved match · \(match.end - match.start) original bytes")
                    .font(.caption.weight(.semibold))
                Spacer()
                Button("Return to saved match") {
                    capture.reader.offsetInput = String(match.contextStart); capture.reader.goToByte()
                }.disabled(!capture.canUseMatch)
                Button("Copy match bytes (hex)") {
                    NSPasteboard.general.clearContents()
                    matchNotice = NSPasteboard.general.setString(match.originalHex, forType: .string)
                        ? "Copied the exact saved match bytes as hexadecimal." : "The pasteboard did not accept the match bytes."
                }
                Button("Keep saved match in Desk", action: keepSavedMatch)
                    .disabled(!canKeep || !capture.canUseMatch)
            }.controlSize(.small)
            Text("Original bytes (hex): \(String(match.originalHex.prefix(256)))\(match.originalHex.count > 256 ? "…" : "")")
                .font(.caption.monospaced()).foregroundStyle(.secondary).lineLimit(3).textSelection(.enabled)
            if !matchNotice.isEmpty { Text(matchNotice).font(.caption).foregroundStyle(.secondary) }
        }.padding(.horizontal, 12)
    }
    private func keepSavedMatch() {
        guard canKeep, capture.canUseMatch, let match = capture.match,
              let domain = capture.reader.retainedRegistryDomain, domain == desk.readerDomain else { return }
        desk.keepCapture(start: match.start, end: match.end, sourceDomain: domain) { work in
            try await capture.withMatchReader(work)
        }
        showsDesk = true
    }
    private func keep(_ reader: AtlasPagedReaderModel) {
        guard canKeep, reader.canPin, reader.retainedRegistryDomain == desk.readerDomain else { return }
        desk.keep(reader: reader); showsDesk = true
    }
}
