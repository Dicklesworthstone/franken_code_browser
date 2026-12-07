import Foundation
#if canImport(CoreGraphics)
import CoreGraphics
#endif

/// Standalone metadata-only regression suite. Compile with AtlasProjectCatalog.swift;
/// no native window, source transport, GPU, or timing threshold is involved.
@main enum AtlasViewportAdmissionTests {
    static func main() {
        prunesUnreadableCatalogsAtTheRoot()
        keepsAnIsolatedReadableParcel()
        doesNotCombineDifferentLeavesIntoACandidate()
        preservesInclusiveAdmissionBoundaries()
        matchesIndependentFlatAdmission()
        preservesNearestBranchAndLeafOrder()
        preservesMetadataNavigation()
        respectsCandidateBudgetAndResetsMetrics()
        print("Atlas viewport admission regressions passed")
    }

    private static func require(_ value: @autoclosure () -> Bool, _ message: String) {
        if !value() { fatalError(message) }
    }

    private static func entry(_ id: UInt64, x: Double = 0, y: Double = 0,
        width: Double, height: Double) -> AtlasProjectCatalog.Entry {
        let path = "file-\(id).rs"
        return .init(id: id, rawPath: Array(path.utf8), displayPath: path,
            sourcePath: path, observedBytes: 128, x: x, y: y, width: width, height: height)
    }

    private static func flatAdmission(_ entries: [AtlasProjectCatalog.Entry], viewport: CGRect,
        scale: Double, readerOnly: Set<UInt64> = [], eligible: (UInt64) -> Bool) -> Set<UInt64> {
        Set(entries.compactMap { entry in
            let rect = AtlasViewportIndex.rect(entry)
            guard !readerOnly.contains(entry.id), rect.intersects(viewport),
                  rect.width * scale >= 48, rect.height * scale >= 32,
                  rect.width * scale * rect.height * scale >= 4096,
                  eligible(entry.id) else { return nil }
            return entry.id
        })
    }

    private static func catalog(width: Double, height: Double) -> [AtlasProjectCatalog.Entry] {
        (0..<AtlasProjectCatalog.maximumFiles).map { ordinal in
            entry(UInt64(ordinal + 1), x: Double(ordinal % 200) * 1000,
                y: Double(ordinal / 200) * 1000, width: width, height: height)
        }
    }

    private static var wholeCatalog: CGRect {
        CGRect(x: -1, y: -1, width: 201_000, height: 101_000)
    }

    private static func prunesUnreadableCatalogsAtTheRoot() {
        // Each union spans the full catalog. Only per-leaf bounds can reject
        // the complete tree before examining thousands of individual parcels.
        for (width, height) in [(1.0, 1.0), (47.0, 200.0), (200.0, 31.0), (64.0, 32.0)] {
            let index = AtlasViewportIndex(entries: catalog(width: width, height: height))
            var metrics = AtlasViewportIndex.CandidateMetrics()
            var eligibilityCalls = 0
            let result = index.candidates(in: wholeCatalog, scale: 1, metrics: &metrics) { _ in
                eligibilityCalls += 1
                return true
            }
            require(result.isEmpty, "unreadable parcels cannot request source previews")
            require(metrics.visitedNodes == 1, "an unreadable 20,000-file catalog must stop at its root")
            require(metrics.examinedLeaves == 0, "root rejection must not scan leaf parcels")
            require(eligibilityCalls == 0, "root rejection must not probe source eligibility")
        }
    }

    private static func keepsAnIsolatedReadableParcel() {
        var entries = catalog(width: 1, height: 1)
        let last = entries.count - 1
        entries[last] = entry(UInt64(last + 1), x: 199_000, y: 99_000, width: 64, height: 64)
        let index = AtlasViewportIndex(entries: entries)
        var metrics = AtlasViewportIndex.CandidateMetrics()
        let result = index.candidates(in: wholeCatalog, scale: 1, metrics: &metrics) { _ in true }
        require(result == [UInt64(last + 1)], "a distant readable leaf must survive every ancestor bound")
        require(metrics.visitedNodes <= 64, "unreadable sibling subtrees must be rejected without a full walk")
        require(metrics.examinedLeaves <= 8, "only the readable leaf's terminal bucket needs examination")

        let readerOnly = AtlasViewportIndex(entries: entries, readerOnly: [UInt64(last + 1)])
        let hidden = readerOnly.candidates(in: wholeCatalog, scale: 1, metrics: &metrics) { _ in true }
        require(hidden.isEmpty && metrics.visitedNodes == 1 && metrics.examinedLeaves == 0,
            "reader-only parcels must not inflate preview-tree admission bounds")
    }

    private static func doesNotCombineDifferentLeavesIntoACandidate() {
        // The widest and tallest members are individually unreadable. Their
        // independent maxima may keep a branch alive but cannot admit a leaf.
        let entries = [
            entry(1, width: 4096, height: 1),
            entry(2, x: 5000, width: 1, height: 4096),
            entry(3, x: 5100, width: 64, height: 64)
        ]
        let viewport = CGRect(x: -1, y: -1, width: 10_000, height: 10_000)
        let index = AtlasViewportIndex(entries: entries)
        var eligibility: [UInt64] = []
        let result = index.candidates(in: viewport, scale: 1) {
            eligibility.append($0)
            return true
        }
        require(result == [3] && eligibility == [3], "leaf admission must still enforce all three thresholds")
    }

    private static func preservesInclusiveAdmissionBoundaries() {
        let cases: [(Double, Double, Double)] = [
            (48.0.nextDown, 100, 1), (48, 100, 1), (48.0.nextUp, 100, 1),
            (200, 32.0.nextDown, 1), (200, 32, 1), (200, 32.0.nextUp, 1),
            (64.0.nextDown, 64, 1), (64, 64, 1), (64.0.nextUp, 64, 1),
            (128, 128, 0.5), (32, 32, 2),
            (64, 64, Double.leastNonzeroMagnitude), (64, 64, Double.greatestFiniteMagnitude),
            (6.4e-299, 6.4e-299, 1e300),
            // Same-order leaf arithmetic yields exactly 4096; multiplying
            // an unscaled area first rounds below the inclusive threshold.
            (73.21, 82.84, 0.8218162519127523)
        ]
        let viewport = CGRect(x: -1, y: -1, width: 1000, height: 1000)
        for (width, height, scale) in cases {
            let entries = [entry(1, width: width, height: height)]
            let index = AtlasViewportIndex(entries: entries)
            let expected = flatAdmission(entries, viewport: viewport, scale: scale) { _ in true }
            let actual = index.candidates(in: viewport, scale: scale) { _ in true }
            require(Set(actual) == expected, "leaf admission must survive exactly at each inclusive threshold")
        }

        let width = 73.21, height = 82.84, scale = 0.8218162519127523
        require(width * scale * height * scale >= 4096, "rounding fixture must be leaf-admissible")
        require(width * height * scale * scale < 4096, "rounding fixture must distinguish reassociated area")
        let index = AtlasViewportIndex(entries: [entry(1, width: width, height: height)])
        require(index.candidates(in: viewport, scale: scale) { _ in true } == [1],
            "retained area bounds must not change floating-point admission at a threshold")
    }

    private static func matchesIndependentFlatAdmission() {
        var entries: [AtlasProjectCatalog.Entry] = []
        let widths = [1.0, 47, 48, 63, 64, 96, 128, 512]
        let heights = [1.0, 31, 32, 48, 64, 96, 128, 512]
        for ordinal in 0..<1000 {
            entries.append(entry(UInt64(ordinal + 1),
                x: Double((ordinal * 139) % 4000) - 2000,
                y: Double((ordinal * 283) % 4000) - 2000,
                width: widths[ordinal % widths.count],
                height: heights[(ordinal / widths.count) % heights.count]))
        }
        let readerOnly = Set(entries.filter { $0.id.isMultiple(of: 7) }.map(\.id))
        let index = AtlasViewportIndex(entries: entries, readerOnly: readerOnly)
        let viewports = [
            CGRect(x: -3000, y: -3000, width: 6000, height: 6000),
            CGRect(x: -300, y: -500, width: 900, height: 700),
            CGRect(x: 1800, y: 1500, width: 500, height: 800),
            CGRect(x: 20_000, y: 20_000, width: 50, height: 50)
        ]
        for viewport in viewports {
            for scale in [0.125, 0.5, 1.0, 2.0, 16.0] {
                var metrics = AtlasViewportIndex.CandidateMetrics()
                var eligibilityCalls: [UInt64] = []
                let eligible: (UInt64) -> Bool = { !$0.isMultiple(of: 5) }
                let expected = flatAdmission(entries, viewport: viewport, scale: scale,
                    readerOnly: readerOnly, eligible: eligible)
                let actual = index.candidates(in: viewport, scale: scale, metrics: &metrics) { id in
                    eligibilityCalls.append(id)
                    return eligible(id)
                }
                require(Set(actual) == expected, "retained hierarchy must agree with flat per-file admission")
                require(Set(actual).count == actual.count, "one parcel must be returned at most once")
                require(Set(eligibilityCalls).count == eligibilityCalls.count, "eligibility must be called once per admitted leaf")
                let geometricallyAdmitted = flatAdmission(entries, viewport: viewport, scale: scale,
                    readerOnly: readerOnly) { _ in true }
                require(Set(eligibilityCalls) == geometricallyAdmitted, "pruning must preserve eligibility callback coverage")
                let repeated = index.candidates(in: viewport, scale: scale, eligible: eligible)
                require(repeated == actual, "an identical query must retain candidate order")
                require(metrics.visitedNodes <= 16_384 && metrics.examinedLeaves <= entries.count,
                    "query counters must stay within the retained traversal bounds")
            }
        }
    }

    private static func preservesNearestBranchAndLeafOrder() {
        // Two terminal buckets with unambiguous distance from the viewport
        // center. IDs deliberately disagree with input/paint order.
        let ids: [UInt64] = [90, 10, 80, 20, 70, 30, 60, 40, 50, 5]
        let entries = ids.enumerated().map { ordinal, id in
            entry(id, x: Double(ordinal) * 100, width: 64, height: 64)
        }
        let index = AtlasViewportIndex(entries: entries)
        let viewport = CGRect(x: -10, y: -10, width: 1200, height: 100)
        let actual = index.candidates(in: viewport, scale: 1) { _ in true }
        require(actual == Array(ids[5...]) + Array(ids[..<5]),
            "nearer branches must still precede farther ones and preserve terminal leaf order")
        let filtered = index.candidates(in: viewport, scale: 1) { $0 != 60 }
        require(filtered == actual.filter { $0 != 60 }, "eligibility must not reorder the remaining candidates")
    }

    private static func preservesMetadataNavigation() {
        let entries = [
            entry(90, width: 1, height: 1),
            entry(1, width: 1, height: 1),
            entry(50, x: 100, width: 1, height: 1),
            entry(40, y: 100, width: 1, height: 1)
        ]
        let index = AtlasViewportIndex(entries: entries, readerOnly: [1, 50])
        let point = CGPoint(x: 0.5, y: 0.5)
        require(index.candidates(in: wholeCatalog, scale: 1) { _ in true }.isEmpty,
            "tiny metadata parcels do not request previews")
        require(index.file(at: point, query: .hit) == 1, "topmost raw ordinal wins overlapping metadata hits")
        require(index.file(at: point, query: .nearest) == 90, "nearest ties retain first raw ordinal")
        require(index.file(at: point, query: .neighbor(.right)) == 50, "reader-only neighbors remain reachable")
        require(index.file(at: point, query: .neighbor(.down)) == 40, "tiny vertical neighbors remain reachable")
        require(index.ordinal(at: point, direction: .right) == 2, "keyboard navigation keeps catalog ordinals")
        require(index.file(at: CGPoint(x: 100.5, y: 0.5), query: .neighbor(.left)) == 90,
            "directional ties retain first raw ordinal across preview and reader-only roots")
    }

    private static func respectsCandidateBudgetAndResetsMetrics() {
        let entries = (0..<5000).map { ordinal in
            entry(UInt64(ordinal + 1), x: Double(ordinal % 100) * 100,
                y: Double(ordinal / 100) * 100, width: 64, height: 64)
        }
        let index = AtlasViewportIndex(entries: entries)
        var metrics = AtlasViewportIndex.CandidateMetrics()
        let viewport = CGRect(x: -1, y: -1, width: 10_001, height: 5001)
        let result = index.candidates(in: viewport, scale: 1, metrics: &metrics) { _ in true }
        require(result.count == 4096 && Set(result).count == 4096, "admission must retain its candidate cap")
        require(metrics.visitedNodes <= 16_384 && metrics.examinedLeaves == 4096,
            "query must stop once its candidate budget is filled")
        let empty = AtlasViewportIndex(entries: [])
        require(empty.candidates(in: viewport, scale: 1, metrics: &metrics) { _ in true }.isEmpty,
            "an empty index cannot produce candidates")
        require(metrics.visitedNodes == 0 && metrics.examinedLeaves == 0, "an empty query resets prior work counts")
        let readerOnly = AtlasViewportIndex(entries: [entry(1, width: 64, height: 64)], readerOnly: [1])
        require(readerOnly.candidates(in: viewport, scale: 1, metrics: &metrics) { _ in true }.isEmpty,
            "an exclusively reader-only index has no preview root")
        require(metrics.visitedNodes == 0 && metrics.examinedLeaves == 0, "reader-only queries have no preview work")
    }
}
