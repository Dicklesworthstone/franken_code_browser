// Scripted foreign receipts for production native lifecycle/decoder tests.
// This fixture does not parse Markdown, resolve paths or capture live files.
import Foundation
import Dispatch

final class ProjectLinksFixture: @unchecked Sendable {
    let index = IndexedFixture()
    let domain = UUID()
    let includesImports: Bool
    let largeImportEncoding: String?
    private let largeImportBytes: [UInt8]?
    init(includesImports: Bool = false, largeImportEncoding: String? = nil) {
        precondition(includesImports || largeImportEncoding == nil)
        self.includesImports = includesImports
        self.largeImportEncoding = largeImportEncoding
        self.largeImportBytes = largeImportEncoding.map(Self.largeImportSource)
        if includesImports {
            index.configure { $0.files = 4 }
            let importBytes = largeImportBytes?.count ?? 4096
            index.patch { _, value in
                var value = value
                if let captured = value["captured_files"] as? String, let count = Int(captured), count >= 3 {
                    let bytes = String(4096 + 100 + importBytes + (count == 3 ? 0 : 100))
                    value["indexed_source_bytes"] = bytes; value["initial_source_bytes_read"] = bytes
                }
                return value
            }
        }
    }
    private let lock = NSLock()
    private var documents: [UInt64: (generation: UInt64, width: UInt64)] = [:]
    private var events: [String] = []
    private var generations: [UInt64: UInt64] = [:]
    private var acceptedGenerations: [UInt64: UInt64] = [:]
    private var readerFiles: [UInt64: UInt64] = [:]
    private var readerProjections: [UInt64: AtlasProjectRelationshipProjection] = [:]
    private var importGenerations: [UInt64: UInt64] = [:]
    private var acceptedImportGenerations: [UInt64: UInt64] = [:]
    private var importSteps: [UInt64: Int] = [:]
    private var readerNext: UInt64 = 100
    private var paused: String?
    private var entered = false
    private var mutation: @Sendable (String, [String: Any]) -> [String: Any] = { _, value in value }
    let gate = DispatchSemaphore(value: 0)
    var log: [String] { lock.lock(); defer { lock.unlock() }; return events }
    var isBlocked: Bool { lock.lock(); defer { lock.unlock() }; return entered }
    func pause(_ phase: String) { lock.lock(); paused = phase; entered = false; lock.unlock() }
    func patch(_ mutate: @escaping @Sendable (String, [String: Any]) -> [String: Any]) {
        lock.lock(); mutation = mutate; lock.unlock()
    }
    static func json(_ value: [String: Any]) -> String {
        String(decoding: try! JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]), as: UTF8.self)
    }
    static func hex(_ bytes: some Sequence<UInt8>) -> String { bytes.map { String(format: "%02x", $0) }.joined() }
    static func path(_ path: String) -> [String: String] {
        ["encoding": "unix-bytes", "hex": hex(path.utf8), "display": path]
    }
    static func source(_ file: UInt64, projection: AtlasProjectRelationshipProjection = .documentation) -> String {
        let text: String
        if projection == .imports {
            text = file == 1 ? "// imports\n" + String(repeating: "mod child;\n", count: 70) : "pub struct Child;\n"
        } else {
            text = file == 1 ? String(repeating: "[guide](guide.md#part)\n", count: 70)
                : String(repeating: "x", count: 32) + "\n\n## Part\n\nCaptured guidance.\n"
        }
        return text + String(repeating: " ", count: (file == 1 ? 4096 : 100) - text.utf8.count)
    }

    /// Fixed original bytes for native protocol/model tests. Extraction and
    /// capture hashing remain the separately tested Rust engine's responsibility.
    static func largeImportSource(_ encoding: String) -> [UInt8] {
        precondition(["utf8", "utf16le", "utf16be"].contains(encoding))
        let unit = encoding == "utf8" ? 1 : 2
        func bytes(_ text: String) -> [UInt8] {
            if unit == 1 { return Array(text.utf8) }
            return text.utf16.flatMap { value in
                encoding == "utf16le" ? [UInt8(value & 255), UInt8(value >> 8)]
                    : [UInt8(value >> 8), UInt8(value & 255)]
            }
        }
        let bom: [UInt8] = encoding == "utf16le" ? [255, 254] : encoding == "utf16be" ? [254, 255] : []
        let suffix = bytes("// 😀\r\n" + String(repeating: "mod child;\n", count: 70))
        let padding = (1_048_576 - bom.count - suffix.count) / unit
        let raw = bom + bytes(String(repeating: " ", count: padding)) + suffix
        precondition(raw.count == 1_048_576)
        return raw
    }
    static func importEvidenceRange(_ id: UInt64, encoding: String? = nil) -> [String: String] {
        let unit: UInt64 = encoding == nil || encoding == "utf8" ? 1 : 2
        let first: UInt64 = encoding == nil ? 11 : 1_048_576 - 70 * 11 * unit
        let start = first + (id - 1) * 11 * unit
        return ["start": String(start), "end": String(start + 10 * unit)]
    }
    private static func importSourceBytes(_ file: UInt64, encoding: String?) -> Int {
        file == 1 && encoding != nil ? 1_048_576 : source(file, projection: .imports).utf8.count
    }

    static func digest(_ file: UInt64) -> String { String(repeating: file == 1 ? "a" : "b", count: 64) }
    static func name(_ file: UInt64, projection: AtlasProjectRelationshipProjection = .documentation) -> String {
        projection == .imports ? (file == 1 ? "src/lib.rs" : "src/child.rs") : (file == 1 ? "docs.md" : "guide.md")
    }
    static func identity(owner: UInt64, generation: UInt64, command: String) -> [String: Any] {
        ["schema": "fcb.atlas-links/1", "status": "ok", "command": command, "owner": String(owner),
         "source_manifest": "1", "layout_revision": "3", "index_generation": "1", "capture_manifest": "2",
         "relationship_generation": String(generation)]
    }
    static func row(_ id: UInt64) -> [String: Any] {
        ["link_id": String(id), "source_file_id": "1", "source_revision": "1", "source_path": path("docs.md"),
         "source_sha256": digest(1), "source_bytes": "4096", "source_link_id": String(id), "block_index": "0",
         "evidence_range": ["start": "0", "end": "4096"], "destination": "guide.md#part", "resolution": "captured",
         "target_file_id": "2", "target_revision": "1", "target_path": path("guide.md"),
         "target_sha256": digest(2), "target_bytes": "100", "destination_suffix": "#part", "fragment_resolution": "unqualified"]
    }
    static func captureHeader(files: Int) -> [String: Any] {
        ["catalogued_files": String(files), "capture_search_scope": "all",
         "capture_scope_extensions": "", "capture_scope_filenames": "",
         "capture_scope_path_kind": "workspace", "capture_scope_path": "", "capture_scope_path_hex": "",
         "capture_case_sensitive": true, "capture_eligible_files": String(files), "capture_excluded_files": "0"]
    }
    static func page(owner: UInt64, generation: UInt64, command: String, running: Bool = false,
        direction: AtlasProjectLinkDirection = .all, path: String? = nil, start: UInt64 = 0, limit: UInt64 = 64,
        catalogFiles: Int = 2) -> [String: Any] {
        var result = identity(owner: owner, generation: generation, command: command)
        result.merge(captureHeader(files: catalogFiles), uniquingKeysWith: { _, value in value })
        let retained: UInt64 = running ? 0 : 70
        let selected: [UInt64] = running ? [] : ((path == nil
            || (direction == .all && ["docs.md", "guide.md"].contains(path!))
            || ((direction == .outgoing || direction == .dependencies) && path == "docs.md")
            || ((direction == .incoming || direction == .dependents) && path == "guide.md")) ? Array(1...70) : [])
        let total = UInt64(selected.count), end = min(total, start + limit)
        result.merge([
            "source_observation": "retained-index-captures", "evidence_precision": "whole-captured-markdown-document",
            "relationship_kind": "parsed-markdown-link", "resolution_domain": "exact-catalog-relative-path",
            "max_links": "4096", "max_parse_bytes": "33554432", "max_markdown_source_bytes": "262144",
            "max_metadata_bytes": "8388608", "metadata_bytes": running ? "0" : "35000",
            "source_bytes_read": "0", "read_calls": "0", "parsed_source_bytes": running ? "0" : "4096",
            "hashed_source_bytes": running ? "0" : "4196", "capture_region_complete": true,
            "markdown_files": "1", "captured_markdown_files": "1", "capture_unavailable_markdown_files": "0",
            "outside_capture_scope_markdown_files": "0", "uncaptured_markdown_files": "0",
            "examined_markdown_files": running ? "0" : "1", "pending_markdown_files": running ? "1" : "0",
            "scanned_markdown_files": running ? "0" : "1", "unsupported_markdown_files": "0", "source_limited_markdown_files": "0",
            "parser_diagnostics": "0", "links_seen": String(retained), "retained_links": String(retained),
            "steps": running ? "0" : "1", "last_step_files": running ? "0" : "1",
            "relationships_in_progress": running, "relationships_complete": !running, "discovery_complete": true,
            "truncated": false, "stop_reason": running ? NSNull() : "all-markdown-examined",
            "direction": direction.rawValue,
            "filter_path": path == nil ? NSNull() : Self.path(path!),
            "filter_file_id": path == nil ? NSNull() : (path == "docs.md" ? "1" : "2"),
            "offset": String(start), "limit": String(limit), "matching_links": String(total),
            "links": start < end ? selected[Int(start)..<Int(end)].map(Self.row) : [],
            "next_offset": end < total ? String(end) as Any : NSNull()
        ], uniquingKeysWith: { _, value in value })
        if direction.isGraph {
            result.merge(["graph_projection": "captured-document-links-v1", "graph_nodes": "2", "graph_edges": "1",
                "graph_omitted_links": "0", "graph_reachable_files": total > 0 ? "1" : "0",
                "graph_has_cycle": false], uniquingKeysWith: { _, value in value })
            result["links"] = (result["links"] as! [[String: Any]]).map { row in
                var row = row; row["graph_depth"] = direction == .dependents ? "1" : "0"; return row
            }
        }
        return result
    }
    static func readerInfo(_ owner: UInt64, file: UInt64, projection: AtlasProjectRelationshipProjection = .documentation,
        importEncoding: String? = nil) -> [String: Any] {
        let large = projection == .imports && file == 1 && importEncoding != nil
        return ["schema": "fcb.reader-session/1", "status": "ok", "command": "info", "owner": String(owner),
         "file_id": "1", "source_revision": "1",
         "captured_bytes": String(large ? 1_048_576 : source(file, projection: projection).utf8.count),
         "encoding": large ? importEncoding! : "utf8",
         "path": path(name(file, projection: projection)), "capture_origin": "host-supplied", "capture_sha256": digest(file),
         "initial_source_bytes_read": "0", "initial_read_calls": "0", "additional_source_bytes_read": "0",
         "native_presented": false, "accepted_query_generation": NSNull(), "accepted_outline_generation": NSNull(),
         "accepted_document_generation": NSNull(), "accepted_reference_generation": NSNull()]
    }
    static func receipt(owner: UInt64, reader: UInt64, generation: UInt64, link: UInt64, side: AtlasProjectLinkSide) -> [String: Any] {
        let file: UInt64 = side == .evidence ? 1 : 2
        var value = identity(owner: owner, generation: generation, command: "links-open-reader")
        value.merge(["link_id": String(link), "side": side.rawValue, "file_id": String(file), "source_revision": "1",
            "path": path(name(file)), "source_sha256": digest(file), "source_bytes": String(source(file).utf8.count),
            "source_observation": "retained-index-capture", "source_reopened": false, "additional_source_bytes_read": "0",
            "reader_owner": String(reader), "reader": readerInfo(reader, file: file),
            "evidence_precision": "whole-captured-markdown-document", "destination_suffix": "#part",
            "fragment_resolution": "unqualified", "fragment_suffix": side == .target ? "#part" : "",
            "fragment_status": side == .target ? "resolved" : "none", "fragment_slug": side == .target ? "part" : NSNull(),
            "target_range": side == .target ? ["start": "34", "end": "42"] : NSNull(),
            "initial_original_offset": side == .target ? "34" : "0"], uniquingKeysWith: { _, value in value })
        return value
    }
    private func call(_ phase: String, _ value: [String: Any]) -> String {
        precondition(!Thread.isMainThread)
        lock.lock(); events.append(phase); let mutate = mutation
        let wait = paused == phase
        if wait { paused = nil; entered = true }
        lock.unlock()
        if wait { precondition(gate.wait(timeout: .now() + 10) == .success) }
        return Self.json(mutate(phase, value))
    }
    private func accepts(_ generation: UInt64, owner: UInt64, imports: Bool = false) -> Bool {
        lock.lock(); defer { lock.unlock() }
        return (imports ? acceptedImportGenerations[owner] : acceptedGenerations[owner]) == generation
    }
    var transport: AtlasProjectLinksTransport {
        .init(index: index.transport, readerDomain: domain, begin: { owner, generation, index, _ in
            precondition(index == 1)
            self.lock.lock(); let previous = self.generations[owner] ?? 0
            precondition(generation > previous); self.generations[owner] = generation; self.lock.unlock()
            return self.call("begin", Self.page(owner: owner, generation: generation, command: "links-begin", running: true,
                catalogFiles: self.includesImports ? 4 : 2))
        }, step: { owner, generation, _ in
            // The engine replaces its sole accepted generation before a host
            // can decode the terminal receipt. A damaged receipt cannot roll
            // the engine back, so native replacements must use a fresh owner.
            self.lock.lock()
            precondition(self.generations[owner] == generation)
            self.acceptedGenerations[owner] = generation; self.lock.unlock()
            return self.call("step", Self.page(owner: owner, generation: generation, command: "links-step",
                catalogFiles: self.includesImports ? 4 : 2))
        }, page: { owner, generation, direction, hex, start, limit in
            guard self.accepts(generation, owner: owner) else {
                return self.call("page", ["schema": "fcb.atlas-links/1", "status": "error",
                    "error": ["code": "ATLAS_LINKS_STALE_GENERATION"]])
            }
            let names = self.includesImports ? ["docs.md", "guide.md", "src/lib.rs", "src/child.rs"] : ["docs.md", "guide.md"]
            let selected = names.first { Self.hex($0.utf8) == hex }
            if hex != nil && selected == nil {
                return self.call("page", ["schema": "fcb.atlas-links/1", "status": "error", "error": ["code": "ATLAS_LINKS_PATH_NOT_FOUND"]])
            }
            var page = Self.page(owner: owner, generation: generation, command: "links-page",
                direction: direction, path: selected, start: start, limit: limit,
                catalogFiles: self.includesImports ? 4 : 2)
            if let selected, let at = names.firstIndex(of: selected) { page["filter_file_id"] = String(at + 1) }
            return self.call("page", page)
        }, openReader: { owner, reader, generation, link, side in
            guard self.accepts(generation, owner: owner) else {
                return self.call("reader", ["schema": "fcb.atlas-links/1", "status": "error",
                    "error": ["code": "ATLAS_LINKS_STALE_GENERATION"]])
            }
            self.lock.lock(); self.readerFiles[reader] = side == .evidence ? 1 : 2; self.lock.unlock()
            return self.call("reader", Self.receipt(owner: owner, reader: reader, generation: generation, link: link, side: side))
        }, imports: includesImports ? importOperations : nil)
    }
    static func documentPath(owner: UInt64, generation: UInt64, source: String, target: String,
        start: UInt64 = 0, limit: UInt64 = 64, catalogFiles: Int = 2) -> [String: Any] {
        var value = page(owner: owner, generation: generation, command: "links-path", catalogFiles: catalogFiles)
        for key in ["filter_file_id", "filter_path"] { value.removeValue(forKey: key) }
        let found = source == target || (source == "docs.md" && target == "guide.md")
        let count = source == target || !found ? 0 : 1
        value.merge(["direction": "path", "path_policy": "unit-hop-bfs-ascending-file-id-first-occurrence-v1",
            "graph_projection": "captured-document-links-v1", "graph_nodes": "2", "graph_edges": "1", "graph_omitted_links": "0",
            "path_source_file_id": source == "docs.md" ? "1" : "2", "path_source_path": path(source),
            "path_target_file_id": target == "docs.md" ? "1" : "2", "path_target_path": path(target),
            "path_found": found, "path_hops": found ? String(count) as Any : NSNull(),
            "offset": String(start), "limit": String(limit), "matching_links": String(count),
            "links": count > 0 && start == 0 ? [row(1)] : [], "next_offset": NSNull()], uniquingKeysWith: { _, next in next })
        return value
    }
    var documentGraphTransport: AtlasProjectLinksTransport {
        var value = transport
        value.documentationPath = { owner, generation, source, target, start, limit, _ in
            guard self.accepts(generation, owner: owner),
                  let from = ["docs.md", "guide.md"].first(where: { Self.hex($0.utf8) == source }),
                  let to = ["docs.md", "guide.md"].first(where: { Self.hex($0.utf8) == target }) else { return nil }
            return self.call("links-path", Self.documentPath(owner: owner, generation: generation,
                source: from, target: to, start: start, limit: limit, catalogFiles: self.includesImports ? 4 : 2))
        }
        return value
    }
    var readerTransport: AtlasReaderTransport {
        .init(create: {
            self.lock.lock(); defer { self.lock.unlock() }; self.readerNext += 1
            self.events.append("create-reader"); return self.readerNext
        }, open: { _, _, _ in preconditionFailure("Retained documentation readers must never reopen live files") },
        window: { owner, offset, count in
            self.lock.lock(); let file = self.readerFiles[owner]
            let projection = self.readerProjections[owner] ?? .documentation; self.lock.unlock()
            guard let file else { return nil }
            let large = projection == .imports && file == 1 && self.largeImportBytes != nil
            let bytes = large ? self.largeImportBytes! : Array(Self.source(file, projection: projection).utf8)
            let encoding = large ? self.largeImportEncoding! : "utf8"
            let end = min(UInt64(bytes.count), offset + count)
            let visibleStart = encoding != "utf8" ? max(2, offset) : offset
            precondition(visibleStart <= end)
            let raw = bytes[Int(visibleStart)..<Int(end)]
            var value = Self.readerInfo(owner, file: file, projection: projection, importEncoding: self.largeImportEncoding)
            value["command"] = "window"; value["text_kind"] = "logical-captured-text-not-shaped"
            value["requested_original_range"] = ["start": String(offset), "end": String(end)]
            value["visible_range"] = ["start": String(visibleStart), "end": String(end)]
            value["range_limited"] = false; value["boundaries_adjusted"] = visibleStart != offset; value["has_replacements"] = false
            value["first_physical_line"] = NSNull(); value["next_offset"] = end < UInt64(bytes.count) ? String(end) as Any : NSNull()
            let textEncoding: String.Encoding = encoding == "utf16le" ? .utf16LittleEndian
                : encoding == "utf16be" ? .utf16BigEndian : .utf8
            value["text"] = String(bytes: raw, encoding: textEncoding)!
            value["original_hex"] = Self.hex(raw); value["selection"] = NSNull()
            return self.call("window", value)
        }, lines: { _, _, _, _ in nil }, cancel: { _ in true }, close: { owner in
            self.lock.lock(); defer { self.lock.unlock() }
            self.readerFiles.removeValue(forKey: owner); self.readerProjections.removeValue(forKey: owner)
            self.events.append("close-reader"); return true
        }, retirementFailed: { preconditionFailure("Unexpected fixture retirement failure") },
        fork: { source, destination in
            self.lock.lock()
            let file = self.readerFiles[source], projection = self.readerProjections[source] ?? .documentation
            if let file {
                self.readerFiles[destination] = file; self.readerProjections[destination] = projection
            }
            self.lock.unlock()
            guard let file else { return nil }
            return self.call("fork", Self.readerInfo(destination, file: file, projection: projection,
                importEncoding: self.largeImportEncoding))
        },
        comparison: .init(domain: domain, compare: { _, _, _, _, _ in nil }),
        textSelection: .init(resolve: { owner, start, end, first, last in
            self.lock.lock()
            let file = self.readerFiles[owner], projection = self.readerProjections[owner]
            self.lock.unlock()
            guard let file, projection == .imports else { return nil }
            let large = file == 1 && self.largeImportBytes != nil
            let bytes = large ? self.largeImportBytes! : Array(Self.source(file, projection: .imports).utf8)
            let encoding: String.Encoding = large && self.largeImportEncoding == "utf16le" ? .utf16LittleEndian
                : (large && self.largeImportEncoding == "utf16be" ? .utf16BigEndian : .utf8)
            guard start <= end, end <= bytes.count,
                  let page = String(bytes: bytes[Int(start)..<Int(end)], encoding: encoding),
                  first < last, last <= page.utf8.count else { return nil }
            let utf8 = Array(page.utf8)
            guard let prefix = String(bytes: utf8.prefix(Int(first)), encoding: .utf8),
                  let text = String(bytes: utf8[Int(first)..<Int(last)], encoding: .utf8),
                  let prefixBytes = prefix.data(using: encoding), let selected = text.data(using: encoding) else { return nil }
            let offset = start + UInt64(prefixBytes.count)
            var value = Self.readerInfo(owner, file: file, projection: .imports, importEncoding: self.largeImportEncoding)
            value["command"] = "resolve-selection"; value["selection_namespace"] = "native-text"
            value["window_original_range"] = ["start": String(start), "end": String(end)]
            value["window_utf8_range"] = ["start": String(first), "end": String(last)]
            value["original_range"] = ["start": String(offset), "end": String(offset + UInt64(selected.count))]
            value["text"] = text; value["original_hex"] = Self.hex(selected); value["contains_replacements"] = false
            return self.call("resolve-selection", value)
        }))
    }
}


// Fixed logical-flow/link receipts exercise the actual preview admission and
// captured relationship navigation; this boundary does not implement a parser.
extension ProjectLinksFixture {
    private func document(_ owner: UInt64, command: String, generation: UInt64,
        width: UInt64? = nil, first: UInt64 = 0, selected: UInt64? = nil) -> String? {
        precondition(!Thread.isMainThread)
        lock.lock()
        guard let file = readerFiles[owner] else { lock.unlock(); return nil }
        if let width { documents[owner] = (generation, width) }
        let accepted = documents[owner]
        lock.unlock()
        guard let accepted, accepted.generation == generation else { return nil }
        var out = Self.readerInfo(owner, file: file)
        out["command"] = command; out["document_generation"] = String(generation)
        out["document_ready"] = true; out["layout_complete"] = true; out["native_shaped"] = false
        out["rendering"] = "logical-frankenmarkdown-flow"
        out["source_mapping"] = "enclosing-regions-not-glyph-exact"
        out["width_columns"] = String(accepted.width); out["parser_source_base"] = "0"
        out["total_flow_lines"] = "1"; out["total_headings"] = "0"; out["rendered_utf8_bytes"] = "8"
        if command == "document-prepare" || command == "document-window" {
            precondition(first == 0)
            out["first_flow_line"] = "0"; out["next_flow_line"] = NSNull(); out["whole_document_visible"] = true
            out["flow_lines"] = [["flow_line": "0", "text": "captured",
                "rendered_utf8_range": ["start": "0", "end": "8"],
                "enclosing_original_range": ["start": "0", "end": String(Self.source(file).utf8.count)]] as [String: Any]]
            out["headings"] = [] as [String]; out["next_heading"] = NSNull()
        } else {
            let total: UInt64 = file == 1 ? 70 : 0
            func row(_ id: UInt64) -> [String: Any] {
                ["link_id": String(id), "block_index": "0", "evidence_range": ["start": "0", "end": "4096"],
                 "destination": "guide.md#part", "destination_display": "guide.md#part",
                 "kind": "local-reference", "fragment_slug": NSNull()]
            }
            out["links_ready"] = true; out["links_complete"] = true; out["links_truncated"] = false
            out["links_seen"] = String(total); out["retained_links"] = String(total); out["parser_diagnostics"] = "0"
            out["evidence_precision"] = "whole-captured-markdown-document"
            if let selected {
                precondition(selected > 0 && selected <= total)
                out["link"] = row(selected); out["activated"] = false
            } else {
                precondition(first <= total)
                let end = min(first + 64, total)
                out["first_link"] = String(first); out["links"] = (first..<end).map { row($0 + 1) }
                out["next_link"] = end < total ? String(end) as Any : NSNull()
            }
        }
        return call(command, out)
    }
    var documentTransport: AtlasReaderDocumentTransport {
        .init(prepare: { self.document($0, command: "document-prepare", generation: $1, width: $2) },
        window: { owner, generation, first, count in
            precondition(count == 64)
            return self.document(owner, command: "document-window", generation: generation, first: first)
        }, headings: { _, _, _, _ in nil }, heading: { _, _, _, _ in nil },
        fromSource: { _, _, _, _ in nil }, source: { _, _, _, _, _ in nil }, copy: { _, _, _, _, _ in nil },
        prepareLinks: { owner, generation, limit in
            precondition(limit == 4096)
            return self.document(owner, command: "document-links-prepare", generation: generation)
        }, links: { owner, generation, first, count in
            precondition(count == 64)
            return self.document(owner, command: "document-links", generation: generation, first: first)
        }, link: { owner, generation, id, count in
            precondition(count == 64)
            return self.document(owner, command: "document-link", generation: generation, selected: id)
        })
    }
}


// Scripted lexical evidence exercises the shared production native lifecycle.
// The Rust extractor and catalog resolver have their own real-source tests.
extension ProjectLinksFixture {
    static var importProof: [String: Any] {
        ["projection": "lexical-source-imports", "relationship_kind": "lexical-import",
         "evidence_precision": "exact-import-source-range", "extractor": "franken-markdown-d6fbd1d5/import-statements-v10",
         "resolver": "fcb-closed-catalog-imports-v13", "extraction_policy": "rust-inline-modules-file-includes-use-tree-js-literal-loads-python-cpp-go-java-v10",
         "compiler_resolved": false, "semantic_complete": false]
    }
    static func importRow(_ id: UInt64, encoding: String? = nil) -> [String: Any] {
        var value = row(id)
        value["source_file_id"] = "3"; value["target_file_id"] = "4"
        value["source_path"] = path(name(1, projection: .imports))
        value["target_path"] = path(name(2, projection: .imports))
        value["destination"] = "child"
        value["source_bytes"] = String(importSourceBytes(1, encoding: encoding))
        let statement = importEvidenceRange(id, encoding: encoding)
        let start = UInt64(statement["start"]!)!, unit: UInt64 = encoding == nil || encoding == "utf8" ? 1 : 2
        value["evidence_range"] = statement
        value["specifier_range"] = ["start": String(start + 4 * unit), "end": String(start + 9 * unit)]
        value["language"] = "rust"; value["lexical_import_kind"] = "rust-module"
        value["resolution_basis"] = "rust-module-file-candidate"
        for key in ["block_index", "destination_suffix", "fragment_resolution"] { value.removeValue(forKey: key) }
        return value
    }
    static func importPage(owner: UInt64, generation: UInt64, command: String, examined: Int = 2,
        direction: AtlasProjectLinkDirection = .all, path: String? = nil, start: UInt64 = 0, limit: UInt64 = 64,
        encoding: String? = nil) -> [String: Any] {
        var value = identity(owner: owner, generation: generation, command: command)
        value["schema"] = "fcb.atlas-imports/1"
        value.merge(importProof, uniquingKeysWith: { _, value in value })
        value.merge(captureHeader(files: 4), uniquingKeysWith: { _, value in value })
        let retained: UInt64 = examined == 0 ? 0 : 70
        let selected: [UInt64] = retained == 0 ? [] : ((path == nil
            || (direction == .all && ["src/lib.rs", "src/child.rs"].contains(path!))
            || ([AtlasProjectLinkDirection.outgoing, .dependencies].contains(direction) && path == "src/lib.rs")
            || ([AtlasProjectLinkDirection.incoming, .dependents].contains(direction) && path == "src/child.rs"))
            ? Array(1...70) : [])
        let total = UInt64(selected.count), end = min(total, start + limit)
        value.merge([
            "source_observation": "retained-index-captures", "max_links": "4096", "max_parse_bytes": "33554432",
            "max_source_bytes": String(AtlasProjectImportEvidence.sourceLimit), "max_metadata_bytes": "8388608",
            "metadata_bytes": examined == 0 ? "0" : "35000", "source_bytes_read": "0", "read_calls": "0",
            "parsed_source_bytes": examined == 0 ? "0" : String(importSourceBytes(1, encoding: encoding) + (examined == 1 ? 0 : 100)),
            "parsed_module_bytes": "0",
            "hashed_source_bytes": examined == 0 ? "0" : String(importSourceBytes(1, encoding: encoding) + 100), "capture_region_complete": true,
            "source_files": "2", "captured_source_files": "2", "capture_unavailable_source_files": "0",
            "outside_capture_scope_source_files": "0", "uncaptured_source_files": "0",
            "examined_source_files": String(examined), "pending_source_files": String(2 - examined),
            "scanned_source_files": String(examined), "unsupported_source_files": "0", "source_limited_source_files": "0",
            "parser_diagnostics": "0", "links_seen": String(retained), "retained_links": String(retained),
            "steps": String(examined), "last_step_files": examined == 0 ? "0" : "1",
            "relationships_in_progress": examined < 2, "relationships_complete": examined == 2, "discovery_complete": true,
            "truncated": false, "stop_reason": examined < 2 ? NSNull() : "all-source-files-examined",
            "direction": direction.rawValue, "filter_path": path == nil ? NSNull() : Self.path(path!),
            "filter_file_id": path == nil ? NSNull() : (path == "src/lib.rs" ? "3" : "4"),
            "offset": String(start), "limit": String(limit), "matching_links": String(total),
            "links": start < end ? selected[Int(start)..<Int(end)].map { Self.importRow($0, encoding: encoding) } : [],
            "next_offset": end < total ? String(end) as Any : NSNull()
        ], uniquingKeysWith: { _, value in value })
        if direction.isGraph {
            // Fixed graph vector: 70 exact occurrences share one captured edge
            // src/lib.rs -> src/child.rs. No native parsing or traversal oracle.
            let rootInGraph = path == "src/lib.rs" || path == "src/child.rs"
            value.merge(["graph_projection": "captured-import-candidates-v1",
                "graph_nodes": rootInGraph ? "2" : "3", "graph_edges": "1",
                "graph_omitted_links": "0", "graph_reachable_files": total > 0 ? "1" : "0",
                "graph_has_cycle": false], uniquingKeysWith: { _, next in next })
            value["links"] = (value["links"] as! [[String: Any]]).map { row in
                var row = row; row["graph_depth"] = direction == .dependents ? "1" : "0"; return row
            }
        }
        return value
    }
    static func importPath(owner: UInt64, generation: UInt64, source: String, target: String,
        start: UInt64 = 0, limit: UInt64 = 64, encoding: String? = nil) -> [String: Any] {
        let names = ["docs.md", "guide.md", "src/lib.rs", "src/child.rs"]
        let sourceID = UInt64(names.firstIndex(of: source)! + 1), targetID = UInt64(names.firstIndex(of: target)! + 1)
        let found = source == target || (source == "src/lib.rs" && target == "src/child.rs")
        let hops: UInt64? = found ? (source == target ? 0 : 1) : nil
        let rows = hops == 1 && start == 0 ? [importRow(1, encoding: encoding)] : []
        var value = importPage(owner: owner, generation: generation, command: "imports-path", encoding: encoding)
        value.merge(["direction": "path", "path_policy": "unit-hop-bfs-ascending-file-id-first-occurrence-v1",
            "graph_projection": "captured-import-candidates-v1", "graph_nodes": String(Set([UInt64(3), 4, sourceID]).count),
            "graph_edges": "1", "graph_omitted_links": "0",
            "path_source_file_id": String(sourceID), "path_target_file_id": String(targetID),
            "path_source_path": path(source), "path_target_path": path(target), "path_found": found,
            "path_hops": hops.map { String($0) as Any } ?? NSNull(),
            "offset": String(start), "limit": String(limit), "matching_links": String(hops ?? 0),
            "links": rows, "next_offset": NSNull()], uniquingKeysWith: { _, next in next })
        return value
    }

    /// A scripted two-hop witness with decreasing original occurrence IDs.
    /// Real BFS tie choices and duplicate-edge selection are tested in Rust.
    static func importPathChainRows() -> [[String: Any]] {
        let first = importRow(5)
        var second = importRow(1)
        second["source_file_id"] = "4"; second["source_path"] = path("src/child.rs")
        second["source_sha256"] = digest(2); second["source_bytes"] = "100"; second["source_link_id"] = "1"
        second["target_file_id"] = "1"; second["target_path"] = path("docs.md")
        second["target_sha256"] = digest(1); second["target_bytes"] = "4096"
        second["evidence_range"] = ["start": "0", "end": "26"]; second["specifier_range"] = ["start": "13", "end": "23"]
        second["destination"] = "../docs.md"; second["lexical_import_kind"] = "rust-include-str"
        second["resolution_basis"] = "rust-include-file-candidate"
        return [first, second]
    }
    static func importPathChain(_ phase: String, _ value: [String: Any]) -> [String: Any] {
        var value = value
        if phase == "imports-page", value["direction"] as? String == "dependencies" {
            var rows = importPathChainRows().reversed().map { $0 }
            rows[0]["graph_depth"] = "1"; rows[1]["graph_depth"] = "0"
            value["links"] = rows; value["matching_links"] = "2"; value["next_offset"] = NSNull()
            value["graph_nodes"] = "3"; value["graph_edges"] = "2"; value["graph_reachable_files"] = "2"
        } else if phase == "imports-path" {
            let offset = Int(value["offset"] as! String)!, rows = importPathChainRows()
            value["graph_nodes"] = "3"; value["graph_edges"] = "2"
            value["path_found"] = true; value["path_hops"] = "2"; value["matching_links"] = "2"
            // Deliberately short pages verify remembered offsets, not start-64.
            value["links"] = offset < 2 ? [rows[offset]] : []
            value["next_offset"] = offset == 0 ? "1" as Any : NSNull()
        }
        return value
    }
    static func importReceipt(owner: UInt64, reader: UInt64, generation: UInt64, link: UInt64,
        side: AtlasProjectLinkSide, encoding: String? = nil) -> [String: Any] {
        let file: UInt64 = side == .evidence ? 1 : 2
        let row = importRow(link, encoding: encoding)
        var value = identity(owner: owner, generation: generation, command: "imports-open-reader")
        value["schema"] = "fcb.atlas-imports/1"
        value.merge(importProof, uniquingKeysWith: { _, value in value })
        value.merge([
            "link_id": String(link), "side": side.rawValue, "file_id": String(file + 2), "source_revision": "1",
            "path": path(name(file, projection: .imports)), "source_sha256": digest(file),
            "source_bytes": String(importSourceBytes(file, encoding: encoding)),
            "source_observation": "retained-index-capture", "source_reopened": false, "additional_source_bytes_read": "0",
            "reader_owner": String(reader), "reader": readerInfo(reader, file: file, projection: .imports, importEncoding: encoding),
            "relationship": row, "evidence_range": row["evidence_range"]!,
            "initial_original_offset": side == .evidence ? importEvidenceRange(link, encoding: encoding)["start"]! : "0"
        ], uniquingKeysWith: { _, value in value })
        return value
    }
    var importOperations: AtlasProjectLinkOperations {
        .init(begin: { owner, generation, index, _ in
            precondition(index == 1)
            self.lock.lock()
            let previous = self.importGenerations[owner] ?? 0
            precondition(generation > previous)
            self.importGenerations[owner] = generation; self.importSteps[owner] = 0
            self.lock.unlock()
            return self.call("imports-begin", Self.importPage(owner: owner, generation: generation,
                command: "imports-begin", examined: 0, encoding: self.largeImportEncoding))
        }, step: { owner, generation, _ in
            self.lock.lock()
            precondition(self.importGenerations[owner] == generation)
            let next = (self.importSteps[owner] ?? 0) + 1
            self.importSteps[owner] = next
            if next == 2 { self.acceptedImportGenerations[owner] = generation }
            self.lock.unlock()
            return self.call("imports-step", Self.importPage(owner: owner, generation: generation,
                command: "imports-step", examined: next, encoding: self.largeImportEncoding))
        }, page: { owner, generation, direction, hex, start, limit in
            guard self.accepts(generation, owner: owner, imports: true) else {
                return self.call("imports-page", ["schema": "fcb.atlas-imports/1", "status": "error",
                    "error": ["code": "ATLAS_IMPORTS_STALE_GENERATION"]])
            }
            let names = ["docs.md", "guide.md", "src/lib.rs", "src/child.rs"]
            let selected = names.first { Self.hex($0.utf8) == hex }
            if hex != nil && selected == nil {
                return self.call("imports-page", ["schema": "fcb.atlas-imports/1", "status": "error",
                    "error": ["code": "ATLAS_IMPORTS_PATH_NOT_FOUND"]])
            }
            var page = Self.importPage(owner: owner, generation: generation, command: "imports-page",
                direction: direction, path: selected, start: start, limit: limit, encoding: self.largeImportEncoding)
            if let selected, let at = names.firstIndex(of: selected) { page["filter_file_id"] = String(at + 1) }
            return self.call("imports-page", page)
        }, openReader: { owner, reader, generation, link, side in
            guard self.accepts(generation, owner: owner, imports: true) else {
                return self.call("imports-reader", ["schema": "fcb.atlas-imports/1", "status": "error",
                    "error": ["code": "ATLAS_IMPORTS_STALE_GENERATION"]])
            }
            self.lock.lock()
            self.readerFiles[reader] = side == .evidence ? 1 : 2
            self.readerProjections[reader] = .imports
            self.lock.unlock()
            return self.call("imports-reader", Self.importReceipt(owner: owner, reader: reader,
                generation: generation, link: link, side: side, encoding: self.largeImportEncoding))
        }, path: { owner, generation, sourceHex, targetHex, start, limit, _ in
            guard self.accepts(generation, owner: owner, imports: true) else {
                return self.call("imports-path", ["schema": "fcb.atlas-imports/1", "status": "error",
                    "error": ["code": "ATLAS_IMPORTS_STALE_GENERATION"]])
            }
            let names = ["docs.md", "guide.md", "src/lib.rs", "src/child.rs"]
            guard let source = names.first(where: { Self.hex($0.utf8) == sourceHex }),
                  let target = names.first(where: { Self.hex($0.utf8) == targetHex }) else { return nil }
            return self.call("imports-path", Self.importPath(owner: owner, generation: generation,
                source: source, target: target, start: start, limit: limit, encoding: self.largeImportEncoding))
        })
    }
}


/// Scoped native receipts reuse the fixed source vectors above. This fixture
/// does not discover, parse or resolve source: it makes the selected catalog
/// explicit so a global capped inventory cannot accidentally satisfy a local
/// request. Each prepared owner and retained reader keeps its original paths.
final class ScopedProjectLinksFixture: @unchecked Sendable {
    let index = IndexedFixture()
    let engine = ProjectLinksFixture(includesImports: true)
    private let lock = NSLock()
    private var headers: [UInt64: [String: Any]] = [:]
    private var readerHeaders: [UInt64: [String: Any]] = [:]
    private var mutation: @Sendable (String, [String: Any]) -> [String: Any] = { _, value in value }
    private static let names = ["docs.md", "guide.md", "src/lib.rs", "src/child.rs"]

    init() {
        configureNext(.workspace, complete: false)
        index.patch { [weak self] phase, value in
            guard let self else { return value }
            var value = value
            // The two source documents have 4096 bytes; each target has 100.
            if let captured = value["captured_files"] as? String, let count = Int(captured), count >= 3 {
                let bytes = String(4096 + 100 + 4096 + (count == 3 ? 0 : 100))
                value["indexed_source_bytes"] = bytes; value["initial_source_bytes_read"] = bytes
            }
            if let raw = value["owner"] as? String, let owner = UInt64(raw) {
                self.lock.lock(); self.headers[owner] = value; self.lock.unlock()
            }
            return value
        }
        engine.patch { [weak self] phase, value in self?.decorate(phase, value) ?? value }
    }

    /// IndexedFixture copies these vectors into each new owner at creation.
    /// Existing accepted owners never observe subsequent fixture configuration.
    func configureNext(_ scope: AtlasProjectLinksScope, complete: Bool = true) {
        index.configure {
            $0.files = scope.catalog.kind == .file ? 1 : 4
            $0.discovery = complete
            $0.ruleFingerprint = String(repeating: "c", count: 64)
        }
    }
    func patch(_ mutate: @escaping @Sendable (String, [String: Any]) -> [String: Any]) {
        lock.lock(); mutation = mutate; lock.unlock()
    }
    private func header(_ owner: UInt64) -> [String: Any] {
        lock.lock(); defer { lock.unlock() }
        return headers[owner]!
    }
    private static func raw(_ hex: String) -> [UInt8] {
        let bytes = Array(hex.utf8)
        return stride(from: 0, to: bytes.count, by: 2).map {
            UInt8(String(decoding: bytes[$0..<$0 + 2], as: UTF8.self), radix: 16)!
        }
    }
    private static func catalog(_ header: [String: Any]) -> AtlasSearchCatalogScope {
        let kind = AtlasSearchCatalogScope.Kind(rawValue: header["discovery_scope"] as! String)!
        let value = header[kind == .file ? "discovery_file" : "discovery_directory"] as? [String: String]
        return try! .init(kind: kind, rawPath: value.map { raw($0["hex"]!) } ?? [])
    }
    static func path(_ raw: [UInt8]) -> [String: String] {
        ["encoding": "unix-bytes", "hex": ProjectLinksFixture.hex(raw),
         "display": try! AtlasProjectLinkPath(bytes: raw).display]
    }
    private static func path(_ name: String, catalog: AtlasSearchCatalogScope) -> [UInt8] {
        switch catalog.kind {
        case .workspace: Array(name.utf8)
        case .directory: catalog.rawPath + [47] + Array(name.utf8)
        case .file: catalog.rawPath
        }
    }
    private func originalHex(_ hex: String?, owner: UInt64) -> String? {
        guard let hex else { return nil }
        let catalog = Self.catalog(header(owner))
        let names = catalog.kind == .file ? ["src/lib.rs"] : Self.names
        return names.first { ProjectLinksFixture.hex(Self.path($0, catalog: catalog)) == hex }
            .map { ProjectLinksFixture.hex($0.utf8) } ?? hex
    }
    private static func remapPath(_ value: Any?, catalog: AtlasSearchCatalogScope) -> Any {
        guard let value = value as? [String: String], let hex = value["hex"],
              let name = Self.names.first(where: { ProjectLinksFixture.hex($0.utf8) == hex }) else {
            return value ?? NSNull()
        }
        return path(path(name, catalog: catalog))
    }
    private static func row(_ row: [String: Any], catalog: AtlasSearchCatalogScope) -> [String: Any] {
        var row = row
        row["source_path"] = remapPath(row["source_path"], catalog: catalog)
        row["target_path"] = remapPath(row["target_path"], catalog: catalog)
        if catalog.kind == .file {
            row["source_file_id"] = "1"; row["resolution"] = "missing"
            row["resolution_basis"] = "no-catalog-target"
            for key in ["target_file_id", "target_revision", "target_path", "target_sha256", "target_bytes"] {
                row[key] = NSNull()
            }
        }
        return row
    }
    private func decorate(_ phase: String, _ input: [String: Any]) -> [String: Any] {
        guard input["status"] as? String == "ok", let rawOwner = input["owner"] as? String,
              let owner = UInt64(rawOwner) else { return input }
        lock.lock()
        let isWindow = phase == "window"
        let header = isWindow ? readerHeaders[owner] : headers[owner]
        let mutate = mutation
        lock.unlock()
        guard let header else { return input }
        let catalog = Self.catalog(header)
        var value = input
        if isWindow {
            value["path"] = Self.remapPath(value["path"], catalog: catalog)
            return mutate(phase, value)
        }
        let isReader = phase == "reader" || phase == "imports-reader"
        for (key, field) in header where key == "catalogued_files" || key == "path_basis"
            || key == "rule_files_enabled" || key == "rule_policy"
            || key.hasPrefix("discovery_") || (!isReader && key.hasPrefix("capture_")) {
            // capture_manifest already belongs to the common identity.
            value[key] = field
        }
        for key in ["filter_path", "path_source_path", "path_target_path", "path"] where value[key] != nil {
            value[key] = Self.remapPath(value[key], catalog: catalog)
        }
        if let reader = value["reader"] as? [String: Any] {
            var reader = reader; reader["path"] = Self.remapPath(reader["path"], catalog: catalog)
            value["reader"] = reader
        }
        if let row = value["relationship"] as? [String: Any] { value["relationship"] = Self.row(row, catalog: catalog) }
        if let rows = value["links"] as? [[String: Any]] { value["links"] = rows.map { Self.row($0, catalog: catalog) } }
        if catalog.kind == .file {
            if value["filter_file_id"] is String { value["filter_file_id"] = "1" }
            if value["file_id"] is String { value["file_id"] = "1" }
            for key in ["path_source_file_id", "path_target_file_id"] where value[key] is String { value[key] = "1" }
            if !isReader {
                let imports = value["schema"] as? String == "fcb.atlas-imports/1"
                let population = imports ? "source" : "markdown"
                let oldExamined = Int(value["examined_\(population)_files"] as! String)!
                let examined = imports ? min(oldExamined, 1) : 0
                value["\(population)_files"] = imports ? "1" : "0"
                value["captured_\(population)_files"] = imports ? "1" : "0"
                value["examined_\(population)_files"] = String(examined)
                value["scanned_\(population)_files"] = String(examined)
                value["pending_\(population)_files"] = String((imports ? 1 : 0) - examined)
                value["last_step_files"] = imports && oldExamined == 1 ? "1" : "0"
                value["parsed_source_bytes"] = examined == 0 ? "0" : "4096"
                value["hashed_source_bytes"] = examined == 0 ? "0" : "4096"
                if !imports {
                    value["links"] = [[String: Any]](); value["matching_links"] = "0"
                    value["links_seen"] = "0"; value["retained_links"] = "0"; value["metadata_bytes"] = "0"
                    value["next_offset"] = NSNull()
                }
                if (value["direction"] as? String).map({ ["dependencies", "dependents", "cycle"].contains($0) }) == true {
                    value["graph_nodes"] = "1"; value["graph_edges"] = "0"
                    value["graph_omitted_links"] = value["retained_links"]; value["graph_reachable_files"] = "0"
                    value["links"] = [[String: Any]](); value["matching_links"] = "0"; value["next_offset"] = NSNull()
                }
            }
        }
        if !isReader {
            // Rust cannot parse Markdown relationship origins whose native
            // path is not UTF-8. Keep that limitation visible while Imports
            // retains its exact reversible raw catalog paths.
            if value["schema"] as? String == "fcb.atlas-links/1",
               catalog.kind == .directory, String(bytes: catalog.rawPath, encoding: .utf8) == nil {
                let examined = value["examined_markdown_files"] as! String
                value["scanned_markdown_files"] = "0"; value["unsupported_markdown_files"] = examined
                value["parsed_source_bytes"] = "0"; value["hashed_source_bytes"] = "0"
                value["links"] = [[String: Any]](); value["matching_links"] = "0"
                value["links_seen"] = "0"; value["retained_links"] = "0"; value["metadata_bytes"] = "0"
                value["next_offset"] = NSNull(); value["relationships_complete"] = false
            }
            let complete = header["discovery_complete"] as? Bool ?? true
            value["discovery_complete"] = complete
            if !complete { value["relationships_complete"] = false }
        }
        return mutate(phase, value)
    }
    private func retainReader(_ reader: UInt64, owner: UInt64) {
        lock.lock(); readerHeaders[reader] = headers[owner]; lock.unlock()
    }
    func transport(index indexTransport: AtlasIndexedSearchTransport) -> AtlasProjectLinksTransport {
        let base = engine.transport, imports = base.imports!
        let scopedImports = AtlasProjectLinkOperations(begin: imports.begin, step: imports.step,
            page: { owner, generation, direction, path, start, limit in
                try imports.page(owner, generation, direction, self.originalHex(path, owner: owner), start, limit)
            }, openReader: { owner, reader, generation, link, side in
                self.retainReader(reader, owner: owner)
                return try imports.openReader(owner, reader, generation, link, side)
            }, path: { owner, generation, source, target, start, limit, cancel in
                try imports.path!(owner, generation, self.originalHex(source, owner: owner)!,
                    self.originalHex(target, owner: owner)!, start, limit, cancel)
            })
        return .init(index: indexTransport, readerDomain: base.readerDomain, begin: base.begin, step: base.step,
            page: { owner, generation, direction, path, start, limit in
                try base.page(owner, generation, direction, self.originalHex(path, owner: owner), start, limit)
            }, openReader: { owner, reader, generation, link, side in
                self.retainReader(reader, owner: owner)
                return try base.openReader(owner, reader, generation, link, side)
            }, imports: scopedImports)
    }
    var transport: AtlasProjectLinksTransport { transport(index: index.catalogAwareTransport) }
    var readerTransport: AtlasReaderTransport { engine.readerTransport }
}
