import Foundation
import Darwin

/// Link with the actual fcb bridge. Source/cache calls are production operations;
/// neither these checks nor the queue tests qualify a physical Mac window.
@_silgen_name("fcb_source_cache_open") private func openCache(_ path: UnsafePointer<CChar>) -> UInt64
@_silgen_name("fcb_source_cache_close") private func closeCache(_ handle: UInt64) -> Bool
@main struct AtlasProjectWorkerTests {
    private struct SourceDocument: Decodable { let text: String }
    static func main() throws {
        // Rust cache confinement rejects symlink ancestors; Foundation's URL
        // helper does not resolve macOS /var here, so canonicalize with realpath.
        let temp = FileManager.default.temporaryDirectory.path
        guard let canonicalTemp = temp.withCString({ realpath($0, nil) }) else {
            preconditionFailure("temporary directory could not be canonicalized")
        }
        defer { free(canonicalTemp) }
        let root = URL(fileURLWithPath: String(cString: canonicalTemp))
            .appendingPathComponent("fcb-project-worker-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        let source = root.appendingPathComponent("source.rs")
        let original = "\u{feff}fn main() { /* 😀 */ }\r\n"
        try Data(original.utf8).write(to: source)
        let token = AtlasSearchCancellation()
        let catalog = try AtlasProjectWorker.catalog(root: root.path, cancellation: token)
        precondition(catalog.count == 1 && catalog[0].path == "source.rs")
        precondition(catalog[0].bytes == original.utf8.count && catalog[0].profile.isEmpty)
        precondition(catalog[0].profileState == "disabled")
        let packet = try AtlasProjectWorker.source(path: source.path, cancellation: token)!
        let document = try JSONDecoder().decode(SourceDocument.self, from: packet.json)
        precondition(document.text.utf8.elementsEqual(original.utf8))
        precondition(packet.key == nil)
        let cachePath = root.appendingPathComponent("cache").path
        let handle = cachePath.withCString { openCache($0) }; precondition(handle != 0)
        defer { precondition(closeCache(handle)) }
        let cached = try AtlasProjectWorker.source(path: source.path, handle: handle, cancellation: token)!
        precondition(cached.json == packet.json && cached.key?.count == 32)
        let again = try AtlasProjectWorker.source(path: source.path, handle: handle, cancellation: token)!
        precondition(cached.key == again.key && cached.json == again.json)
        let missing = try AtlasProjectWorker.source(path: root.appendingPathComponent("missing").path, cancellation: token)
        precondition(missing == nil)
        let empty = root.appendingPathComponent("empty.rs"); try Data().write(to: empty)
        let emptyPacket = try AtlasProjectWorker.source(path: empty.path, cancellation: token)!
        let emptyDocument = try JSONDecoder().decode(SourceDocument.self, from: emptyPacket.json)
        precondition(emptyDocument.text.isEmpty)
        token.cancel()
        do { _ = try AtlasProjectWorker.catalog(root: root.path, cancellation: token); preconditionFailure("canceled catalog accepted") }
        catch AtlasProjectIOError.canceled { }
        do { _ = try AtlasProjectWorker.source(path: source.path, handle: handle, cancellation: token); preconditionFailure("canceled source accepted") }
        catch AtlasProjectIOError.canceled { }
        for text in ["{}", "{\"files\":[{}]}", "{\"files\":null}"] {
            do { _ = try AtlasProjectWorker.decodeCatalog(Data(text.utf8)); preconditionFailure("invalid catalog accepted") }
            catch AtlasProjectIOError.invalidResponse { }
        }
        // Every native C-string reply has a strict byte ceiling. The bound is
        // inclusive, and malformed/overlong data is rejected before a Data copy.
        let boundary = "1234567890abcdef"
        try boundary.withCString { pointer in
            let accepted = try AtlasProjectWorker.boundedResponse(pointer, limit: 16)
            precondition(accepted == Data(boundary.utf8))
            for limit in [15, 0, -1] {
                do {
                    _ = try AtlasProjectWorker.boundedResponse(pointer, limit: limit)
                    preconditionFailure("native reply admitted past its limit")
                } catch AtlasProjectIOError.limit { }
            }
        }
        let terminated: [CChar] = [65, 0, 66, 0]
        try terminated.withUnsafeBufferPointer { buffer in
            let accepted = try AtlasProjectWorker.boundedResponse(buffer.baseAddress!, limit: 3)
            precondition(accepted == Data([65]))
        }
        let emptyCatalog = try AtlasProjectWorker.decodeCatalog(Data("{\\"files\\":[]}".utf8))
        precondition(emptyCatalog.isEmpty)
        print("AtlasProjectWorker: production catalog/source/cache, cancellation and decoding checks passed")
    }
}
