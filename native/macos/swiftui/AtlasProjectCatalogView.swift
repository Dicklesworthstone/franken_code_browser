import SwiftUI

/// A real file browser over validated metadata, available before any previews.
/// Labels are the engine's escaped display form; only the parent resolves the
/// selected response-local ID into its current authorized source path.
@MainActor struct AtlasProjectCatalogView: View {
    let catalog: AtlasProjectCatalog
    let entries: [AtlasProjectCatalog.Entry]
    let preparing: Bool
    let canPrepare: Bool
    let hasAtlas: Bool
    let progress: String
    let build: () -> Void
    let cancel: () -> Void
    let refresh: () -> Void
    let showAtlas: () -> Void
    let open: (UInt64) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 10) {
                Label("Project files", systemImage: "folder").font(.headline)
                Spacer()
                if hasAtlas { Button("Show text atlas", action: showAtlas) }
                if preparing {
                    ProgressView().controlSize(.small).accessibilityLabel("Preparing text atlas")
                    Button("Stop previews", action: cancel)
                } else if !hasAtlas {
                    Button("Build text atlas", action: build).disabled(!canPrepare)
                        .help("Prepare bounded source previews explicitly. File reading and search do not require them.")
                }
                Button("Refresh project", action: refresh)
                    .help("Rediscover project membership and retire the old project view")
            }.padding(12)
            Text(catalog.summary).font(.callout).foregroundStyle(.secondary)
                .textSelection(.enabled).padding(.horizontal, 12).padding(.bottom, 6)
            if preparing {
                Text(progress + " You can keep opening files and searching.")
                    .font(.caption).padding(.horizontal, 12).padding(.bottom, 6)
            }
            Text("\(entries.count) files in the current filter · catalog limit \(AtlasProjectCatalog.maximumFiles) · policy: \(catalog.policy)")
                .font(.caption).foregroundStyle(.secondary).padding(.horizontal, 12).padding(.bottom, 8)
            Divider()
            if entries.isEmpty {
                ContentUnavailableView {
                    Label(catalog.entries.isEmpty && catalog.discoveryComplete ? "No catalogued files" : "No files in this view", systemImage: "folder")
                } description: {
                    Text(catalog.discoveryComplete ? "Change the file filter or choose another project."
                        : "Discovery was partial. Unseen files are not known to be absent; refresh or choose a narrower project root.")
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                List(entries) { entry in
                    let route = entry.readerRoute(captureLimit: AtlasReaderLimits.captureBytes)
                    Button { open(entry.id) } label: {
                        HStack(alignment: .top, spacing: 10) {
                            Image(systemName: route == .observed ? "text.magnifyingglass" : "doc.text")
                                .accessibilityHidden(true)
                            VStack(alignment: .leading, spacing: 3) {
                                Text(verbatim: entry.displayPath)
                                    .font(.system(size: 12, design: .monospaced)).lineLimit(2)
                                if route == .observed {
                                    Text("Read in bounded ranges.")
                                        .font(.caption2).foregroundStyle(.secondary)
                                }
                            }
                            Spacer()
                            Text(String(entry.observedBytes) + " bytes")
                                .font(.system(size: 10, design: .monospaced)).foregroundStyle(.secondary)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(route == nil)
                    .accessibilityLabel("Open " + entry.displayPath)
                    .help(route == .observed ? "Read ranges of the current file using its original path bytes"
                        : "Open a new retained source capture")
                }
                .listStyle(.inset)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// The sidebar uses the active catalog's raw identities and reader routes,
/// including files that have no UTF-8 spelling or complete-capture preview.
@MainActor struct AtlasCatalogFileList: View {
    let entries: [AtlasProjectCatalog.Entry]
    let earlier: Bool
    let open: (AtlasProjectCatalog.Entry) -> Void
    @State private var selectedPage = 1

    var body: some View {
        let size = AtlasCatalogNavigation.pageSize
        let pageCount = max(1, (entries.count + size - 1) / size)
        let page = min(max(1, selectedPage), pageCount)
        let start = (page - 1) * size, end = min(start + size, entries.count)
        VStack(spacing: 0) {
            List {
                Section("\(earlier ? "Earlier atlas files" : "Project files") · \(entries.count)") {
                    ForEach(entries[start..<end]) { entry in
                        let route = entry.readerRoute(captureLimit: AtlasReaderLimits.captureBytes)
                        Button { open(entry) } label: {
                            Text(verbatim: entry.displayPath)
                                .font(.system(size: 11, design: .monospaced))
                                .lineLimit(2)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .disabled(route == nil)
                        .accessibilityLabel("Open " + entry.displayPath)
                        .help(route == .observed ? "Read the current file in bounded ranges"
                            : "Open a retained source capture")
                    }
                }
            }.listStyle(.sidebar).id(page)
            if pageCount > 1 {
                HStack {
                    Button { selectedPage = page - 1 } label: { Image(systemName: "chevron.left") }
                        .disabled(page == 1).accessibilityLabel("Previous file page")
                    Spacer()
                    Text("Page")
                    TextField("Page", value: Binding(get: { page }, set: { selectedPage = min(max(1, $0), pageCount) }),
                        format: .number.grouping(.never))
                        .frame(width: 42).multilineTextAlignment(.trailing)
                        .accessibilityLabel("File page number")
                    Text("of \(pageCount)")
                    Spacer()
                    Button { selectedPage = page + 1 } label: { Image(systemName: "chevron.right") }
                        .disabled(page == pageCount).accessibilityLabel("Next file page")
                }.font(.caption).controlSize(.small).padding(8)
            }
        }
    }
}
