import AppKit
import QuartzCore

// Run with the production retained surface and its ordinary CPU acceptance path.
// Metal submission does not participate in directory path construction.
@main struct AtlasDirectoryPathTests {
    @MainActor static func appearanceRetainsSceneIdentity() {
        let text = "fn same_source() { /* retained */ }\n"
        let capture = AtlasHighlightCapture(schema: "fcb.source-document/1", text: text,
            runs: [.init(start: "0", length: String(text.utf16.count), role: "keyword")])
        let document = AtlasDocument(path: "src/theme.rs", capture: capture)!, tile = document.tiles[0]
        tile.rect = CGRect(x: 5, y: 5, width: 300, height: 65)
        tile.parcelRect = CGRect(x: 0, y: 0, width: 310, height: 75); tile.parcelFirst = true
        tile.prepareRaster(pixelBudget: 32768)
        let raster = tile.raster!, mutation = AtlasTextTile.renderMutationEpoch
        let metadata = [AtlasProjectCatalog.Entry(id: 1, rawPath: Array(tile.path.utf8), displayPath: tile.path,
            sourcePath: tile.path, observedBytes: UInt64(text.utf8.count), x: 0, y: 0, width: 310, height: 75)]
        let surface = AtlasRetainedSurface(metalEnabled: false), revision = UUID()
        let geometry = AtlasParcelDisplayGeometry(entries: metadata, revision: revision)!
        surface.frame = CGRect(x: 0, y: 0, width: 320, height: 180)
        func update(_ palette: AtlasAppearancePalette) {
            surface.update(tiles: [tile], revision: revision, scale: 1, offset: .zero,
                selectedPath: tile.path, hitPaths: [tile.path], preparedMetadata: geometry, palette: palette)
        }
        update(.canonical)
        let installs = surface.metrics.installs, metadataInstalls = surface.metrics.metadataInstalls
        let path = surface.retainedMetadataPath, rect = tile.rect
        for palette in [AtlasAppearancePalette.light, .dark, .highContrastLight, .highContrastDark] {
            update(palette)
            surface.prepareDetailPass()
            precondition(surface.metrics.installs == installs && surface.metrics.metadataInstalls == metadataInstalls,
                         "appearance must not reinstall the source scene or metadata layout")
            precondition(surface.retainedMetadataPath == path && tile.rect == rect)
            precondition(tile.raster === raster && AtlasTextTile.renderMutationEpoch == mutation,
                         "canonical source caches and retained glyph geometry remain immutable")
            precondition(surface.retainedOverviewImages.allSatisfy { !$0.visible },
                         "canonical dark overview pixels must never cover a themed frame")
            precondition(surface.retainedTransitionImage != nil || !surface.retainedDetailImages.isEmpty,
                         "a themed CPU frame must retain readable source coverage")
            precondition(AtlasAppearanceColor(surface.layer!.backgroundColor!) == palette.background)
        }
        update(.canonical)
        precondition(surface.retainedOverviewImages.contains { $0.image === raster && $0.visible },
                     "canonical appearance can reuse its original overview image")
        surface.stopClock()
    }

    @MainActor static func main() {
        _ = NSApplication.shared
        let capture = AtlasHighlightCapture(schema: "fcb.source-document/1", text: "let source = 1\n",
            runs: [.init(start: "0", length: "15", role: "keyword")])
        guard let document = AtlasDocument(path: "root/nested/leaf/file.swift", capture: capture),
              let tile = document.tiles.first else { preconditionFailure("source fixture") }
        let parcel = CGRect(x: 0, y: 0, width: 500, height: 300)
        tile.rect = parcel.insetBy(dx: 5, dy: 5); tile.parcelRect = parcel; tile.parcelFirst = true
        let surface = AtlasRetainedSurface(metalEnabled: false)
        surface.frame = CGRect(x: 0, y: 0, width: 200, height: 100)
        let revision = UUID()
        func update(_ scale: Double, _ offset: CGPoint, selected: Bool = false) {
            surface.update(tiles: [tile], revision: revision, scale: scale, offset: offset,
                           selectedPath: selected ? tile.path : nil, hitPaths: [])
        }
        func shapes(_ layer: CALayer) -> [CAShapeLayer] {
            (layer as? CAShapeLayer).map { [$0] } ?? (layer.sublayers ?? []).flatMap(shapes)
        }
        func boundaries() -> [CAShapeLayer] {
            guard let layer = surface.layer else { preconditionFailure("retained root layer") }
            return shapes(layer).filter { $0.superlayer?.zPosition == 2.2 }
        }
        var checks = 0
        func verify(_ scale: Double) {
            let layers = boundaries().sorted { ($0.path?.boundingBox.minX ?? -1) < ($1.path?.boundingBox.minX ?? -1) }
            precondition(layers.count == 3, "three real directory ancestors")
            for (index, layer) in layers.enumerated() {
                let depth = index + 1
                let width = min((depth <= 2 ? 2.0 : 1.25) / scale, 3.75)
                let inset = min((1 + Double(depth) * 1.75) / scale, 5 - width, 75)
                let expected = CGPath(rect: CGRect(x: inset, y: inset,
                    width: 500 - 2 * inset, height: 300 - 2 * inset), transform: nil)
                precondition(!layer.isHidden && layer.path == expected,
                             "visible directory must restore current-scale ancestor geometry")
                precondition(layer.lineWidth == width)
                precondition(inset + width <= 5, "directory stroke must stay outside source text")
                precondition(layer.strokeColor != nil)
                checks += 1
            }
            let fileBorders = shapes(surface.layer!).filter { $0.zPosition == 2 }
            precondition(fileBorders.isEmpty, "file outlines are retained border layers, not stroked paths")
            let fileOutline = (surface.layer!.sublayers ?? []).flatMap { $0.sublayers ?? [] }
                .first { $0.zPosition == 2 && !($0 is CAShapeLayer) }
            precondition(fileOutline != nil && fileOutline!.borderWidth < 5,
                         "file border must stay inside its text-free parcel gutter")
        }
        update(1, CGPoint(x: -4000, y: -4000))
        precondition(boundaries().count == 3 && boundaries().allSatisfy { $0.isHidden && $0.path == nil },
                     "initially hidden directories need no geometry")
        update(1, .zero); verify(1)
        let colors = surface.retainedDirectoryColors
        let initial = boundaries().map { $0.path }
        update(2, CGPoint(x: -4000, y: -4000))
        precondition(boundaries().allSatisfy(\.isHidden))
        precondition(zip(boundaries(), initial).allSatisfy { $0.path == $1 },
                     "hidden directory geometry must remain retained instead of rebuilding")
        update(2, .zero); verify(2) // Pure pan: scale is unchanged, stale paths must refresh.
        update(0.01, .zero)
        precondition(boundaries().allSatisfy(\.isHidden), "sub-threshold boundaries stay hidden")
        update(0.2, .zero); verify(0.2)
        update(0.4, CGPoint(x: -4000, y: -4000))
        surface.frame.size = CGSize(width: 300, height: 200)
        update(0.4, .zero, selected: true); verify(0.4)
        precondition(surface.retainedDirectoryColors == colors, "selection and camera preserve colors")
        surface.stopClock()
        metadataResidency()
        visibleDirectoryLayers()
        directoryCaptionTransition()
        appearanceRetainsSceneIdentity()
        print("Directory path regression passed: \(checks) exact visible states, pure-pan re-entry, threshold, resize and selection")
    }

    @MainActor static func directoryCaptionTransition() {
        let entries: [AtlasProjectCatalog.Entry] = (0..<32).map { i in
            let path = "Sources/f\(i).swift"
            return .init(id: UInt64(i + 1), rawPath: Array(path.utf8), displayPath: path,
                sourcePath: path, observedBytes: 9, x: Double(i % 8 * 20), y: Double(i / 8 * 20),
                width: 20, height: 20)
        }
        let revision = UUID(), geometry = AtlasParcelDisplayGeometry(entries: entries, revision: revision)!
        let surface = AtlasRetainedSurface(metalEnabled: false)
        surface.frame = CGRect(x: 0, y: 0, width: 200, height: 100)
        func present(scale: Double) {
            surface.update(tiles: [], revision: revision, scale: scale, offset: .zero, selectedPath: nil,
                hitPaths: [], preparedMetadata: geometry)
            for _ in 0..<32 where surface.hasPendingCPUDetail { surface.prepareDetailPass() }
        }
        present(scale: 1)
        let overview = surface.retainedCaptionImages.filter(\.visible)
        precondition(overview.count == 1 && geometry.metadataLabels[overview[0].path] == "Sources · 32 mapped files")
        present(scale: 4)
        let filenames = surface.retainedCaptionImages.filter(\.visible)
        precondition(!filenames.isEmpty && filenames.allSatisfy { $0.path != overview[0].path })
        present(scale: 1)
        precondition(surface.retainedCaptionImages.first(where: \.visible)?.image === overview[0].image,
                     "Returning to the overview reuses its caption without rebuilding source or geometry")
        surface.stopClock()
    }

    @MainActor static func visibleDirectoryLayers() {
        let layout = UUID(), content = UUID()
        let rows = (0..<1024).map { i in
            let path = "folder-\(i)/source.rs"
            return AtlasProjectCatalog.Entry(id: UInt64(i + 1), rawPath: Array(path.utf8), displayPath: path,
                sourcePath: path, observedBytes: 1, x: Double(i * 200), y: 0, width: 100, height: 80)
        }
        let geometry = AtlasParcelDisplayGeometry(entries: rows, revision: layout)!
        let surface = AtlasRetainedSurface(metalEnabled: false)
        surface.frame = CGRect(x: 0, y: 0, width: 90, height: 60)
        func show(_ x: Double, scale: Double = 1) {
            surface.update(tiles: [], revision: layout, scale: scale, offset: CGPoint(x: -x * scale, y: 0),
                selectedPath: nil, hitPaths: [], preparedMetadata: geometry, contentRevision: content)
        }
        show(0)
        precondition(surface.retainedDirectoryRects.count == rows.count && surface.attachedDirectoryCount == 1
            && surface.retainedDirectoryDrawnPaths == ["folder-0"] && surface.metrics.directoryLayersCreated == 1)
        show(200_000)
        precondition(surface.attachedDirectoryCount == 1 && surface.retainedDirectoryDrawnPaths == ["folder-1000"]
            && surface.metrics.directoryLayersCreated == 2, "A pan replaces only the onscreen directory layer")
        show(200_000, scale: 0.1)
        precondition(surface.attachedDirectoryCount == 0 && surface.retainedDirectoryDrawnPaths.isEmpty
            && surface.metrics.directoryLayersCreated == 2, "Sub-threshold outlines consume no layers")
        show(0)
        precondition(surface.retainedDirectoryDrawnPaths == ["folder-0"] && surface.attachedDirectoryCount == 1)
        surface.stopClock()
    }

    @MainActor static func metadataResidency() {
        func entry(_ id: UInt64, _ raw: [UInt8], _ x: Double) -> AtlasProjectCatalog.Entry {
            .init(id: id, rawPath: raw, displayPath: String(decoding: raw, as: UTF8.self),
                sourcePath: String(bytes: raw, encoding: .utf8), observedBytes: 12,
                x: x, y: 0, width: 150, height: 120)
        }
        let composed = "src/é.rs", decomposed = "src/e\u{301}.rs"
        let metadata = [entry(1, Array(composed.utf8), 0), entry(2, Array(decomposed.utf8), 160),
            entry(3, [115, 114, 99, 47, 255, 46, 114, 115], 320)]
        let surface = AtlasRetainedSurface(metalEnabled: false)
        surface.frame = CGRect(x: 0, y: 0, width: 500, height: 200)
        let layout = UUID(), cold = UUID(), hot = UUID(), evicted = UUID()
        let geometry = AtlasParcelDisplayGeometry(entries: metadata, revision: layout)!
        surface.update(tiles: [], revision: UUID(), scale: 1, offset: .zero, selectedPath: nil,
            hitPaths: [], preparedMetadata: geometry, contentRevision: cold)
        precondition(surface.metrics.metadataInstalls == 0, "Geometry prepared for an older layout must never become visible")
        var receipts: [(UUID, UUID, Double, CGPoint)] = []
        var legacyLayouts: [UUID] = []
        surface.onPresentedContent = { receipts.append(($0, $1, $2, $3)) }
        surface.onPresentedFrame = { revision, _, _ in legacyLayouts.append(revision) }
        func drainReceipts() {
            let deadline = Date(timeIntervalSinceNow: 1)
            while surface.hasPendingContentNotification && Date() < deadline {
                _ = RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.001))
            }
            precondition(!surface.hasPendingContentNotification, "bounded deferred receipt must drain")
        }
        surface.update(tiles: [], revision: layout, scale: 1, offset: .zero,
            selectedPath: composed, hitPaths: [], preparedMetadata: geometry, contentRevision: cold)
        precondition(surface.metrics.metadataParcels == 3 && surface.retainedMetadataRects.count == 3,
                     "every cold raw file remains visible, including distinct canonical Unicode spellings")
        precondition(surface.metrics.overviewAssignments == 0 && surface.metrics.captionRasters == 0,
                     "publishing metadata must not create source tiles or shape every filename")
        precondition(receipts.isEmpty && surface.hasPendingContentNotification,
                     "CPU acceptance must not mutate observable residency during updateNSView")
        drainReceipts()
        precondition(receipts.last?.0 == layout && receipts.last?.1 == cold,
                     "an empty resident set must acknowledge metadata so first viewport demand can run")
        for file in metadata {
            precondition(surface.retainedMetadataPath!.contains(CGPoint(x: file.x + file.width / 2, y: file.height / 2)))
        }
        precondition(surface.retainedMetadataSelectionPath!.contains(CGPoint(x: 75, y: 60)))
        precondition(!surface.retainedMetadataSelectionPath!.contains(CGPoint(x: 235, y: 60)))
        let markerBuilds = surface.metrics.metadataMarkerBuilds
        surface.update(tiles: [], revision: layout, scale: 1, offset: CGPoint(x: -20, y: -10),
            selectedPath: composed, hitPaths: [], preparedMetadata: geometry, contentRevision: cold)
        precondition(surface.metrics.metadataMarkerBuilds == markerBuilds,
                     "panning reuses marker geometry instead of rebuilding hit paths")
        surface.update(tiles: [], revision: layout, scale: 2, offset: .zero,
            selectedPath: composed, hitPaths: [], preparedMetadata: geometry, contentRevision: cold)
        precondition(surface.metrics.metadataMarkerBuilds == markerBuilds, "zoom only changes retained marker stroke width")
        surface.update(tiles: [], revision: layout, scale: 1, offset: .zero,
            selectedPath: decomposed, hitPaths: [], preparedMetadata: geometry, contentRevision: cold)
        precondition(surface.retainedMetadataSelectionPath!.contains(CGPoint(x: 235, y: 60)))
        precondition(!surface.retainedMetadataSelectionPath!.contains(CGPoint(x: 75, y: 60)),
                     "selection compares native bytes rather than canonical String equality")
        precondition(surface.metrics.contentNotificationsScheduled == 2,
                     "three camera/selection updates share one queued main-thread drain")
        drainReceipts()
        precondition(receipts.count == 2 && receipts.last?.2 == 1 && receipts.last?.3 == CGPoint.zero,
                     "the deferred callback reports only the newest accepted camera")

        let text = "let late = 1\n"
        let capture = AtlasHighlightCapture(schema: "fcb.source-document/1", text: text,
            runs: [.init(start: "0", length: String(text.utf16.count), role: "keyword")])
        let document = AtlasDocument(path: composed, capture: capture)!
        let tile = document.tiles[0]
        tile.parcelRect = CGRect(x: 0, y: 0, width: 150, height: 120)
        tile.rect = tile.parcelRect!.insetBy(dx: 4, dy: 4); tile.parcelFirst = true
        let metadataPath = surface.retainedMetadataPath
        // Real caption bitmaps, including the two different native spellings.
        for _ in 0..<32 where surface.hasPendingCPUDetail { surface.prepareDetailPass() }
        let images = Dictionary(uniqueKeysWithValues: surface.retainedCaptionImages.map { ($0.path, $0.image) })
        precondition(images.count == 3 && surface.retainedDirectoryDrawnPaths == ["src"])
        let directoryLayers = surface.metrics.directoryLayersCreated
        let camera = CGPoint(x: 17, y: -9)
        surface.update(tiles: [tile], revision: layout, scale: 1.5, offset: camera,
            selectedPath: composed, hitPaths: [], preparedMetadata: geometry, contentRevision: hot)
        drainReceipts()
        precondition(surface.metrics.metadataInstalls == 1 && surface.retainedMetadataPath == metadataPath,
                     "source arrival does not rebuild or move the metadata map")
        precondition(receipts.last?.0 == layout && receipts.last?.1 == hot &&
                     receipts.last?.2 == 1.5 && receipts.last?.3 == camera)
        precondition(surface.retainedCaptionImages.count == images.count &&
            surface.retainedCaptionImages.allSatisfy { images[$0.path] === $0.image },
            "streaming a source must preserve previously drawn catalog filename images")
        precondition(surface.metrics.directoryLayersCreated == directoryLayers &&
            surface.retainedDirectoryDrawnPaths == ["src"], "directory geometry survived source arrival")
        surface.prepareDetailPass()
        surface.update(tiles: [], revision: layout, scale: 1.5, offset: camera,
            selectedPath: nil, hitPaths: [], preparedMetadata: geometry, contentRevision: evicted)
        drainReceipts()
        precondition(surface.retainedDetailImages.isEmpty && surface.retainedOverviewImages.isEmpty,
                     "content eviction clears caches keyed by old tile array slots")
        precondition(surface.metrics.metadataInstalls == 1 && surface.retainedMetadataRects.count == 3)
        precondition(surface.metrics.directoryLayersCreated == directoryLayers &&
            surface.retainedCaptionImages.count == images.count &&
            surface.retainedCaptionImages.allSatisfy { images[$0.path] === $0.image },
            "evicting tiles keeps layout-qualified directory layers and filename images")
        precondition(surface.retainedMetadataSelectionPath == nil, "eviction cannot leave a cleared selection marked")
        precondition(receipts.last?.1 == evicted && legacyLayouts.allSatisfy { $0 == layout },
                     "content receipts advance independently of navigation history")

        let many = (0..<20_000).map { index -> AtlasProjectCatalog.Entry in
            let name = "file-\(index).rs"
            return .init(id: UInt64(index + 1), rawPath: Array(name.utf8), displayPath: name,
                sourcePath: name, observedBytes: 0, x: Double(index % 200) * 10,
                y: Double(index / 200) * 10, width: 10, height: 10)
        }
        let rasters = surface.metrics.captionRasters
        let largeLayout = UUID()
        let largeGeometry = AtlasParcelDisplayGeometry(entries: many, revision: largeLayout)!
        surface.update(tiles: [], revision: largeLayout, scale: 0.2, offset: .zero,
            selectedPath: nil, hitPaths: [], preparedMetadata: largeGeometry, contentRevision: UUID())
        precondition(surface.metrics.metadataParcels == 20_000 && surface.retainedMetadataRects.count == 20_000)
        precondition(surface.retainedMetadataPath!.contains(CGPoint(x: 1995, y: 995)),
                     "the last cold file is present without any source preparation")
        precondition(surface.metrics.metadataCaptionVisits <= AtlasRetainedSurface.maximumMetadataCaptionVisits)
        precondition(surface.retainedCaptionImages.isEmpty && surface.retainedDirectoryRects.isEmpty,
                     "response-local caption and directory identities must retire on layout replacement")
        precondition(surface.metrics.captionRasters == rasters && surface.metrics.requestedCaptions == 0,
                     "an overview never shapes the complete metadata catalog")
        surface.update(tiles: [], revision: UUID(), scale: 1, offset: .zero,
            selectedPath: nil, hitPaths: [], contentRevision: UUID())
        precondition(surface.retainedMetadataRects.isEmpty, "an empty scope replaces prior geometry")
        drainReceipts()
        surface.stopClock()
    }
}
