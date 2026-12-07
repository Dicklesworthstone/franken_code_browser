import Foundation

enum AtlasByteWindowError: Error {
    case invalidResponse
}

/// Exact original bytes from one already admitted source page. These offsets
/// are independent of decoded text: a BOM, malformed byte, or partial code unit
/// remains visible. The owning reader supplies capture/observation identity.
struct AtlasByteWindow: Equatable, Sendable {
    static let maximumBytes: UInt64 = 256 * 1024
    static let bytesPerRow = 16
    private static let digits = Array("0123456789abcdef".utf8)

    let start: UInt64
    let end: UInt64
    let originalHex: String
    let nextOffset: UInt64?
    private let decodedBytes: [UInt8]

    var count: Int { decodedBytes.count }
    var rowCount: Int { (count + Self.bytesPerRow - 1) / Self.bytesPerRow }

    /// Construction happens on the bounded page worker. Rows only format up
    /// to sixteen already decoded bytes when the native viewport needs them.
    init(start: UInt64, end: UInt64, originalHex: String, nextOffset: UInt64?) throws {
        guard start <= end, end - start <= Self.maximumBytes,
              Self.validHex(originalHex, bytes: end - start),
              nextOffset == nil || (start < end && nextOffset == end) else {
            throw AtlasByteWindowError.invalidResponse
        }
        let encoded = Array(originalHex.utf8)
        var bytes: [UInt8] = []
        bytes.reserveCapacity(encoded.count / 2)
        for index in stride(from: 0, to: encoded.count, by: 2) {
            let high = encoded[index] <= 57 ? encoded[index] - 48 : encoded[index] - 87
            let low = encoded[index + 1] <= 57 ? encoded[index + 1] - 48 : encoded[index + 1] - 87
            bytes.append(high * 16 + low)
        }
        self.start = start
        self.end = end
        self.originalHex = originalHex
        self.nextOffset = nextOffset
        decodedBytes = bytes
    }

    struct Row: Equatable, Sendable, Identifiable {
        let offset: UInt64
        let bytes: [UInt8]
        let hex: String
        let ascii: String
        var id: UInt64 { offset }
    }

    /// The ASCII gutter is a display aid only. Control bytes, high bytes, bidi
    /// controls and encoding fragments are never interpreted as Unicode here.
    func row(at index: Int) -> Row? {
        guard index >= 0, index < rowCount else { return nil }
        let lower = index * Self.bytesPerRow
        let upper = min(lower + Self.bytesPerRow, count)
        let bytes = Array(decodedBytes[lower..<upper])
        var hex: [UInt8] = []
        var ascii: [UInt8] = []
        hex.reserveCapacity(bytes.count * 3)
        ascii.reserveCapacity(bytes.count)
        for byte in bytes {
            if !hex.isEmpty { hex.append(32) }
            hex.append(Self.digits[Int(byte >> 4)])
            hex.append(Self.digits[Int(byte & 15)])
            ascii.append((32...126).contains(byte) ? byte : 46)
        }
        return Row(offset: start + UInt64(lower), bytes: bytes,
            hex: String(decoding: hex, as: UTF8.self),
            ascii: String(decoding: ascii, as: UTF8.self))
    }

    /// Copy/query input is an explicit absolute byte range. No formatted row,
    /// gutter character, UTF-16 position or replacement text can name a byte.
    func sliceHex(start: UInt64, end: UInt64) -> String? {
        guard self.start <= start, start <= end, end <= self.end else { return nil }
        let encoded = originalHex.utf8
        let lower = encoded.index(encoded.startIndex, offsetBy: Int(start - self.start) * 2)
        let upper = encoded.index(lower, offsetBy: Int(end - start) * 2)
        return String(decoding: encoded[lower..<upper], as: UTF8.self)
    }

    /// Wire admission binds the byte window to the exact predecoder request
    /// and checks every byte shared with the independently admitted text page.
    /// Missing byte_window metadata is handled by the owner as unsupported;
    /// trimmed text bytes are never used to manufacture a raw window.
    static func decode(_ wire: Wire, expectedStart: UInt64, expectedEnd: UInt64,
        sourceLength: UInt64, textStart: UInt64, textEnd: UInt64, textHex: String) throws -> Self {
        guard expectedStart <= expectedEnd, expectedEnd <= sourceLength,
              wire.original_range.start.value == expectedStart,
              wire.original_range.end.value == expectedEnd,
              textStart <= textEnd, textEnd <= sourceLength,
              textEnd - textStart <= maximumBytes + 16,
              validHex(textHex, bytes: textEnd - textStart) else {
            throw AtlasByteWindowError.invalidResponse
        }
        let next = wire.next_offset?.value
        let expectedNext: UInt64? = expectedStart < expectedEnd && expectedEnd < sourceLength ? expectedEnd : nil
        guard next == expectedNext else { throw AtlasByteWindowError.invalidResponse }
        let window = try Self(start: expectedStart, end: expectedEnd,
            originalHex: wire.original_hex, nextOffset: next)
        let overlapStart = max(expectedStart, textStart)
        let overlapEnd = min(expectedEnd, textEnd)
        if overlapStart < overlapEnd {
            let encodedText = textHex.utf8
            let lower = encodedText.index(encodedText.startIndex, offsetBy: Int(overlapStart - textStart) * 2)
            let upper = encodedText.index(lower, offsetBy: Int(overlapEnd - overlapStart) * 2)
            guard let original = window.sliceHex(start: overlapStart, end: overlapEnd),
                  original.utf8.elementsEqual(encodedText[lower..<upper]) else {
                throw AtlasByteWindowError.invalidResponse
            }
        }
        return window
    }

    private static func validHex(_ value: String, bytes: UInt64) -> Bool {
        guard bytes <= maximumBytes + 16, value.utf8.count == Int(bytes) * 2 else { return false }
        return value.utf8.allSatisfy { (48...57).contains($0) || (97...102).contains($0) }
    }

    struct Wire: Decodable {
        let original_range: OriginalRange
        let original_hex: String
        let next_offset: Number?

        struct OriginalRange: Decodable {
            let start: Number
            let end: Number
        }

        struct Number: Decodable {
            let value: UInt64
            init(from decoder: Decoder) throws {
                let text = try decoder.singleValueContainer().decode(String.self)
                guard !text.isEmpty, text.utf8.count <= 20,
                      text.utf8.allSatisfy({ (48...57).contains($0) }),
                      let value = UInt64(text), String(value) == text else {
                    throw AtlasByteWindowError.invalidResponse
                }
                self.value = value
            }
        }

        private enum CodingKeys: CodingKey { case original_range, original_hex, next_offset }
        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            original_range = try c.decode(OriginalRange.self, forKey: .original_range)
            original_hex = try c.decode(String.self, forKey: .original_hex)
            next_offset = try c.decode(Number?.self, forKey: .next_offset)
        }
    }
}

/// Shared bounded input admission for original-byte Find. Whitespace separates
/// complete byte pairs; this does not decode source text or perform matching.
enum AtlasHexBytePattern {
    static func bytes(_ draft: String, maximumBytes: Int) -> [UInt8]? {
        guard (1...4096).contains(maximumBytes), draft.utf8.count <= maximumBytes * 4 else { return nil }
        var bytes: [UInt8] = []
        var high: UInt8?
        for scalar in draft.utf8 {
            if [9, 10, 13, 32].contains(scalar) {
                guard high == nil else { return nil }
                continue
            }
            let nibble: UInt8
            switch scalar {
            case 48...57: nibble = scalar - 48
            case 65...70: nibble = scalar - 55
            case 97...102: nibble = scalar - 87
            default: return nil
            }
            if let first = high {
                guard bytes.count < maximumBytes else { return nil }
                bytes.append(first * 16 + nibble)
                high = nil
            } else { high = nibble }
        }
        guard high == nil, !bytes.isEmpty else { return nil }
        return bytes
    }
}
