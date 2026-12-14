import Foundation

/// A live, explicitly chosen file is observed in bounded independent ranges.
/// These values never enter the complete-capture reader, search or desk APIs.
enum AtlasObservedReaderLimits {
    static let pageBytes: UInt64 = 64 * 1024
    static let maximumPageBytes: UInt64 = 256 * 1024
    static let contextBytes: UInt64 = 8
    static let maximumPathBytes = 16_384
    static let retainedObservations = 8
    static let maximumReadCalls: UInt64 = 4096
    static let maximumLineCount: UInt64 = 4096
    static let lineScanBytes: UInt64 = 256 * 1024 * 1024
    static let maximumLineScanBytes: UInt64 = 4 * 1024 * 1024 * 1024
    static let maximumLineReadCalls: UInt64 = 1_048_576
    static let responseBytes = 8 * 1024 * 1024
}

enum AtlasObservedReaderError: Error, Sendable {
    case invalidInput, unavailable, invalidResponse, canceled
    case engine(String)
    var message: String {
        switch self {
        case .invalidInput: return "Choose an authorized local file and a valid byte offset or one-based line and column."
        case .unavailable: return "The observed range reader is unavailable. Close another range reader and try again."
        case .invalidResponse: return "The observed range response could not be verified. The accepted range is unchanged."
        case .canceled: return "Range reading canceled. Entered work may still be draining."
        case .engine(let code): return "The requested observation is unavailable (\(code)). The accepted range is unchanged."
        }
    }
}

enum AtlasObservedReaderEncoding: String, CaseIterable, Identifiable, Sendable {
    case utf8, utf16le, utf16be
    var id: Self { self }
    var abi: UInt64 { switch self { case .utf8: 1; case .utf16le: 2; case .utf16be: 3 } }
    var label: String { switch self { case .utf8: "UTF-8"; case .utf16le: "UTF-16 LE"; case .utf16be: "UTF-16 BE" } }
}

/// A lexical request, never a filesystem grant. A selected-file route names
/// exactly one absolute path and does not manufacture a parent project root.
struct AtlasObservedReaderInput: Equatable, Sendable {
    enum Route: Equatable, Sendable { case project, selectedFile }
    let route: Route
    let root: String
    let relativePath: [UInt8]
    let absolutePath: [UInt8]
    let relativeHex: String

    init(root: String, relativePath: [UInt8]) throws {
        let rootBytes = Array(root.utf8)
        guard rootBytes.first == 47, rootBytes.count <= AtlasObservedReaderLimits.maximumPathBytes,
              !rootBytes.contains(0), rootBytes == [47] || !rootBytes.dropFirst().split(separator: 47,
                omittingEmptySubsequences: false).contains(where: {
                    $0.isEmpty || $0.elementsEqual([46]) || $0.elementsEqual([46, 46])
                }), !relativePath.isEmpty, relativePath.first != 47,
              relativePath.count <= AtlasObservedReaderLimits.maximumPathBytes, !relativePath.contains(0),
              relativePath.split(separator: 47, omittingEmptySubsequences: false).count <= 256,
              !relativePath.split(separator: 47, omittingEmptySubsequences: false).contains(where: {
                  $0.isEmpty || $0.elementsEqual([46]) || $0.elementsEqual([46, 46])
              }) else { throw AtlasObservedReaderError.invalidInput }
        let absolute = rootBytes + (rootBytes.last == 47 ? [] : [47]) + relativePath
        guard absolute.count <= AtlasObservedReaderLimits.maximumPathBytes else {
            throw AtlasObservedReaderError.invalidInput
        }
        route = .project
        self.root = root; self.relativePath = relativePath; absolutePath = absolute
        relativeHex = AtlasObservedReaderWire.hex(relativePath)
    }

    init(selectedFile absolutePath: [UInt8]) throws {
        guard absolutePath.first == 47, absolutePath.count > 1,
              absolutePath.count <= AtlasObservedReaderLimits.maximumPathBytes,
              !absolutePath.contains(0) else { throw AtlasObservedReaderError.invalidInput }
        let parts = absolutePath.dropFirst().split(separator: 47, omittingEmptySubsequences: false)
        guard parts.count <= 256,
              !parts.contains(where: { $0.isEmpty || $0.elementsEqual([46]) || $0.elementsEqual([46, 46]) }) else {
            throw AtlasObservedReaderError.invalidInput
        }
        route = .selectedFile
        root = ""; relativePath = []; relativeHex = ""
        self.absolutePath = absolutePath
    }

    var absoluteHex: String { AtlasObservedReaderWire.hex(absolutePath) }

    static func == (a: Self, b: Self) -> Bool {
        a.route == b.route && a.root.utf8.elementsEqual(b.root.utf8)
            && a.relativePath == b.relativePath && a.absolutePath == b.absolutePath
    }

    var displayPath: String {
        if route == .selectedFile {
            return String(bytes: absolutePath, encoding: .utf8) ?? "Native path (hex): " + absoluteHex
        }
        return String(bytes: relativePath, encoding: .utf8) ?? "Native path (hex): " + relativeHex
    }
}

struct AtlasObservedReaderRequest: Equatable, Sendable {
    let offset, bytes: UInt64
    let encoding: AtlasObservedReaderEncoding
    init(offset: UInt64, bytes: UInt64 = AtlasObservedReaderLimits.pageBytes,
         encoding: AtlasObservedReaderEncoding = .utf8) throws {
        guard (4...AtlasObservedReaderLimits.maximumPageBytes).contains(bytes),
              !offset.addingReportingOverflow(bytes).overflow else { throw AtlasObservedReaderError.invalidInput }
        self.offset = offset; self.bytes = bytes; self.encoding = encoding
    }
}

/// The worker resolves EOF on the already opened descriptor. The UI supplies
/// a byte budget and encoding, never the length of a previous observation.
struct AtlasObservedReaderTailRequest: Sendable {
    let bytes: UInt64
    let encoding: AtlasObservedReaderEncoding

    init(bytes: UInt64, encoding: AtlasObservedReaderEncoding) throws {
        guard (4...AtlasObservedReaderLimits.maximumPageBytes).contains(bytes) else {
            throw AtlasObservedReaderError.invalidInput
        }
        self.bytes = bytes; self.encoding = encoding
    }

    func admits(_ observation: AtlasObservedReaderObservation, visible: AtlasObservedByteRange) -> Bool {
        let length = observation.observedLength
        // The engine leaves three budget bytes for scalar/surrogate/CRLF
        // alignment at the beginning when the requested budget cannot fit all.
        let offset = length <= bytes ? 0 : length - (bytes - 3)
        let bomBytes: UInt64 = encoding == .utf8 ? 3 : 2
        return observation.request.offset == offset && observation.request.bytes == bytes
            && observation.request.encoding == encoding && observation.captureFilled
            && observation.consistency == "unchanged-metadata-not-atomic"
            && observation.finalObservedLength == length && visible.end == length
            && visible.start >= (offset > 3 ? offset - 3 : 0)
            && (visible.start <= offset || (observation.capturedRange.start == 0 && visible.start == bomBytes))
    }
}

/// A physical-line request scans the same opened descriptor from byte zero.
/// Its independent scan and retained-byte limits must both resolve before the
/// host may publish a page. A budget stop is not evidence of a missing line.
struct AtlasObservedReaderLineRequest: Equatable, Sendable {
    let firstLine, lines, maximumSelectedBytes, maximumScanBytes: UInt64
    let encoding: AtlasObservedReaderEncoding
    init(firstLine: UInt64, lines: UInt64 = 20,
         maximumSelectedBytes: UInt64 = AtlasObservedReaderLimits.pageBytes,
         maximumScanBytes: UInt64 = AtlasObservedReaderLimits.lineScanBytes,
         encoding: AtlasObservedReaderEncoding = .utf8) throws {
        guard firstLine > 0, (1...AtlasObservedReaderLimits.maximumLineCount).contains(lines),
              !firstLine.addingReportingOverflow(lines - 1).overflow,
              (4...AtlasObservedReaderLimits.maximumPageBytes).contains(maximumSelectedBytes),
              (1...AtlasObservedReaderLimits.maximumLineScanBytes).contains(maximumScanBytes) else {
            throw AtlasObservedReaderError.invalidInput
        }
        self.firstLine = firstLine; self.lines = lines
        self.maximumSelectedBytes = maximumSelectedBytes; self.maximumScanBytes = maximumScanBytes
        self.encoding = encoding
    }
}

/// Physical line identity belongs to the exact retained sequence established
/// by this prefix scan, never to an unrelated byte observation or live file.
struct AtlasObservedReaderLineNavigation: Equatable, Sendable, Decodable {
    let firstLine, lastLine, requestedFirstLine, requestedLines: UInt64
    let maximumScanBytes, maximumSelectedBytes, scannedInputBytes, payloadBytesRead, readCalls, linesSeen: UInt64
    let metadataConsistency: String

    init(from decoder: Decoder) throws {
        let w = try Wire(from: decoder)
        firstLine = w.first_line.value; lastLine = w.last_line.value
        requestedFirstLine = w.requested_first_line.value; requestedLines = w.requested_lines.value
        maximumScanBytes = w.max_scan_bytes.value; maximumSelectedBytes = w.max_selected_bytes.value
        scannedInputBytes = w.scanned_input_bytes.value; payloadBytesRead = w.payload_bytes_read.value
        readCalls = w.read_calls.value; linesSeen = w.lines_seen.value
        metadataConsistency = w.metadata_consistency
        let validated = try self.request(encoding: .utf8)
        guard firstLine == validated.firstLine, lastLine >= firstLine,
              lastLine - firstLine < validated.lines, linesSeen >= lastLine,
              scannedInputBytes > 0, scannedInputBytes <= payloadBytesRead,
              payloadBytesRead <= maximumScanBytes, linesSeen <= scannedInputBytes + 1,
              (1...AtlasObservedReaderLimits.maximumLineReadCalls).contains(readCalls),
              metadataConsistency == "unchanged-metadata-not-atomic" else {
            throw AtlasObservedReaderError.invalidResponse
        }
    }
    func request(encoding: AtlasObservedReaderEncoding) throws -> AtlasObservedReaderLineRequest {
        try .init(firstLine: requestedFirstLine, lines: requestedLines,
            maximumSelectedBytes: maximumSelectedBytes, maximumScanBytes: maximumScanBytes, encoding: encoding)
    }
    private struct Wire: Decodable {
        let first_line, last_line, requested_first_line, requested_lines: AtlasObservedReaderWire.Number
        let max_scan_bytes, max_selected_bytes, scanned_input_bytes, payload_bytes_read, read_calls, lines_seen: AtlasObservedReaderWire.Number
        let metadata_consistency: String
    }
}


/// Column units describe decoded line content, before shaping or tab expansion.
/// A UTF-16 or decoded UTF-8 offset inside a scalar is refused, never rounded.
enum AtlasObservedReaderColumnKind: String, CaseIterable, Identifiable, Sendable {
    case unicodeScalar = "unicode_scalar"
    case utf16CodeUnit = "utf16_code_unit"
    case decodedUTF8Byte = "decoded_utf8_byte"
    var id: Self { self }
    var abi: UInt64 { switch self { case .unicodeScalar: 1; case .utf16CodeUnit: 2; case .decodedUTF8Byte: 3 } }
    var label: String {
        switch self {
        case .unicodeScalar: "Unicode scalars"
        case .utf16CodeUnit: "UTF-16 code units"
        case .decodedUTF8Byte: "Decoded UTF-8 bytes"
        }
    }
}

struct AtlasObservedReaderPositionRequest: Equatable, Sendable {
    let line, column: UInt64
    let kind: AtlasObservedReaderColumnKind
    let maximumSelectedBytes, maximumScanBytes: UInt64
    let encoding: AtlasObservedReaderEncoding
    init(line: UInt64, column: UInt64, kind: AtlasObservedReaderColumnKind = .unicodeScalar,
         maximumSelectedBytes: UInt64 = AtlasObservedReaderLimits.pageBytes,
         maximumScanBytes: UInt64 = AtlasObservedReaderLimits.lineScanBytes,
         encoding: AtlasObservedReaderEncoding = .utf8) throws {
        guard line > 0, column > 0,
              (4...AtlasObservedReaderLimits.maximumPageBytes).contains(maximumSelectedBytes),
              (1...AtlasObservedReaderLimits.maximumLineScanBytes).contains(maximumScanBytes) else {
            throw AtlasObservedReaderError.invalidInput
        }
        self.line = line; self.column = column; self.kind = kind
        self.maximumSelectedBytes = maximumSelectedBytes; self.maximumScanBytes = maximumScanBytes
        self.encoding = encoding
    }
}

/// The point and its bounded context were retained during the same forward
/// scan. Copy and history keep this receipt relative to the accepted page.
struct AtlasObservedReaderPositionNavigation: Equatable, Sendable, Decodable {
    let line, column, originalOffset, windowUTF8Offset: UInt64
    let kind: AtlasObservedReaderColumnKind
    let maximumScanBytes, maximumSelectedBytes, scannedInputBytes, payloadBytesRead, readCalls: UInt64
    let metadataConsistency: String

    init(from decoder: Decoder) throws {
        let w = try Wire(from: decoder)
        guard let kind = AtlasObservedReaderColumnKind(rawValue: w.column_kind) else {
            throw AtlasObservedReaderError.invalidResponse
        }
        line = w.line.value; column = w.column.value; self.kind = kind
        originalOffset = w.original_offset.value; windowUTF8Offset = w.window_utf8_offset.value
        maximumScanBytes = w.max_scan_bytes.value; maximumSelectedBytes = w.max_selected_bytes.value
        scannedInputBytes = w.scanned_input_bytes.value; payloadBytesRead = w.payload_bytes_read.value
        readCalls = w.read_calls.value; metadataConsistency = w.metadata_consistency
        _ = try request(encoding: .utf8)
        guard scannedInputBytes > 0, originalOffset <= scannedInputBytes,
              scannedInputBytes <= payloadBytesRead, payloadBytesRead <= maximumScanBytes,
              windowUTF8Offset <= maximumSelectedBytes * 4,
              (1...AtlasObservedReaderLimits.maximumLineReadCalls).contains(readCalls),
              metadataConsistency == "unchanged-metadata-not-atomic" else {
            throw AtlasObservedReaderError.invalidResponse
        }
    }

    func request(encoding: AtlasObservedReaderEncoding) throws -> AtlasObservedReaderPositionRequest {
        try .init(line: line, column: column, kind: kind,
            maximumSelectedBytes: maximumSelectedBytes, maximumScanBytes: maximumScanBytes, encoding: encoding)
    }

    /// Convert an already decoded, bounded receipt to a native caret on the
    /// worker. Source decoding and original-byte resolution remain in Rust.
    /// A valid scalar point inside a composed character has no native caret.
    func nativeSelection(text: String, originalHex: String, visible: AtlasObservedByteRange,
                         encoding: AtlasObservedReaderEncoding, hasReplacements: Bool) throws -> NSRange? {
        guard originalOffset >= visible.start, originalOffset <= visible.end,
              windowUTF8Offset <= UInt64(text.utf8.count),
              let prefix = String(bytes: text.utf8.prefix(Int(windowUTF8Offset)), encoding: .utf8) else {
            throw AtlasObservedReaderError.invalidResponse
        }
        // A replacement can obscure the original width of earlier input.
        // Keep the exact engine point but do not invent a native mapping.
        guard !hasReplacements else { return nil }
        let encoded = AtlasObservedReaderSearchRequest.originalBytes(text, encoding: encoding)
        let prefixBytes = AtlasObservedReaderSearchRequest.originalBytes(prefix, encoding: encoding)
        guard AtlasObservedReaderWire.hex(encoded) == originalHex,
              UInt64(prefixBytes.count) == originalOffset - visible.start else {
            throw AtlasObservedReaderError.invalidResponse
        }
        let offset = prefix.utf16.count, native = text as NSString
        guard offset == 0 || offset == native.length
                || native.rangeOfComposedCharacterSequence(at: offset).location == offset else { return nil }
        return NSRange(location: offset, length: 0)
    }

    private struct Wire: Decodable {
        let line, column, original_offset, window_utf8_offset: AtlasObservedReaderWire.Number
        let column_kind, metadata_consistency: String
        let max_scan_bytes, max_selected_bytes, scanned_input_bytes, payload_bytes_read, read_calls: AtlasObservedReaderWire.Number
    }
}

struct AtlasObservedByteRange: Equatable, Sendable, Decodable {
    let start, end: UInt64
    var count: UInt64 { end - start }
    init(start: UInt64, end: UInt64) throws {
        guard start <= end else { throw AtlasObservedReaderError.invalidResponse }
        self.start = start; self.end = end
    }
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        try self.init(start: c.decode(AtlasObservedReaderWire.Number.self, forKey: .start).value,
            end: c.decode(AtlasObservedReaderWire.Number.self, forKey: .end).value)
    }
    func contains(_ other: Self) -> Bool { start <= other.start && other.end <= end }
    private enum CodingKeys: CodingKey { case start, end }
}

struct AtlasObservedReaderIdentity: Equatable, Sendable {
    let owner, file: UInt64
    let path: [UInt8]
    let displayPath: String
    static func == (a: Self, b: Self) -> Bool { a.owner == b.owner && a.file == b.file && a.path == b.path }
}

struct AtlasObservedReaderInfo: Sendable {
    let identity: AtlasObservedReaderIdentity
    let initialLength, sourceBytesRead, readCalls, retainedBytes: UInt64
    let retained: [UInt64]
    var copiedBytes: UInt64 = 0

    static func decode(_ json: String?, handle: UInt64, input: AtlasObservedReaderInput,
                       initial: Bool = false) throws -> Self {
        let data = try AtlasObservedReaderWire.admit(json, handle: handle)
        do {
            let header = try JSONDecoder().decode(AtlasObservedReaderWire.Header.self, from: data)
            let identity = try header.identity(handle: handle, input: input, command: "info")
            let wire = try JSONDecoder().decode(Wire.self, from: data)
            let ids = wire.retained_observations.map(\.value)
            let copied = wire.retained_copied_bytes?.value ?? 0
            guard wire.cache_capacity.value == UInt64(AtlasObservedReaderLimits.retainedObservations),
                  ids.count <= AtlasObservedReaderLimits.retainedObservations,
                  ids.allSatisfy({ $0 > 0 }), zip(ids, ids.dropFirst()).allSatisfy({ $0.0 < $0.1 }),
                  wire.retained_payload_bytes.value <= UInt64(ids.count)
                    * (AtlasObservedReaderLimits.maximumPageBytes + 2 * AtlasObservedReaderLimits.contextBytes),
                  copied <= wire.retained_payload_bytes.value,
                  copied <= UInt64(ids.count) * (UInt64(AtlasObservedReaderSearchLimits.maximumWitnessBytes)
                    + AtlasRetainedSearchContext.beforeBytes + AtlasRetainedSearchContext.afterBytes),
                  wire.retained_payload_bytes.value - copied <= wire.payload_bytes_read.value,
                  !initial || (ids.isEmpty && wire.payload_bytes_read.value == 0 && wire.read_calls.value == 0) else {
                throw AtlasObservedReaderError.invalidResponse
            }
            return Self(identity: identity, initialLength: wire.initial_observed_length.value,
                sourceBytesRead: wire.payload_bytes_read.value, readCalls: wire.read_calls.value,
                retainedBytes: wire.retained_payload_bytes.value, retained: ids, copiedBytes: copied)
        } catch { throw AtlasObservedReaderError.invalidResponse }
    }
    private struct Wire: Decodable {
        let initial_observed_length, payload_bytes_read, read_calls, cache_capacity, retained_payload_bytes: AtlasObservedReaderWire.Number
        let retained_observations: [AtlasObservedReaderWire.Number]
        let retained_copied_bytes: AtlasObservedReaderWire.Number?
    }
}

/// The digest identifies only capturedRange, including bounded decode context.
/// A different observation is never another page of one immutable whole file.
struct AtlasObservedReaderObservation: Equatable, Sendable {
    let identity: AtlasObservedReaderIdentity
    let id: UInt64
    let request: AtlasObservedReaderRequest
    let requestedVisible, requestedCapture: AtlasObservedByteRange
    let observedLength: UInt64
    let finalObservedLength: UInt64?
    let capturedRange: AtlasObservedByteRange
    let extentSHA256, consistency: String
    let captureFilled, wholeFileObserved: Bool
    let sourceBytesRead, readCalls: UInt64
    var retainedSearchContext: AtlasObservedReaderRetainedContext? = nil
}

struct AtlasObservedReaderPage: Sendable {
    let observation: AtlasObservedReaderObservation
    let visibleRange: AtlasObservedByteRange
    let boundariesAdjusted: Bool
    let firstPhysicalLine: UInt64?
    let text, originalHex: String
    let hasReplacements: Bool
    let nextOffset: UInt64?
    let findHit: AtlasObservedReaderHitNavigation?
    let lineNavigation: AtlasObservedReaderLineNavigation?
    var positionNavigation: AtlasObservedReaderPositionNavigation? = nil
    var positionSelection: NSRange? = nil
    var isTail = false
    /// Only bytes retained by this observation, before decoder boundary trims.
    /// An absent field on an older transport does not imply raw-byte coverage.
    var byteWindow: AtlasByteWindow? = nil
    /// Raw Find pages grant byte selection only and create no decoded source.
    var isByteOnly = false

    var verifiedSearchSelection: NSRange? {
        guard !isByteOnly, let decoded = findHit?.decodedRange else { return nil }
        return AtlasSource(path: observation.identity.displayPath, text: text)
            .utf16Range(byteStart: decoded.start, byteEnd: decoded.end)
    }

    func matches(_ other: Self) -> Bool {
        observation == other.observation && visibleRange == other.visibleRange
            && boundariesAdjusted == other.boundariesAdjusted && firstPhysicalLine == other.firstPhysicalLine
            && text.utf8.elementsEqual(other.text.utf8) && originalHex == other.originalHex
            && hasReplacements == other.hasReplacements && nextOffset == other.nextOffset
            && byteWindow == other.byteWindow && isByteOnly == other.isByteOnly
            && findHit == other.findHit && lineNavigation == other.lineNavigation
            && isTail == other.isTail && positionNavigation == other.positionNavigation && positionSelection == other.positionSelection
    }

    static func decode(_ json: String?, handle: UInt64, input: AtlasObservedReaderInput,
                       request: AtlasObservedReaderRequest? = nil, retained: Self? = nil,
                       hit: AtlasObservedReaderSearchWitness? = nil,
                       lines: AtlasObservedReaderLineRequest? = nil,
                       capturedHit: AtlasObservedReaderSearchWitness? = nil,
                       position: AtlasObservedReaderPositionRequest? = nil,
                       tail: AtlasObservedReaderTailRequest? = nil) throws -> Self {
        guard [request != nil, retained != nil, lines != nil, capturedHit != nil, position != nil, tail != nil].filter({ $0 }).count == 1,
              hit == nil || request != nil else {
            throw AtlasObservedReaderError.invalidInput
        }
        let data = try AtlasObservedReaderWire.admit(json, handle: handle)
        do {
            let header = try JSONDecoder().decode(AtlasObservedReaderWire.Header.self, from: data)
            let command: String
            if retained != nil { command = "retained-window" }
            else if capturedHit != nil { command = "search-excerpt" }
            else if position != nil { command = "position" }
            else if lines != nil { command = "lines" }
            else if hit != nil { command = "observe-hit" }
            else if tail != nil { command = "tail" }
            else { command = "window" }
            let identity = try header.identity(handle: handle, input: input, command: command)
            let w = try JSONDecoder().decode(Wire.self, from: data)
            guard retained != nil || (w.line_navigation != nil) == (lines != nil),
                  retained != nil || (w.position_navigation != nil) == (position != nil),
                  [w.line_navigation != nil, w.position_navigation != nil, w.find_hit != nil].filter({ $0 }).count <= 1 else {
                throw AtlasObservedReaderError.invalidResponse
            }
            let isByteOnly = w.text_kind == "original-bytes"
            let basis = try JSONDecoder().decode(AtlasObservedReaderWire.Observation.self, from: data)
            let observation = try basis.value(identity: identity, reads: retained == nil && capturedHit == nil,
                lineNavigation: w.line_navigation, positionNavigation: w.position_navigation, isByteOnly: isByteOnly)
            guard retained != nil || (observation.retainedSearchContext != nil) == (capturedHit != nil),
                  w.find_hit?.isCapturedExcerpt == true || observation.retainedSearchContext == nil else {
                throw AtlasObservedReaderError.invalidResponse
            }
            if let origin = observation.retainedSearchContext {
                guard let selected = w.find_hit, origin.matches(selected), w.line_navigation == nil else {
                    throw AtlasObservedReaderError.invalidResponse
                }
            } else if w.find_hit?.isCapturedExcerpt == true { throw AtlasObservedReaderError.invalidResponse }
            if let tail, !tail.admits(observation, visible: w.visible_range) {
                throw AtlasObservedReaderError.invalidResponse
            }
            if let lines {
                guard let navigation = w.line_navigation,
                      try navigation.request(encoding: observation.request.encoding) == lines else {
                    throw AtlasObservedReaderError.invalidResponse
                }
            }
            if let position {
                guard let navigation = w.position_navigation,
                      try navigation.request(encoding: observation.request.encoding) == position else {
                    throw AtlasObservedReaderError.invalidResponse
                }
            }
            let first = w.first_physical_line?.value, next = w.next_offset?.value
            // Removing a source BOM is the only valid start adjustment for a
            // scan-resolved line. The receipt also proves the first physical
            // line of a BOM-only source even when its decoded text is empty.
            let startsAtResolvedLine = w.visible_range.start == observation.requestedVisible.start
                || (w.line_navigation?.firstLine == 1 && observation.requestedVisible.start == 0
                    && w.visible_range.start == (observation.request.encoding == .utf8 ? 3 : 2))
            let prefixProvesFirstLine = first == nil
                || (w.visible_range.count > 0 && w.visible_range.start <= 4
                    && observation.capturedRange.start == 0 && first! > 0
                    && first! <= w.visible_range.start + 1)
            let validFirstLine: Bool
            if let lines = w.line_navigation {
                validFirstLine = first == lines.firstLine && startsAtResolvedLine
                    && w.visible_range.end == observation.requestedVisible.end
            } else if let position = w.position_navigation {
                // The prefix scan can establish the target line for a page
                // beginning inside it. A page containing earlier lines keeps
                // only independently known file-prefix line evidence.
                validFirstLine = first == position.line || prefixProvesFirstLine
            } else {
                validFirstLine = prefixProvesFirstLine
            }
            let text: String, hasReplacements: Bool
            if isByteOnly {
                guard w.text == nil, w.has_replacements == nil,
                      w.text_unavailable_reason == "raw-bytes", w.find_hit?.mode == "raw-bytes",
                      w.find_hit?.decodedRange == nil, w.line_navigation == nil, w.position_navigation == nil,
                      first == nil, !w.boundaries_adjusted, w.visible_range.count > 0 else {
                    throw AtlasObservedReaderError.invalidResponse
                }
                // Compatibility storage only; the model creates no AtlasSource
                // for this explicit byte-only page.
                text = ""; hasReplacements = false
            } else {
                guard w.text_kind == "logical-observed-text-not-shaped",
                      let decoded = w.text, let replacements = w.has_replacements,
                      w.text_unavailable_reason == nil, w.find_hit?.mode != "raw-bytes" else {
                    throw AtlasObservedReaderError.invalidResponse
                }
                text = decoded; hasReplacements = replacements
            }
            guard request == nil || observation.request == request,
                  observation.capturedRange.contains(w.visible_range),
                  w.visible_range.end <= observation.requestedVisible.end,
                  w.visible_range.count <= observation.request.bytes,
                  isByteOnly || w.boundaries_adjusted == (w.visible_range != observation.requestedVisible),
                  text.utf8.count <= Int(AtlasObservedReaderLimits.maximumPageBytes) * 4,
                  AtlasObservedReaderWire.validHex(w.original_hex, bytes: w.visible_range.count),
                  validFirstLine,
                  next == (w.visible_range.end < observation.observedLength ? w.visible_range.end : nil),
                  next == nil || next! > observation.request.offset else {
                throw AtlasObservedReaderError.invalidResponse
            }
            let byteWindow = try w.byte_window.map { bytes in
                try AtlasByteWindow.decode(bytes,
                    expectedStart: max(observation.requestedVisible.start, observation.capturedRange.start),
                    expectedEnd: min(observation.requestedVisible.end, observation.capturedRange.end),
                    sourceLength: observation.observedLength,
                    textStart: w.visible_range.start, textEnd: w.visible_range.end, textHex: w.original_hex)
            }
            if isByteOnly {
                guard let byteWindow, byteWindow.start == w.visible_range.start,
                      byteWindow.end == w.visible_range.end, byteWindow.originalHex == w.original_hex,
                      byteWindow.nextOffset == next else { throw AtlasObservedReaderError.invalidResponse }
            }
            let page = Self(observation: observation, visibleRange: w.visible_range,
                boundariesAdjusted: w.boundaries_adjusted, firstPhysicalLine: first,
                text: text, originalHex: w.original_hex, hasReplacements: hasReplacements, nextOffset: next,
                findHit: w.find_hit, lineNavigation: w.line_navigation, positionNavigation: w.position_navigation,
                positionSelection: try w.position_navigation?.nativeSelection(text: text, originalHex: w.original_hex,
                    visible: w.visible_range, encoding: observation.request.encoding, hasReplacements: hasReplacements),
                isTail: tail != nil || retained?.isTail == true, byteWindow: byteWindow, isByteOnly: isByteOnly)
            if let hit = hit ?? capturedHit { try hit.validateVerifiedContext(page) }
            else if retained == nil, w.find_hit != nil { throw AtlasObservedReaderError.invalidResponse }
            guard retained == nil || page.matches(retained!) else { throw AtlasObservedReaderError.invalidResponse }
            return page
        } catch { throw AtlasObservedReaderError.invalidResponse }
    }
    private struct Wire: Decodable {
        let text_kind, original_hex: String
        let text, text_unavailable_reason: String?
        let byte_window: AtlasByteWindow.Wire?
        let visible_range: AtlasObservedByteRange
        let boundaries_adjusted: Bool
        let has_replacements: Bool?
        let first_physical_line, next_offset: AtlasObservedReaderWire.Number?
        let find_hit: AtlasObservedReaderHitNavigation?
        let line_navigation: AtlasObservedReaderLineNavigation?
        let position_navigation: AtlasObservedReaderPositionNavigation?
        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            text_kind = try c.decode(String.self, forKey: .text_kind)
            text = try c.decode(String?.self, forKey: .text)
            text_unavailable_reason = try c.decodeIfPresent(String.self, forKey: .text_unavailable_reason)
            original_hex = try c.decode(String.self, forKey: .original_hex)
            byte_window = try c.decodeIfPresent(AtlasByteWindow.Wire.self, forKey: .byte_window)
            visible_range = try c.decode(AtlasObservedByteRange.self, forKey: .visible_range)
            boundaries_adjusted = try c.decode(Bool.self, forKey: .boundaries_adjusted)
            has_replacements = try c.decode(Bool?.self, forKey: .has_replacements)
            first_physical_line = try c.decodeIfPresent(AtlasObservedReaderWire.Number.self, forKey: .first_physical_line)
            next_offset = try c.decodeIfPresent(AtlasObservedReaderWire.Number.self, forKey: .next_offset)
            find_hit = try c.decodeIfPresent(AtlasObservedReaderHitNavigation.self, forKey: .find_hit)
            line_navigation = try c.decodeIfPresent(AtlasObservedReaderLineNavigation.self, forKey: .line_navigation)
            position_navigation = try c.decodeIfPresent(AtlasObservedReaderPositionNavigation.self, forKey: .position_navigation)
        }
        private enum CodingKeys: CodingKey {
            case text_kind, text, text_unavailable_reason, original_hex, byte_window, visible_range,
                 boundaries_adjusted, has_replacements, first_physical_line, next_offset,
                 find_hit, line_navigation, position_navigation
        }
    }
}

struct AtlasObservedReaderCopy: Sendable {
    let originalHex: String
    static func decode(_ json: String?, handle: UInt64, input: AtlasObservedReaderInput,
                       page: AtlasObservedReaderPage) throws -> Self {
        let data = try AtlasObservedReaderWire.admit(json, handle: handle)
        do {
            let header = try JSONDecoder().decode(AtlasObservedReaderWire.Header.self, from: data)
            let identity = try header.identity(handle: handle, input: input, command: "copy-range")
            let basis = try JSONDecoder().decode(AtlasObservedReaderWire.Observation.self, from: data)
            let w = try JSONDecoder().decode(Wire.self, from: data)
            let observation = try basis.value(identity: identity, reads: false, lineNavigation: w.line_navigation, positionNavigation: w.position_navigation, isByteOnly: page.isByteOnly)
            guard observation == page.observation, w.line_navigation == page.lineNavigation,
                  w.position_navigation == page.positionNavigation, w.copy_domain == "original-bytes",
                  w.original_range == page.visibleRange, w.original_hex == page.originalHex,
                  AtlasObservedReaderWire.validHex(w.original_hex, bytes: w.original_range.count) else {
                throw AtlasObservedReaderError.invalidResponse
            }
            return Self(originalHex: w.original_hex)
        } catch { throw AtlasObservedReaderError.invalidResponse }
    }
    private struct Wire: Decodable {
        let copy_domain, original_hex: String
        let original_range: AtlasObservedByteRange
        let line_navigation: AtlasObservedReaderLineNavigation?
        let position_navigation: AtlasObservedReaderPositionNavigation?
    }
}

/// Native coordinates name one displayed observation. UTF-16 to UTF-8
/// conversion happens on the worker; only the retained Rust decoder maps those
/// display coordinates to original bytes.
struct AtlasObservedReaderSelectionRequest: Sendable {
    let page: AtlasObservedReaderPage
    let nativeRange: NSRange
    let utf8Start, utf8End: UInt64
    let text: String

    init(page: AtlasObservedReaderPage, nativeRange: NSRange) throws {
        guard page.visibleRange.count <= AtlasObservedReaderLimits.maximumPageBytes,
              page.text.utf8.count <= Int(AtlasObservedReaderLimits.maximumPageBytes * 3),
              AtlasObservedReaderWire.validHex(page.originalHex, bytes: page.visibleRange.count) else {
            throw AtlasObservedReaderError.invalidInput
        }
        let native = page.text as NSString
        guard nativeRange.location != NSNotFound, nativeRange.location >= 0,
              nativeRange.length > 0, nativeRange.location <= native.length,
              nativeRange.length <= native.length - nativeRange.location,
              native.rangeOfComposedCharacterSequences(for: nativeRange) == nativeRange,
              let range = Range(nativeRange, in: page.text) else {
            throw AtlasObservedReaderError.invalidInput
        }
        let start = page.text.utf8.distance(from: page.text.utf8.startIndex, to: range.lowerBound)
        let end = page.text.utf8.distance(from: page.text.utf8.startIndex, to: range.upperBound)
        guard start >= 0, start < end else { throw AtlasObservedReaderError.invalidInput }
        self.page = page; self.nativeRange = nativeRange
        utf8Start = UInt64(start); utf8End = UInt64(end); text = String(page.text[range])
    }
}

/// Exact selected bytes of one immutable observed extent. This does not claim
/// that unseen ranges were captured or that the whole file had one revision.
struct AtlasObservedReaderSelection: Sendable, Identifiable {
    let id: UUID
    let observation: AtlasObservedReaderObservation
    let visibleRange: AtlasObservedByteRange
    let nativeRange: NSRange
    let utf8Start, utf8End: UInt64
    let originalRange: AtlasObservedByteRange
    let text, originalHex, withLocationText: String
    let containsReplacements: Bool

    var summary: String {
        "Selected original bytes \(originalRange.start)..<\(originalRange.end) · observation \(observation.id)"
            + (containsReplacements ? " · decoded text includes replacement characters." : " · line endings preserved.")
    }

    static func decode(_ json: String?, input: AtlasObservedReaderInput,
                       request: AtlasObservedReaderSelectionRequest) throws -> Self {
        let page = request.page, owner = request.page.observation.identity.owner
        let data = try AtlasObservedReaderWire.admit(json, handle: owner)
        do {
            let decoder = JSONDecoder(), w = try decoder.decode(Wire.self, from: data)
            let identity = try decoder.decode(AtlasObservedReaderWire.Header.self, from: data)
                .identity(handle: owner, input: input, command: "resolve-selection")
            let basis = try decoder.decode(AtlasObservedReaderWire.Observation.self, from: data)
            let observation = try basis.value(identity: identity, reads: false, lineNavigation: w.line_navigation, positionNavigation: w.position_navigation)
            guard observation == page.observation, w.line_navigation == page.lineNavigation,
                  w.position_navigation == page.positionNavigation,
                  w.selection_namespace == "native-text", w.window_original_range == page.visibleRange,
                  w.window_utf8_range.start == request.utf8Start, w.window_utf8_range.end == request.utf8End,
                  w.original_range.count > 0, page.visibleRange.contains(w.original_range),
                  w.original_range.count <= AtlasObservedReaderLimits.maximumPageBytes,
                  w.text.utf8.elementsEqual(request.text.utf8),
                  AtlasObservedReaderWire.validHex(w.original_hex, bytes: w.original_range.count),
                  !w.contains_replacements || page.hasReplacements,
                  !w.contains_replacements || w.text.unicodeScalars.contains(where: { $0.value == 0xfffd }) else {
                throw AtlasObservedReaderError.invalidResponse
            }
            let raw = Array(page.originalHex.utf8)
            let start = Int((w.original_range.start - page.visibleRange.start) * 2)
            let end = Int((w.original_range.end - page.visibleRange.start) * 2)
            guard raw[start..<end].elementsEqual(w.original_hex.utf8) else {
                throw AtlasObservedReaderError.invalidResponse
            }
            let encoding = observation.request.encoding
            let encoded = AtlasObservedReaderSearchRequest.originalBytes(w.text, encoding: encoding)
            let roundTrips = AtlasObservedReaderWire.hex(encoded) == w.original_hex
            guard roundTrips == !w.contains_replacements else { throw AtlasObservedReaderError.invalidResponse }
            if !page.hasReplacements {
                // Encoding a qualified lossless prefix is a receipt correlation
                // check, not another source decoder. Equal words elsewhere in
                // the page cannot lend their offsets to this native selection.
                guard let range = Range(request.nativeRange, in: page.text),
                      AtlasObservedReaderWire.hex(AtlasObservedReaderSearchRequest.originalBytes(page.text,
                        encoding: encoding)) == page.originalHex else { throw AtlasObservedReaderError.invalidResponse }
                let prefixBytes = AtlasObservedReaderSearchRequest.originalBytes(
                    String(page.text[..<range.lowerBound]), encoding: encoding).count
                guard w.original_range.start == page.visibleRange.start + UInt64(prefixBytes),
                      w.original_range.end == w.original_range.start + UInt64(encoded.count) else {
                    throw AtlasObservedReaderError.invalidResponse
                }
            }
            var provenance: [String: Any] = [
                "source": "retained-observed-extent", "whole_file_immutable": false,
                "owner": String(owner), "file_id": String(identity.file), "observation": String(observation.id),
                "extent_sha256": observation.extentSHA256,
                "captured_range": ["start": String(observation.capturedRange.start), "end": String(observation.capturedRange.end)],
                "original_range": ["start": String(w.original_range.start), "end": String(w.original_range.end)],
                "path": ["encoding": "unix-bytes", "hex": AtlasObservedReaderWire.hex(identity.path),
                         "display": identity.displayPath],
                "encoding": encoding.rawValue, "copy_representation": "logical-unicode",
                "line_endings": "preserved", "contains_replacements": w.contains_replacements
            ]
            if let origin = observation.retainedSearchContext {
                provenance["retained_search_context"] = [
                    "query_generation": String(origin.generation), "search_observation": String(origin.searchObservation),
                    "page_start_after": String(origin.pageStartAfter), "hit_index": String(origin.index),
                    "occurrence_id": String(origin.occurrence), "complete": origin.complete,
                    "match_range": ["start": String(origin.matchRange.start), "end": String(origin.matchRange.end)],
                    "requested_range": ["start": String(origin.requestedRange.start), "end": String(origin.requestedRange.end)],
                    "original_range": ["start": String(origin.originalRange.start), "end": String(origin.originalRange.end)]
                ] as [String: Any]
            }
            let location = String(decoding: try JSONSerialization.data(withJSONObject: provenance,
                options: [.sortedKeys]), as: UTF8.self)
            return Self(id: UUID(), observation: observation, visibleRange: page.visibleRange,
                nativeRange: request.nativeRange, utf8Start: request.utf8Start, utf8End: request.utf8End,
                originalRange: w.original_range, text: w.text, originalHex: w.original_hex,
                withLocationText: "FCB observed selection (original byte offsets; other ranges unknown)\n"
                    + location + "\n\n" + w.text,
                containsReplacements: w.contains_replacements)
        } catch { throw AtlasObservedReaderError.invalidResponse }
    }
    private struct Wire: Decodable {
        let selection_namespace: String
        let window_original_range, window_utf8_range, original_range: AtlasObservedByteRange
        let text, original_hex: String
        let contains_replacements: Bool
        let line_navigation: AtlasObservedReaderLineNavigation?
        let position_navigation: AtlasObservedReaderPositionNavigation?
    }
}

struct AtlasObservedReaderTransport: Sendable {
    // Shared only by the real native registry. Injected transports opt in with
    // their own domain; a numeric handle is never sufficient for a transfer.
    static let nativeDomain = UUID()
    let create: @Sendable () -> UInt64
    let open: @Sendable (UInt64, AtlasObservedReaderInput, AtlasSearchCancellation) throws -> String?
    let info: @Sendable (UInt64) throws -> String?
    let window: @Sendable (UInt64, AtlasObservedReaderRequest, AtlasSearchCancellation) throws -> String?
    let retained: @Sendable (UInt64, UInt64) throws -> String?
    let copy: @Sendable (UInt64, UInt64, UInt64, UInt64) throws -> String?
    let cancel: @Sendable (UInt64) -> Bool
    let close: @Sendable (UInt64) -> Bool
    let retirementFailed: @Sendable () -> Void
    var search: AtlasObservedReaderSearchTransport? = nil
    var lines: (@Sendable (UInt64, AtlasObservedReaderLineRequest, AtlasSearchCancellation) throws -> String?)? = nil
    var position: (@Sendable (UInt64, AtlasObservedReaderPositionRequest, AtlasSearchCancellation) throws -> String?)? = nil
    var resolveSelection: (@Sendable (UInt64, UInt64, UInt64, UInt64) throws -> String?)? = nil
    var tail: (@Sendable (UInt64, AtlasObservedReaderTailRequest, AtlasSearchCancellation) throws -> String?)? = nil
    var domain: UUID? = nil
    var compareRanges: (@Sendable (AtlasObservedReaderComparisonRequest) throws -> String?)? = nil
}

// Shared by the bounded range and search receipts. Neither admits a complete
// capture identity or grants authority to follow a pathname again.
enum AtlasObservedReaderWire {
    struct Number: Decodable {
        let value: UInt64
        init(from decoder: Decoder) throws {
            let string = try decoder.singleValueContainer().decode(String.self)
            guard let value = UInt64(string), String(value) == string else { throw AtlasObservedReaderError.invalidResponse }
            self.value = value
        }
    }
    static func hex(_ bytes: [UInt8]) -> String { bytes.map { String(format: "%02x", $0) }.joined() }
    static func validHex(_ value: String, bytes: UInt64) -> Bool {
        guard bytes <= UInt64(AtlasObservedReaderLimits.responseBytes / 2), value.utf8.count == Int(bytes) * 2 else { return false }
        return value.utf8.allSatisfy { (48...57).contains($0) || (97...102).contains($0) }
    }
    static func admit(_ json: String?, handle: UInt64) throws -> Data {
        guard let json, handle > 0, json.utf8.count <= AtlasObservedReaderLimits.responseBytes,
              let data = json.data(using: .utf8) else { throw AtlasObservedReaderError.invalidResponse }
        struct Status: Decodable {
            let schema, status: String
            let owner: Number
            let error: Failure?
            struct Failure: Decodable { let code: String }
        }
        guard let status = try? JSONDecoder().decode(Status.self, from: data),
              status.schema == "fcb.observed-reader/1", status.owner.value == handle else {
            throw AtlasObservedReaderError.invalidResponse
        }
        if status.status == "error" {
            guard let code = status.error?.code, !code.isEmpty, code.utf8.count <= 512,
                  code.unicodeScalars.allSatisfy({ $0.value >= 32 && $0.value != 127 }) else {
                throw AtlasObservedReaderError.invalidResponse
            }
            throw AtlasObservedReaderError.engine(code)
        }
        guard status.status == "ok", status.error == nil else { throw AtlasObservedReaderError.invalidResponse }
        return data
    }
    struct Header: Decodable {
        let command, capture_kind, source_observation: String
        let owner, file_id: Number
        let native_presented, whole_file_immutable: Bool
        let path: Path
        let capture_sha256, whole_file_sha256, source_revision: String?
        struct Path: Decodable { let encoding, hex, display: String }
        func identity(handle: UInt64, input: AtlasObservedReaderInput, command expected: String) throws -> AtlasObservedReaderIdentity {
            guard command == expected, owner.value == handle, file_id.value == 1,
                  capture_kind == "observed-extent", source_observation == "open-file-ranges-not-atomic",
                  !native_presented, !whole_file_immutable, capture_sha256 == nil,
                  whole_file_sha256 == nil, source_revision == nil, path.encoding == "unix-bytes",
                  path.hex == AtlasObservedReaderWire.hex(input.absolutePath), path.display.utf8.count <= 65_536 else {
                throw AtlasObservedReaderError.invalidResponse
            }
            return AtlasObservedReaderIdentity(owner: handle, file: file_id.value,
                path: input.absolutePath, displayPath: path.display)
        }
    }
    struct Observation: Decodable {
        let observation, requested_offset, requested_bytes, observed_length, captured_bytes: Number
        let final_observed_length: Number?
        let observation_source_bytes_read, observation_read_calls, additional_source_bytes_read, additional_read_calls: Number
        let encoding, encoding_basis, extent_sha256, consistency: String
        let requested_visible_range, requested_capture_range, captured_range: AtlasObservedByteRange
        let requested_capture_filled, whole_file_observed: Bool
        let retained_search_context: AtlasObservedReaderRetainedContext?
        func value(identity: AtlasObservedReaderIdentity, reads: Bool,
                   lineNavigation: AtlasObservedReaderLineNavigation? = nil,
                   positionNavigation: AtlasObservedReaderPositionNavigation? = nil,
                    isByteOnly: Bool = false) throws -> AtlasObservedReaderObservation {
            guard let kind = AtlasObservedReaderEncoding(rawValue: encoding) else { throw AtlasObservedReaderError.invalidResponse }
            let request = try AtlasObservedReaderRequest(offset: requested_offset.value, bytes: requested_bytes.value, encoding: kind)
            let length = observed_length.value
            guard observation.value > 0, encoding_basis == "explicit-for-this-observation",
                  request.offset <= length, requested_visible_range.start == request.offset,
                  requested_visible_range.end <= min(length, request.offset + request.bytes),
                  requested_capture_range.contains(requested_visible_range), requested_capture_range.end <= length,
                  requested_visible_range.start - requested_capture_range.start <= AtlasObservedReaderLimits.contextBytes,
                  requested_capture_range.end - requested_visible_range.end <= AtlasObservedReaderLimits.contextBytes,
                  requested_capture_range.contains(captured_range), captured_range.start == requested_capture_range.start,
                  captured_bytes.value == captured_range.count,
                  captured_range.count <= AtlasObservedReaderLimits.maximumPageBytes + 2 * AtlasObservedReaderLimits.contextBytes,
                  AtlasObservedReaderWire.validHex(extent_sha256, bytes: 32),
                  requested_capture_filled == (captured_range == requested_capture_range),
                  !whole_file_observed || (captured_range.start == 0 && captured_range.end == length
                    && consistency == "unchanged-metadata-not-atomic"),
                  captured_range.count == 0 || observation_read_calls.value > 0 || retained_search_context != nil,
                  consistency != "unchanged-metadata-not-atomic" || final_observed_length?.value == length,
                  (reads ? (additional_source_bytes_read.value == observation_source_bytes_read.value
                    && additional_read_calls.value == observation_read_calls.value)
                    : (additional_source_bytes_read.value == 0 && additional_read_calls.value == 0)) else {
                throw AtlasObservedReaderError.invalidResponse
            }
            if let origin = retained_search_context {
                try origin.validate(page: observation.value, length: length)
                let visibleStart = isByteOnly ? captured_range.start
                    : (captured_range.start == 0 ? 0 : captured_range.start + 4)
                let visibleEnd = isByteOnly ? captured_range.end
                    : (captured_range.end == length ? length : captured_range.end - min(captured_range.end, 4))
                guard lineNavigation == nil, positionNavigation == nil,
                      consistency == "host-supplied-sequence", final_observed_length?.value == length,
                      origin.originalRange == captured_range, requested_capture_filled, !whole_file_observed,
                      request.bytes == max(4, captured_range.count),
                      requested_visible_range.start == visibleStart, requested_visible_range.end == visibleEnd,
                      requested_visible_range.contains(origin.matchRange),
                      observation_source_bytes_read.value == 0, observation_read_calls.value == 0,
                      additional_source_bytes_read.value == 0, additional_read_calls.value == 0 else {
                    throw AtlasObservedReaderError.invalidResponse
                }
            } else if let lineNavigation {
                guard positionNavigation == nil, request.bytes == lineNavigation.maximumSelectedBytes,
                      requested_visible_range.count > 0, requested_capture_filled,
                      (lineNavigation.lastLine - lineNavigation.firstLine + 1 == lineNavigation.requestedLines
                        || requested_visible_range.end == length),
                      requested_visible_range.start - requested_capture_range.start <= 4,
                      requested_capture_range.end - requested_visible_range.end <= 4,
                      captured_range.end <= lineNavigation.payloadBytesRead,
                      requested_visible_range.end <= lineNavigation.scannedInputBytes,
                      observation_source_bytes_read.value == lineNavigation.payloadBytesRead,
                      observation_read_calls.value == lineNavigation.readCalls,
                      consistency == "host-supplied-sequence", final_observed_length?.value == length else {
                    throw AtlasObservedReaderError.invalidResponse
                }
            } else if let positionNavigation {
                guard request.bytes == positionNavigation.maximumSelectedBytes,
                      requested_capture_filled, !whole_file_observed,
                      positionNavigation.originalOffset >= requested_visible_range.start,
                      positionNavigation.originalOffset <= requested_visible_range.end,
                      captured_range.end <= positionNavigation.payloadBytesRead,
                      requested_visible_range.end <= positionNavigation.payloadBytesRead,
                      observation_source_bytes_read.value == positionNavigation.payloadBytesRead,
                      observation_read_calls.value == positionNavigation.readCalls,
                      consistency == "host-supplied-sequence", final_observed_length?.value == length else {
                    throw AtlasObservedReaderError.invalidResponse
                }
            } else {
                guard requested_visible_range.end == min(length, request.offset + request.bytes),
                      ["unchanged-metadata-not-atomic", "changed-during-read", "short-read", "metadata-unavailable"].contains(consistency),
                      observation_source_bytes_read.value == captured_range.count,
                      observation_read_calls.value <= AtlasObservedReaderLimits.maximumReadCalls else {
                    throw AtlasObservedReaderError.invalidResponse
                }
            }
            return AtlasObservedReaderObservation(identity: identity, id: observation.value, request: request,
                requestedVisible: requested_visible_range, requestedCapture: requested_capture_range,
                observedLength: length, finalObservedLength: final_observed_length?.value,
                capturedRange: captured_range, extentSHA256: extent_sha256, consistency: consistency,
                captureFilled: requested_capture_filled, wholeFileObserved: whole_file_observed,
                sourceBytesRead: observation_source_bytes_read.value, readCalls: observation_read_calls.value,
                retainedSearchContext: retained_search_context)
        }
    }
}
