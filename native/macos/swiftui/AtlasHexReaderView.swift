import SwiftUI
import AppKit

/// Distinguish remounts of the same page from a later page or capture.
struct AtlasReaderPresentationID: Hashable {
    let navigation: UUID
    let generation: UUID
}

/// Native presentation of a bounded, validated original-byte window. Each
/// visible row formats at most sixteen bytes; offsets and copy operations never
/// pass through the decoded text selection or the ASCII display gutter.
@MainActor struct AtlasHexReaderView: View {
    let window: AtlasByteWindow
    let selection: Range<UInt64>?
    let isEnabled: Bool
    let onSelect: (UInt64, UInt64) -> Void
    let onCopy: (UInt64, UInt64) -> Void

    @State private var anchor: UInt64?
    @State private var focusedByte: UInt64?
    @State private var requestedScroll: UInt64?

    private var canCopy: Bool {
        guard isEnabled, let selection, !selection.isEmpty else { return false }
        return window.start <= selection.lowerBound && selection.upperBound <= window.end
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Original bytes · hexadecimal values and ASCII preview")
                .font(.caption).foregroundStyle(.secondary)
            if window.count == 0 {
                ContentUnavailableView("No bytes in this window", systemImage: "doc",
                    description: Text("The exact original range is empty."))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ScrollViewReader { proxy in
                    ScrollView([.horizontal, .vertical]) {
                        LazyVStack(alignment: .leading, spacing: 0) {
                            columns
                            ForEach(0..<window.rowCount, id: \.self) { index in
                                if let row = window.row(at: index) {
                                    byteRow(row).id(index)
                                }
                            }
                        }.padding(8)
                    }
                    .background(Color(nsColor: .textBackgroundColor))
                    .onChange(of: requestedScroll) { _, value in
                        guard let value, window.start <= value, value < window.end else { return }
                        proxy.scrollTo(Int((value - window.start) / UInt64(AtlasByteWindow.bytesPerRow)),
                            anchor: .center)
                    }
                }
                .focusable()
                .onMoveCommand(perform: move)
                .accessibilityLabel("Original byte grid")
            }
            HStack(spacing: 10) {
                if let selection {
                    Text("\(selection.upperBound - selection.lowerBound) bytes selected · \(selection.lowerBound)..<\(selection.upperBound)")
                        .font(.caption).textSelection(.enabled)
                } else {
                    Text("Click a byte to select it.").font(.caption).foregroundStyle(.secondary)
                }
                Spacer(minLength: 8)
                Button("Select shown bytes") {
                    guard isEnabled, window.start < window.end else { return }
                    anchor = window.start
                    focusedByte = window.start
                    onSelect(window.start, window.end)
                }.disabled(!isEnabled || window.count == 0)
                Button("Copy selected hex") {
                    guard canCopy, let selection else { return }
                    onCopy(selection.lowerBound, selection.upperBound)
                }.disabled(!canCopy)
            }.controlSize(.small)
            Text("Shift-click extends the selection within this window. Arrow keys move one byte or one row; Shift extends. The ASCII preview uses a dot for bytes outside printable ASCII. Copy selected hex preserves the original bytes.")
                .font(.caption2).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.horizontal, 10)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    private var columns: some View {
        HStack(spacing: 2) {
            Text("Offset (hex)").frame(width: 148, alignment: .leading)
            ForEach(0..<AtlasByteWindow.bytesPerRow, id: \.self) { index in
                Text("+" + String(index, radix: 16, uppercase: true)).frame(width: 24)
            }
            Text("ASCII").frame(width: 160, alignment: .leading).padding(.leading, 12)
        }
        .font(.system(size: 11, design: .monospaced))
        .foregroundStyle(.secondary)
        .padding(.bottom, 6)
        .accessibilityHidden(true)
    }

    private func byteRow(_ row: AtlasByteWindow.Row) -> some View {
        HStack(spacing: 2) {
            Text("0x" + hexadecimalOffset(row.offset))
                .frame(width: 148, alignment: .leading)
                .foregroundStyle(.secondary)
                .accessibilityLabel("Original byte offset \(row.offset)")
            ForEach(0..<AtlasByteWindow.bytesPerRow, id: \.self) { index in
                if index < row.bytes.count {
                    let offset = row.offset + UInt64(index)
                    let byte = row.bytes[index]
                    let selected = selection?.contains(offset) == true
                    Button {
                        choose(offset, extending: NSEvent.modifierFlags.contains(.shift))
                    } label: {
                        Text(hexadecimalByte(byte))
                            .frame(width: 24, height: 22)
                            .foregroundStyle(selected ? Color(nsColor: .selectedTextColor) : Color.primary)
                            .background(selected ? Color(nsColor: .selectedTextBackgroundColor) : Color.clear)
                    }
                    .buttonStyle(.plain)
                    .disabled(!isEnabled)
                    .accessibilityLabel("Byte \(offset), hexadecimal \(hexadecimalByte(byte)), decimal \(byte)")
                    .accessibilityValue(selected ? "Selected" : "Not selected")
                    .help("Original byte \(offset). Shift-click to extend the byte selection.")
                } else {
                    Color.clear.frame(width: 24, height: 22).accessibilityHidden(true)
                }
            }
            Text(verbatim: row.ascii)
                .frame(width: 160, alignment: .leading).padding(.leading, 12)
                .accessibilityLabel("ASCII preview: " + row.ascii)
        }
        .font(.system(size: 12, design: .monospaced))
        .accessibilityElement(children: .contain)
    }

    private func choose(_ offset: UInt64, extending: Bool) {
        guard isEnabled, window.start <= offset, offset < window.end else { return }
        let previous = anchor ?? selection?.lowerBound ?? offset
        let origin = extending && window.start <= previous && previous < window.end ? previous : offset
        anchor = origin
        focusedByte = offset
        // Both endpoints name admitted bytes, so the exclusive end cannot
        // overflow even for a source whose length is UInt64.max.
        onSelect(min(origin, offset), max(origin, offset) + 1)
    }

    private func move(_ direction: MoveCommandDirection) {
        guard isEnabled, window.start < window.end else { return }
        let last = window.end - 1
        let current = min(max(focusedByte ?? selection?.lowerBound ?? window.start, window.start), last)
        let next: UInt64
        switch direction {
        case .left: next = current > window.start ? current - 1 : current
        case .right: next = current < last ? current + 1 : current
        case .up: next = current - window.start >= 16 ? current - 16 : window.start
        case .down: next = last - current >= 16 ? current + 16 : last
        @unknown default: return
        }
        choose(next, extending: NSEvent.modifierFlags.contains(.shift))
        requestedScroll = next
    }

    private func hexadecimalOffset(_ value: UInt64) -> String {
        let digits = String(value, radix: 16, uppercase: true)
        return String(repeating: "0", count: max(0, 16 - digits.count)) + digits
    }

    private func hexadecimalByte(_ value: UInt8) -> String {
        let digits = String(value, radix: 16, uppercase: true)
        return value < 16 ? "0" + digits : digits
    }
}
