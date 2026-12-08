import Foundation

/// A source selection is a range in one complete retained capture. It carries
/// no source payload and does not depend on the currently materialized page.
/// Original-byte boundaries may split encoded text; only an explicit byte
/// export may materialize them without a separate decoder qualification.
struct AtlasReaderByteSelection: Sendable, Identifiable {
    let id = UUID()
    let identity: AtlasReaderIdentity
    let start, end: UInt64
    var byteCount: UInt64 { end - start }

    init(identity: AtlasReaderIdentity, start: UInt64, end: UInt64) throws {
        guard identity.owner > 0, identity.file > 0, identity.revision > 0,
              identity.capturedBytes <= AtlasReaderLimits.captureBytes,
              start <= end, end <= identity.capturedBytes else {
            throw AtlasReaderError.invalidInput
        }
        self.identity = identity; self.start = start; self.end = end
    }

    var summary: String {
        start == end ? "Original-byte bookmark at \(start) in the retained capture."
            : "Selected original bytes \(start)..<\(end) (\(byteCount) bytes) in the retained capture."
    }
}

/// Coordinates supplied by the native text control belong only to this decoded
/// page. Converting them to UTF-8 is display-coordinate work, not a source-byte
/// mapping. The retained Rust decoder alone resolves original source offsets.
struct AtlasReaderTextSelectionRequest: Sendable {
    let page: AtlasReaderPage
    let nativeRange: NSRange
    let utf8Start: UInt64
    let utf8End: UInt64
    let text: String

    /// Runs on the bounded reader worker, never on the selection callback.
    init(page: AtlasReaderPage, nativeRange: NSRange, allowCaret: Bool = false) throws {
        guard page.start <= page.end, page.end <= page.identity.capturedBytes,
              page.end - page.start <= AtlasReaderLimits.maximumPageBytes + 16,
              page.text.utf8.count <= Int((AtlasReaderLimits.maximumPageBytes + 16) * 3),
              AtlasReaderWire.validHex(page.originalHex, bytes: page.end - page.start) else {
            throw AtlasReaderError.invalidInput
        }
        let native = page.text as NSString
        guard nativeRange.location != NSNotFound, nativeRange.location >= 0,
              (nativeRange.length > 0 || (allowCaret && nativeRange.length == 0)), nativeRange.location <= native.length,
              nativeRange.length <= native.length - nativeRange.location,
              native.rangeOfComposedCharacterSequences(for: nativeRange) == nativeRange,
              let range = Range(nativeRange, in: page.text) else {
            throw AtlasReaderError.invalidInput
        }
        let start = page.text.utf8.distance(from: page.text.utf8.startIndex, to: range.lowerBound)
        let end = page.text.utf8.distance(from: page.text.utf8.startIndex, to: range.upperBound)
        guard start >= 0, start < end || (allowCaret && start == end) else { throw AtlasReaderError.invalidInput }
        if nativeRange.length == 0, nativeRange.location < native.length,
           native.rangeOfComposedCharacterSequence(at: nativeRange.location).location != nativeRange.location {
            throw AtlasReaderError.invalidInput
        }
        self.page = page; self.nativeRange = nativeRange
        utf8Start = UInt64(start); utf8End = UInt64(end)
        text = String(page.text[range])
    }
}

/// A verified, bounded selection of one immutable captured page. The logical
/// text preserves source order and CR/LF; originalHex preserves original
/// encoding and any malformed bytes. Neither value reads a live pathname.
struct AtlasReaderTextSelection: Sendable, Identifiable {
    let id: UUID
    let identity: AtlasReaderIdentity
    let pageStart: UInt64
    let pageEnd: UInt64
    let nativeRange: NSRange
    let utf8Start: UInt64
    let utf8End: UInt64
    let originalStart: UInt64
    let originalEnd: UInt64
    let text: String
    let originalHex: String
    let containsReplacements: Bool
    let withLocationText: String

    var summary: String {
        let kind = containsReplacements ? "decoded text with replacement characters" : "logical Unicode text"
        return "Selected original bytes \(originalStart)..<\(originalEnd) · \(kind); line endings preserved."
    }

    /// A query is the exact selected spelling, without trimming, normalization
    /// or expression escaping. Replacement-decoded bytes have no lossless text
    /// query; the existing original-byte copy action remains available for them.
    func searchText(maximumUTF8Bytes: Int) -> String? {
        guard !containsReplacements, !text.isEmpty,
              text.utf8.count <= maximumUTF8Bytes, !text.utf8.contains(0) else { return nil }
        return text
    }

    /// Eligibility comes only from a resolved, lossless single ASCII scalar.
    /// Original offsets retain their encoding width; UTF-16 is never rebased
    /// to the one-byte decoded spelling used by the native text control.
    var matchingBracket: String? {
        guard !containsReplacements, text.utf8.count == 1,
              nativeRange.length == 1, utf8Start < utf8End, utf8End - utf8Start == 1,
              originalStart >= pageStart, originalStart < originalEnd,
              originalEnd <= pageEnd, pageEnd <= identity.capturedBytes,
              let byte = text.utf8.first, let partner = Self.bracketPartner(for: byte) else { return nil }
        let hex = String(format: "%02x", byte)
        let expected: String
        switch identity.encoding {
        case "utf8": expected = hex
        case "utf16le":
            guard originalStart.isMultiple(of: 2) else { return nil }
            expected = hex + "00"
        case "utf16be":
            guard originalStart.isMultiple(of: 2) else { return nil }
            expected = "00" + hex
        default: return nil
        }
        guard originalEnd - originalStart == UInt64(expected.utf8.count / 2),
              originalHex == expected else { return nil }
        return partner
    }

    private static func bracketPartner(for byte: UInt8) -> String? {
        switch byte {
        case 40: return ")"
        case 41: return "("
        case 91: return "]"
        case 93: return "["
        case 123: return "}"
        case 125: return "{"
        default: return nil
        }
    }

    /// AppKit insertion offsets are UTF-16. Prefer the bracket after the
    /// insertion point when two touch, then try the preceding character.
    /// This chooses a visible character only. Rust verifies its source bytes
    /// and lexical context before authorizing a match.
    static func bracketRange(at location: Int, in text: String) -> NSRange? {
        let native = text as NSString
        guard location >= 0, location <= native.length else { return nil }
        for index in [location, location - 1] where index >= 0 && index < native.length {
            let range = NSRange(location: index, length: 1)
            if let byte = UInt8(exactly: native.character(at: index)),
               bracketPartner(for: byte) != nil,
               native.rangeOfComposedCharacterSequence(at: index) == range { return range }
        }
        return nil
    }

    static func decode(_ json: String?, request: AtlasReaderTextSelectionRequest,
                       captureSHA256: String? = nil) throws -> Self {
        let page = request.page
        let data = try AtlasReaderWire.admit(json, handle: page.identity.owner)
        do {
            let wire = try JSONDecoder().decode(Wire.self, from: data)
            let identity = try wire.header.identity(handle: page.identity.owner)
            let window = try wire.window_original_range.values()
            let utf8 = try wire.window_utf8_range.values()
            let original = try wire.original_range.values()
            guard wire.header.command == "resolve-selection",
                  wire.selection_namespace == "native-text", identity.matches(page.identity),
                  window.start == page.start, window.end == page.end,
                  utf8.start == request.utf8Start, utf8.end == request.utf8End,
                  original.start >= page.start, original.start < original.end,
                  original.end <= page.end,
                  original.end - original.start <= AtlasReaderLimits.maximumPageBytes,
                  wire.text.utf8.elementsEqual(request.text.utf8),
                  AtlasReaderWire.validHex(wire.original_hex, bytes: original.end - original.start),
                  !wire.contains_replacements || page.hasReplacements,
                  !wire.contains_replacements || wire.text.unicodeScalars.contains(where: { $0.value == 0xfffd }) else {
                throw AtlasReaderError.invalidResponse
            }
            // The engine's original range must also carry the exact bytes of
            // the accepted page, not a valid-looking witness from another page.
            let raw = Array(page.originalHex.utf8)
            let start = Int((original.start - page.start) * 2)
            let end = Int((original.end - page.start) * 2)
            guard raw[start..<end].elementsEqual(wire.original_hex.utf8) else {
                throw AtlasReaderError.invalidResponse
            }
            // Reverse encoding checks lossless consistency; it does not
            // interpret malformed source or recreate the shared decoder map.
            // A duplicate equal token elsewhere in a lossless page cannot
            // substitute its original offsets for the selected display range.
            if !page.hasReplacements {
                guard try AtlasReaderPosition.verifiesSourceOffset(text: page.text,
                    utf8Offset: request.utf8Start, utf16Offset: request.nativeRange.location,
                    originalHex: page.originalHex, visibleStart: page.start,
                    originalOffset: original.start, encoding: identity.encoding, hasReplacements: false),
                    try AtlasReaderPosition.verifiesSourceOffset(text: page.text,
                    utf8Offset: request.utf8End,
                    utf16Offset: request.nativeRange.location + request.nativeRange.length,
                    originalHex: page.originalHex, visibleStart: page.start,
                    originalOffset: original.end, encoding: identity.encoding, hasReplacements: false) else {
                    throw AtlasReaderError.invalidResponse
                }
            }
            let encoded: Data
            switch identity.encoding {
            case "utf8": encoded = Data(wire.text.utf8)
            case "utf16le", "utf16be":
                guard let bytes = wire.text.data(using: identity.encoding == "utf16le"
                    ? .utf16LittleEndian : .utf16BigEndian) else { throw AtlasReaderError.invalidResponse }
                encoded = bytes
            default: throw AtlasReaderError.invalidResponse
            }
            func nibble(_ byte: UInt8) -> UInt8 { byte <= 57 ? byte - 48 : byte - 87 }
            let roundTrips = encoded.count * 2 == end - start && encoded.enumerated().allSatisfy { index, byte in
                let at = start + index * 2
                return nibble(raw[at]) * 16 + nibble(raw[at + 1]) == byte
            }
            guard roundTrips == !wire.contains_replacements else { throw AtlasReaderError.invalidResponse }
            var provenance: [String: Any] = [
                "source": "retained-capture", "owner": String(identity.owner),
                "file_id": String(identity.file), "source_revision": String(identity.revision),
                "original_range": ["start": String(original.start), "end": String(original.end)],
                "path": ["encoding": "unix-bytes", "hex": identity.pathBytes.map { String(format: "%02x", $0) }.joined(),
                         "display": identity.displayPath],
                "encoding": identity.encoding, "copy_representation": "logical-unicode",
                "line_endings": "preserved", "contains_replacements": wire.contains_replacements
            ]
            if let captureSHA256 {
                guard captureSHA256.utf8.count == 64,
                      captureSHA256.utf8.allSatisfy({ (48...57).contains($0) || (97...102).contains($0) }) else {
                    throw AtlasReaderError.invalidResponse
                }
                provenance["capture_sha256"] = captureSHA256
            }
            let location = String(decoding: try JSONSerialization.data(withJSONObject: provenance,
                options: [.sortedKeys]), as: UTF8.self)
            return Self(id: UUID(), identity: identity, pageStart: page.start, pageEnd: page.end,
                nativeRange: request.nativeRange, utf8Start: utf8.start, utf8End: utf8.end,
                originalStart: original.start, originalEnd: original.end,
                text: wire.text, originalHex: wire.original_hex,
                containsReplacements: wire.contains_replacements,
                withLocationText: "FCB captured selection (original byte offsets)\n" + location + "\n\n" + wire.text)
        } catch let error as AtlasReaderError { throw error }
        catch { throw AtlasReaderError.invalidResponse }
    }

    private struct Wire: Decodable {
        let header: AtlasReaderWire.Header
        let selection_namespace: String
        let window_original_range, window_utf8_range, original_range: AtlasReaderWire.Range
        let text, original_hex: String
        let contains_replacements: Bool
        enum CodingKeys: String, CodingKey {
            case selection_namespace, window_original_range, window_utf8_range, original_range,
                 text, original_hex, contains_replacements
        }
        init(from decoder: Decoder) throws {
            header = try AtlasReaderWire.Header(from: decoder)
            let c = try decoder.container(keyedBy: CodingKeys.self)
            selection_namespace = try c.decode(String.self, forKey: .selection_namespace)
            window_original_range = try c.decode(AtlasReaderWire.Range.self, forKey: .window_original_range)
            window_utf8_range = try c.decode(AtlasReaderWire.Range.self, forKey: .window_utf8_range)
            original_range = try c.decode(AtlasReaderWire.Range.self, forKey: .original_range)
            text = try c.decode(String.self, forKey: .text)
            original_hex = try c.decode(String.self, forKey: .original_hex)
            contains_replacements = try c.decode(Bool.self, forKey: .contains_replacements)
        }
    }
}

/// The selection seeds an independent project query. Its source identity is
/// provenance, never a grant or an assertion that other captures share a binding.
/// The receiving host freezes its own visible location/file scope and access.
struct AtlasReaderSelectionQuery: Sendable {
    let selectionID: UUID
    let identity: AtlasReaderIdentity
    let originalStart: UInt64
    let originalEnd: UInt64
    let text: String
    let mode: AtlasSearchMode

    init(selection: AtlasReaderTextSelection, mode: AtlasSearchMode) throws {
        guard mode == .text || mode == .symbols || mode == .occurrences,
              let text = selection.searchText(maximumUTF8Bytes: 1024) else {
            throw AtlasReaderError.invalidInput
        }
        selectionID = selection.id; identity = selection.identity
        originalStart = selection.originalStart; originalEnd = selection.originalEnd
        self.text = text; self.mode = mode
    }

    init(identifier: AtlasReaderIdentifier, mode: AtlasSearchMode) throws {
        guard mode == .symbols || mode == .occurrences else { throw AtlasReaderError.invalidInput }
        selectionID = identifier.id; identity = identifier.identity
        originalStart = identifier.start; originalEnd = identifier.end
        text = identifier.text; self.mode = mode
    }
}

struct AtlasReaderTextSelectionTransport: Sendable {
    let resolve: @Sendable (UInt64, UInt64, UInt64, UInt64, UInt64) -> String?
    let identifier: (@Sendable (UInt64, UInt64, UInt64, UInt64) -> String?)?

    init(resolve: @escaping @Sendable (UInt64, UInt64, UInt64, UInt64, UInt64) -> String?,
         identifier: (@Sendable (UInt64, UInt64, UInt64, UInt64) -> String?)? = nil) {
        self.resolve = resolve; self.identifier = identifier
    }
}

/// The Rust token policy and captured decoder establish the complete spelling,
/// including bytes beyond the displayed page. Native checks qualify its exact
/// identity, caret, bounded witness and overlap with the page the user saw.
struct AtlasReaderIdentifier: Sendable {
    let id = UUID()
    let identity: AtlasReaderIdentity
    let start, end: UInt64
    let text: String

    static func decode(_ json: String?, request: AtlasReaderTextSelectionRequest) throws -> Self {
        let page = request.page
        let data = try AtlasReaderWire.admit(json, handle: page.identity.owner)
        do {
            let wire = try JSONDecoder().decode(Wire.self, from: data)
            let identity = try wire.header.identity(handle: page.identity.owner)
            let window = try wire.window_original_range.values(), token = try wire.original_range.values()
            guard request.nativeRange.length == 0, request.utf8Start == request.utf8End,
                  wire.header.command == "identifier-at-caret", identity.matches(page.identity),
                  wire.evidence_level == "whole-token-text-candidate",
                  window.start == page.start, window.end == page.end,
                  AtlasReaderWire.integer(wire.window_utf8_caret) == request.utf8Start,
                  let caret = AtlasReaderWire.integer(wire.caret_original_offset),
                  caret >= page.start, caret <= page.end,
                  token.start <= caret, caret <= token.end, token.start < token.end,
                  token.end <= identity.capturedBytes, token.end - token.start <= 2048,
                  AtlasSearchText.validActualText(wire.text), wire.text.utf8.count <= 1024,
                  AtlasReaderWire.validHex(wire.original_hex, bytes: token.end - token.start) else {
                throw AtlasReaderError.invalidResponse
            }
            let encoded: Data
            switch identity.encoding {
            case "utf8": encoded = Data(wire.text.utf8)
            case "utf16le", "utf16be":
                guard token.start.isMultiple(of: 2), token.end.isMultiple(of: 2),
                      let bytes = wire.text.data(using: identity.encoding == "utf16le"
                        ? .utf16LittleEndian : .utf16BigEndian) else { throw AtlasReaderError.invalidResponse }
                encoded = bytes
            default: throw AtlasReaderError.invalidResponse
            }
            guard encoded.map({ String(format: "%02x", $0) }).joined() == wire.original_hex else {
                throw AtlasReaderError.invalidResponse
            }
            let first = max(page.start, token.start), last = min(page.end, token.end)
            guard first < last else { throw AtlasReaderError.invalidResponse }
            let raw = Array(page.originalHex.utf8), tokenRaw = Array(wire.original_hex.utf8)
            guard raw[Int((first - page.start) * 2)..<Int((last - page.start) * 2)]
                .elementsEqual(tokenRaw[Int((first - token.start) * 2)..<Int((last - token.start) * 2)]) else {
                throw AtlasReaderError.invalidResponse
            }
            if !page.hasReplacements {
                guard try AtlasReaderPosition.verifiesSourceOffset(text: page.text,
                    utf8Offset: request.utf8Start, utf16Offset: request.nativeRange.location,
                    originalHex: page.originalHex, visibleStart: page.start,
                    originalOffset: caret, encoding: identity.encoding, hasReplacements: false) else {
                    throw AtlasReaderError.invalidResponse
                }
            }
            return Self(identity: identity, start: token.start, end: token.end, text: wire.text)
        } catch let error as AtlasReaderError { throw error }
        catch { throw AtlasReaderError.invalidResponse }
    }

    private struct Wire: Decodable {
        let header: AtlasReaderWire.Header
        let evidence_level, window_utf8_caret, caret_original_offset, text, original_hex: String
        let window_original_range, original_range: AtlasReaderWire.Range
        enum CodingKeys: CodingKey {
            case evidence_level, window_utf8_caret, caret_original_offset, text, original_hex,
                 window_original_range, original_range
        }
        init(from decoder: Decoder) throws {
            header = try .init(from: decoder)
            let c = try decoder.container(keyedBy: CodingKeys.self)
            evidence_level = try c.decode(String.self, forKey: .evidence_level)
            window_utf8_caret = try c.decode(String.self, forKey: .window_utf8_caret)
            caret_original_offset = try c.decode(String.self, forKey: .caret_original_offset)
            text = try c.decode(String.self, forKey: .text)
            original_hex = try c.decode(String.self, forKey: .original_hex)
            window_original_range = try c.decode(AtlasReaderWire.Range.self, forKey: .window_original_range)
            original_range = try c.decode(AtlasReaderWire.Range.self, forKey: .original_range)
        }
    }
}

/// A lexical candidate bound to the selected original range of one complete
/// capture. Its mate becomes a native destination only after a fresh retained
/// window proves the expected bracket at that original range.
struct AtlasReaderDelimiterMatch: Sendable {
    static let sourceLimit: UInt64 = 1024 * 1024
    enum State: String, Decodable, Equatable, Sendable {
        case matched, unmatched, mismatched
        case notCode = "not-code"
        case notDelimiter = "not-delimiter"
    }
    let identity: AtlasReaderIdentity
    let selectionID: UUID
    let state: State
    let matchingRange: AtlasReaderComparisonReport.Range?
    let expectedBracket: String

    var notice: String {
        switch state {
        case .matched: return "Matching bracket candidate · lexical source structure."
        case .unmatched: return "No matching bracket was found in this retained source."
        case .mismatched: return "The bracket nesting is inconsistent before a matching bracket could be established."
        case .notCode: return "The selected bracket is in a comment, string, or other non-code text."
        case .notDelimiter: return "Select one parenthesis, square bracket, or brace to find its matching bracket."
        }
    }

    func selection(in page: AtlasReaderPage) throws -> AtlasReaderComparisonSelection {
        guard state == .matched, let matchingRange else { throw AtlasReaderError.invalidResponse }
        let selection = try AtlasReaderComparisonSelection.make(range: matchingRange, identity: identity, page: page)
        guard selection.showsWholeRange, selection.nativeRange?.length == 1,
              selection.shownText?.utf8.elementsEqual(expectedBracket.utf8) == true else {
            throw AtlasReaderError.invalidResponse
        }
        return selection
    }

    static func decode(_ json: String?, selection: AtlasReaderTextSelection) throws -> Self {
        guard let expectedBracket = selection.matchingBracket else { throw AtlasReaderError.invalidInput }
        let data = try AtlasReaderWire.admit(json, handle: selection.identity.owner)
        do {
            let wire = try JSONDecoder().decode(Wire.self, from: data)
            let identity = try wire.header.identity(handle: selection.identity.owner)
            let selected = try wire.selected_range.values()
            guard wire.header.command == "matching-delimiter", identity.matches(selection.identity),
                  identity.capturedBytes <= sourceLimit,
                  selected.start == selection.originalStart, selected.end == selection.originalEnd,
                  wire.evidence_level == "lexical-delimiter-candidate",
                  wire.source_context == "complete-capture", !wire.semantic_resolution,
                  ["rust", "python", "javascript", "typescript", "jsx", "tsx", "go", "cpp", "swift", "java", "csharp"]
                    .contains(wire.language) else { throw AtlasReaderError.invalidResponse }
            let matchingRange: AtlasReaderComparisonReport.Range?
            if let range = wire.matching_range {
                let match = try range.values()
                let opens = ["(", "[", "{"].contains(selection.text)
                guard wire.delimiter_state == .matched, match.start < match.end,
                      match.end <= identity.capturedBytes,
                      match.end - match.start == selection.originalEnd - selection.originalStart,
                      identity.encoding == "utf8" || match.start.isMultiple(of: 2),
                      (opens ? match.start >= selected.end : match.end <= selected.start) else {
                    throw AtlasReaderError.invalidResponse
                }
                matchingRange = .init(start: match.start, end: match.end)
            } else {
                guard wire.delimiter_state != .matched else { throw AtlasReaderError.invalidResponse }
                matchingRange = nil
            }
            return Self(identity: identity, selectionID: selection.id, state: wire.delimiter_state,
                matchingRange: matchingRange, expectedBracket: expectedBracket)
        } catch let error as AtlasReaderError { throw error }
        catch { throw AtlasReaderError.invalidResponse }
    }

    private struct Wire: Decodable {
        let header: AtlasReaderWire.Header
        let delimiter_state: State
        let selected_range: AtlasReaderWire.Range
        let matching_range: AtlasReaderWire.Range?
        let evidence_level, source_context, language: String
        let semantic_resolution: Bool
        enum CodingKeys: String, CodingKey {
            case delimiter_state, selected_range, matching_range, evidence_level,
                 source_context, language, semantic_resolution
        }
        init(from decoder: Decoder) throws {
            header = try AtlasReaderWire.Header(from: decoder)
            let c = try decoder.container(keyedBy: CodingKeys.self)
            delimiter_state = try c.decode(State.self, forKey: .delimiter_state)
            selected_range = try c.decode(AtlasReaderWire.Range.self, forKey: .selected_range)
            if try c.decodeNil(forKey: .matching_range) { matching_range = nil }
            else { matching_range = try c.decode(AtlasReaderWire.Range.self, forKey: .matching_range) }
            evidence_level = try c.decode(String.self, forKey: .evidence_level)
            source_context = try c.decode(String.self, forKey: .source_context)
            language = try c.decode(String.self, forKey: .language)
            semantic_resolution = try c.decode(Bool.self, forKey: .semantic_resolution)
        }
    }
}
