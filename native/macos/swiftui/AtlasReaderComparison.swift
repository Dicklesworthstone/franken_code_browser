import Foundation

/// The domain identifies the loaded reader registry, not a source, root grant,
/// or process-global native handle. Imports/forks preserve this explicit host
/// capability; independent embedded transports cannot mix numeric handles.
struct AtlasReaderComparisonTransport: Sendable {
    typealias Compare = @Sendable (UInt64, UInt64, UInt64, UInt64, UInt64) -> String?
    typealias CompareRanges = @Sendable (UInt64, UInt64, UInt64, AtlasReaderComparisonRanges, UInt64, UInt64) -> String?
    let domain: UUID
    let compare: Compare
    let compareRanges: CompareRanges?
    init(domain: UUID, compare: @escaping Compare, compareRanges: CompareRanges? = nil) {
        self.domain = domain; self.compare = compare; self.compareRanges = compareRanges
    }
}

/// Frozen request coordinates, distinct from the pages opened while navigating
/// the result. Refinement must reuse these exact ranges and source identities.
struct AtlasReaderComparisonRanges: Equatable, Sendable {
    static let maximumBytes: UInt64 = 1024 * 1024
    let before: AtlasReaderComparisonReport.Range
    let after: AtlasReaderComparisonReport.Range

    func isValid(before: AtlasReaderIdentity, after: AtlasReaderIdentity) -> Bool {
        self.before.start <= self.before.end && self.before.end <= before.capturedBytes
            && self.before.length <= Self.maximumBytes
            && self.after.start <= self.after.end && self.after.end <= after.capturedBytes
            && self.after.length <= Self.maximumBytes
    }

    var label: String {
        "Compared passages: before \(before.start)..<\(before.end), after \(after.start)..<\(after.end). Other source bytes were not compared."
    }
}

/// UI requests keep the source identities with their explicit byte ranges.
struct AtlasReaderComparisonInput: Sendable {
    let before: AtlasReaderIdentity
    let after: AtlasReaderIdentity
    let ranges: AtlasReaderComparisonRanges

    init(before: AtlasReaderIdentity, after: AtlasReaderIdentity, ranges: AtlasReaderComparisonRanges) {
        self.before = before; self.after = after; self.ranges = ranges
    }
    init(before: AtlasReaderPage, after: AtlasReaderPage) {
        self.init(before: before.identity, after: after.identity,
            ranges: .init(before: .init(start: before.start, end: before.end),
                after: .init(start: after.start, end: after.end)))
    }
    func matches(before: AtlasReaderIdentity?, after: AtlasReaderIdentity?) -> Bool {
        before.map { self.before.matches($0) } == true && after.map { self.after.matches($0) } == true
    }
}

/// The full comparison target and its bounded presentation are separate. A
/// changed range can exceed a page or bisect a scalar; neither case authorizes
/// widening its copied bytes or claiming the entire range is selected in AppKit.
struct AtlasReaderComparisonSelection: Sendable {
    typealias ByteRange = AtlasReaderComparisonReport.Range
    enum CopyFormat { case shownText, shownHex, location }

    let id = UUID()
    let identity: AtlasReaderIdentity
    let range: ByteRange
    let pageStart, pageEnd: UInt64
    let shownRange: ByteRange?
    let nativeRange: NSRange?
    let shownHex: String?
    let shownText: String?

    var showsWholeRange: Bool { shownRange == range }
    var summary: String {
        let target = range.length == 0 ? "Compared point at byte \(range.start)"
            : "Compared bytes \(range.start)..<\(range.end) (\(range.length) bytes)"
        let coverage: String
        if showsWholeRange { coverage = "" }
        else if let shownRange { coverage = " · showing \(shownRange.start)..<\(shownRange.end) only" }
        else { coverage = " · these original bytes are outside the displayed text" }
        let mapping = nativeRange == nil && shownRange != nil
            ? " · exact text highlight unavailable at these byte boundaries" : ""
        return target + coverage + mapping
    }

    func matches(_ page: AtlasReaderPage) -> Bool {
        identity.matches(page.identity) && pageStart == page.start && pageEnd == page.end
    }

    /// Use the admitted page's original bytes. Reverse encoding proves a
    /// presentation range; it does not decode source or infer text positions in
    /// malformed input. The shared retained reader remains the decoder owner.
    static func make(range: ByteRange, identity: AtlasReaderIdentity,
                     page: AtlasReaderPage) throws -> Self {
        guard identity.matches(page.identity), range.start <= range.end,
              range.end <= identity.capturedBytes, page.start <= page.end,
              page.end <= identity.capturedBytes,
              page.end - page.start <= AtlasReaderLimits.maximumPageBytes,
              AtlasReaderWire.validHex(page.originalHex, bytes: page.end - page.start) else {
            throw AtlasReaderError.invalidResponse
        }
        let shown: ByteRange?
        if range.length == 0 {
            shown = (page.start...page.end).contains(range.start) ? range : nil
        } else {
            let start = max(range.start, page.start), end = min(range.end, page.end)
            shown = start < end ? .init(start: start, end: end) : nil
        }
        let originalHex: String?
        let native: NSRange?
        if let shown {
            let bytes = Array(page.originalHex.utf8)
            let start = Int(shown.start - page.start) * 2, end = Int(shown.end - page.start) * 2
            originalHex = String(decoding: bytes[start..<end], as: UTF8.self)
            native = nativeSelection(shown, in: page)
        } else { originalHex = nil; native = nil }
        let text = native.flatMap { Range($0, in: page.text) }.map { String(page.text[$0]) }
        return Self(identity: identity, range: range, pageStart: page.start, pageEnd: page.end,
            shownRange: shown, nativeRange: native, shownHex: originalHex, shownText: text)
    }

    private static func nativeSelection(_ shown: ByteRange, in page: AtlasReaderPage) -> NSRange? {
        guard !page.hasReplacements else { return nil }
        let start = shown.start - page.start, end = shown.end - page.start
        let range: NSRange
        let utf8Start: UInt64
        switch page.identity.encoding {
        case "utf8":
            guard let first = AtlasReaderPosition.caret(in: page.text, atUTF8: start), first.range != nil,
                  let last = AtlasReaderPosition.caret(in: page.text, atUTF8: end), last.range != nil else { return nil }
            range = NSRange(location: first.offset, length: last.offset - first.offset)
            utf8Start = start
        case "utf16le", "utf16be":
            guard start % 2 == 0, end % 2 == 0 else { return nil }
            let native = page.text as NSString
            guard end / 2 <= UInt64(native.length) else { return nil }
            range = NSRange(location: Int(start / 2), length: Int((end - start) / 2))
            if range.length == 0 {
                guard range.location == 0 || range.location == native.length
                    || native.rangeOfComposedCharacterSequence(at: range.location).location == range.location else { return nil }
            } else {
                guard native.rangeOfComposedCharacterSequences(for: range) == range,
                      Range(range, in: page.text) != nil else { return nil }
            }
            // The existing verifier uses UTF-16 units for original UTF-16.
            utf8Start = 0
        default: return nil
        }
        guard (try? AtlasReaderPosition.verifiesSourceOffset(text: page.text,
            utf8Offset: utf8Start, utf16Offset: range.location, originalHex: page.originalHex,
            visibleStart: page.start, originalOffset: shown.start,
            encoding: page.identity.encoding, hasReplacements: false)) == true else { return nil }
        return range
    }
}

/// Both readers reserve a navigation before either page is published. A later
/// operation, source replacement, or cancellation revokes the reservation.
struct AtlasReaderComparisonNavigation: Sendable {
    let operation: UUID
    let previousNavigation: UUID
    let identity: AtlasReaderIdentity
    let range: AtlasReaderComparisonReport.Range
    let request: AtlasReaderRequest
}

struct AtlasReaderComparisonPage: Sendable {
    let navigation: AtlasReaderComparisonNavigation
    let page: AtlasReaderPage
    let selection: AtlasReaderComparisonSelection
}

struct AtlasReaderComparisonLimits: Equatable, Sendable {
    var editDistance: UInt64 = 256
    var work: UInt64 = 8 * 1024 * 1024
    func validate() throws {
        guard editDistance <= 512, work <= 64 * 1024 * 1024 else {
            throw AtlasReaderError.invalidInput
        }
    }
}

/// Immutable correspondence bound to two original reader identities and their
/// SHA-256 witnesses. Ranges are original bytes, including empty insertion or
/// deletion sides; decoded text boundaries may differ when a page is opened.
struct AtlasReaderComparisonReport: Sendable {
    struct Range: Equatable, Sendable {
        let start: UInt64
        let end: UInt64
        var length: UInt64 { end - start }
    }
    enum SpanPortion { case entire, leading, trailing }
    enum Kind: String, Sendable { case equal, changed, unresolved }
    struct Span: Identifiable, Sendable {
        let id: UInt64
        let kind: Kind
        let before: Range
        let after: Range
        var fitsPassage: Bool {
            before.length <= AtlasReaderComparisonRanges.maximumBytes && after.length <= AtlasReaderComparisonRanges.maximumBytes
        }
        func refinementRanges(_ portion: SpanPortion) -> AtlasReaderComparisonRanges? {
            guard kind == .unresolved else { return nil }
            let limit = AtlasReaderComparisonRanges.maximumBytes
            func portionOf(_ range: Range) -> Range {
                let bytes = min(range.length, limit)
                switch portion {
                case .entire: return range
                case .leading: return Range(start: range.start, end: range.start + bytes)
                case .trailing: return Range(start: range.end - bytes, end: range.end)
                }
            }
            switch portion {
            case .entire: guard fitsPassage else { return nil }
            case .leading, .trailing: guard !fitsPassage else { return nil }
            }
            return .init(before: portionOf(before), after: portionOf(after))
        }
        var label: String {
            switch kind {
            case .equal: return "Equal bytes"
            case .unresolved: return "Unresolved range"
            case .changed:
                if before.length == 0 { return "Added bytes" }
                if after.length == 0 { return "Removed bytes" }
                return "Changed bytes"
            }
        }
    }
    let generation: UInt64
    let before: AtlasReaderIdentity
    let after: AtlasReaderIdentity
    let beforeSHA256: String
    let afterSHA256: String
    let quality: String
    let relation: String
    let work: UInt64
    let limits: AtlasReaderComparisonLimits
    let spans: [Span]
    let ranges: AtlasReaderComparisonRanges?
    var changes: [Span] { spans.filter { $0.kind != .equal } }
    var summary: String {
        if relation == "identical" {
            return ranges == nil ? "The two retained captures contain identical original bytes."
                : "The selected passages contain identical original bytes."
        }
        let changed = spans.filter { $0.kind == .changed }.count
        let unresolved = spans.filter { $0.kind == .unresolved }.count
        if unresolved > 0 {
            let reason = quality == "work-limit" ? "work budget" : "edit budget"
            return "\(changed) changed ranges; \(unresolved) ranges remain unresolved after the \(reason)."
        }
        return ranges == nil ? "\(changed) changed ranges in an exact byte comparison."
            : "\(changed) changed ranges in an exact comparison of the selected passages."
    }
    func matches(before: AtlasReaderIdentity?, after: AtlasReaderIdentity?) -> Bool {
        before.map { self.before.matches($0) } == true && after.map { self.after.matches($0) } == true
    }

    static func decode(_ json: String?, before: AtlasReaderInfo, after: AtlasReaderInfo,
                       generation: UInt64, limits: AtlasReaderComparisonLimits,
                       ranges: AtlasReaderComparisonRanges? = nil) throws -> Self {
        try limits.validate()
        let sourceLimit = ranges == nil ? AtlasReaderLimits.comparisonBytes : AtlasReaderLimits.captureBytes
        let inputLimit = ranges == nil ? AtlasReaderLimits.comparisonBytes : AtlasReaderComparisonRanges.maximumBytes
        guard generation > 0, before.identity.owner != after.identity.owner,
              before.identity.capturedBytes <= sourceLimit, after.identity.capturedBytes <= sourceLimit,
              ranges?.isValid(before: before.identity, after: after.identity) != false,
              let beforeDigest = before.captureSHA256, let afterDigest = after.captureSHA256 else {
            throw AtlasReaderError.invalidResponse
        }
        let data = try AtlasReaderWire.admit(json, handle: before.identity.owner)
        do {
            let wire = try JSONDecoder().decode(Wire.self, from: data)
            let header = try wire.header.identity(handle: before.identity.owner)
            guard wire.header.command == (ranges == nil ? "compare" : "compare-ranges"), header.matches(before.identity),
                  AtlasReaderWire.integer(wire.comparison_generation) == generation,
                  let analysisOwner = AtlasReaderWire.integer(wire.comparison_owner), analysisOwner > 0,
                  analysisOwner != before.identity.owner, analysisOwner != after.identity.owner,
                  wire.coordinate_domain == "original-bytes-may-split-text",
                  wire.alignment_semantics == "deterministic-not-identity-proof", !wire.source_reopened,
                  AtlasReaderWire.integer(wire.max_source_bytes) == inputLimit,
                  AtlasReaderWire.integer(wire.max_edit_distance) == limits.editDistance,
                  AtlasReaderWire.integer(wire.max_work) == limits.work,
                  let work = AtlasReaderWire.integer(wire.work_units), work <= limits.work,
                  AtlasReaderWire.integer(wire.total_spans) == UInt64(wire.spans.count),
                  wire.spans.count <= Int(2 * limits.editDistance + 5),
                  ["exact", "work-limit", "edit-limit"].contains(wire.comparison_quality),
                  wire.comparison_complete == (wire.comparison_quality == "exact"),
                  ["identical", "different", "undetermined"].contains(wire.relation) else {
                throw AtlasReaderError.invalidResponse
            }
            try wire.before_source.validate(before.identity, digest: beforeDigest)
            try wire.after_source.validate(after.identity, digest: afterDigest)
            let input: AtlasReaderComparisonRanges
            if let ranges {
                guard wire.comparison_scope == "explicit-original-ranges",
                      let old = try wire.before_input_range?.values(),
                      let new = try wire.after_input_range?.values(),
                      ranges.before == .init(start: old.start, end: old.end),
                      ranges.after == .init(start: new.start, end: new.end) else {
                    throw AtlasReaderError.invalidResponse
                }
                input = ranges
            } else {
                guard wire.comparison_scope == nil, wire.before_input_range == nil,
                      wire.after_input_range == nil else { throw AtlasReaderError.invalidResponse }
                input = .init(before: .init(start: 0, end: before.identity.capturedBytes),
                    after: .init(start: 0, end: after.identity.capturedBytes))
            }
            var positions: [UInt64] = [input.before.start, input.after.start]
            var spans: [Span] = []
            spans.reserveCapacity(wire.spans.count)
            var unresolved = 0
            var editDistance: UInt64 = 0
            for (index, item) in wire.spans.enumerated() {
                let old = try item.before_range.values(), new = try item.after_range.values()
                guard AtlasReaderWire.integer(item.span) == UInt64(index), let kind = Kind(rawValue: item.kind),
                      old.start == positions[0], new.start == positions[1],
                      old.end <= input.before.end, new.end <= input.after.end,
                      old.end != old.start || new.end != new.start else { throw AtlasReaderError.invalidResponse }
                let oldLength = old.end - old.start, newLength = new.end - new.start
                if kind == .equal {
                    guard oldLength == newLength, oldLength > 0 else { throw AtlasReaderError.invalidResponse }
                } else if kind == .unresolved { unresolved += 1 }
                else { editDistance += oldLength + newLength }
                spans.append(Span(id: UInt64(index), kind: kind,
                    before: Range(start: old.start, end: old.end), after: Range(start: new.start, end: new.end)))
                positions = [old.end, new.end]
            }
            guard positions == [input.before.end, input.after.end] else {
                throw AtlasReaderError.invalidResponse
            }
            if wire.comparison_complete {
                guard unresolved == 0, wire.edit_distance.flatMap(AtlasReaderWire.integer) == editDistance,
                      wire.relation == (editDistance == 0 ? "identical" : "different") else {
                    throw AtlasReaderError.invalidResponse
                }
            } else {
                guard unresolved > 0, wire.edit_distance == nil, wire.relation != "identical" else {
                    throw AtlasReaderError.invalidResponse
                }
            }
            return Self(generation: generation, before: before.identity, after: after.identity,
                beforeSHA256: beforeDigest, afterSHA256: afterDigest, quality: wire.comparison_quality,
                relation: wire.relation, work: work, limits: limits, spans: spans, ranges: ranges)
        } catch let error as AtlasReaderError { throw error }
        catch { throw AtlasReaderError.invalidResponse }
    }

    private struct Wire: Decodable {
        let header: AtlasReaderWire.Header
        let comparison_owner, comparison_generation, comparison_quality, relation: String
        let comparison_complete, source_reopened: Bool
        let coordinate_domain, alignment_semantics: String
        let max_source_bytes, max_edit_distance, max_work, work_units, total_spans: String
        let edit_distance: String?
        let before_source, after_source: Source
        let comparison_scope: String?
        let before_input_range, after_input_range: AtlasReaderWire.Range?
        let spans: [Item]
        struct Source: Decodable {
            let owner, file_id, source_revision, captured_bytes, encoding, capture_sha256: String
            let path: AtlasReaderWire.Header.NativePath
            func validate(_ expected: AtlasReaderIdentity, digest: String) throws {
                guard AtlasReaderWire.integer(owner) == expected.owner,
                      AtlasReaderWire.integer(file_id) == expected.file,
                      AtlasReaderWire.integer(source_revision) == expected.revision,
                      AtlasReaderWire.integer(captured_bytes) == expected.capturedBytes,
                      encoding == expected.encoding, capture_sha256 == digest,
                      path.encoding == "unix-bytes", path.display.utf8.count <= 65_536,
                      try AtlasReaderWire.pathBytes(path.hex) == expected.pathBytes else {
                    throw AtlasReaderError.invalidResponse
                }
            }
        }
        struct Item: Decodable {
            let span, kind: String
            let before_range, after_range: AtlasReaderWire.Range
        }
        enum CodingKeys: CodingKey {
            case comparison_owner, comparison_generation, comparison_quality, relation,
                 comparison_complete, source_reopened, coordinate_domain, alignment_semantics,
                 max_source_bytes, max_edit_distance, max_work, work_units, total_spans,
                 edit_distance, before_source, after_source, spans,
                 comparison_scope, before_input_range, after_input_range
        }
        init(from decoder: Decoder) throws {
            header = try .init(from: decoder)
            let c = try decoder.container(keyedBy: CodingKeys.self)
            comparison_owner = try c.decode(String.self, forKey: .comparison_owner)
            comparison_generation = try c.decode(String.self, forKey: .comparison_generation)
            comparison_quality = try c.decode(String.self, forKey: .comparison_quality)
            comparison_complete = try c.decode(Bool.self, forKey: .comparison_complete)
            relation = try c.decode(String.self, forKey: .relation)
            source_reopened = try c.decode(Bool.self, forKey: .source_reopened)
            coordinate_domain = try c.decode(String.self, forKey: .coordinate_domain)
            alignment_semantics = try c.decode(String.self, forKey: .alignment_semantics)
            max_source_bytes = try c.decode(String.self, forKey: .max_source_bytes)
            max_edit_distance = try c.decode(String.self, forKey: .max_edit_distance)
            max_work = try c.decode(String.self, forKey: .max_work)
            work_units = try c.decode(String.self, forKey: .work_units)
            total_spans = try c.decode(String.self, forKey: .total_spans)
            edit_distance = try c.decodeIfPresent(String.self, forKey: .edit_distance)
            before_source = try c.decode(Source.self, forKey: .before_source)
            after_source = try c.decode(Source.self, forKey: .after_source)
            spans = try c.decode([Item].self, forKey: .spans)
            comparison_scope = try c.decodeIfPresent(String.self, forKey: .comparison_scope)
            before_input_range = try c.decodeIfPresent(AtlasReaderWire.Range.self, forKey: .before_input_range)
            after_input_range = try c.decodeIfPresent(AtlasReaderWire.Range.self, forKey: .after_input_range)
        }
    }
}
