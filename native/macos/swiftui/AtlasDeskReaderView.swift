import SwiftUI

/// Full retained-reader tools for a captured or restored desk source. Pinning
/// forks these exact bytes; the two pins can be compared using the existing
/// comparison sheet. Neither reader appearance nor a pin opens a disk label.
@MainActor struct AtlasDeskReaderView: View {
    @Bindable var desk: AtlasReadingDeskModel
    let capture: AtlasDeskReaderCapture
    @Bindable var pins: AtlasPinnedReaders<AtlasPagedReaderModel>
    var project: AtlasProjectBrowserModel? = nil
    @Environment(\.dismiss) private var dismiss
    @State private var updateNotice = ""

    private var pinGroup: String { "reading-desk:\(capture.owner)" }
    private var keepLabel: String {
        if capture.reader.currentByteSelection != nil { return "Update saved byte range" }
        if capture.reader.hasTextSelectionIntent { return "Update saved text range" }
        return capture.reader.matchHex != nil || capture.reader.symbolHex != nil
            || capture.reader.referenceHex != nil ? "Update saved result" : "Update saved page"
    }

    var body: some View {
        VStack(spacing: 8) {
            HStack(alignment: .top) {
                VStack(alignment: .leading, spacing: 3) {
                    Text(capture.identity.displayPath).font(.headline).lineLimit(2).textSelection(.enabled)
                    if let range = capture.pane.location.selection {
                        Text("Saved desk selection: original bytes \(range.start)..<\(range.end)")
                            .font(.caption).foregroundStyle(.secondary)
                    } else {
                        Text("Saved desk location: original byte \(capture.pane.location.offset)")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                }
                Spacer()
                Button("Return to saved location") {
                    capture.returnToSavedLocation()
                }.disabled(!capture.reader.canSelectOriginalBytes)
                Button(keepLabel) {
                    if capture.keepCurrentPage(in: desk) {
                        updateNotice = "Updating the original desk location. Save a new checkpoint when you want to preserve it after closing the app."
                    }
                }
                .disabled(!capture.canUpdate(desk))
                .help("Update the original retained pane's location, including point and cross-page ranges. The reader toolbar's Keep action creates a separate saved passage or pane. Pending text selections must resolve before updating.")
                Button("Done") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            .controlSize(.small).padding(.horizontal, 12).padding(.top, 12)
            HSplitView {
                AtlasPagedSourceView(model: capture.reader, canPin: pins.canAdd, pin: { reader in
                    pins.pin(reader, root: pinGroup, label: capture.identity.displayPath)
                }, canKeep: desk.canOperate, keep: keepSource, project: project)
                    .frame(minWidth: 420, maxWidth: .infinity, maxHeight: .infinity)
                if !pins.entries.isEmpty || pins.busy {
                    AtlasPinnedReadersView(readers: pins, canKeep: desk.canOperate, keep: keepSource,
                        project: project).frame(minWidth: 350, idealWidth: 480)
                }
            }
            HStack {
                Text(updateNotice.isEmpty ? "Update the saved location to move this pane's anchor. Use Keep in a reader to save separate evidence and personal notes." : updateNotice)
                    .font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                Spacer()
                if desk.busy { ProgressView().controlSize(.small) }
            }.padding(.horizontal, 12).padding(.bottom, 8)
        }
        .frame(minWidth: 980, idealWidth: 1280, minHeight: 680, idealHeight: 820)
        .onAppear { pins.bind(root: pinGroup) }
        .onChange(of: desk.busy) { _, busy in
            if !busy && !updateNotice.isEmpty { updateNotice = desk.notice }
        }
        .onDisappear { capture.reader.close() }
    }

    private func keepSource(_ reader: AtlasPagedReaderModel) {
        guard desk.canOperate, reader.canKeep, let domain = desk.readerDomain,
              reader.retainedRegistryDomain == domain else { return }
        desk.keep(reader: reader)
        updateNotice = desk.notice
    }
}
