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
        if capture.reader.currentByteSelection != nil { return "Keep selected byte range in desk" }
        if capture.reader.hasTextSelectionIntent { return "Keep selected text in desk" }
        return capture.reader.matchHex != nil || capture.reader.symbolHex != nil
            || capture.reader.referenceHex != nil ? "Keep selected result in desk" : "Keep current page in desk"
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
                .help("Store the selected original-byte range, verified text selection, exact result, or this page in the original retained pane. A saved byte range survives paging; clear it to keep the shown page. Pending text selections must resolve before saving.")
                Button("Done") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            .controlSize(.small).padding(.horizontal, 12).padding(.top, 12)
            HSplitView {
                AtlasPagedSourceView(model: capture.reader, canPin: pins.canAdd, pin: { reader in
                    pins.pin(reader, root: pinGroup, label: capture.identity.displayPath)
                }, project: project).frame(minWidth: 420, maxWidth: .infinity, maxHeight: .infinity)
                if !pins.entries.isEmpty || pins.busy {
                    AtlasPinnedReadersView(readers: pins, project: project).frame(minWidth: 350, idealWidth: 480)
                }
            }
            HStack {
                Text(updateNotice.isEmpty ? "The desk keeps its original range until you explicitly keep selected text, a reader page or a result." : updateNotice)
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
}
