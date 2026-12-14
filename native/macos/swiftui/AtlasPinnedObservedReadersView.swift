import SwiftUI

/// Transferred observed owners keep their descriptors, accepted observations,
/// Find state and selections. Switching tabs only changes presentation; it
/// never reopens a path or converts an extent into a complete captured source.
@MainActor struct AtlasPinnedObservedReadersView: View {
    @Bindable var readers: AtlasPinnedReaders<AtlasObservedReaderPresentation>
    let desk: AtlasReadingDeskModel
    var showsBoth = false
    var searchProject: @MainActor (AtlasObservedReaderPresentation) -> ((AtlasObservedReaderSelectionQuery) -> Void)? = { _ in nil }

    @State private var comparison: AtlasObservedReaderComparisonPresentation?

    var body: some View {
        VStack(spacing: 0) {
            if readers.entries.count == 2 {
                let before = readers.entries[0], after = readers.entries[1]
                HStack {
                    Text("Pinned observations").font(.caption.weight(.semibold))
                    Spacer()
                    Menu("Compare passages") {
                        Button("Compare selections") { compare(before: before, after: after, selections: true) }
                            .disabled(AtlasObservedReaderComparisonInput(before: before.reader.model,
                                after: after.reader.model, selections: true) == nil)
                        Button("Compare visible passages") { compare(before: before, after: after, selections: false) }
                            .disabled(AtlasObservedReaderComparisonInput(before: before.reader.model,
                                after: after.reader.model, selections: false) == nil)
                    }
                    .help("Compare up to 256 KiB of retained original bytes per pin. The first pin is before; the second is after.")
                    .disabled(!before.reader.model.canCompareObservedPassages || !after.reader.model.canCompareObservedPassages)
                }.padding(.horizontal, 8).padding(.vertical, 4).controlSize(.small).background(.bar)
            }
            if showsBoth && readers.entries.count == 2 {
                HSplitView {
                    ForEach(readers.entries) { entry in
                        pane(entry).frame(minWidth: 360, maxWidth: .infinity, maxHeight: .infinity)
                    }
                }
            } else {
                if readers.entries.count > 1 {
                    ScrollView(.horizontal) {
                        HStack(spacing: 6) {
                            ForEach(readers.entries) { entry in
                                Button { readers.select(entry.id) } label: {
                                    Text((entry.label as NSString).lastPathComponent)
                                        .lineLimit(1).truncationMode(.middle)
                                }
                                .buttonStyle(.bordered).controlSize(.small)
                                .tint(readers.selectedID == entry.id ? .accentColor : .secondary)
                                .help(entry.label)
                                .accessibilityLabel("Pinned observed file: " + entry.label)
                                .accessibilityAddTraits(readers.selectedID == entry.id ? .isSelected : [])
                            }
                        }.padding(.horizontal, 8).padding(.vertical, 4)
                    }.frame(height: 32)
                }
                if let entry = readers.selected { pane(entry) }
            }
        }.background(.background)
        .sheet(item: $comparison) { presentation in
            AtlasObservedReaderComparisonView(presentation: presentation)
        }
    }

    private func compare(before: AtlasPinnedReaders<AtlasObservedReaderPresentation>.Entry,
                         after: AtlasPinnedReaders<AtlasObservedReaderPresentation>.Entry,
                         selections: Bool) {
        guard let input = AtlasObservedReaderComparisonInput(before: before.reader.model,
            after: after.reader.model, selections: selections) else { return }
        comparison = .init(beforeLabel: before.label, afterLabel: after.label,
            model: .init(input: input, before: before.reader.model, after: after.reader.model))
    }

    private func pane(_ entry: AtlasPinnedReaders<AtlasObservedReaderPresentation>.Entry) -> some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Image(systemName: "pin.fill")
                Text(entry.label).lineLimit(1).truncationMode(.middle).help(entry.label)
                Spacer(minLength: 0)
                Button { readers.close(entry.id) } label: { Image(systemName: "xmark") }
                    .help("Close this observed reader; other readers keep their observations")
                    .accessibilityLabel("Close pinned observed file: " + entry.label)
            }.font(.caption).controlSize(.small).padding(8).background(.bar)
            AtlasObservedReaderView(presentation: entry.reader, showsCloseButton: false,
                desk: desk, compact: true, searchProject: searchProject(entry.reader))
                .id(entry.id)
        }
    }
}
