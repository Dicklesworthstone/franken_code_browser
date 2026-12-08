import Foundation

/// A distinct registry and wire schema for bounded complete-capture Regex.
/// The progressive owner, paging and retained-reader lifecycle is shared with
/// project structure search; no pattern is sent to the literal stream service.
@_silgen_name("fcb_catalog_regex_create") private func regexCreate() -> UInt64
@_silgen_name("fcb_catalog_regex_open_with_policy") private func regexOpen(
    _ owner: UInt64, _ root: UnsafePointer<CChar>?, _ generation: UInt64,
    _ query: UnsafePointer<UInt8>?, _ queryBytes: UInt64, _ startAfter: UInt64,
    _ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?,
    _ pathKind: UInt64, _ path: UnsafePointer<CChar>?, _ maximumMatches: UInt64,
    _ maximumBytes: UInt64, _ maximumCalls: UInt64, _ maximumTransitions: UInt64,
    _ policy: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_catalog_regex_advance") private func regexAdvance(
    _ owner: UInt64, _ generation: UInt64, _ revision: UInt64, _ steps: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_catalog_regex_page") private func regexPage(
    _ owner: UInt64, _ generation: UInt64, _ revision: UInt64, _ offset: UInt64, _ count: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_catalog_regex_stop") private func regexStop(
    _ owner: UInt64, _ generation: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_catalog_regex_open_hit_reader") private func regexOpenReader(
    _ owner: UInt64, _ reader: UInt64, _ generation: UInt64, _ revision: UInt64, _ index: UInt64) -> UnsafeMutablePointer<CChar>?
@_silgen_name("fcb_catalog_regex_cancel") private func regexCancel(_ owner: UInt64) -> UInt8
@_silgen_name("fcb_catalog_regex_close") private func regexClose(_ owner: UInt64) -> UInt8
@_silgen_name("fcb_free_string") private func regexFree(_ pointer: UnsafeMutablePointer<CChar>?)

extension AtlasWorkspaceStructureTransport {
    static let regex = Self(create: { regexCreate() },
        open: { owner, root, generation, request in
            guard request.mode == .regex, request.caseSensitive, request.nameMode == .contains,
                  owner > 0, generation > 0, root.utf8.first == 47,
                  root.utf8.count <= 16_384, !root.utf8.contains(0) else {
                throw AtlasWorkspaceStructureError.invalidInput
            }
            let bytes = Array(request.needle.utf8)
            return try root.withCString { root in
                try bytes.withUnsafeBufferPointer { query in
                    try request.fileScope.withCStrings { extensions, filenames in
                        try request.pathScope.withCString { kind, path in
                            try regexTake(regexOpen(owner, root, generation, query.baseAddress,
                                UInt64(query.count), request.startAfter, extensions, filenames, kind, path,
                                request.maximumMatches, request.maximumScanBytes, request.maximumReadCalls,
                                request.maximumTransitions, request.discoveryPolicy.rawValue))
                        }
                    }
                }
            }
        },
        advance: { try regexTake(regexAdvance($0, $1, $2, $3)) },
        page: { try regexTake(regexPage($0, $1, $2, $3, $4)) },
        stop: { try regexTake(regexStop($0, $1)) },
        openReader: { try regexTake(regexOpenReader($0, $1, $2, $3, $4)) },
        cancel: { regexCancel($0) == 1 }, close: { regexClose($0) == 1 },
        retirementFailed: { NSLog("Progressive Regex search retirement could not be confirmed") })
}

private func regexTake(_ pointer: UnsafeMutablePointer<CChar>?) throws -> String? {
    guard let pointer else { return nil }
    defer { regexFree(pointer) }
    let length = strnlen(pointer, AtlasWorkspaceStructureLimits.responseBytes + 1)
    guard length > 0, length <= AtlasWorkspaceStructureLimits.responseBytes,
          let text = String(bytes: UnsafeBufferPointer(start: UnsafeRawPointer(pointer).assumingMemoryBound(to: UInt8.self),
            count: length), encoding: .utf8) else { throw AtlasWorkspaceStructureError.invalidResponse }
    return text
}
