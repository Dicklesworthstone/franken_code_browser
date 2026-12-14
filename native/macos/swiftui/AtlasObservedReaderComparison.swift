import Foundation

/// A passage names bytes in one already retained observation. Keeping the
/// admitted page value freezes the native witness before a sheet or worker can
/// run; later page changes never retarget the comparison or its copy actions.
struct AtlasObservedReaderComparisonInput: Sendable {
    static let maximumBytes: UInt64 = 256 * 1024
    struct Source: Sendable {
        let input: AtlasObservedReaderInput
        let page: AtlasObservedReaderPage
        let range: AtlasObservedByteRange

        init(input: AtlasObservedReaderInput, page: AtlasObservedReaderPage,
             range: AtlasObservedByteRange) throws {
            let observation = page.observation
            let start = max(observation.requestedVisible.start, observation.capturedRange.start)
            let end = min(observation.requestedVisible.end, observation.capturedRange.end)
            guard observation.identity.path == input.absolutePath, start <= end,
                  start <= range.start, range.end <= end, range.count <= AtlasObservedReaderComparisonInput.maximumBytes,
                  page.byteWindow.map({ $0.start <= range.start && range.end <= $0.end })
                    ?? page.visibleRange.contains(range) else { throw AtlasObservedReaderError.invalidInput }
            self.input = input; self.page = page; self.range = range
        }
        var observation: AtlasObservedReaderObservation { page.observation }
    }
    let domain: UUID
    let before, after: Source
    init(domain: UUID, before: Source, after: Source) throws {
        guard before.observation.identity.owner != after.observation.identity.owner else {
            throw AtlasObservedReaderError.invalidInput
        }
        self.domain = domain; self.before = before; self.after = after
    }
}

struct AtlasObservedReaderComparisonLimits: Equatable, Sendable {
    var edits: UInt64 = 256
    var work: UInt64 = 8 * 1024 * 1024
    static let detailed = Self(edits: 512, work: 64 * 1024 * 1024)
    func validate() throws {
        guard edits <= 512, work <= 64 * 1024 * 1024 else { throw AtlasObservedReaderError.invalidInput }
    }
}

struct AtlasObservedReaderComparisonRequest: Sendable {
    let input: AtlasObservedReaderComparisonInput
    let generation: UInt64
    let limits: AtlasObservedReaderComparisonLimits
}

/// All bytes here come from the admitted, frozen page, never from another
/// reader request. Text is optional: reverse encoding verifies existing
/// admitted text, but does not decode malformed bytes or widen a byte range.
struct AtlasObservedReaderComparedPassage: Sendable {
    let observation: AtlasObservedReaderObservation
    let window: AtlasByteWindow
    let text: String?
    var range: AtlasObservedByteRange {
        // The byte window was checked before publication.
        try! .init(start: window.start, end: window.end)
    }

    static func freeze(_ source: AtlasObservedReaderComparisonInput.Source) throws -> Self {
        let page = source.page, range = source.range
        let hex: String
        if let window = page.byteWindow, let selected = window.sliceHex(start: range.start, end: range.end) {
            hex = selected
        } else {
            guard page.visibleRange.contains(range),
                  AtlasObservedReaderWire.validHex(page.originalHex, bytes: page.visibleRange.count) else {
                throw AtlasObservedReaderError.invalidResponse
            }
            hex = try slice(page.originalHex, base: page.visibleRange.start, range: range)
        }
        let window = try AtlasByteWindow(start: range.start, end: range.end, originalHex: hex, nextOffset: nil)
        let text = !page.hasReplacements && !page.isByteOnly
            ? qualifiedText(page.text, base: page.visibleRange, range: range,
                encoding: page.observation.request.encoding, originalHex: hex) : nil
        return .init(observation: page.observation, window: window, text: text)
    }

    func portion(_ range: AtlasObservedByteRange) throws -> Self {
        guard self.range.contains(range),
              let hex = window.sliceHex(start: range.start, end: range.end) else {
            throw AtlasObservedReaderError.invalidResponse
        }
        let selected = try AtlasByteWindow(start: range.start, end: range.end, originalHex: hex, nextOffset: nil)
        return .init(observation: observation, window: selected,
            text: text.flatMap { Self.qualifiedText($0, base: self.range, range: range,
                encoding: observation.request.encoding, originalHex: hex) })
    }

    private static func slice(_ hex: String, base: UInt64, range: AtlasObservedByteRange) throws -> String {
        guard base <= range.start, range.end - base <= UInt64(hex.utf8.count / 2) else {
            throw AtlasObservedReaderError.invalidResponse
        }
        let bytes = hex.utf8
        let first = bytes.index(bytes.startIndex, offsetBy: Int(range.start - base) * 2)
        let last = bytes.index(first, offsetBy: Int(range.count) * 2)
        return String(decoding: bytes[first..<last], as: UTF8.self)
    }

    private static func qualifiedText(_ text: String, base: AtlasObservedByteRange,
        range: AtlasObservedByteRange, encoding: AtlasObservedReaderEncoding, originalHex: String) -> String? {
        guard base.contains(range) else { return nil }
        let start = range.start - base.start, end = range.end - base.start
        let selected: String
        switch encoding {
        case .utf8:
            let bytes = text.utf8
            guard end <= UInt64(bytes.count),
                  let first = bytes.index(bytes.startIndex, offsetBy: Int(start)).samePosition(in: text),
                  let last = bytes.index(bytes.startIndex, offsetBy: Int(end)).samePosition(in: text) else { return nil }
            selected = String(text[first..<last])
        case .utf16le, .utf16be:
            guard start % 2 == 0, end % 2 == 0, end / 2 <= UInt64(text.utf16.count),
                  let native = Range(NSRange(location: Int(start / 2), length: Int((end - start) / 2)), in: text)
            else { return nil }
            selected = String(text[native])
        }
        let bytes = AtlasObservedReaderSearchRequest.originalBytes(selected, encoding: encoding)
        guard AtlasObservedReaderWire.hex(bytes) == originalHex else { return nil }
        return selected
    }

    var location: String {
        "\(observation.identity.displayPath) · owner \(observation.identity.owner) · observation \(observation.id)"
            + " · original bytes \(window.start)..<\(window.end)"
            + " · extent SHA-256 \(observation.extentSHA256)"
    }
}

/// The engine supplies correspondence. Native admission verifies provenance,
/// limits and a complete partition of the exact requested intervals; equal
/// spans must also agree byte for byte with both independently frozen witnesses.
struct AtlasObservedReaderComparisonReport: Sendable {
    enum Kind: String, Sendable { case equal, changed, unresolved }
    struct Span: Identifiable, Sendable {
        let id: UInt64
        let kind: Kind
        let before, after: AtlasObservedByteRange
        var label: String {
            switch kind {
            case .equal: return "Equal bytes"
            case .unresolved: return "Unresolved range"
            case .changed:
                if before.count == 0 { return "Added bytes" }
                if after.count == 0 { return "Removed bytes" }
                return "Changed bytes"
            }
        }
    }
    let generation, owner: UInt64
    let before, after: AtlasObservedReaderComparedPassage
    let quality, relation: String
    let work: UInt64
    let limits: AtlasObservedReaderComparisonLimits
    let spans: [Span]
    var changes: [Span] { spans.filter { $0.kind != .equal } }
    var summary: String {
        if relation == "identical" { return "The compared passages contain identical original bytes." }
        let changed = spans.filter { $0.kind == .changed }.count
        let unresolved = spans.filter { $0.kind == .unresolved }.count
        if unresolved > 0 {
            return "\(changed) changed ranges; \(unresolved) unresolved after the \(quality == "work-limit" ? "work" : "edit") budget."
        }
        return "\(changed) changed ranges in an exact comparison of these passages."
    }

    static func decode(_ json: String?, request: AtlasObservedReaderComparisonRequest) throws -> Self {
        try request.limits.validate()
        let input = request.input
        guard request.generation > 0, let json, json.utf8.count <= 1024 * 1024 else {
            throw AtlasObservedReaderError.invalidResponse
        }
        let data = try AtlasObservedReaderWire.admit(json, handle: input.before.observation.identity.owner)
        do {
            let header = try JSONDecoder().decode(AtlasObservedReaderWire.Header.self, from: data)
            guard try header.identity(handle: input.before.observation.identity.owner,
                input: input.before.input, command: "compare-ranges") == input.before.observation.identity else {
                throw AtlasObservedReaderError.invalidResponse
            }
            let wire = try JSONDecoder().decode(Wire.self, from: data)
            let owner = wire.comparison_owner.value
            guard owner > 0, owner != input.before.observation.identity.owner,
                  owner != input.after.observation.identity.owner,
                  wire.comparison_generation.value == request.generation,
                  wire.comparison_scope == "retained-observed-ranges",
                  wire.coordinate_domain == "original-bytes-may-split-text",
                  wire.alignment_semantics == "deterministic-not-identity-proof",
                  !wire.source_reopened, !wire.whole_file_comparison,
                  wire.additional_source_bytes_read.value == 0, wire.additional_read_calls.value == 0,
                  wire.before_input_range == input.before.range, wire.after_input_range == input.after.range,
                  wire.max_source_bytes.value == AtlasObservedReaderComparisonInput.maximumBytes,
                  wire.max_edit_distance.value == request.limits.edits, wire.max_work.value == request.limits.work,
                  wire.work_units.value <= request.limits.work,
                  wire.total_spans.value == UInt64(wire.spans.count),
                  wire.spans.count <= Int(2 * request.limits.edits + 5),
                  ["exact", "work-limit", "edit-limit"].contains(wire.comparison_quality),
                  wire.comparison_complete == (wire.comparison_quality == "exact"),
                  ["identical", "different", "undetermined"].contains(wire.relation) else {
                throw AtlasObservedReaderError.invalidResponse
            }
            try wire.before_source.validate(input.before)
            try wire.after_source.validate(input.after)
            let before = try AtlasObservedReaderComparedPassage.freeze(input.before)
            let after = try AtlasObservedReaderComparedPassage.freeze(input.after)
            var oldPosition = input.before.range.start, newPosition = input.after.range.start
            var spans: [Span] = []
            spans.reserveCapacity(wire.spans.count)
            var unresolved = 0
            var edits: UInt64 = 0
            for (index, item) in wire.spans.enumerated() {
                let old = item.before_range, new = item.after_range
                guard item.span.value == UInt64(index), let kind = Kind(rawValue: item.kind),
                      old.start == oldPosition, new.start == newPosition,
                      old.end <= input.before.range.end, new.end <= input.after.range.end,
                      old.count > 0 || new.count > 0 else { throw AtlasObservedReaderError.invalidResponse }
                if kind == .equal {
                    guard old.count > 0, old.count == new.count,
                          before.window.sliceHex(start: old.start, end: old.end)
                            == after.window.sliceHex(start: new.start, end: new.end) else {
                        throw AtlasObservedReaderError.invalidResponse
                    }
                } else if kind == .unresolved { unresolved += 1 }
                else { edits += old.count + new.count }
                spans.append(.init(id: UInt64(index), kind: kind, before: old, after: new))
                oldPosition = old.end; newPosition = new.end
            }
            guard oldPosition == input.before.range.end, newPosition == input.after.range.end else {
                throw AtlasObservedReaderError.invalidResponse
            }
            if wire.comparison_complete {
                guard unresolved == 0, wire.edit_distance?.value == edits,
                      wire.relation == (edits == 0 ? "identical" : "different") else {
                    throw AtlasObservedReaderError.invalidResponse
                }
            } else {
                guard unresolved > 0, wire.edit_distance == nil, wire.relation != "identical" else {
                    throw AtlasObservedReaderError.invalidResponse
                }
            }
            return .init(generation: request.generation, owner: owner, before: before, after: after,
                quality: wire.comparison_quality, relation: wire.relation, work: wire.work_units.value,
                limits: request.limits, spans: spans)
        } catch let error as AtlasObservedReaderError { throw error }
        catch { throw AtlasObservedReaderError.invalidResponse }
    }

    private struct Wire: Decodable {
        typealias Number = AtlasObservedReaderWire.Number
        let comparison_owner, comparison_generation, max_source_bytes, max_edit_distance: Number
        let max_work, work_units, total_spans, additional_source_bytes_read, additional_read_calls: Number
        let edit_distance: Number?
        let comparison_scope, comparison_quality, relation, coordinate_domain, alignment_semantics: String
        let comparison_complete, source_reopened, whole_file_comparison: Bool
        let before_input_range, after_input_range: AtlasObservedByteRange
        let before_source, after_source: Source
        let spans: [Item]
        struct Item: Decodable {
            let span: Number
            let kind: String
            let before_range, after_range: AtlasObservedByteRange
        }
        struct Source: Decodable {
            let owner, file_id, source_revision: Number
            let path: AtlasObservedReaderWire.Header.Path
            let capture_kind, source_observation: String
            let whole_file_immutable: Bool
            let capture_sha256, whole_file_sha256: String?
            let basis: AtlasObservedReaderWire.Observation
            enum CodingKeys: CodingKey {
                case owner, file_id, source_revision, path, capture_kind, source_observation,
                     whole_file_immutable, capture_sha256, whole_file_sha256
            }
            init(from decoder: Decoder) throws {
                let c = try decoder.container(keyedBy: CodingKeys.self)
                owner = try c.decode(Number.self, forKey: .owner)
                file_id = try c.decode(Number.self, forKey: .file_id)
                source_revision = try c.decode(Number.self, forKey: .source_revision)
                path = try c.decode(AtlasObservedReaderWire.Header.Path.self, forKey: .path)
                capture_kind = try c.decode(String.self, forKey: .capture_kind)
                source_observation = try c.decode(String.self, forKey: .source_observation)
                whole_file_immutable = try c.decode(Bool.self, forKey: .whole_file_immutable)
                capture_sha256 = try c.decodeIfPresent(String.self, forKey: .capture_sha256)
                whole_file_sha256 = try c.decodeIfPresent(String.self, forKey: .whole_file_sha256)
                basis = try .init(from: decoder)
            }
            func validate(_ expected: AtlasObservedReaderComparisonInput.Source) throws {
                let observation = expected.observation, identity = observation.identity
                guard owner.value == identity.owner, file_id.value == identity.file,
                      source_revision.value == observation.id, path.encoding == "unix-bytes",
                      capture_kind == "observed-extent", source_observation == "open-file-ranges-not-atomic",
                      !whole_file_immutable, capture_sha256 == nil, whole_file_sha256 == nil,
                      path.hex == AtlasObservedReaderWire.hex(identity.path), path.display.utf8.count <= 65_536,
                      try basis.value(identity: identity, reads: false,
                          lineNavigation: expected.page.lineNavigation, positionNavigation: expected.page.positionNavigation,
                          isByteOnly: expected.page.isByteOnly) == observation else {
                    throw AtlasObservedReaderError.invalidResponse
                }
            }
        }
    }
}
