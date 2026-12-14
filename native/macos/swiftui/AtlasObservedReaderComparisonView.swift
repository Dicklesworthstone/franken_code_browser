import SwiftUI
import AppKit

@MainActor struct AtlasObservedReaderComparisonPresentation: Identifiable {
    let id = UUID()
    let beforeLabel, afterLabel: String
    let model: AtlasObservedReaderComparisonModel
}

/// The comparison has its own frozen source views. Opening a correspondence
/// never navigates or changes the selection in either pinned observed reader.
@MainActor struct AtlasObservedReaderComparisonView: View {
    let presentation: AtlasObservedReaderComparisonPresentation
    @Bindable private var comparison: AtlasObservedReaderComparisonModel
    @Environment(\.dismiss) private var dismiss

    init(presentation: AtlasObservedReaderComparisonPresentation) {
        self.presentation = presentation
        comparison = presentation.model
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Label("Compare observed passages", systemImage: "arrow.left.arrow.right").font(.headline)
                Spacer()
                if comparison.busy || comparison.preparing {
                    ProgressView().controlSize(.small)
                    Button(comparison.canceling ? "Canceling…" : "Cancel", action: comparison.cancel)
                        .disabled(comparison.canceling)
                } else {
                    Button("Compare again") { comparison.compare() }.disabled(!comparison.canCompare)
                    if let report = comparison.report, report.quality != "exact", report.limits != .detailed {
                        Button("Refine") { comparison.compare(refine: true) }.disabled(!comparison.canRefine)
                            .help("Retry these same frozen observation IDs and original ranges with a larger bounded allowance")
                    }
                }
                Button("Done") { comparison.close(); dismiss() }.keyboardShortcut(.cancelAction)
            }.padding(12).background(.bar)
            VStack(alignment: .leading, spacing: 6) {
                Text(comparison.notice).font(.callout)
                Text("Before and after follow pin order. Only these retained passages are compared; other file bytes and Git history are outside this comparison.")
                    .font(.caption).foregroundStyle(.secondary)
                Text("Before \(comparison.input.before.range.start)..<\(comparison.input.before.range.end) · After \(comparison.input.after.range.start)..<\(comparison.input.after.range.end) · original bytes")
                    .font(.system(.caption, design: .monospaced)).textSelection(.enabled)
                if let report = comparison.report {
                    HStack {
                        Button { comparison.moveChange(backwards: true) } label: {
                            Label("Previous change", systemImage: "chevron.up")
                        }.disabled(!comparison.canMoveChange(backwards: true))
                        Button { comparison.moveChange(backwards: false) } label: {
                            Label("Next change", systemImage: "chevron.down")
                        }.disabled(!comparison.canMoveChange(backwards: false))
                        Text(comparison.changePosition).font(.caption)
                        Button("Show full passages", action: comparison.showPassages)
                            .disabled(comparison.selectedSpanID == nil || comparison.busy || comparison.preparing)
                        Spacer()
                        Toggle("Show equal ranges", isOn: $comparison.showsEqual).toggleStyle(.checkbox)
                    }.font(.caption).controlSize(.small)
                    ScrollViewReader { proxy in
                        ScrollView {
                            LazyVStack(alignment: .leading, spacing: 5) {
                                ForEach(comparison.showsEqual ? report.spans : report.changes) { span in
                                    HStack(spacing: 10) {
                                        Image(systemName: comparison.selectedSpanID == span.id ? "arrow.right.circle.fill" : "circle")
                                            .foregroundStyle(comparison.selectedSpanID == span.id ? Color.accentColor : Color.secondary)
                                            .accessibilityHidden(true)
                                        Text(span.label).font(.caption.weight(.semibold)).frame(width: 125, alignment: .leading)
                                        Text("\(span.before.start)..<\(span.before.end) → \(span.after.start)..<\(span.after.end)")
                                            .font(.system(.caption, design: .monospaced))
                                        Spacer()
                                        Button("Inspect range") { comparison.select(span.id) }
                                            .disabled(comparison.busy || comparison.preparing)
                                            .accessibilityLabel("Inspect \(span.label.lowercased()), before byte \(span.before.start), after byte \(span.after.start)")
                                    }.id(span.id)
                                }
                            }.padding(.vertical, 3)
                        }
                        .onChange(of: comparison.selectedSpanID) { _, id in
                            if let id { proxy.scrollTo(id, anchor: .center) }
                        }
                    }.frame(height: 120)
                    HStack {
                        Text("While this comparison is open, frozen observations remain readable after the original readers move or close.")
                        Spacer()
                        Text("\(report.work) / \(report.limits.work) work units")
                    }.font(.caption2).foregroundStyle(.secondary)
                    if !comparison.busy, !comparison.preparing, !comparison.canCompare {
                        Text("Further comparison requires the original retained observations. The accepted result and copied bytes remain available.")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                }
            }.padding(.horizontal, 12).padding(.vertical, 8)
            Divider()
            if let display = comparison.display {
                HSplitView {
                    AtlasObservedComparedPassageView(role: "Before", label: presentation.beforeLabel, passage: display.before)
                        .frame(minWidth: 360)
                    AtlasObservedComparedPassageView(role: "After", label: presentation.afterLabel, passage: display.after)
                        .frame(minWidth: 360)
                }
                .id("\(comparison.report?.generation ?? 0):\(comparison.selectedSpanID.map(String.init) ?? "passages")")
            } else {
                ContentUnavailableView(comparison.busy ? "Comparing retained passages…" : "No accepted comparison",
                    systemImage: "arrow.left.arrow.right",
                    description: Text("Both inputs keep their original observation identities. A new live file read is never substituted."))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .frame(minWidth: 960, idealWidth: 1180, minHeight: 620, idealHeight: 780)
        .task { comparison.compare() }
        .onDisappear { comparison.close() }
    }
}

@MainActor private struct AtlasObservedComparedPassageView: View {
    let role, label: String
    let passage: AtlasObservedReaderComparedPassage
    @State private var source: AtlasSource?
    @State private var showsHex: Bool
    @State private var selection: Range<UInt64>?
    @State private var navigation = UUID()
    @State private var copyNotice = ""

    init(role: String, label: String, passage: AtlasObservedReaderComparedPassage) {
        self.role = role; self.label = label; self.passage = passage
        _source = State(initialValue: passage.text.map { AtlasSource(path: label, text: $0) })
        _showsHex = State(initialValue: passage.text == nil)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            HStack {
                Text(role).font(.headline)
                Text(label).font(.caption).lineLimit(1).truncationMode(.middle).help(label)
                Spacer()
                Picker("Presentation", selection: $showsHex) {
                    Text("Text").tag(false).disabled(source == nil)
                    Text("Hex").tag(true)
                }.pickerStyle(.segmented).frame(width: 125)
            }
            Text("Observation \(passage.observation.id) · bytes \(passage.window.start)..<\(passage.window.end) · \(passage.observation.request.encoding.label)")
                .font(.system(.caption, design: .monospaced)).textSelection(.enabled)
            if passage.window.count == 0 {
                ContentUnavailableView("Empty compared range", systemImage: "text.insert",
                    description: Text("Original byte point \(passage.window.start). No bytes on this side."))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if showsHex {
                AtlasHexReaderView(window: passage.window, selection: selection, isEnabled: true,
                    onSelect: { start, end in selection = start..<end },
                    onCopy: { start, end in
                        guard selection == (start..<end),
                              let hex = passage.window.sliceHex(start: start, end: end) else { return }
                        copy(hex, label: "selected original bytes as hex")
                    })
            } else if let source {
                AtlasSourceReader(source: source, navigation: navigation, selection: nil,
                    firstLineStartsHere: passage.window.start == 0,
                    backgroundColor: Monokai.background, foregroundColor: Monokai.color("plain")) {
                    AtlasDocument.style(text: source.text, runs: [])
                }
            }
            if passage.text == nil, passage.window.count > 0 {
                Text("These exact byte boundaries have no verified text presentation. Hex preserves partial characters and malformed bytes.")
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Button("Copy shown hex") { copy(passage.window.originalHex, label: "shown original bytes as hex") }
                if let text = passage.text {
                    Button("Copy shown text") { copy(text, label: "verified shown text") }
                }
                Button("Copy location") { copy(passage.location, label: "observation location") }
                Spacer()
            }.controlSize(.small)
            if !copyNotice.isEmpty { Text(copyNotice).font(.caption).foregroundStyle(.secondary) }
        }.padding(10).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    private func copy(_ value: String, label: String) {
        let pasteboard = NSPasteboard.general
        pasteboard.clearContents()
        copyNotice = pasteboard.setString(value, forType: .string) ? "Copied \(label)." : "Copy could not be completed."
    }
}
