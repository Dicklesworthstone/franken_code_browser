import Foundation

@_silgen_name("fcb_reader_resolve_selection")
private func fcb_reader_resolve_selection(_ handle: UInt64, _ windowStart: UInt64,
    _ windowEnd: UInt64, _ utf8Start: UInt64, _ utf8End: UInt64) -> UnsafeMutablePointer<CChar>?

@_silgen_name("fcb_reader_identifier_at_caret")
private func fcb_reader_identifier_at_caret(_ handle: UInt64, _ windowStart: UInt64,
    _ windowEnd: UInt64, _ utf8Caret: UInt64) -> UnsafeMutablePointer<CChar>?

private func selectionReply(_ pointer: UnsafeMutablePointer<CChar>?) -> String? {
    guard let pointer else { return nil }
    defer { fcb_free_string(pointer) }
    var length = 0
    while length <= AtlasReaderLimits.responseBytes && pointer[length] != 0 { length += 1 }
    guard length > 0, length <= AtlasReaderLimits.responseBytes else { return nil }
    return String(data: Data(bytes: pointer, count: length), encoding: .utf8)
}

extension AtlasReaderTextSelectionTransport {
    static let native = Self(resolve: { handle, windowStart, windowEnd, utf8Start, utf8End in
        selectionReply(fcb_reader_resolve_selection(handle, windowStart, windowEnd, utf8Start, utf8End))
    }, identifier: { handle, windowStart, windowEnd, utf8Caret in
        selectionReply(fcb_reader_identifier_at_caret(handle, windowStart, windowEnd, utf8Caret))
    })
}
