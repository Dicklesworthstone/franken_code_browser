import Foundation
import CoreGraphics
import CoreText
import CryptoKit

/// Capture-verified source rows or explicitly qualified Markdown block geometry.
/// Neither kind claims substring glyph bounds: source replay has no character-to-
/// glyph map, and upstream Markdown exposes enclosing original-source blocks.
struct AtlasMatch {
    let sourceRange: NSRange
    let rowRects: [CGRect]
    let focusRect: CGRect
    var mapsEnclosingBlocks = false
    /// The entire original range was proved even when only part of its
    /// geometry fits the renderer. The first row remains the navigation target.
    var bandsComplete = true

    private static let bandLimit = 256
    private struct BandKey: Hashable {
        let x, y, width, height: CGFloat
        init(_ rect: CGRect) {
            x = rect.minX; y = rect.minY; width = rect.width; height = rect.height
        }
    }

    /// Keep report order when all bands fit. When they exceed the renderer
    /// budget, first represent the verified files, then spend spare slots in
    /// report order. Use native path bytes so canonical Unicode equivalents
    /// remain different files.
    static func overlayRows(_ results: [(path: [UInt8], match: AtlasMatch)]) -> (rows: [CGRect], limited: Bool) {
        var rows: [CGRect] = []
        var seen: Set<BandKey> = []
        func append(_ rect: CGRect) {
            if rows.count < bandLimit, seen.insert(BandKey(rect)).inserted { rows.append(rect) }
        }
        var overflow = false
        scan: for result in results {
            for rect in result.match.rowRects {
                if rows.count == bandLimit, !seen.contains(BandKey(rect)) {
                    overflow = true
                    break scan
                }
                append(rect)
            }
        }
        guard overflow else { return (rows, results.contains { !$0.match.bandsComplete }) }

        var files: Set<[UInt8]> = []
        var representatives: [CGRect] = []
        for result in results {
            if let first = result.match.rowRects.first, files.insert(result.path).inserted {
                representatives.append(first)
            }
        }
        rows.removeAll(keepingCapacity: true)
        seen.removeAll(keepingCapacity: true)
        if representatives.count > bandLimit {
            // Include the first and last file and space the others across the
            // same stable report order, independent of a file's hit density.
            for i in 0..<bandLimit { append(representatives[i * (representatives.count - 1) / (bandLimit - 1)]) }
        } else { for rect in representatives { append(rect) } }
        fill: for result in results {
            for rect in result.match.rowRects {
                if rows.count == bandLimit { break fill }
                append(rect)
            }
        }
        return (rows, true)
    }

    /// Keep the accepted reader's exact bands visible even when earlier hits
    /// already fill the shared renderer budget. The input rows stay in report order.
    func highlightedRows(in reportRows: [CGRect]) -> [CGRect] {
        var result = Array(rowRects.prefix(256))
        for row in reportRows {
            if result.count == 256 { break }
            if !rowRects.contains(row) { result.append(row) }
        }
        return result
    }

    /// Hash and map a captured file once for all occurrences. Result order and
    /// per-occurrence refusal are identical to resolving each range separately.
    static func resolveBatch(document: AtlasDocument, ranges: [(UInt64, UInt64)],
                             expectedSHA256: String, expectedByteCount: UInt64) -> [AtlasMatch?] {
        guard ranges.count <= 4096,
              document.capture.text.utf8.elementsEqual(document.source.text.utf8),
              verifies(source: document.source, expectedSHA256: expectedSHA256,
                       expectedByteCount: expectedByteCount)
        else { return ranges.map { _ in nil } }
        let length = document.source.text.utf16.count
        // The shaped and restored tile/row arrays already carry source ranges.
        // Establish their ordering once per presentation and reuse them for all
        // occurrences. Unordered renderings retain their original resolver.
        let ordered = ranges.count > 1 && document.presentation != .markdown
            && orderedSourceRows(document.renderTiles, sourceLength: length)
        return document.source.utf16Ranges(byteRanges: ranges).map { range in
            guard let range else { return nil }
            return geometry(document: document, match: range, sourceLength: length, ordered: ordered)
        }
    }

    /// An exact native-reader target does not require atlas geometry. A file can
    /// be absent from the eager atlas, or a match can span more overlay rows than
    /// we admit, without invalidating its independently verified source offsets.
    /// AppKit still decides whether it can select the exact UTF-16 range.
    static func resolveSourceRange(source: AtlasSource, byteStart: UInt64, byteEnd: UInt64,
                                   expectedSHA256: String, expectedByteCount: UInt64) -> NSRange? {
        guard byteStart < byteEnd, byteEnd <= expectedByteCount,
              verifies(source: source, expectedSHA256: expectedSHA256,
                       expectedByteCount: expectedByteCount) else { return nil }
        return source.utf16Range(byteStart: byteStart, byteEnd: byteEnd)
    }

    static func resolve(document: AtlasDocument, byteStart: UInt64, byteEnd: UInt64,
                        expectedSHA256: String, expectedByteCount: UInt64) -> AtlasMatch? {
        guard document.capture.text.utf8.elementsEqual(document.source.text.utf8),
              let range = resolveSourceRange(source: document.source, byteStart: byteStart,
                  byteEnd: byteEnd, expectedSHA256: expectedSHA256,
                  expectedByteCount: expectedByteCount) else { return nil }
        return geometry(document: document, match: range, sourceLength: document.source.text.utf16.count)
    }

    private static func verifies(source: AtlasSource, expectedSHA256: String,
                                 expectedByteCount: UInt64) -> Bool {
        let bytes = source.text.utf8
        guard expectedByteCount == UInt64(bytes.count),
              expectedSHA256.utf8.count == 64,
              expectedSHA256.utf8.allSatisfy({ (48...57).contains($0) || (65...70).contains($0) || (97...102).contains($0) })
        else { return false }
        let digest = SHA256.hash(data: Data(bytes)).map { String(format: "%02x", $0) }.joined()
        return digest == expectedSHA256.lowercased()
    }

    private static func sourceRange(in tile: AtlasTextTile, row: Int) -> NSRange {
        if let prepared = tile.preparedLines { return prepared[row].sourceRange }
        let raw = CTLineGetStringRange(tile.lines[row])
        return NSRange(location: raw.location, length: raw.length)
    }

    private static func orderedSourceRows(_ tiles: [AtlasTextTile], sourceLength: Int) -> Bool {
        var previousTileEnd = 0
        for tile in tiles {
            let range = tile.sourceRange
            guard range.location >= previousTileEnd, range.location <= sourceLength,
                  range.length >= 0, range.length <= sourceLength - range.location else { return false }
            previousTileEnd = NSMaxRange(range)
            var previousRowEnd = range.location
            for row in 0..<tile.lineCount {
                let part = sourceRange(in: tile, row: row)
                guard part.location >= previousRowEnd, part.location <= previousTileEnd,
                      part.length >= 0, part.length <= previousTileEnd - part.location else { return false }
                previousRowEnd = NSMaxRange(part)
            }
        }
        return true
    }

    /// Locate candidate intervals in an already validated, monotonically
    /// ordered source-range table. Empty intervals may occur between hits;
    /// the exact intersection and coverage checks still handle those.
    static func intersectingIndices(count: Int, match: NSRange, rangeAt: (Int) -> NSRange) -> Range<Int> {
        var low = 0, high = count
        while low < high {
            let mid = low + (high - low) / 2
            if NSMaxRange(rangeAt(mid)) <= match.location { low = mid + 1 } else { high = mid }
        }
        let first = low, end = NSMaxRange(match)
        high = count
        while low < high {
            let mid = low + (high - low) / 2
            if rangeAt(mid).location < end { low = mid + 1 } else { high = mid }
        }
        return first..<low
    }

    private static func geometry(document: AtlasDocument, match: NSRange, sourceLength: Int,
                                 ordered: Bool = false) -> AtlasMatch? {
        if document.presentation == .markdown {
            return documentGeometry(document: document, match: match, sourceLength: sourceLength)
        }
        let start = match.location, end = match.location + match.length
        var rows: [CGRect] = []
        var runs: [CGRect] = []
        var allRowsFit = true, allRunsFit = true
        func finishRun(_ run: CGRect?) {
            guard let run else { return }
            if runs.count < bandLimit { runs.append(run) } else { allRunsFit = false }
        }
        var focus: CGRect?
        var coveredUntil = start
        let tiles = document.renderTiles
        let candidates = ordered ? intersectingIndices(count: tiles.count, match: match, rangeAt: { tiles[$0].sourceRange })
            : tiles.indices
        for index in candidates {
            let tile = tiles[index]
            let tileRange = tile.sourceRange
            guard tileRange.location >= 0, tileRange.length >= 0,
                  tileRange.location <= sourceLength,
                  tileRange.length <= sourceLength - tileRange.location else { return nil }
            guard NSIntersectionRange(tileRange, match).length > 0 else { continue }
            let scale = tile.contentScale
            guard scale.isFinite, scale > 0,
                  [tile.rect.minX, tile.rect.minY, tile.rect.maxX, tile.rect.maxY].allSatisfy(\.isFinite),
                  tile.rect.height > 0 else { return nil }
            // Only consecutive verified rows in the same tile form a band.
            // File headers, column gaps and separate tiles are never bridged.
            var run: CGRect?
            var previousRow: Int?
            let candidates = ordered ? intersectingIndices(count: tile.lineCount, match: match,
                rangeAt: { sourceRange(in: tile, row: $0) }) : 0..<tile.lineCount
            for row in candidates {
                let range = sourceRange(in: tile, row: row)
                guard range.location >= tileRange.location, range.length >= 0,
                      range.location <= tileRange.location + tileRange.length,
                      range.length <= tileRange.location + tileRange.length - range.location else { return nil }
                let overlap = NSIntersectionRange(range, match)
                guard overlap.length > 0 else { continue }
                guard overlap.location == coveredUntil else { return nil }
                coveredUntil += overlap.length
                let rect = CGRect(x: tile.rect.minX + 4 * scale,
                    y: tile.rect.minY + (22 + Double(row) * AtlasTextTile.lineHeight) * scale,
                    width: (AtlasTextTile.width - 8) * scale, height: AtlasTextTile.lineHeight * scale)
                let clipped = rect.intersection(tile.rect)
                guard !clipped.isNull, !clipped.isEmpty else { return nil }
                if rows.count < bandLimit { rows.append(clipped) } else { allRowsFit = false }
                if let prior = run, previousRow == row - 1 {
                    run = prior.union(clipped)
                } else {
                    finishRun(run)
                    run = clipped
                }
                previousRow = row
                if focus == nil {
                    focus = clipped.insetBy(dx: -4 * scale, dy: -3 * AtlasTextTile.lineHeight * scale).intersection(tile.rect)
                }
            }
            finishRun(run)
        }
        guard let focus, !rows.isEmpty, coveredUntil == end else { return nil }
        return AtlasMatch(sourceRange: match, rowRects: allRowsFit ? rows : runs,
                          focusRect: focus, bandsComplete: allRowsFit || allRunsFit)
    }

    /// Upstream block evidence can overlap and repeat across display items.
    /// Require coverage of the entire source match, then retain its qualified
    /// rectangles without interpreting rendered offsets as original bytes.
    private static func documentGeometry(document: AtlasDocument, match: NSRange,
                                         sourceLength: Int) -> AtlasMatch? {
        var ranges: [NSRange] = [], bands: [CGRect] = []
        var bandsComplete = true
        for tile in document.renderTiles {
            guard let display = tile.display, tile.contentScale.isFinite, tile.contentScale > 0,
                  [tile.rect.minX, tile.rect.minY, tile.rect.maxX, tile.rect.maxY].allSatisfy(\.isFinite),
                  tile.rect.width > 0, tile.rect.height > 0 else { return nil }
            for region in display.sourceRegions {
                let range = region.sourceRange
                guard range.location >= 0, range.length > 0, range.location <= sourceLength,
                      range.length <= sourceLength - range.location else { return nil }
                let overlap = NSIntersectionRange(range, match)
                guard overlap.length > 0 else { continue }
                ranges.append(overlap)
                let scale = tile.contentScale
                let rect = CGRect(x: tile.rect.minX + region.rect.minX * scale,
                    y: tile.rect.minY + region.rect.minY * scale,
                    width: region.rect.width * scale, height: region.rect.height * scale).intersection(tile.rect)
                guard [rect.minX, rect.minY, rect.maxX, rect.maxY].allSatisfy(\.isFinite),
                      !rect.isNull, !rect.isEmpty else { return nil }
                if !bands.contains(rect) {
                    if bands.count < bandLimit { bands.append(rect) } else { bandsComplete = false }
                }
            }
        }
        var covered = match.location
        for range in ranges.sorted(by: { $0.location < $1.location }) {
            guard range.location <= covered else { return nil }
            covered = max(covered, range.location + range.length)
        }
        guard covered == match.location + match.length, let first = bands.first else { return nil }
        return AtlasMatch(sourceRange: match, rowRects: bands, focusRect: first, mapsEnclosingBlocks: true,
                          bandsComplete: bandsComplete)
    }

}
