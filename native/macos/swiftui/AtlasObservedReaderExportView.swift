import SwiftUI
import AppKit

/// Review a cheap byte-range intent, then explicitly authorize a fresh streamed
/// read of the opened descriptor into one new destination.
@MainActor struct AtlasObservedReaderExportView: View {
    @Bindable var reader: AtlasObservedReaderModel
    @Bindable var exporter: AtlasObservedReaderExportModel
    let target: AtlasObservedReaderExportTarget
    @Environment(\.dismiss) private var dismiss
    @State private var startInput: String
    @State private var endInput: String
    @State private var panelNotice = ""

    init(reader: AtlasObservedReaderModel, exporter: AtlasObservedReaderExportModel,
         target: AtlasObservedReaderExportTarget) {
        self.reader = reader; self.exporter = exporter; self.target = target
        _startInput = State(initialValue: String(target.start))
        _endInput = State(initialValue: String(target.end))
    }

    private var currentTarget: AtlasObservedReaderExportTarget? {
        guard reader.acceptsFreshExport(target), let start = number(startInput), let end = number(endInput) else { return nil }
        return try? target.replacingRange(start: start, end: end)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Label("Export a new observed byte range", systemImage: "square.and.arrow.up").font(.title2)
                Spacer()
                Button("Done") { dismiss() }.keyboardShortcut(.cancelAction).disabled(exporter.busy)
            }
            Text(verbatim: target.identity.displayPath).font(.headline).textSelection(.enabled).lineLimit(3)
            Text("Last observed file length: \(target.observedLengthHint) bytes. The file may have changed since that observation.")
                .font(.caption).foregroundStyle(.secondary)
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Start byte").font(.caption)
                    TextField("0", text: $startInput).textFieldStyle(.roundedBorder).frame(width: 190)
                        .accessibilityLabel("Fresh export start byte, inclusive, zero based")
                }
                VStack(alignment: .leading, spacing: 4) {
                    Text("End byte, exclusive").font(.caption)
                    TextField("End byte", text: $endInput).textFieldStyle(.roundedBorder).frame(width: 190)
                        .accessibilityLabel("Fresh export end byte, exclusive")
                }
                Button("Original range") {
                    startInput = String(target.start); endInput = String(target.end)
                }
                Button("Whole observed length") {
                    startInput = "0"; endInput = String(target.observedLengthHint)
                }.disabled(target.observedLengthHint > AtlasObservedReaderExportTarget.maximumBytes)
            }.disabled(exporter.busy)
            if exporter.busy, let request = exporter.request {
                Text("Exporting original bytes \(request.target.start)..<\(request.target.end). Reader navigation resumes when the writer finishes.")
                    .font(.callout).foregroundStyle(.secondary)
            } else if let currentTarget {
                Text("\(currentTarget.byteCount) bytes will be read and exported. This range may span many reader windows.")
                    .font(.callout).foregroundStyle(.secondary)
            } else {
                Text(reader.acceptsFreshExport(target)
                    ? "Enter whole byte offsets with start ≤ end and at most 4 GiB per export. The writer checks the current file length."
                    : "The reader or original selection changed. Close this panel and choose Export again.")
                    .font(.callout).foregroundStyle(.orange)
            }
            Text("This action reads the opened file again. It preserves the newly read encoding bytes, BOM, line endings and malformed bytes without text decoding. Earlier retained observations remain separate evidence. The receipt reports changes detected while reading; matching metadata does not prove an atomic snapshot.")
                .font(.callout).fixedSize(horizontal: false, vertical: true)
            Text("Choose a new filename. Existing files are preserved, and cancellation can leave an incomplete destination for inspection.")
                .font(.callout).fixedSize(horizontal: false, vertical: true)
            if let request = exporter.request {
                Divider()
                Text("Last destination").font(.caption.weight(.semibold))
                Text(verbatim: request.destination).font(.caption.monospaced()).textSelection(.enabled)
                if let receipt = exporter.receipt {
                    Text("Read \(receipt.sourceBytesRead) bytes · wrote \(receipt.bytesWritten) bytes · \(receipt.readCalls) reads · \(receipt.writeCalls) writes")
                        .font(.caption).foregroundStyle(.secondary)
                    if let digest = receipt.writtenSHA256 {
                        Text(verbatim: "Written-prefix SHA-256: " + digest).font(.caption.monospaced()).textSelection(.enabled)
                    }
                }
            }
            if !panelNotice.isEmpty { Text(panelNotice).font(.callout).foregroundStyle(.orange) }
            if !exporter.notice.isEmpty {
                Text(exporter.notice).font(.callout).textSelection(.enabled)
                    .accessibilityLabel("Observed source export outcome: " + exporter.notice)
            }
            HStack {
                if exporter.busy {
                    ProgressView().controlSize(.small)
                    Button(exporter.cancellationRequested ? "Cancel requested" : "Cancel export", action: exporter.cancel)
                        .disabled(exporter.cancellationRequested)
                }
                Spacer()
                Button(exporter.request == nil ? "Choose destination…" : "Choose another destination…", action: chooseDestination)
                    .buttonStyle(.borderedProminent)
                    .disabled(exporter.busy || currentTarget == nil || exporter.domain == nil)
            }
        }
        .padding(20).frame(minWidth: 760, idealWidth: 860)
        .interactiveDismissDisabled(exporter.busy)
        .onDisappear { exporter.cancel() }
    }

    private func chooseDestination() {
        guard !exporter.busy, let currentTarget, exporter.domain != nil else { return }
        let panel = NSSavePanel()
        panel.title = "Export a new observation of original bytes"
        panel.prompt = "Export"
        panel.nameFieldStringValue = "ObservedSource.bin"
        panel.message = "Read and write \(currentTarget.byteCount) new original bytes from the opened file. Choose a new filename."
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let url = panel.url else { return }
        let access = AtlasSavedFileAccess(selectedURL: url)
        guard reader.acceptsFreshExport(currentTarget) else {
            panelNotice = "The source or original selection changed while choosing a destination. No export was started."
            return
        }
        guard let destination = access.nativePath else {
            panelNotice = "The selected destination cannot be represented exactly by the native export interface. No export was started."
            return
        }
        panelNotice = ""
        exporter.save(reader: reader, target: currentTarget, destination: destination, destinationAccess: access)
    }

    private func number(_ value: String) -> UInt64? {
        let value = value.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let number = UInt64(value), String(number) == value else { return nil }
        return number
    }
}
