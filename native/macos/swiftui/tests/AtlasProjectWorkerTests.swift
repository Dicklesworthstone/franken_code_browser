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
        let packet = try AtlasProjectWorker.source(root: root.path, path: catalog[0].path, cancellation: token)!
        let document = try JSONDecoder().decode(SourceDocument.self, from: packet.json)
        precondition(document.text.utf8.elementsEqual(original.utf8))
        precondition(packet.key == nil)
        let cachePath = root.appendingPathComponent("cache").path
        let handle = cachePath.withCString { openCache($0) }; precondition(handle != 0)
        defer { precondition(closeCache(handle)) }
        let cached = try AtlasProjectWorker.source(root: root.path, path: "source.rs", handle: handle, cancellation: token)!
        precondition(cached.json == packet.json && cached.key?.count == 32)
        let again = try AtlasProjectWorker.source(root: root.path, path: "source.rs", handle: handle, cancellation: token)!
        precondition(cached.key == again.key && cached.json == again.json)
        let missing = try AtlasProjectWorker.source(root: root.path, path: "missing", cancellation: token)
        precondition(missing == nil)
        let empty = root.appendingPathComponent("empty.rs"); try Data().write(to: empty)
        let emptyPacket = try AtlasProjectWorker.source(root: root.path, path: "empty.rs", cancellation: token)!
        let emptyDocument = try JSONDecoder().decode(SourceDocument.self, from: emptyPacket.json)
        precondition(emptyDocument.text.isEmpty)
        // Replace a parent after a real capture. Even a warm cache and the
        // legacy text-only match reader must reject the redirected member.
        let nested = root.appendingPathComponent("src")
        try FileManager.default.createDirectory(at: nested, withIntermediateDirectories: false)
        let member = "src/🧭.rs"
        try Data(original.utf8).write(to: root.appendingPathComponent(member))
        let raw = try AtlasProjectWorker.read(root: root.path, path: member, cancellation: token)
        precondition(raw?.utf8.elementsEqual(original.utf8) == true)
        let warm = try AtlasProjectWorker.source(root: root.path, path: member, handle: handle, cancellation: token)
        precondition(warm?.json == packet.json && warm?.key == cached.key)
        let outside = root.deletingLastPathComponent().appendingPathComponent("fcb-outside-\(UUID().uuidString)")
        try FileManager.default.moveItem(at: nested, to: outside)
        try FileManager.default.createSymbolicLink(at: nested, withDestinationURL: outside)
        for rejected in [member, "../source.rs", source.path] {
            for cache in [0, handle] {
                let value = try AtlasProjectWorker.source(root: root.path, path: rejected, handle: cache, cancellation: token)
                precondition(value == nil)
            }
            let value = try AtlasProjectWorker.read(root: root.path, path: rejected, cancellation: token)
            precondition(value == nil)
        }
        do {
            _ = try AtlasProjectWorker.source(root: root.path, path: "source.rs\0other", cancellation: token)
            preconditionFailure("truncated member passed to the bridge")
        } catch AtlasProjectIOError.invalidRequest { }
        token.cancel()
        do { _ = try AtlasProjectWorker.catalog(root: root.path, cancellation: token); preconditionFailure("canceled catalog accepted") }
        catch AtlasProjectIOError.canceled { }
        do { _ = try AtlasProjectWorker.source(root: root.path, path: "source.rs", handle: handle, cancellation: token); preconditionFailure("canceled source accepted") }
        catch AtlasProjectIOError.canceled { }
        do { _ = try AtlasProjectWorker.read(root: root.path, path: "source.rs", cancellation: token); preconditionFailure("canceled text accepted") }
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
        let emptyCatalog = try AtlasProjectWorker.decodeCatalog(Data("{\"files\":[]}".utf8))
        precondition(emptyCatalog.isEmpty)
        print("AtlasProjectWorker: production catalog/source/cache, cancellation and decoding checks passed")
    }
}
