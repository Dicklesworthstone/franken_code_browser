import Foundation
import Dispatch

/// The foreign replies are fixed protocol vectors, not a second extractor.
/// The shared fixture supplies independently retained original-byte readers.
private final class SavedImportFixture: @unchecked Sendable {
    let base: SavedRepositoryFixture
    let sourceOrdinal: UInt64
    let largeEncoding: String?
    init(sourceOrdinal: UInt64 = 1, largeEncoding: String? = nil) {
        precondition(largeEncoding == nil || sourceOrdinal == 1)
        self.sourceOrdinal = sourceOrdinal; self.largeEncoding = largeEncoding
        let replacement = largeEncoding.map { encoding in
            SavedRepositoryFixture.Member(path: Array("src/large.rs".utf8), display: "src/large.rs",
                bytes: Self.largeSource(encoding), digest: String(repeating: "c", count: 64), encoding: encoding)
        }
        base = SavedRepositoryFixture(searchVectors: true, sourceMemberOverride: replacement)
    }
    /// Exact original source vectors; the native fixture does not extract or
    /// hash declarations. Real extraction is covered by host and C regressions.
    private static func largeSource(_ encoding: String) -> [UInt8] {
        precondition(["utf8", "utf16le", "utf16be"].contains(encoding))
        let unit = encoding == "utf8" ? 1 : 2
        func bytes(_ text: String) -> [UInt8] {
            if unit == 1 { return Array(text.utf8) }
            return text.utf16.flatMap { value in
                encoding == "utf16le" ? [UInt8(value & 255), UInt8(value >> 8)]
                    : [UInt8(value >> 8), UInt8(value & 255)]
            }
        }
        let bom: [UInt8] = encoding == "utf8" ? [239, 187, 191]
            : encoding == "utf16le" ? [255, 254] : [254, 255]
        let suffix = bytes("// 😀\r\n" + String(repeating: "mod saved;\n", count: 70))
        let padding = (1_048_576 - bom.count - suffix.count) / unit
        let raw = bom + bytes(String(repeating: " ", count: padding)) + suffix
        precondition(raw.count == 1_048_576)
        return raw
    }
    var evidenceStart: UInt64 {
        if let largeEncoding { return 1_048_576 - 70 * 11 * (largeEncoding == "utf8" ? 1 : 2) }
        return sourceOrdinal == 1 ? 202 : (sourceOrdinal == 2 ? 404 : 2)
    }
    var evidenceEnd: UInt64 {
        if let largeEncoding { return evidenceStart + 10 * (largeEncoding == "utf8" ? 1 : 2) }
        return sourceOrdinal == 1 ? 208 : (sourceOrdinal == 2 ? 416 : 8)
    }
    var source: SavedRepositoryFixture.Member { base.members[Int(sourceOrdinal)] }
    let entered = DispatchSemaphore(value: 0), resume = DispatchSemaphore(value: 0)
    private let lock = NSLock()
    private var generation: UInt64?
    private var attempt: UInt64 = 0
    private var fault: String?
    private var block = false
    private var operations: [String] = []
    private func locked<T>(_ body: () -> T) -> T { lock.lock(); defer { lock.unlock() }; return body() }
    var calls: [String] { locked { operations } }
    func corrupt(_ value: String) { locked { fault = value } }
    func blockNextBuild() { locked { block = true } }
    func object(_ json: String?) -> [String: Any] {
        try! JSONSerialization.jsonObject(with: Data(json!.utf8)) as! [String: Any]
    }
    var contract: [String: Any] {
        ["projection": "lexical-source-imports", "relationship_kind": "lexical-import",
         "evidence_precision": "exact-import-source-range", "resolution_domain": "declared-catalog-candidates",
         "compiler_resolved": false, "semantic_complete": false,
         "extractor": "franken-markdown-d6fbd1d5/import-statements-v10",
         "extraction_policy": "rust-inline-modules-file-includes-use-tree-js-literal-loads-python-cpp-go-java-v10", "resolver": "fcb-closed-catalog-imports-v13"]
    }
    func link(_ id: UInt64) -> [String: Any] {
        let target = base.members[id == 1 ? 3 : 4]
        let unit: UInt64 = largeEncoding == nil || largeEncoding == "utf8" ? 1 : 2
        let specifierStart = largeEncoding == nil ? evidenceStart + 2 : evidenceStart + 4 * unit
        let specifierEnd = largeEncoding == nil ? evidenceEnd - 2 : evidenceEnd - unit
        var row: [String: Any] = ["link_id": String(id), "source_member": String(sourceOrdinal), "source_file_id": String(sourceOrdinal + 1),
            "source_revision": String(sourceOrdinal + 1), "source_digest": source.digest!, "source_path": base.path(source.path, source.display),
            "source_bytes": String(source.bytes!.count), "source_link_id": String(id),
            "evidence_range": ["start": String(evidenceStart), "end": String(evidenceEnd)],
            "specifier_range": ["start": String(specifierStart), "end": String(specifierEnd)],
            "language": "rust", "lexical_import_kind": "rust-module", "destination": "saved",
            "resolution": id == 1 ? "captured" : "unavailable", "resolution_basis": "rust-module-file-candidate",
            "target_member": id == 1 ? "3" : "4", "target_file_id": id == 1 ? "4" : "5",
            "target_path": base.path(target.path, target.display), "target_revision": NSNull(),
            "target_digest": NSNull(), "target_bytes": NSNull()]
        if id == 1 {
            row["target_revision"] = "4"; row["target_digest"] = target.digest!; row["target_bytes"] = String(target.bytes!.count)
        }
        return row
    }
    func page(_ owner: UInt64, generation: UInt64, direction: AtlasSavedImportDirection = .all, member: UInt64? = nil,
        start: UInt64 = 0, limit: UInt64 = 64, preparing: Bool = false) -> [String: Any] {
        var out = base.header(owner, preparing ? "imports-prepare" : "imports")
        out.merge(contract) { _, next in next }
        let matches: [UInt64]
        if direction.isGraph {
            // One captured edge sourceOrdinal -> 3 and one omitted unavailable
            // occurrence. These fixed vectors exercise admission, not extraction.
            let included = direction == .dependencies ? member == sourceOrdinal
                : (direction == .dependents ? member == 3 : sourceOrdinal == 3 && member == 3)
            matches = included ? [1] : []
            let reachable = !included || sourceOrdinal == 3 ? 0 : 1
            out.merge(["graph_projection": "captured-import-candidates-v1",
                "graph_nodes": String(Set([sourceOrdinal, 3, member!]).count), "graph_edges": "1",
                "graph_omitted_links": "1", "graph_reachable_files": String(reachable),
                "graph_has_cycle": sourceOrdinal == 3 && member == 3]) { _, next in next }
        } else {
            matches = [UInt64(1), 2].filter { direction == .all ||
                (direction == .outgoing ? member == sourceOrdinal : member == ($0 == 1 ? 3 : 4)) }
        }
        let rows = Array(matches.dropFirst(Int(start)).prefix(Int(limit))).map { id -> [String: Any] in
            var row = link(id)
            if direction.isGraph { row["graph_depth"] = member == sourceOrdinal ? "0" : "1" }
            return row
        }
        out.merge(["import_generation": String(generation), "completeness_scope": "parsed-source-imports-in-saved-manifest",
            "source_observation": "verified-saved-members", "imports_complete": true, "truncated": false,
            "source_members": "1", "scanned_source_members": "1", "unavailable_source_members": "0",
            "unsupported_source_members": "0", "source_limited_members": "0", "diagnostic_source_members": "0",
            "parser_diagnostics": "0", "retained_links": "2", "links_seen": "2",
            "member_bytes_read": String(source.bytes!.count), "member_read_calls": "1",
            "peak_source_bytes": String(source.bytes!.count), "retained_source_payload_bytes": "0",
            "max_links": "4096", "max_source_bytes": "33554432", "max_member_source_bytes": String(AtlasSavedImportWire.maximumMemberBytes),
            "direction": direction.rawValue, "filter_member": member.map { String($0) as Any } ?? NSNull(),
            "offset": String(start), "limit": String(limit), "matching_links": String(matches.count), "links": rows,
            "next_offset": start + UInt64(rows.count) < UInt64(matches.count) ? String(start + UInt64(rows.count)) as Any : NSNull()
        ]) { _, next in next }
        return out
    }
    var transport: AtlasSavedTransport {
        let saved = base.savedTransport
        return AtlasSavedTransport(create: saved.create, run: { [self] owner, request in
            if case .prepareImports = request {
                let shouldBlock = locked { let value = block; block = false; return value }
                if shouldBlock { entered.signal(); resume.wait() }
            }
            switch request {
            case .open, .info:
                guard let reply = saved.run(owner, request) else { return nil }
                return locked {
                    if case .info = request, fault == "info-lost" { fault = nil; return nil }
                    var out = object(reply)
                    out["accepted_import_generation"] = generation.map { String($0) as Any } ?? NSNull()
                    out["last_import_attempt"] = String(attempt)
                    return base.encode(out)
                }
            case .prepareImports(let next, let links, let bytes):
                return locked {
                    precondition(links == 4096 && bytes == 33_554_432)
                    operations.append("prepare:\(next)")
                    guard next > attempt else { return nil }; attempt = next
                    if fault == "refused" { fault = nil; return nil }
                    generation = next
                    if fault == "lost" { fault = nil; return nil }
                    if fault == "unknown" { fault = "info-lost"; return nil }
                    return base.encode(page(owner, generation: next, preparing: true))
                }
            case .imports(let next, let direction, let member, let start, let limit):
                return locked {
                    guard generation == next else { return nil }
                    operations.append("page:\(next):\(direction.rawValue):\(start)")
                    return base.encode(page(owner, generation: next, direction: direction, member: member, start: start, limit: limit))
                }
            case .clearImports(let next):
                return locked {
                    guard next > attempt else { return nil }; attempt = next; generation = nil
                    operations.append("clear:\(next)")
                    if fault == "clear-lost" { fault = nil; return nil }
                    var out = base.header(owner, "imports-clear")
                    out["accepted_import_generation"] = NSNull(); out["last_import_attempt"] = String(next); out["retained_links"] = "0"
                    return base.encode(out)
                }
            case .openImport(let reader, let next, let id, let side):
                guard locked({ generation == next && (1...2).contains(id) && (side == .evidence || id == 1) }) else { return nil }
                let ordinal: UInt64 = side == .evidence ? sourceOrdinal : 3
                guard let reply = saved.run(owner, .openMember(reader: reader, member: ordinal)) else { return nil }
                var out = object(reply)
                out.merge(contract) { _, next in next }
                out["command"] = "imports-open-reader"; out["import_generation"] = String(next)
                out["link_id"] = String(id); out["side"] = side.rawValue; out["relationship"] = link(id)
                let member = base.members[Int(ordinal)]
                out["path"] = base.path(member.path, member.display); out["source_bytes"] = String(member.bytes!.count)
                out["offset"] = side == .evidence ? String(evidenceStart) : "0"
                out["selection"] = side == .evidence ? ["start": String(evidenceStart), "end": String(evidenceEnd)] as Any : NSNull()
                let offset = side == .evidence ? evidenceStart - min(evidenceStart, 128) : 0
                out["window"] = object(base.readerTransport().window(reader, offset, 16 * 1024))
                return locked {
                    operations.append("open:\(next):\(id):\(side.rawValue)")
                    if let corrupt = fault {
                        fault = nil
                        switch corrupt {
                        case "reader-generation": out["import_generation"] = String(next + 1)
                        case "reader-selection": out["selection"] = ["start": String(evidenceStart + 1), "end": String(evidenceEnd)]
                        case "reader-row": var row = link(id); row["destination"] = "forged"; out["relationship"] = row
                        case "reader-owner": out["reader_owner"] = String(reader + 1)
                        case "reader-live": out["live_source_reopened"] = true
                        case "reader-many-calls": out["member_read_calls"] = "1048576"
                        case "reader-lost": return nil
                        default: preconditionFailure("unknown import fixture fault")
                        }
                    }
                    return base.encode(out)
                }
            default: return saved.run(owner, request)
            }
        }, cancel: saved.cancel, close: saved.close, retirementFailed: saved.retirementFailed, readerDomain: base.domain)
    }
}



/// Fixed route receipts exercise native admission and lifecycle. The Rust host
/// tests establish extraction, shortest-path choice and original occurrence IDs.
private final class SavedImportPathFixture: @unchecked Sendable {
    let imports = SavedImportFixture()
    var base: SavedRepositoryFixture { imports.base }
    let entered = DispatchSemaphore(value: 0), resume = DispatchSemaphore(value: 0)
    private let lock = NSLock()
    private var generation: UInt64?
    private var attempt: UInt64 = 0
    private var fault: String?
    private var blocked = false
    private var operations: [String] = []
    private func locked<T>(_ body: () -> T) -> T { lock.lock(); defer { lock.unlock() }; return body() }
    var calls: [String] { locked { operations } }
    func corrupt(_ value: String) { locked { fault = value } }
    func blockNextPath() { locked { blocked = true } }

    func link(_ id: UInt64) -> [String: Any] {
        let endpoints: (UInt64, UInt64, UInt64)
        switch id {
        case 1: endpoints = (0, 2, 1)
        case 2: endpoints = (1, 0, 1)
        case 3: endpoints = (1, 0, 2)
        case 4: endpoints = (1, 4, 3)
        case 5: endpoints = (2, 3, 1)
        default: preconditionFailure("unknown path occurrence")
        }
        let (source, target, local) = endpoints
        let from = base.members[Int(source)], to = base.members[Int(target)]
        let ranges: [UInt64: (UInt64, UInt64, UInt64, UInt64)] = [
            0: (3, 9, 5, 8), 1: (202, 208, 204, 206), 2: (404, 416, 408, 412),
        ]
        let (start, end, specifierStart, specifierEnd) = ranges[source]!
        return [
            "link_id": String(id), "source_member": String(source), "source_file_id": String(source + 1),
            "source_revision": String(source + 1), "source_digest": from.digest!,
            "source_path": base.path(from.path, from.display), "source_bytes": String(from.bytes!.count),
            "source_link_id": String(local), "evidence_range": ["start": String(start), "end": String(end)],
            "specifier_range": ["start": String(specifierStart), "end": String(specifierEnd)],
            "language": "rust", "lexical_import_kind": "rust-module", "destination": "saved",
            "resolution": to.bytes == nil ? "unavailable" : "captured", "resolution_basis": "rust-module-file-candidate",
            "target_member": String(target), "target_file_id": String(target + 1),
            "target_path": base.path(to.path, to.display),
            "target_revision": to.bytes == nil ? NSNull() : String(target + 1) as Any,
            "target_digest": to.digest.map { $0 as Any } ?? NSNull(),
            "target_bytes": to.bytes.map { String($0.count) as Any } ?? NSNull(),
        ]
    }
    func page(_ owner: UInt64, generation: UInt64, direction: AtlasSavedImportDirection = .all,
        member: UInt64? = nil, start: UInt64 = 0, limit: UInt64 = 64, preparing: Bool = false) -> [String: Any] {
        var out = imports.page(owner, generation: generation, preparing: preparing)
        let ids: [UInt64]
        if direction.isGraph {
            let included = (direction == .dependencies && member == 1) || (direction == .dependents && member == 3)
            ids = included ? [1, 2, 3, 5] : []
            out.merge(["graph_projection": "captured-import-candidates-v1", "graph_nodes": "4", "graph_edges": "3",
                "graph_omitted_links": "1", "graph_reachable_files": included ? "3" : "0", "graph_has_cycle": false]) { _, next in next }
        } else {
            ids = [1, 2, 3, 4, 5].filter { id in
                let row = link(id)
                return direction == .all || (direction == .outgoing
                    ? row["source_member"] as? String == member.map { String($0) }
                    : row["target_member"] as? String == member.map { String($0) })
            }
        }
        let rows = Array(ids.dropFirst(Int(start)).prefix(Int(limit))).map { id -> [String: Any] in
            var row = link(id)
            if direction.isGraph {
                let source = row["source_member"] as! String
                let depths = direction == .dependencies ? ["0": "1", "1": "0", "2": "2"] : ["0": "2", "1": "3", "2": "1"]
                row["graph_depth"] = depths[source]!
            }
            return row
        }
        let sourceBytes = [0, 1, 2].map { base.members[$0].bytes!.count }
        out.merge([
            "source_members": "3", "scanned_source_members": "3", "retained_links": "5", "links_seen": "5",
            "member_bytes_read": String(sourceBytes.reduce(0, +)), "member_read_calls": "3",
            "peak_source_bytes": String(sourceBytes.max()!), "direction": direction.rawValue,
            "filter_member": member.map { String($0) as Any } ?? NSNull(),
            "offset": String(start), "limit": String(limit), "matching_links": String(ids.count), "links": rows,
            "next_offset": start + UInt64(rows.count) < UInt64(ids.count) ? String(start + UInt64(rows.count)) as Any : NSNull(),
        ]) { _, next in next }
        return out
    }
    func path(_ owner: UInt64, generation: UInt64, source: UInt64, target: UInt64,
        start: UInt64 = 0, limit: UInt64 = 64, short: Bool = false) -> [String: Any] {
        let ids: [UInt64]?
        switch (source, target) {
        case let (a, b) where a == b: ids = []
        case (1, 0): ids = [2]
        case (1, 2): ids = [2, 1]
        case (1, 3): ids = [2, 1, 5]
        case (0, 2): ids = [1]
        case (0, 3): ids = [1, 5]
        case (2, 3): ids = [5]
        default: ids = nil
        }
        let hops = ids?.count ?? 0, rows = Array((ids ?? []).dropFirst(Int(start)).prefix(Int(short ? min(limit, 1) : limit))).map(link)
        let from = base.members[Int(source)], to = base.members[Int(target)]
        var out = page(owner, generation: generation)
        out.removeValue(forKey: "filter_member")
        out.merge([
            "command": "imports-path", "direction": "path", "path_policy": "unit-hop-bfs-ascending-file-id-first-occurrence-v1",
            "graph_projection": "captured-import-candidates-v1", "graph_nodes": "4", "graph_edges": "3", "graph_omitted_links": "1",
            "path_source_member": String(source), "path_target_member": String(target),
            "path_source_file_id": String(source + 1), "path_target_file_id": String(target + 1),
            "path_source_path": base.path(from.path, from.display), "path_target_path": base.path(to.path, to.display),
            "path_found": ids != nil, "path_hops": ids.map { String($0.count) as Any } ?? NSNull(),
            "offset": String(start), "limit": String(limit), "matching_links": String(hops), "links": rows,
            "next_offset": start + UInt64(rows.count) < UInt64(hops) ? String(start + UInt64(rows.count)) as Any : NSNull(),
        ]) { _, next in next }
        return out
    }

    var transport: AtlasSavedTransport {
        let saved = base.savedTransport
        return AtlasSavedTransport(create: saved.create, run: { [self] owner, request in
            if case .importPath = request {
                let shouldBlock = locked { let value = blocked; blocked = false; return value }
                if shouldBlock { entered.signal(); resume.wait() }
            }
            switch request {
            case .open, .info:
                guard let reply = saved.run(owner, request) else { return nil }
                return locked {
                    var out = imports.object(reply)
                    out["accepted_import_generation"] = generation.map { String($0) as Any } ?? NSNull()
                    out["last_import_attempt"] = String(attempt)
                    return base.encode(out)
                }
            case .prepareImports(let next, let links, let bytes):
                return locked {
                    precondition(links == 4096 && bytes == 33_554_432 && next > attempt)
                    attempt = next; generation = next; operations.append("prepare:\(next)")
                    return base.encode(page(owner, generation: next, preparing: true))
                }
            case .imports(let next, let direction, let member, let start, let limit):
                return locked {
                    guard generation == next else { return nil }
                    operations.append("page:\(next):\(direction.rawValue):\(start)")
                    return base.encode(page(owner, generation: next, direction: direction, member: member, start: start, limit: limit))
                }
            case .importPath(let next, let source, let target, let start, let limit):
                return locked {
                    guard generation == next else { return nil }
                    operations.append("path:\(next):\(source):\(target):\(start)")
                    var out = path(owner, generation: next, source: source, target: target, start: start, limit: limit, short: true)
                    if let corrupt = fault {
                        fault = nil
                        switch corrupt {
                        case "path-lost": return nil
                        case "path-policy": out["path_policy"] = "untrusted"
                        case "path-generation": out["import_generation"] = String(next + 1)
                        case "path-join":
                            var rows = out["links"] as! [[String: Any]]
                            rows[0]["source_digest"] = String(repeating: "e", count: 64); out["links"] = rows
                        default: preconditionFailure("unknown path fixture fault")
                        }
                    }
                    return base.encode(out)
                }
            case .clearImports(let next):
                return locked {
                    guard next > attempt else { return nil }
                    attempt = next; generation = nil; operations.append("clear:\(next)")
                    var out = base.header(owner, "imports-clear")
                    out["accepted_import_generation"] = NSNull(); out["last_import_attempt"] = String(next); out["retained_links"] = "0"
                    return base.encode(out)
                }
            case .openImport(let reader, let next, let id, let side):
                guard locked({ generation == next && (1...5).contains(id) && (side == .evidence || id != 4) }) else { return nil }
                let row = link(id), key = side == .evidence ? "source_member" : "target_member"
                let ordinal = UInt64(row[key] as! String)!
                guard let reply = saved.run(owner, .openMember(reader: reader, member: ordinal)) else { return nil }
                var out = imports.object(reply)
                out.merge(imports.contract) { _, next in next }
                let range = row["evidence_range"] as! [String: String]
                let start = UInt64(range["start"]!)!, end = UInt64(range["end"]!)!
                let member = base.members[Int(ordinal)]
                out["command"] = "imports-open-reader"; out["import_generation"] = String(next)
                out["link_id"] = String(id); out["side"] = side.rawValue; out["relationship"] = row
                out["path"] = base.path(member.path, member.display); out["source_bytes"] = String(member.bytes!.count)
                out["offset"] = side == .evidence ? String(start) : "0"
                out["selection"] = side == .evidence ? ["start": String(start), "end": String(end)] as Any : NSNull()
                let offset = side == .evidence ? start - min(start, 128) : 0
                out["window"] = imports.object(base.readerTransport().window(reader, offset, 16 * 1024))
                return locked { operations.append("open:\(next):\(id):\(side.rawValue)"); return base.encode(out) }
            default: return saved.run(owner, request)
            }
        }, cancel: saved.cancel, close: saved.close, retirementFailed: saved.retirementFailed, readerDomain: base.domain)
    }
}

@main private enum AtlasSavedImportTests {
    @MainActor private static func wait(_ message: String, _ ready: () -> Bool) async {
        for _ in 0..<2000 { if ready() { return }; try? await Task.sleep(nanoseconds: 1_000_000) }
        preconditionFailure(message)
    }
    private static func reject(_ work: () throws -> Void) {
        do { try work(); preconditionFailure("forged import receipt accepted") } catch {}
    }
    @MainActor private static func rustUseWire(_ fixture: SavedImportFixture, identity: AtlasSavedIdentity,
        source: AtlasSavedReaderCapture, target: AtlasSavedReaderCapture) throws {
        func decode(_ value: [String: Any]) throws -> AtlasSavedImports {
            try AtlasSavedImports.decode(fixture.base.encode(value), identity: identity, generation: 1,
                direction: .all, member: nil, start: 0, limit: 64)
        }
        let original = fixture.page(identity.owner, generation: 1)
        let targetFields = ["target_member", "target_file_id", "target_path", "target_revision", "target_digest", "target_bytes"]
        let localBases = ["rust-use-module-file-candidate", "rust-use-module-prefix-candidate"]
        var previous: AtlasSavedImport?
        for basis in localBases {
            var value = original, rows = original["links"] as! [[String: Any]]
            for i in rows.indices {
                rows[i]["lexical_import_kind"] = "rust-use"
                rows[i]["destination"] = basis == localBases[0] ? "crate::saved" : "crate::saved::Item"
                rows[i]["resolution_basis"] = basis
            }
            value["links"] = rows
            let page = try decode(value), link = page.links[0], unavailable = page.links[1]
            precondition(link.canOpenTarget && link.targetMember == 3 && link.kind == "rust-use")
            precondition(!unavailable.canOpenTarget && unavailable.targetMember == 4 && unavailable.targetDigest == nil)
            precondition(link.resolutionLabel.contains("containing-module candidate") == (basis == localBases[1]))
            precondition(unavailable.resolutionLabel.lowercased().contains("containing-module candidate") == (basis == localBases[1]))
            let targetCapture = AtlasSavedReaderCapture(reader: target.reader, owner: target.owner, member: target.member,
                origin: .importLink(generation: 1, link: link, side: .target), archiveIdentity: identity)
            precondition(targetCapture.evidenceLabel.contains("containing-module candidate") == (basis == localBases[1]))
            if basis == localBases[1] {
                precondition(targetCapture.evidenceLabel.contains("imported item location and compiler resolution are not established"))
            }
            let evidenceCapture = AtlasSavedReaderCapture(reader: source.reader, owner: source.owner, member: source.member,
                origin: .importLink(generation: 1, link: link, side: .evidence), archiveIdentity: identity)
            precondition(evidenceCapture.evidenceLabel.contains("exact statement bytes \(link.evidence.start)..<\(link.evidence.end)")
                && evidenceCapture.evidenceLabel.contains("specifier bytes \(link.specifier.start)..<\(link.specifier.end)"))
            if let previous { precondition(!link.matches(previous), "Module prefix evidence cannot replace a module file receipt") }
            previous = link
            for (language, kind) in [("rust", "rust-module"), ("python", "python-from"),
                ("javascript", "javascript-import"), ("typescript", "javascript-export"),
                ("jsx", "javascript-import"), ("tsx", "javascript-export")] {
                var bad = value, changed = rows
                changed[0]["language"] = language; changed[0]["lexical_import_kind"] = kind
                bad["links"] = changed; reject { _ = try decode(bad) }
            }
            for resolution in ["missing", "ambiguous", "external", "unresolved"] {
                var bad = value, changed = rows
                for i in changed.indices {
                    changed[i]["resolution"] = resolution
                    for field in targetFields { changed[i][field] = NSNull() }
                }
                bad["links"] = changed; reject { _ = try decode(bad) }
            }
            var old = value; old["resolver"] = "fcb-closed-catalog-imports-v2"
            reject { _ = try decode(old) }
        }
        var inline = original, inlineRow = fixture.link(1)
        inlineRow["lexical_import_kind"] = "rust-use"; inlineRow["destination"] = "self::*"
        inlineRow["resolution_basis"] = "rust-use-inline-module-candidate"
        for (target, source) in [("target_member", "source_member"), ("target_file_id", "source_file_id"),
            ("target_path", "source_path"), ("target_revision", "source_revision"),
            ("target_digest", "source_digest"), ("target_bytes", "source_bytes")] {
            inlineRow[target] = inlineRow[source]
        }
        inline["links"] = [inlineRow, fixture.link(2)]
        let inlineLink = try decode(inline).links[0]
        precondition(inlineLink.canOpenTarget && inlineLink.targetMember == inlineLink.sourceMember
            && inlineLink.resolutionLabel.contains("inline module"))
        let inlineCapture = AtlasSavedReaderCapture(reader: source.reader, owner: source.owner, member: source.member,
            origin: .importLink(generation: 1, link: inlineLink, side: .target), archiveIdentity: identity)
        precondition(inlineCapture.evidenceLabel.contains("inline module")
            && inlineCapture.evidenceLabel.contains("module position and compiler resolution are not established"))
        for (field, changed) in [("target_member", "3" as Any), ("target_file_id", "4"),
            ("target_path", fixture.base.path(Array("src/other.rs".utf8), "src/other.rs")),
            ("target_revision", "4"), ("target_digest", String(repeating: "f", count: 64)),
            ("target_bytes", "1"), ("lexical_import_kind", "rust-module")] {
            var bad = inline, changedRow = inlineRow
            changedRow[field] = changed; bad["links"] = [changedRow, fixture.link(2)]
            reject { _ = try decode(bad) }
        }
        var unavailableInline = inline, unavailableRow = inlineRow
        unavailableRow["resolution"] = "unavailable"
        for field in ["target_revision", "target_digest", "target_bytes"] { unavailableRow[field] = NSNull() }
        unavailableInline["links"] = [unavailableRow, fixture.link(2)]
        reject { _ = try decode(unavailableInline) }
        var ambiguous = original, rows = original["links"] as! [[String: Any]]
        for i in rows.indices {
            rows[i]["lexical_import_kind"] = "rust-use"; rows[i]["destination"] = "crate::saved"
            rows[i]["resolution"] = "ambiguous"; rows[i]["resolution_basis"] = "ambiguous-rust-crate-root"
            for field in targetFields { rows[i][field] = NSNull() }
        }
        ambiguous["links"] = rows
        let refusedRoot = try decode(ambiguous).links[0]
        precondition(!refusedRoot.canOpenTarget && refusedRoot.targetMember == nil && refusedRoot.targetPath == nil
            && refusedRoot.resolutionLabel.contains("crate roots")
            && refusedRoot.resolutionLabel.contains("no target was selected"))
        for (language, kind) in [("rust", "rust-module"), ("python", "python-from"), ("javascript", "javascript-import")] {
            var bad = ambiguous, changed = rows
            changed[0]["language"] = language; changed[0]["lexical_import_kind"] = kind
            bad["links"] = changed; reject { _ = try decode(bad) }
        }
        for resolution in ["missing", "external", "unresolved"] {
            var bad = ambiguous, changed = rows
            changed[0]["resolution"] = resolution; bad["links"] = changed
            reject { _ = try decode(bad) }
        }
        var forgedTarget = original, targetRows = original["links"] as! [[String: Any]]
        targetRows[0]["lexical_import_kind"] = "rust-use"
        targetRows[0]["resolution_basis"] = "ambiguous-rust-crate-root"
        forgedTarget["links"] = targetRows; reject { _ = try decode(forgedTarget) }
    }
    private static func pythonAbsoluteWire(_ f: SavedImportFixture, identity: AtlasSavedIdentity) throws {
        let decode: ([String: Any]) throws -> AtlasSavedImports = {
            try AtlasSavedImports.decode(f.base.encode($0), identity: identity, generation: 1,
                direction: .all, member: nil, start: 0, limit: 64)
        }
        let original = f.page(identity.owner, generation: 1)
        for kind in ["python-import", "python-from"] {
            var value = original, rows = original["links"] as! [[String: Any]]
            for i in rows.indices {
                rows[i]["language"] = "python"; rows[i]["lexical_import_kind"] = kind
                rows[i]["destination"] = "pkg.worker"; rows[i]["resolution_basis"] = "python-absolute-module-candidate"
                rows[i]["source_path"] = f.base.path(Array("src/pkg/main.py".utf8), "src/pkg/main.py")
                rows[i]["target_path"] = f.base.path(Array("src/pkg/worker.py".utf8), "src/pkg/worker.py")
            }
            value["links"] = rows
            let page = try decode(value)
            precondition(page.links[0].canOpenTarget && !page.links[1].canOpenTarget)
            precondition(page.links[0].resolutionLabel.contains("Captured Python source-file candidate")
                && page.links[0].resolutionLabel.contains("runtime import binding is not resolved"))
            precondition(page.links[1].resolutionLabel.contains("recorded without source bytes"))
            for (key, wrong) in [("language", "rust"), ("lexical_import_kind", "rust-use"),
                ("destination", ".worker"), ("resolution_basis", "external-specifier")] {
                var bad = value, changed = rows
                changed[0][key] = wrong; bad["links"] = changed; reject { _ = try decode(bad) }
            }
            var forged = value, foreign = rows
            foreign[0]["language"] = "rust"; foreign[0]["lexical_import_kind"] = "rust-use"
            forged["links"] = foreign; reject { _ = try decode(forged) }
            for resolution in ["missing", "ambiguous", "external", "unresolved"] {
                var bad = value, changed = rows
                changed[0]["resolution"] = resolution
                for key in ["target_member", "target_file_id", "target_path", "target_revision", "target_digest", "target_bytes"] {
                    changed[0][key] = NSNull()
                }
                bad["links"] = changed; reject { _ = try decode(bad) }
            }
            var old = value; old["resolver"] = "fcb-closed-catalog-imports-v7"
            reject { _ = try decode(old) }
        }
    }
    private static func javaWire(_ f: SavedImportFixture, identity: AtlasSavedIdentity) throws {
        let decode: ([String: Any]) throws -> AtlasSavedImports = {
            try AtlasSavedImports.decode(f.base.encode($0), identity: identity, generation: 1,
                direction: .all, member: nil, start: 0, limit: 64)
        }
        let original = f.page(identity.owner, generation: 1)
        for (kind, destination, basis) in [
            ("java-import", "example.Tool", "java-source-file-candidate"),
            ("java-import", "example.Tool.Nested", "java-enclosing-type-candidate"),
            ("java-static-import", "example.Tool.VALUE", "java-source-file-candidate"),
            ("java-static-import", "example.Tool.*", "java-source-file-candidate")
        ] {
            var value = original, rows = original["links"] as! [[String: Any]]
            for i in rows.indices {
                rows[i]["language"] = "java"; rows[i]["lexical_import_kind"] = kind
                rows[i]["destination"] = destination; rows[i]["resolution_basis"] = basis
                rows[i]["source_path"] = f.base.path(Array("src/main/java/app/Main.java".utf8), "src/main/java/app/Main.java")
                rows[i]["target_path"] = f.base.path(Array("src/main/java/example/Tool.java".utf8), "src/main/java/example/Tool.java")
            }
            value["links"] = rows
            let page = try decode(value)
            precondition(page.links[0].canOpenTarget && !page.links[1].canOpenTarget)
            precondition(page.links[0].label == (kind == "java-import" ? "Java type import" : "Java static member import"))
            precondition(page.links[0].resolutionLabel.contains("classpath are not resolved"))
            precondition(page.links[1].resolutionLabel.contains("recorded without source bytes"))
            for (key, wrong) in [("language", "csharp"), ("lexical_import_kind", "go-import"),
                ("resolution_basis", "go-module-package-file-candidate"), ("resolution_basis", "external-specifier"),
                ("resolution_basis", "unresolved-java-wildcard"), ("resolution_basis", "ambiguous-catalog-target")] {
                var bad = value, changed = rows
                changed[0][key] = wrong; bad["links"] = changed; reject { _ = try decode(bad) }
            }
            var wrongLanguage = value, changed = rows
            changed[0]["language"] = "rust"; changed[0]["lexical_import_kind"] = "rust-use"
            wrongLanguage["links"] = changed; reject { _ = try decode(wrongLanguage) }
            for (key, old) in [("extractor", "franken-markdown-d6fbd1d5/import-statements-v6"),
                ("resolver", "fcb-closed-catalog-imports-v6"),
                ("extraction_policy", "rust-use-tree-js-literal-loads-python-cpp-go-v6")] {
                var bad = value; bad[key] = old; reject { _ = try decode(bad) }
            }
        }
        for (resolution, basis) in [("unresolved", "unresolved-java-wildcard"),
            ("missing", "no-catalog-target"), ("ambiguous", "ambiguous-catalog-target")] {
            var value = original, rows = original["links"] as! [[String: Any]]
            for i in rows.indices {
                rows[i]["language"] = "java"; rows[i]["lexical_import_kind"] = "java-import"
                rows[i]["destination"] = resolution == "unresolved" ? "example.*" : "example.Tool"
                rows[i]["resolution"] = resolution; rows[i]["resolution_basis"] = basis
                for key in ["target_member", "target_file_id", "target_revision", "target_digest", "target_path", "target_bytes"] { rows[i][key] = NSNull() }
            }
            value["links"] = rows
            let edge = try decode(value).links[0]
            precondition(!edge.canOpenTarget && edge.targetMember == nil)
            if resolution == "unresolved" {
                precondition(edge.resolutionLabel.contains("on-demand import"))
                var staticWildcard = value, changed = rows
                changed[0]["lexical_import_kind"] = "java-static-import"
                staticWildcard["links"] = changed; reject { _ = try decode(staticWildcard) }
            }
            rows[0]["target_member"] = "3"; rows[0]["target_file_id"] = "4"
            rows[0]["target_path"] = f.base.path(Array("src/main/java/example/Tool.java".utf8), "src/main/java/example/Tool.java")
            value["links"] = rows; reject { _ = try decode(value) }
        }
    }

    private static func cargoDependencyWire(_ f: SavedImportFixture, identity: AtlasSavedIdentity) throws {
        let decode: ([String: Any]) throws -> AtlasSavedImports = {
            try AtlasSavedImports.decode(f.base.encode($0), identity: identity, generation: 1,
                direction: .all, member: nil, start: 0, limit: 64)
        }
        for basis in ["rust-path-dependency-file-candidate", "rust-path-dependency-prefix-candidate"] {
            var value = f.page(identity.owner, generation: 1)
            // The verified source, importer and per-use target manifests can
            // require more reads than the former source + go.mod ceiling.
            value["member_read_calls"] = String(3 * AtlasSavedImportWire.maximumMemberReadCalls)
            var rows = value["links"] as! [[String: Any]]
            for i in rows.indices {
                rows[i]["language"] = "rust"; rows[i]["lexical_import_kind"] = "rust-use"
                rows[i]["destination"] = "dep_alias::model::Thing"; rows[i]["resolution_basis"] = basis
                rows[i]["source_path"] = f.base.path(Array("app/src/main.rs".utf8), "app/src/main.rs")
                rows[i]["target_path"] = f.base.path(Array("dep/src/model.rs".utf8), "dep/src/model.rs")
            }
            value["links"] = rows
            let page = try decode(value)
            precondition(page.links[0].canOpenTarget && !page.links[1].canOpenTarget
                && page.links[0].resolutionLabel.contains("Cargo path dependency")
                && page.links[0].resolutionLabel.contains("compiler resolution is not evaluated"))
            for (key, wrong) in [("language", "go"), ("lexical_import_kind", "rust-module"),
                ("resolution", "external"), ("resolution_basis", "rust-dependency-context-unavailable")] {
                var bad = value, changed = rows
                changed[0][key] = wrong; bad["links"] = changed; reject { _ = try decode(bad) }
            }
            var old = value; old["resolver"] = "fcb-closed-catalog-imports-v12"; reject { _ = try decode(old) }
            var excess = value
            excess["member_read_calls"] = String(4 * AtlasSavedImportWire.maximumMemberReadCalls + 1)
            reject { _ = try decode(excess) }
            var unresolved = value, changed = rows
            for i in changed.indices {
                changed[i]["resolution"] = "unresolved"; changed[i]["resolution_basis"] = "rust-dependency-context-unavailable"
                for key in ["target_member", "target_file_id", "target_revision", "target_digest", "target_path", "target_bytes"] {
                    changed[i][key] = NSNull()
                }
            }
            unresolved["links"] = changed
            let edge = try decode(unresolved).links[0]
            precondition(!edge.canOpenTarget && edge.resolutionLabel.contains("Cargo path dependency context"))
            changed[0]["target_member"] = "3"; changed[0]["target_file_id"] = "4"
            changed[0]["target_path"] = f.base.path(Array("dep/src/model.rs".utf8), "dep/src/model.rs")
            unresolved["links"] = changed; reject { _ = try decode(unresolved) }
        }
    }

    private static func cargoWorkspaceMetadataWire(_ f: SavedImportFixture, identity: AtlasSavedIdentity) throws {
        let decode: ([String: Any]) throws -> AtlasSavedImports = {
            try AtlasSavedImports.decode(f.base.encode($0), identity: identity, generation: 1,
                direction: .all, member: nil, start: 0, limit: 64)
        }
        var legacy = f.page(identity.owner, generation: 1)
        // One source, its importing manifest and two target manifests admit
        // four bounded reads. V14 additionally admits one workspace manifest.
        legacy["member_read_calls"] = String(4 * AtlasSavedImportWire.maximumMemberReadCalls)
        let oldPage = try decode(legacy)
        precondition(oldPage.scanned == 1 && oldPage.retained == 2
            && oldPage.readCalls == 4 * AtlasSavedImportWire.maximumMemberReadCalls)
        var excessLegacy = legacy
        excessLegacy["member_read_calls"] = String(4 * AtlasSavedImportWire.maximumMemberReadCalls + 1)
        reject { _ = try decode(excessLegacy) }

        var workspace = excessLegacy
        workspace["resolver"] = "fcb-closed-catalog-imports-v14"
        var rows = workspace["links"] as! [[String: Any]]
        for i in rows.indices {
            rows[i]["language"] = "rust"; rows[i]["lexical_import_kind"] = "rust-use"
            rows[i]["destination"] = "dep_alias::Thing"
            rows[i]["resolution_basis"] = "rust-path-dependency-prefix-candidate"
            rows[i]["source_path"] = f.base.path(Array("crates/app/src/main.rs".utf8), "crates/app/src/main.rs")
            rows[i]["target_path"] = f.base.path(Array("crates/dep/src/lib.rs".utf8), "crates/dep/src/lib.rs")
        }
        workspace["links"] = rows
        let inherited = try decode(workspace)
        precondition(inherited.links[0].canOpenTarget && !inherited.links[1].canOpenTarget
            && inherited.links[0].resolutionLabel.contains("Cargo path dependency"))
        workspace["member_read_calls"] = String(5 * AtlasSavedImportWire.maximumMemberReadCalls)
        let fullAllowance = try decode(workspace)
        precondition(fullAllowance.readCalls == 5 * AtlasSavedImportWire.maximumMemberReadCalls)
        var excess = workspace
        excess["member_read_calls"] = String(5 * AtlasSavedImportWire.maximumMemberReadCalls + 1)
        reject { _ = try decode(excess) }
        var v15 = workspace; v15["resolver"] = "fcb-closed-catalog-imports-v15"
        v15["cpp_angle_include_policy"] = "project-root-and-include-exact-candidates-v1"
        let continuedAllowance = try decode(v15)
        precondition(continuedAllowance.readCalls == fullAllowance.readCalls)
        var v16 = v15; v16["resolver"] = "fcb-closed-catalog-imports-v16"
        let configAllowance = try decode(v16)
        precondition(configAllowance.readCalls == fullAllowance.readCalls)
        var inheritedConfig = v16; inheritedConfig["resolver"] = "fcb-closed-catalog-imports-v17"
        inheritedConfig["member_read_calls"] = String(11 * AtlasSavedImportWire.maximumMemberReadCalls)
        let ancestryAllowance = try decode(inheritedConfig)
        precondition(ancestryAllowance.readCalls == 11 * AtlasSavedImportWire.maximumMemberReadCalls)
        inheritedConfig["member_read_calls"] = String(11 * AtlasSavedImportWire.maximumMemberReadCalls + 1)
        reject { _ = try decode(inheritedConfig) }
        var unknown = workspace; unknown["resolver"] = "fcb-closed-catalog-imports-v23"
        reject { _ = try decode(unknown) }

        // Workspace metadata does not enlarge archive I/O or peak residency.
        var aggregate = workspace
        aggregate["member_bytes_read"] = "33554432"; aggregate["peak_source_bytes"] = "1048576"
        let bounded = try decode(aggregate)
        precondition(bounded.sourceBytes == 33_554_432 && bounded.peakSourceBytes == 1_048_576)
        var excessBytes = aggregate; excessBytes["member_bytes_read"] = "33554433"
        reject { _ = try decode(excessBytes) }
        var excessPeak = aggregate; excessPeak["peak_source_bytes"] = "1048577"
        reject { _ = try decode(excessPeak) }
    }

    private static func goWire(_ f: SavedImportFixture, identity: AtlasSavedIdentity) throws {
        let decode: ([String: Any]) throws -> AtlasSavedImports = {
            try AtlasSavedImports.decode(f.base.encode($0), identity: identity, generation: 1,
                direction: .all, member: nil, start: 0, limit: 64)
        }
        var value = f.page(identity.owner, generation: 1)
        var rows = value["links"] as! [[String: Any]]
        for i in rows.indices {
            rows[i]["language"] = "go"; rows[i]["lexical_import_kind"] = "go-import"
            rows[i]["destination"] = "example.local/project/pkg"
            rows[i]["resolution_basis"] = "go-module-package-file-candidate"
            rows[i]["source_path"] = f.base.path(Array("main.go".utf8), "main.go")
            rows[i]["target_path"] = f.base.path(Array("pkg/a.go".utf8), "pkg/a.go")
        }
        value["links"] = rows
        let page = try decode(value)
        precondition(page.links[0].canOpenTarget && !page.links[1].canOpenTarget
            && page.links[0].label == "Go package import"
            && page.links[0].resolutionLabel.contains("representative Go package file")
            && page.links[1].resolutionLabel.contains("has no captured bytes"))
        var replacement = value, replacementRows = rows
        for i in replacementRows.indices {
            replacementRows[i]["resolution_basis"] = "go-local-replacement-package-candidate"
        }
        replacement["links"] = replacementRows
        replacement["resolver"] = "fcb-closed-catalog-imports-v21"
        replacement["cpp_angle_include_policy"] = "project-root-and-include-exact-candidates-v1"
        let replaced = try decode(replacement).links[0]
        precondition(replaced.canOpenTarget && replaced.resolutionLabel.contains("local go.mod replacement"))
        replacement["resolver"] = "fcb-closed-catalog-imports-v22"
        _ = try decode(replacement)
        replacement["resolver"] = "fcb-closed-catalog-imports-v20"
        reject { _ = try decode(replacement) }
        for (key, wrong) in [("language", "python"), ("lexical_import_kind", "python-from"),
            ("resolution_basis", "python-relative-module-candidate"), ("resolution_basis", "ambiguous-catalog-target")] {
            var bad = value, changed = rows
            changed[0][key] = wrong; bad["links"] = changed; reject { _ = try decode(bad) }
        }
        for (basis, label) in [("go-module-context-unavailable", "go.mod context"),
            ("go-nested-module-boundary", "nested Go module")] {
            var unresolved = value, changed = rows
            for i in changed.indices {
                changed[i]["resolution"] = "unresolved"; changed[i]["resolution_basis"] = basis
                for key in ["target_member", "target_file_id", "target_revision", "target_digest", "target_path", "target_bytes"] {
                    changed[i][key] = NSNull()
                }
            }
            unresolved["links"] = changed
            let edge = try decode(unresolved).links[0]
            precondition(!edge.canOpenTarget && edge.resolutionLabel.contains(label))
            changed[0]["target_member"] = "3"; changed[0]["target_file_id"] = "4"
            changed[0]["target_path"] = f.base.path(Array("pkg/a.go".utf8), "pkg/a.go")
            unresolved["links"] = changed; reject { _ = try decode(unresolved) }
        }
    }

    private static func cppWire(_ f: SavedImportFixture, identity: AtlasSavedIdentity) throws {
        let decode: ([String: Any]) throws -> AtlasSavedImports = {
            try AtlasSavedImports.decode(f.base.encode($0), identity: identity, generation: 1,
                direction: .all, member: nil, start: 0, limit: 64)
        }
        var value = f.page(identity.owner, generation: 1)
        var rows = value["links"] as! [[String: Any]]
        for i in rows.indices {
            rows[i]["language"] = "cpp"; rows[i]["lexical_import_kind"] = "cpp-quoted-include"
            rows[i]["destination"] = "detail/value.h"
            rows[i]["resolution_basis"] = "cpp-source-relative-include-candidate"
            rows[i]["source_path"] = f.base.path(Array("src/main.cpp".utf8), "src/main.cpp")
            rows[i]["target_path"] = f.base.path(Array("src/detail/value.h".utf8), "src/detail/value.h")
        }
        value["links"] = rows
        let accepted = try decode(value)
        precondition(accepted.links[0].canOpenTarget && !accepted.links[1].canOpenTarget
            && accepted.links[0].language == "cpp" && accepted.links[0].label == "Quoted C/C++ include")
        for (key, wrong) in [("language", "python"), ("lexical_import_kind", "cpp-angle-include"),
            ("lexical_import_kind", "cpp-computed-include"), ("resolution_basis", "unique-relative-module-candidate"),
            ("resolution_basis", "python-relative-module-candidate"), ("resolution_basis", "ambiguous-catalog-target")] {
            var bad = value, changed = rows
            changed[0][key] = wrong; bad["links"] = changed; reject { _ = try decode(bad) }
        }
        var compiler = value; compiler["compiler_resolved"] = true; reject { _ = try decode(compiler) }
        var oldPolicy = value; oldPolicy["resolver"] = "fcb-closed-catalog-imports-v3"
        reject { _ = try decode(oldPolicy) }
        for (kind, destination, resolution, basis, label) in [
            ("cpp-angle-include", "vector", "external", "external-specifier", "Angle C/C++ include"),
            ("cpp-computed-include", "HEADER_NAME", "unresolved", "unresolved-cpp-include", "Unresolved computed C/C++ include"),
            ("cpp-quoted-include", "missing.h", "missing", "no-catalog-target", "Quoted C/C++ include"),
            ("cpp-angle-include", "broken\\header", "unresolved", "unsupported-specifier", "Angle C/C++ include")
        ] {
            var other = value, changed = rows
            for i in changed.indices {
                changed[i]["lexical_import_kind"] = kind; changed[i]["destination"] = destination
                changed[i]["resolution"] = resolution; changed[i]["resolution_basis"] = basis
                for key in ["target_member", "target_file_id", "target_revision", "target_digest", "target_path", "target_bytes"] {
                    changed[i][key] = NSNull()
                }
            }
            other["links"] = changed
            let edge = try decode(other).links[0]
            precondition(!edge.canOpenTarget && edge.targetMember == nil && edge.label == label)
            changed[0]["target_member"] = "3"; changed[0]["target_file_id"] = "4"
            changed[0]["target_path"] = f.base.path(Array("src/detail/value.h".utf8), "src/detail/value.h")
            other["links"] = changed; reject { _ = try decode(other) }
        }
        var partial = value
        partial["source_members"] = "2"; partial["unsupported_source_members"] = "1"
        partial["imports_complete"] = false
        let page = try decode(partial)
        precondition(!page.complete && page.unsupported == 1 && page.links[0].canOpenTarget)
        partial["imports_complete"] = true; reject { _ = try decode(partial) }
    }

    private static func cppProjectIncludeWire(_ f: SavedImportFixture, identity: AtlasSavedIdentity) throws {
        let policy = "project-root-and-include-exact-candidates-v1"
        let decode: ([String: Any]) throws -> AtlasSavedImports = {
            try AtlasSavedImports.decode(f.base.encode($0), identity: identity, generation: 1,
                direction: .all, member: nil, start: 0, limit: 64)
        }
        let targetFields = ["target_member", "target_file_id", "target_path", "target_revision", "target_digest", "target_bytes"]
        func vector(_ destination: String = "project/widget.hpp", prefix: String = "include/") -> [String: Any] {
            var value = f.page(identity.owner, generation: 1), row = f.link(1)
            row["language"] = "cpp"; row["lexical_import_kind"] = "cpp-angle-include"
            row["destination"] = destination; row["resolution_basis"] = "cpp-project-include-candidate"
            row["source_path"] = f.base.path(Array("src/main.cpp".utf8), "src/main.cpp")
            row["target_path"] = f.base.path(Array((prefix + destination).utf8), prefix + destination)
            value["resolver"] = "fcb-closed-catalog-imports-v15"; value["cpp_angle_include_policy"] = policy
            value["links"] = [row]; value["next_offset"] = NSNull()
            for key in ["links_seen", "retained_links", "matching_links"] { value[key] = "1" }
            return value
        }
        for destination in ["project/header", "project/Value.HPP", "value.h", "value.HH", "value.hpp", "value.hxx",
            "value.h++", "value.inl", "value.inc", "value.ipp", "value.tpp"] {
            for prefix in ["", "include/"] {
                let link = try decode(vector(destination, prefix: prefix)).links[0]
                precondition(link.canOpenTarget && link.targetPath?.bytes == Array((prefix + destination).utf8))
                precondition(link.label == "Angle C/C++ include"
                    && link.resolutionLabel.contains("compiler search paths are not resolved"))
                precondition(link.sourceMember == f.sourceOrdinal && link.sourceOccurrence == 1
                    && link.evidence.start == f.evidenceStart && link.evidence.end == f.evidenceEnd)
            }
        }
        let valid = vector(), row = (valid["links"] as! [[String: Any]])[0]
        var unavailable = valid, unavailableRow = row
        unavailableRow["resolution"] = "unavailable"
        for key in ["target_revision", "target_digest", "target_bytes"] { unavailableRow[key] = NSNull() }
        unavailable["links"] = [unavailableRow]
        let withheld = try decode(unavailable).links[0]
        precondition(!withheld.canOpenTarget && withheld.targetMember == 3 && withheld.targetFile == 4
            && withheld.targetPath?.bytes == Array("include/project/widget.hpp".utf8))
        for (resolution, basis, destination) in [("ambiguous", "ambiguous-catalog-target", "project/widget.hpp"),
            ("external", "external-specifier", "vector"), ("external", "external-specifier", "absent/header.h"),
            ("unresolved", "unsupported-specifier", "../escape.h")] {
            var value = valid, changed = row
            changed["resolution"] = resolution; changed["resolution_basis"] = basis; changed["destination"] = destination
            for key in targetFields { changed[key] = NSNull() }
            value["links"] = [changed]
            let link = try decode(value).links[0]
            precondition(!link.canOpenTarget && link.targetMember == nil && link.label == "Angle C/C++ include")
            if resolution == "ambiguous" {
                for version in ["v13", "v14"] {
                    var old = value; old["resolver"] = "fcb-closed-catalog-imports-" + version
                    old.removeValue(forKey: "cpp_angle_include_policy"); reject { _ = try decode(old) }
                }
            }
            changed["target_member"] = "3"; changed["target_file_id"] = "4"
            changed["target_path"] = f.base.path(Array("include/project/widget.hpp".utf8), "include/project/widget.hpp")
            value["links"] = [changed]; reject { _ = try decode(value) }
        }
        for (field, wrong) in [("language", "rust"), ("lexical_import_kind", "cpp-quoted-include"),
            ("lexical_import_kind", "cpp-computed-include"), ("resolution_basis", "cpp-source-relative-include-candidate")] {
            var bad = valid, changed = row; changed[field] = wrong; bad["links"] = [changed]; reject { _ = try decode(bad) }
        }
        for resolution in ["external", "missing", "ambiguous", "unresolved"] {
            var bad = valid, changed = row; changed["resolution"] = resolution
            for key in targetFields { changed[key] = NSNull() }
            bad["links"] = [changed]; reject { _ = try decode(bad) }
        }
        for destination in ["vector", "value.cpp", "", "/absolute.h", "./value.h", "../value.h", "a//b.h", "a/../b.h",
            "a/", "C:value.h", "a\\value.h", "a\"value.h", "a<value.h", "a>value.h", "a\nvalue.h", "a\u{0085}value.h"] {
            reject { _ = try decode(vector(destination, prefix: "")) }
        }
        for target in ["src/project/widget.hpp", "include/project/WIDGET.hpp", "elsewhere/widget.hpp"] {
            var bad = valid, changed = row
            changed["target_path"] = f.base.path(Array(target.utf8), "include/project/widget.hpp")
            bad["links"] = [changed]; reject { _ = try decode(bad) }
        }
        var v16 = valid; v16["resolver"] = "fcb-closed-catalog-imports-v16"
        let continuedHeader = try decode(v16).links[0]
        precondition(continuedHeader.canOpenTarget && continuedHeader.resolutionBasis == "cpp-project-include-candidate")
        for version in ["v13", "v14", "v17"] {
            var bad = valid; bad["resolver"] = "fcb-closed-catalog-imports-" + version
            reject { _ = try decode(bad) }
            bad.removeValue(forKey: "cpp_angle_include_policy"); reject { _ = try decode(bad) }
        }
        for key in ["compiler_resolved", "semantic_complete"] {
            var bad = valid; bad[key] = true; reject { _ = try decode(bad) }
        }
        for wrong in ["compiler-search-paths", NSNull()] as [Any] {
            var bad = valid; bad["cpp_angle_include_policy"] = wrong; reject { _ = try decode(bad) }
        }
        var missing = valid; missing.removeValue(forKey: "cpp_angle_include_policy"); reject { _ = try decode(missing) }
        // Reader receipts carry the same contract around a repeated row.
        var repeated = valid; repeated.removeValue(forKey: "links"); repeated["relationship"] = row
        try AtlasSavedImportWire.validateContract(Data(f.base.encode(repeated).utf8))
        for version in ["v13", "v14"] {
            var old = repeated; old["resolver"] = "fcb-closed-catalog-imports-" + version
            old.removeValue(forKey: "cpp_angle_include_policy")
            reject { try AtlasSavedImportWire.validateContract(Data(f.base.encode(old).utf8)) }
        }
    }


    private static func javascriptLoadWire(_ f: SavedImportFixture, identity: AtlasSavedIdentity) throws {
        let decode: ([String: Any]) throws -> AtlasSavedImports = {
            try AtlasSavedImports.decode(f.base.encode($0), identity: identity, generation: 1,
                direction: .all, member: nil, start: 0, limit: 64)
        }
        let original = f.page(identity.owner, generation: 1)
        for (kind, label) in [
            ("javascript-require", "Bare require() candidate (binding not resolved)"),
            ("javascript-dynamic-import", "Literal import() expression")
        ] {
            var value = original, rows = original["links"] as! [[String: Any]]
            for i in rows.indices {
                rows[i]["language"] = "typescript"; rows[i]["lexical_import_kind"] = kind
                rows[i]["destination"] = "./child"; rows[i]["resolution_basis"] = "unique-relative-module-candidate"
                rows[i]["source_path"] = f.base.path(Array("src/main.cts".utf8), "src/main.cts")
                rows[i]["target_path"] = f.base.path(Array("src/child.cjs".utf8), "src/child.cjs")
            }
            value["links"] = rows
            let page = try decode(value)
            precondition(page.links[0].canOpenTarget && !page.links[1].canOpenTarget)
            precondition(page.links[0].kind == kind && page.links[0].label == label)
            for (key, wrong) in [("language", "rust"), ("language", "python"),
                ("resolution_basis", "rust-module-file-candidate"),
                ("resolution_basis", "python-relative-module-candidate"),
                ("resolution_basis", "cpp-source-relative-include-candidate")] {
                var bad = value, changed = rows
                changed[0][key] = wrong; bad["links"] = changed; reject { _ = try decode(bad) }
            }
            for (key, old) in [("extractor", "franken-markdown-d6fbd1d5/import-statements-v4"),
                ("resolver", "fcb-closed-catalog-imports-v4"),
                ("extraction_policy", "rust-use-tree-js-python-and-cpp-literal-include-v4")] {
                var bad = value; bad[key] = old; reject { _ = try decode(bad) }
            }
            for i in rows.indices {
                rows[i]["resolution"] = "external"; rows[i]["resolution_basis"] = "external-specifier"
                rows[i]["destination"] = "package"
                for key in ["target_member", "target_file_id", "target_revision", "target_digest", "target_path", "target_bytes"] {
                    rows[i][key] = NSNull()
                }
            }
            value["links"] = rows
            let external = try decode(value).links[0]
            precondition(!external.canOpenTarget && external.kind == kind)
        }
    }

    private static func typescriptSourceWire(_ f: SavedImportFixture, identity: AtlasSavedIdentity) throws {
        let decode: ([String: Any]) throws -> AtlasSavedImports = {
            try AtlasSavedImports.decode(f.base.encode($0), identity: identity, generation: 1,
                direction: .all, member: nil, start: 0, limit: 64)
        }
        for language in ["typescript", "tsx"] {
            var value = f.page(identity.owner, generation: 1)
            var rows = value["links"] as! [[String: Any]]
            for i in rows.indices {
                rows[i]["language"] = language; rows[i]["lexical_import_kind"] = "javascript-import"
                rows[i]["destination"] = "./child.js"
                rows[i]["resolution_basis"] = "typescript-source-extension-candidate"
                rows[i]["source_path"] = f.base.path(Array("src/main.ts".utf8), "src/main.ts")
                rows[i]["target_path"] = f.base.path(Array("src/child.ts".utf8), "src/child.ts")
            }
            value["links"] = rows
            let page = try decode(value)
            precondition(page.links[0].canOpenTarget && !page.links[1].canOpenTarget)
            precondition(page.links[0].resolutionBasis == "typescript-source-extension-candidate")
            for (key, wrong) in [("language", "javascript"), ("language", "jsx"), ("language", "rust"),
                ("lexical_import_kind", "rust-module"), ("resolution", "missing"), ("resolution", "ambiguous")] {
                var bad = value, changed = rows
                changed[0][key] = wrong; bad["links"] = changed; reject { _ = try decode(bad) }
            }
            var old = value; old["resolver"] = "fcb-closed-catalog-imports-v8"
            reject { _ = try decode(old) }
        }
    }

    /// The native layer consumes bounded Rust receipts without resolving aliases.
    private static func typescriptConfigWire(_ f: SavedImportFixture, identity: AtlasSavedIdentity) throws {
        let decode: ([String: Any]) throws -> AtlasSavedImports = {
            try AtlasSavedImports.decode(f.base.encode($0), identity: identity, generation: 1,
                direction: .all, member: nil, start: 0, limit: 64)
        }
        let targetFields = ["target_member", "target_file_id", "target_path", "target_revision", "target_digest", "target_bytes"]
        let localBases = ["typescript-config-path-candidate", "typescript-base-url-candidate"]
        func vector(_ basis: String = "typescript-config-path-candidate",
            language: String = "typescript", kind: String = "javascript-import",
            destination: String = "@app/widget") -> [String: Any] {
            var value = f.page(identity.owner, generation: 1), row = f.link(1)
            row["language"] = language; row["lexical_import_kind"] = kind
            row["destination"] = destination; row["resolution_basis"] = basis
            let source = language == "tsx" ? "app/main.tsx" : "app/main.ts"
            row["source_path"] = f.base.path(Array(source.utf8), source)
            row["target_path"] = f.base.path(Array("shared/widget.ts".utf8), "shared/widget.ts")
            value["resolver"] = "fcb-closed-catalog-imports-v17"
            value["cpp_angle_include_policy"] = "project-root-and-include-exact-candidates-v1"
            value["links"] = [row]; value["next_offset"] = NSNull()
            for key in ["links_seen", "retained_links", "matching_links"] { value[key] = "1" }
            return value
        }
        let reference = try decode(f.page(identity.owner, generation: 1)).links[0]
        for basis in localBases {
            for language in ["typescript", "tsx"] {
                for kind in ["javascript-import", "javascript-export", "javascript-require", "javascript-dynamic-import"] {
                    let link = try decode(vector(basis, language: language, kind: kind)).links[0]
                    precondition(link.canOpenTarget && link.language == language && link.kind == kind
                        && link.targetPath?.bytes == Array("shared/widget.ts".utf8))
                    precondition(link.sourceMember == reference.sourceMember && link.sourceFile == reference.sourceFile
                        && link.sourceRevision == reference.sourceRevision && link.sourceDigest == reference.sourceDigest
                        && link.sourceBytes == reference.sourceBytes && link.sourceOccurrence == reference.sourceOccurrence
                        && link.evidence == reference.evidence && link.specifier == reference.specifier)
                    precondition(link.resolutionLabel.contains(basis == localBases[0] ? "captured tsconfig paths" : "explicit legacy baseUrl")
                        && link.resolutionLabel.contains("compiler binding is not resolved"))
                }
            }
            var unavailable = vector(basis), row = (unavailable["links"] as! [[String: Any]])[0]
            row["resolution"] = "unavailable"
            for key in ["target_revision", "target_digest", "target_bytes"] { row[key] = NSNull() }
            unavailable["links"] = [row]
            let retained = try decode(unavailable).links[0]
            precondition(!retained.canOpenTarget && retained.targetMember == 3 && retained.targetFile == 4
                && retained.targetPath?.bytes == Array("shared/widget.ts".utf8)
                && retained.resolutionLabel.contains("without source bytes"))
            for resolution in ["missing", "ambiguous", "external", "unresolved"] {
                var value = vector(basis), row = (value["links"] as! [[String: Any]])[0]
                row["resolution"] = resolution
                for key in targetFields { row[key] = NSNull() }
                value["links"] = [row]; reject { _ = try decode(value) }
            }
        }
        let valid = vector()
        for (resolution, basis) in [("unresolved", "typescript-config-context-unavailable"),
            ("ambiguous", "typescript-config-pattern-ambiguous"), ("ambiguous", "ambiguous-catalog-target"),
            ("missing", "no-catalog-target"), ("external", "external-specifier")] {
            var value = valid, row = (valid["links"] as! [[String: Any]])[0]
            row["resolution"] = resolution; row["resolution_basis"] = basis
            for key in targetFields { row[key] = NSNull() }
            value["links"] = [row]
            let retained = try decode(value).links[0]
            precondition(!retained.canOpenTarget && retained.targetMember == nil
                && retained.evidence == reference.evidence && retained.specifier == reference.specifier)
            if basis == "typescript-config-context-unavailable" { precondition(retained.resolutionLabel.contains("context is unavailable")) }
            if basis == "typescript-config-pattern-ambiguous" { precondition(retained.resolutionLabel.contains("alias patterns")) }
            row["target_member"] = "3"; row["target_file_id"] = "4"
            row["target_path"] = f.base.path(Array("shared/widget.ts".utf8), "shared/widget.ts")
            value["links"] = [row]; reject { _ = try decode(value) }
        }
        for basis in AtlasSavedImportWire.typeScriptConfigBases {
            var value = vector(basis), row = (value["links"] as! [[String: Any]])[0]
            if !localBases.contains(basis) {
                row["resolution"] = basis == "typescript-config-pattern-ambiguous" ? "ambiguous" : "unresolved"
                for key in targetFields { row[key] = NSNull() }
                value["links"] = [row]
            }
            _ = try decode(value)
            for language in ["javascript", "jsx", "rust"] {
                var bad = value, changed = row; changed["language"] = language
                bad["links"] = [changed]; reject { _ = try decode(bad) }
            }
            for destination in ["./widget", "../widget", "/widget", "a//b", "a/../b", "a/",
                "node:fs", "a*b", "a?b", "a#b", "a%b", "a\\b", "a\nb", "a\u{0085}b"] {
                var bad = value, changed = row; changed["destination"] = destination
                bad["links"] = [changed]; reject { _ = try decode(bad) }
            }
            var repeated = value; repeated.removeValue(forKey: "links"); repeated["relationship"] = row
            try AtlasSavedImportWire.validateContract(Data(f.base.encode(repeated).utf8))
            var previous = value, previousReader = repeated
            previous["resolver"] = "fcb-closed-catalog-imports-v16"
            previousReader["resolver"] = "fcb-closed-catalog-imports-v16"
            _ = try decode(previous)
            try AtlasSavedImportWire.validateContract(Data(f.base.encode(previousReader).utf8))
            for version in ["v13", "v14", "v15", "v23"] {
                var old = value, oldReader = repeated
                old["resolver"] = "fcb-closed-catalog-imports-" + version
                oldReader["resolver"] = "fcb-closed-catalog-imports-" + version
                if ["v13", "v14"].contains(version) {
                    old.removeValue(forKey: "cpp_angle_include_policy")
                    oldReader.removeValue(forKey: "cpp_angle_include_policy")
                }
                reject { _ = try decode(old) }
                reject { try AtlasSavedImportWire.validateContract(Data(f.base.encode(oldReader).utf8)) }
            }
        }
        for key in ["compiler_resolved", "semantic_complete"] {
            var bad = valid; bad[key] = true; reject { _ = try decode(bad) }
        }
        var missingPolicy = valid; missingPolicy.removeValue(forKey: "cpp_angle_include_policy")
        reject { _ = try decode(missingPolicy) }
    }

    private static func rustPathModuleWire(_ f: SavedImportFixture, identity: AtlasSavedIdentity) throws {
        let decode: ([String: Any]) throws -> AtlasSavedImports = {
            try AtlasSavedImports.decode(f.base.encode($0), identity: identity, generation: 1,
                direction: .all, member: nil, start: 0, limit: 64)
        }
        var value = f.page(identity.owner, generation: 1)
        let destination = "platform/custom.rs", prefix = "#[path = \""
        let declaration = prefix + destination + "\"]\npub mod child;"
        var rows = value["links"] as! [[String: Any]]
        for i in rows.indices {
            rows[i]["language"] = "rust"; rows[i]["lexical_import_kind"] = "rust-path-module"
            rows[i]["destination"] = destination; rows[i]["resolution_basis"] = "rust-path-attribute-candidate"
            rows[i]["source_path"] = f.base.path(Array("src/lib.rs".utf8), "src/lib.rs")
            rows[i]["target_path"] = f.base.path(Array("src/platform/custom.rs".utf8), "src/platform/custom.rs")
            rows[i]["evidence_range"] = ["start": "0", "end": String(declaration.utf8.count)]
            rows[i]["specifier_range"] = ["start": String(prefix.utf8.count),
                "end": String(prefix.utf8.count + destination.utf8.count)]
        }
        value["links"] = rows
        let page = try decode(value), link = page.links[0], unavailable = page.links[1]
        precondition(link.canOpenTarget && !unavailable.canOpenTarget
            && link.kind == "rust-path-module" && link.language == "rust"
            && link.label == "Rust path module declaration"
            && link.resolutionBasis == "rust-path-attribute-candidate"
            && link.destination == destination && link.targetPath?.bytes == Array("src/platform/custom.rs".utf8)
            && link.evidence.start == 0 && link.evidence.end == UInt64(declaration.utf8.count)
            && link.specifier.start == UInt64(prefix.utf8.count)
            && link.specifier.end == UInt64(prefix.utf8.count + destination.utf8.count)
            && unavailable.targetMember == 4 && unavailable.targetDigest == nil,
            "Saved path modules retain exact attribute/declaration ranges and unavailable target identity")

        for (kind, label) in [("rust-include", "Rust include! file candidate"),
            ("rust-include-str", "Rust include_str! text candidate"), ("rust-include-bytes", "Rust include_bytes! data candidate")] {
            var includes = value, includedRows = rows
            for i in includedRows.indices {
                includedRows[i]["lexical_import_kind"] = kind
                includedRows[i]["resolution_basis"] = "rust-include-file-candidate"
            }
            includes["links"] = includedRows
            let included = try decode(includes).links[0]
            precondition(included.canOpenTarget && included.label == label)
            includedRows[0]["resolution_basis"] = "rust-path-attribute-candidate"
            includes["links"] = includedRows
            reject { _ = try decode(includes) }
            includedRows[0]["lexical_import_kind"] = "rust-module"
            includedRows[0]["resolution_basis"] = "rust-include-file-candidate"
            includes["links"] = includedRows
            reject { _ = try decode(includes) }
        }
        for (language, kind) in [("rust", "rust-module"), ("rust", "rust-use"),
            ("python", "python-from"), ("javascript", "javascript-import"), ("typescript", "rust-path-module")] {
            var bad = value, changed = rows
            changed[0]["language"] = language; changed[0]["lexical_import_kind"] = kind
            bad["links"] = changed; reject { _ = try decode(bad) }
        }
        for basis in ["rust-module-file-candidate", "rust-use-module-file-candidate",
            "exact-relative-path", "unique-relative-module-candidate"] {
            var bad = value, changed = rows
            changed[0]["resolution_basis"] = basis; bad["links"] = changed
            reject { _ = try decode(bad) }
        }
        for resolution in ["missing", "ambiguous", "external", "unresolved"] {
            var bad = value, changed = rows
            changed[0]["resolution"] = resolution
            for key in ["target_member", "target_file_id", "target_path", "target_revision", "target_digest", "target_bytes"] {
                changed[0][key] = NSNull()
            }
            bad["links"] = changed; reject { _ = try decode(bad) }
        }
        for (key, old) in [("extractor", "franken-markdown-d6fbd1d5/import-statements-v7"),
            ("extraction_policy", "rust-use-tree-js-literal-loads-python-cpp-go-java-v7"),
            ("resolver", "fcb-closed-catalog-imports-v9")] {
            var bad = value; bad[key] = old; reject { _ = try decode(bad) }
        }
    }

    @MainActor private static func largeSourceReaders() async throws {
        precondition(AtlasSavedImportWire.maximumMemberBytes == 1_048_576)
        for encoding in ["utf8", "utf16le", "utf16be"] {
            let fixture = SavedImportFixture(largeEncoding: encoding)
            let browser = AtlasSavedRepositoryModel(transport: fixture.transport)
            browser.open(path: "/saved/repository.fcbs", accessLease: nil)
            await wait("large import archive") { !browser.busy }
            let identity = browser.info!.identity
            func decode(_ value: [String: Any]) throws -> AtlasSavedImports {
                try AtlasSavedImports.decode(fixture.base.encode(value), identity: identity, generation: 1,
                    direction: .all, member: nil, start: 0, limit: 64)
            }
            let wire = fixture.page(identity.owner, generation: 1)
            let admitted = try decode(wire)
            precondition(admitted.links[0].sourceBytes == 1_048_576
                && admitted.links[0].evidence.end == fixture.evidenceEnd)
            var oldLimit = wire; oldLimit["max_member_source_bytes"] = "131072"
            reject { _ = try decode(oldLimit) }
            // The same ceiling bounds the simultaneously held source and Go
            // module payload, even when the aggregate read budget has room.
            var excessPeak = wire
            excessPeak["member_bytes_read"] = "1114112"; excessPeak["peak_source_bytes"] = "1048577"
            reject { _ = try decode(excessPeak) }
            for (field, wrong) in [
                ("source_bytes", "1048577" as Any),
                ("evidence_range", ["start": String(fixture.evidenceStart), "end": "1048577"])
            ] {
                var invalid = wire, rows = wire["links"] as! [[String: Any]]
                rows[0][field] = wrong; invalid["links"] = rows
                reject { _ = try decode(invalid) }
            }
            browser.prepareImports(); await wait("large import build") { !browser.busy }
            let page = browser.imports!, link = page.links[0]
            let source = try await browser.openImport(link, from: page, side: .evidence,
                readerTransport: fixture.base.readerTransport())
            let target = try await browser.openImport(link, from: page, side: .target,
                readerTransport: fixture.base.readerTransport())
            let shown = source.reader.page!, bytes = fixture.source.bytes!
            let unit: UInt64 = encoding == "utf8" ? 1 : 2
            precondition(source.member.observedBytes == 1_048_576
                && shown.identity.encoding == encoding && shown.start == fixture.evidenceStart - 128
                && shown.text.contains("// 😀\r\nmod saved;\n") && !shown.hasReplacements
                && !source.reader.canRefresh)
            let selectedHex = String(shown.originalHex.dropFirst(Int((fixture.evidenceStart - shown.start) * 2))
                .prefix(Int((fixture.evidenceEnd - fixture.evidenceStart) * 2)))
            precondition(selectedHex == fixture.base.hex(bytes[Int(fixture.evidenceStart)..<Int(fixture.evidenceEnd)]),
                "Late import statement copy bytes must come from the retained original encoding")
            precondition(target.member.id == 3 && target.reader.page?.identity.encoding == "utf16be")
            browser.closeArchive()
            precondition(source.reader.canPin && target.reader.canPin)
            let last = fixture.evidenceStart + 69 * 11 * unit
            source.reader.offsetInput = String(last); source.reader.goToByte()
            await wait("large retained import navigation") { !source.reader.busy }
            precondition(source.reader.page?.start == last && source.reader.page?.text == "mod saved;\n"
                && source.reader.page?.originalHex == fixture.base.hex(bytes[Int(last)...])
                && !fixture.base.calls.contains("LIVE-OPEN")
                && fixture.calls.filter { $0.hasPrefix("prepare:") }.count == 1,
                "Archive closure must not recapture or discard the independently retained large source")
            source.reader.close(); target.reader.close(); browser.close()
        }
    }

    private static func graphWire(_ f: SavedImportFixture, identity: AtlasSavedIdentity) throws {
        let decode: ([String: Any]) throws -> AtlasSavedImports = {
            try AtlasSavedImports.decode(f.base.encode($0), identity: identity, generation: 1,
                direction: .dependencies, member: f.sourceOrdinal, start: 0, limit: 64)
        }
        let value = f.page(identity.owner, generation: 1, direction: .dependencies, member: f.sourceOrdinal)
        let accepted = try decode(value)
        precondition(accepted.graph?.edges == 1 && accepted.graph?.omitted == 1 && accepted.graph?.reachable == 1)
        precondition(accepted.links.count == 1 && accepted.links[0].graphDepth == 0 && accepted.links[0].canOpenTarget)
        let incoming = try AtlasSavedImports.decode(f.base.encode(f.page(identity.owner, generation: 1,
            direction: .dependents, member: 3)), identity: identity, generation: 1,
            direction: .dependents, member: 3, start: 0, limit: 64)
        precondition(incoming.links.first?.graphDepth == 1 && incoming.graph?.reachable == 1)
        let cycle = try AtlasSavedImports.decode(f.base.encode(f.page(identity.owner, generation: 1,
            direction: .cycle, member: f.sourceOrdinal)), identity: identity, generation: 1,
            direction: .cycle, member: f.sourceOrdinal, start: 0, limit: 64)
        precondition(cycle.links.isEmpty && cycle.graph?.hasCycle == false)
        for key in ["graph_projection", "graph_nodes", "graph_edges", "graph_omitted_links", "graph_reachable_files", "graph_has_cycle"] {
            var bad = value; bad.removeValue(forKey: key); reject { _ = try decode(bad) }
        }
        for (key, invalid) in [("graph_projection", "compiler-dependencies"), ("graph_nodes", "0"),
            ("graph_nodes", "8194"), ("graph_edges", "4097"), ("graph_omitted_links", "3"), ("graph_reachable_files", "2")] {
            var bad = value; bad[key] = invalid; reject { _ = try decode(bad) }
        }
        for invalid in [NSNull() as Any, "1", "2"] {
            var bad = value, row = f.link(1); row["graph_depth"] = invalid; bad["links"] = [row]
            reject { _ = try decode(bad) }
        }
        var unavailable = value, row = f.link(2); row["graph_depth"] = "0"; unavailable["links"] = [row]
        reject { _ = try decode(unavailable) }
        var noReachable = value; noReachable["graph_reachable_files"] = "0"
        reject { _ = try decode(noReachable) }
        var emptyCycle = value; emptyCycle["graph_has_cycle"] = true; emptyCycle["graph_reachable_files"] = "0"
        emptyCycle["matching_links"] = "0"; emptyCycle["links"] = [[String: Any]](); emptyCycle["next_offset"] = NSNull()
        reject { _ = try decode(emptyCycle) }
        var changed = value; changed["graph_omitted_links"] = "0"
        let changedPage = try decode(changed)
        precondition(!accepted.matchesInventory(changedPage), "graph coverage belongs to page identity")
        for (key, invalid) in [("graph_has_cycle", true as Any), ("graph_reachable_files", "1" as Any)] {
            var bad = f.page(identity.owner, generation: 1, direction: .cycle, member: f.sourceOrdinal)
            bad[key] = invalid
            reject { _ = try AtlasSavedImports.decode(f.base.encode(bad), identity: identity, generation: 1,
                direction: .cycle, member: f.sourceOrdinal, start: 0, limit: 64) }
        }
        var direct = f.page(identity.owner, generation: 1); direct["graph_projection"] = "captured-import-candidates-v1"
        reject { _ = try AtlasSavedImports.decode(f.base.encode(direct), identity: identity, generation: 1,
            direction: .all, member: nil, start: 0, limit: 64) }
    }


    private static func shortestPathWire(_ fixture: SavedImportPathFixture, identity: AtlasSavedIdentity,
        members: [AtlasSavedMember]) throws {
        let parentWire = fixture.page(identity.owner, generation: 1, direction: .dependencies, member: 1)
        func inventory() throws -> AtlasSavedImports {
            try AtlasSavedImports.decode(fixture.base.encode(parentWire), identity: identity, generation: 1,
                direction: .dependencies, member: 1, start: 0, limit: 64)
        }
        let parent = try inventory(), source = try AtlasSavedImportPathFile(members[1])
        let target = try AtlasSavedImportPathFile(members[3])
        func decode(_ value: [String: Any], start: UInt64 = 0) throws -> AtlasSavedImportPath {
            try AtlasSavedImportPath.decode(fixture.base.encode(value), parent: parent, source: source, target: target, start: start)
        }
        let wire = fixture.path(identity.owner, generation: 1, source: 1, target: 3)
        let route = try decode(wire)
        precondition(route.found && route.hops == 3 && route.nodes == 4 && route.edges == 3 && route.omitted == 1)
        precondition(route.links.map(\.id) == [2, 1, 5], "Route rows preserve hop order, including decreasing original IDs")
        precondition(!route.links.contains(where: { $0.id == 3 }), "The first retained parallel occurrence is the witness")
        precondition(route.source.path.bytes == fixture.base.rawPath && route.target.member == 3)
        precondition(route.summary.contains("compiler dependencies are not established"))
        precondition(route.links.allSatisfy { $0.graphDepth == nil && $0.canOpenTarget })
        let first = try decode(fixture.path(identity.owner, generation: 1, source: 1, target: 3, short: true))
        let second = try decode(fixture.path(identity.owner, generation: 1, source: 1, target: 3, start: 1, short: true), start: 1)
        let last = try decode(fixture.path(identity.owner, generation: 1, source: 1, target: 3, start: 2, short: true), start: 2)
        try first.validateContinuation(second); try second.validateContinuation(last)
        precondition(first.next == 1 && second.next == 2 && last.next == nil && route.matchesRoute(last))
        let end = try decode(fixture.path(identity.owner, generation: 1, source: 1, target: 3, start: 3), start: 3)
        precondition(end.links.isEmpty && end.hops == 3 && end.next == nil)
        let replacementParent = try inventory()
        let replaced = try AtlasSavedImportPath.decode(fixture.base.encode(wire), parent: replacementParent,
            source: source, target: target)
        precondition(!route.matchesRoute(replaced), "A new accepted ordinary page owns a separate route identity")

        for key in ["path_policy", "path_source_member", "path_target_member", "path_source_file_id",
            "path_target_file_id", "path_source_path", "path_target_path", "path_found", "path_hops",
            "graph_nodes", "graph_edges", "graph_omitted_links"] {
            var bad = wire; bad.removeValue(forKey: key); reject { _ = try decode(bad) }
        }
        for (key, value) in [
            ("command", "imports" as Any), ("import_generation", "2"), ("path_policy", "arbitrary-dfs"),
            ("path_source_member", "0"), ("path_target_member", "2"), ("path_source_file_id", "1"),
            ("path_target_file_id", "3"), ("path_hops", "03"), ("path_hops", 3), ("path_found", "true"),
            ("path_hops", "4"), ("matching_links", "2"), ("next_offset", "3"), ("offset", "1"), ("limit", "63"),
            ("graph_nodes", "0"), ("graph_nodes", "8194"), ("graph_edges", "4"), ("graph_omitted_links", "0"),
            ("graph_projection", "compiler-dependencies"), ("graph_has_cycle", false), ("graph_reachable_files", "3"),
            ("filter_member", "1"), ("source_members", "2"), ("member_read_calls", "4"),
            ("retained_source_payload_bytes", "1"),
        ] {
            var bad = wire; bad[key] = value; reject { _ = try decode(bad) }
        }
        for (key, value) in [
            ("source_digest", String(repeating: "e", count: 64) as Any),
            ("target_digest", String(repeating: "e", count: 64)), ("graph_depth", "0"), ("link_id", "6"),
            ("evidence_range", ["start": "202", "end": "999"]),
        ] {
            var bad = wire, rows = wire["links"] as! [[String: Any]]
            rows[0][key] = value; bad["links"] = rows; reject { _ = try decode(bad) }
        }
        var disconnected = wire, rows = wire["links"] as! [[String: Any]]
        disconnected["links"] = [rows[1], rows[0], rows[2]]
        reject { _ = try decode(disconnected) }
        rows[1]["link_id"] = "2"; var duplicate = wire; duplicate["links"] = rows
        reject { _ = try decode(duplicate) }
        var changedJoin = fixture.path(identity.owner, generation: 1, source: 1, target: 3, start: 1, short: true)
        var joined = changedJoin["links"] as! [[String: Any]]
        joined[0]["source_digest"] = String(repeating: "e", count: 64); changedJoin["links"] = joined
        let isolatedPage = try decode(changedJoin, start: 1)
        reject { try first.validateContinuation(isolatedPage) }
        reject { try first.validateContinuation(last) }

        let zeroWire = fixture.path(identity.owner, generation: 1, source: 1, target: 1)
        let zero = try AtlasSavedImportPath.decode(fixture.base.encode(zeroWire), parent: parent, source: source, target: source)
        precondition(zero.found && zero.hops == 0 && zero.links.isEmpty && zero.next == nil)
        precondition(zero.summary.contains("not evidence of a cycle"))
        for (key, value) in [("source_digest", String(repeating: "e", count: 64)), ("source_bytes", "210")] {
            var forged = fixture.link(2); forged[key] = value
            let changed = try JSONDecoder().decode(AtlasSavedImport.self, from: Data(fixture.base.encode(forged).utf8))
            let wrongIdentity = try AtlasSavedImportPathFile(changed, side: .evidence)
            reject { _ = try AtlasSavedImportPath.decode(fixture.base.encode(zeroWire), parent: parent,
                source: source, target: wrongIdentity) }
        }
        let absentWire = fixture.path(identity.owner, generation: 1, source: 3, target: 1)
        let absent = try AtlasSavedImportPath.decode(fixture.base.encode(absentWire), parent: parent, source: target, target: source)
        precondition(!absent.found && absent.hops == nil && absent.links.isEmpty && absent.next == nil)
        var missingHopField = absentWire; missingHopField.removeValue(forKey: "path_hops")
        reject { _ = try AtlasSavedImportPath.decode(fixture.base.encode(missingHopField), parent: parent, source: target, target: source) }
        reject { _ = try AtlasSavedImportPath.decode(fixture.base.encode(absentWire), parent: parent, source: target, target: source, start: 1) }
        reject { _ = try AtlasSavedImportPath.decode(fixture.base.encode(wire), parent: parent, source: source, target: target, limit: 0) }
        reject { _ = try AtlasSavedImportPath.decode(fixture.base.encode(wire), parent: parent, source: source, target: target, limit: 129) }
    }

    @MainActor private static func shortestPathWorkflow() async throws {
        let fixture = SavedImportPathFixture()
        let browser = AtlasSavedRepositoryModel(transport: fixture.transport)
        browser.open(path: "/saved/repository.fcbs", accessLease: nil)
        await wait("path archive open") { !browser.busy }
        let identity = browser.info!.identity
        try shortestPathWire(fixture, identity: identity, members: browser.members!.items)
        browser.prepareImports(); await wait("path inventory build") { !browser.busy }
        browser.selectMember(browser.members!.items[1], from: identity, forImports: true)
        browser.loadImports(direction: .dependencies); await wait("path dependency scope") { !browser.busy }
        let parent = browser.imports!, terminal = parent.links.first { $0.id == 5 }!
        precondition(parent.graph?.nodes == 4 && parent.graph?.edges == 3 && parent.graph?.omitted == 1)
        browser.explainDependency(terminal, from: parent)
        precondition(browser.importPathPending && browser.busy)
        await wait("first path page") { !browser.busy }
        let first = browser.importPath!
        precondition(browser.importPathIsCurrent && !browser.importPathPending && first.links.map(\.id) == [2])
        precondition(first.next == 1 && browser.previousImportPathStart == nil && browser.imports?.id == parent.id)
        for fault in ["path-policy", "path-generation", "path-lost"] {
            fixture.corrupt(fault); browser.explainDependency(terminal, from: parent)
            await wait("failed path replacement") { !browser.busy }
            precondition(browser.importPath?.id == first.id && browser.importPathIsCurrent && browser.previousImportPathStart == nil)
        }
        fixture.blockNextPath(); browser.explainDependency(terminal, from: parent)
        await wait("replacement path entered") { fixture.entered.wait(timeout: .now()) == .success }
        browser.cancel()
        precondition(browser.busy && browser.importPath?.id == first.id && !browser.importPathPending)
        fixture.resume.signal(); await wait("replacement path cancellation drained") { !browser.busy }
        precondition(browser.importPath?.id == first.id && browser.importPathIsCurrent)
        fixture.corrupt("path-join"); browser.loadImportPathPage(start: 1)
        await wait("wrong cross-page proof") { !browser.busy }
        precondition(browser.importPath?.id == first.id && browser.previousImportPathStart == nil)
        browser.loadImportPathPage(start: 1); await wait("second short path page") { !browser.busy }
        let second = browser.importPath!
        precondition(second.start == 1 && second.links.map(\.id) == [1] && second.next == 2)
        precondition(browser.previousImportPathStart == 0)
        let requests = fixture.calls.count
        browser.loadImportPathPage(start: 64)
        precondition(!browser.busy && fixture.calls.count == requests, "Only actual accepted page boundaries can be requested")
        fixture.blockNextPath(); browser.loadImportPathPage(start: 2)
        await wait("path page entered") { fixture.entered.wait(timeout: .now()) == .success }
        browser.cancel()
        precondition(browser.busy && browser.importPath?.id == second.id && browser.previousImportPathStart == 0)
        fixture.resume.signal(); await wait("path page cancellation drained") { !browser.busy }
        precondition(browser.importPath?.id == second.id && browser.previousImportPathStart == 0 && browser.importPathIsCurrent)
        browser.loadImportPathPage(start: 2); await wait("third short path page") { !browser.busy }
        precondition(browser.importPath?.links.map(\.id) == [5] && browser.previousImportPathStart == 1)
        browser.loadImportPathPage(start: browser.previousImportPathStart!); await wait("previous middle page") { !browser.busy }
        precondition(browser.importPath?.start == 1 && browser.importPath?.links.map(\.id) == [1]
            && browser.previousImportPathStart == 0, "Previous must restore short-page offsets, not subtract the requested limit")
        browser.loadImportPathPage(start: browser.previousImportPathStart!); await wait("previous first page") { !browser.busy }
        let restored = browser.importPath!
        precondition(restored.start == 0 && restored.links.map(\.id) == [2] && browser.previousImportPathStart == nil)
        do {
            _ = try await browser.openImportPathStep(first.links[0], from: first, side: .evidence,
                readerTransport: fixture.base.readerTransport())
            preconditionFailure("An earlier path-page identity authorized a reader")
        } catch {}
        let source = try await browser.openImportPathStep(restored.links[0], from: restored, side: .evidence,
            readerTransport: fixture.base.readerTransport())
        let shown = source.reader.page!, evidence = restored.links[0].evidence
        let selectedHex = String(shown.originalHex.dropFirst(Int((evidence.start - shown.start) * 2))
            .prefix(Int((evidence.end - evidence.start) * 2)))
        precondition(source.member.id == 1 && source.reader.page?.identity.pathBytes == fixture.base.rawPath)
        precondition(selectedHex == fixture.base.hex(fixture.base.members[1].bytes![Int(evidence.start)..<Int(evidence.end)]))
        browser.loadImportPathPage(start: 1); await wait("middle page for terminal target") { !browser.busy }
        browser.loadImportPathPage(start: 2); await wait("last page for terminal target") { !browser.busy }
        let last = browser.importPath!
        let target = try await browser.openImportPathStep(last.links[0], from: last, side: .target,
            readerTransport: fixture.base.readerTransport())
        precondition(target.member.id == 3 && target.reader.page?.start == 0 && target.reader.page?.identity.encoding == "utf16be")
        precondition(fixture.calls.filter { $0.hasPrefix("prepare:") }.count == 1
            && !fixture.base.calls.contains("LIVE-OPEN"), "Path paging and readers reuse the accepted archive")

        browser.loadImports(direction: .dependencies); await wait("ordinary page replacement") { !browser.busy }
        precondition(browser.importPath == nil && !browser.importPathIsCurrent && browser.previousImportPathStart == nil)
        do {
            _ = try await browser.openImportPathStep(last.links[0], from: last, side: .target,
                readerTransport: fixture.base.readerTransport())
            preconditionFailure("A retired route authorized a reader")
        } catch {}
        let current = browser.imports!, currentTerminal = current.links.first { $0.id == 5 }!
        let count = fixture.calls.count
        browser.explainDependency(terminal, from: parent)
        precondition(!browser.busy && fixture.calls.count == count, "A stale parent cannot request a path")
        browser.explainDependency(currentTerminal, from: current); await wait("route before dismissal") { !browser.busy }
        let dismissed = browser.importPath!
        browser.dismissImportPath()
        precondition(browser.importPath == nil && browser.previousImportPathStart == nil)
        do {
            _ = try await browser.openImportPathStep(dismissed.links[0], from: dismissed, side: .evidence,
                readerTransport: fixture.base.readerTransport())
            preconditionFailure("A dismissed route authorized a reader")
        } catch {}
        browser.explainDependency(currentTerminal, from: current); await wait("route before refresh") { !browser.busy }
        browser.prepareImports(); await wait("new import generation") { !browser.busy }
        precondition(browser.importGeneration == 2 && browser.importPath == nil && source.reader.canPin && target.reader.canPin)
        browser.loadImports(direction: .dependencies); await wait("new generation scope") { !browser.busy }
        let next = browser.imports!
        browser.explainDependency(next.links.first { $0.id == 5 }!, from: next)
        await wait("new generation path") { !browser.busy }
        fixture.blockNextPath(); browser.loadImportPathPage(start: 1)
        await wait("closing path entered") { fixture.entered.wait(timeout: .now()) == .success }
        browser.close()
        precondition(browser.closed && browser.importPath == nil && !browser.importPathIsCurrent)
        fixture.resume.signal(); await wait("closed path worker drained") { !browser.busy }
        precondition(browser.importPath == nil && source.reader.canPin && target.reader.canPin)
        source.reader.offsetInput = "202"; source.reader.goToByte()
        await wait("retained path source after close") { !source.reader.busy }
        precondition(source.reader.page?.originalHex == fixture.base.hex(fixture.base.members[1].bytes![202...])
            && target.reader.page?.originalHex == fixture.base.hex(fixture.base.members[3].bytes!)
            && !fixture.base.calls.contains("LIVE-OPEN"))
        source.reader.close(); target.reader.close()
    }


    private static func workspacePackageWire(_ f: SavedImportFixture, identity: AtlasSavedIdentity) throws {
        let decode: ([String: Any]) throws -> AtlasSavedImports = {
            try AtlasSavedImports.decode(f.base.encode($0), identity: identity, generation: 1,
                direction: .all, member: nil, start: 0, limit: 64)
        }
        let targets = ["target_member", "target_file_id", "target_path", "target_revision", "target_digest", "target_bytes"]
        func vector(_ basis: String, resolution: String = "captured", language: String = "typescript",
            kind: String = "javascript-import", destination: String = "@local/core/feature") -> [String: Any] {
            var value = f.page(identity.owner, generation: 1), row = f.link(1)
            row["language"] = language; row["lexical_import_kind"] = kind
            row["destination"] = destination; row["resolution_basis"] = basis; row["resolution"] = resolution
            row["source_path"] = f.base.path(Array("app/main.ts".utf8), "app/main.ts")
            row["target_path"] = f.base.path(Array("packages/core/feature.ts".utf8), "packages/core/feature.ts")
            if resolution != "captured" {
                for key in resolution == "unavailable" ? ["target_revision", "target_digest", "target_bytes"] : targets {
                    row[key] = NSNull()
                }
            }
            value["resolver"] = "fcb-closed-catalog-imports-v22"
            value["cpp_angle_include_policy"] = "project-root-and-include-exact-candidates-v1"
            value["links"] = [row]; value["next_offset"] = NSNull()
            for key in ["links_seen", "retained_links", "matching_links"] { value[key] = "1" }
            return value
        }
        struct RepeatedReader: Decodable { let relationship: AtlasSavedImport }
        func repeated(_ value: [String: Any]) throws -> AtlasSavedImport {
            let data = Data(f.base.encode(value).utf8)
            try AtlasSavedImportWire.validateContract(data)
            return try JSONDecoder().decode(RepeatedReader.self, from: data).relationship
        }
        for basis in AtlasSavedImportWire.workspaceBases {
            let candidate = AtlasSavedImportWire.workspaceCandidateBases.contains(basis)
            let resolution = candidate ? "captured" : basis.hasSuffix("-missing") ? "missing"
                : basis.hasSuffix("-ambiguous") ? "ambiguous" : "unresolved"
            let value = vector(basis, resolution: resolution), link = try decode(value).links[0]
            let row = (value["links"] as! [[String: Any]])[0]
            precondition(link.canOpenTarget == candidate && link.resolutionBasis == basis
                && link.resolutionLabel.lowercased().contains("workspace"))
            for language in ["javascript", "jsx", "typescript", "tsx"] {
                for kind in ["javascript-import", "javascript-export", "javascript-require", "javascript-dynamic-import"] {
                    _ = try decode(vector(basis, resolution: resolution, language: language, kind: kind))
                }
            }
            for (language, kind) in [("rust", "rust-use"), ("python", "python-import"), ("go", "go-import")] {
                reject { _ = try decode(vector(basis, resolution: resolution, language: language, kind: kind)) }
            }
            for destination in ["#private", "#private/sub", "../core", "@local", "pkg//entry", "node:fs", "pkg/../entry"] {
                reject { _ = try decode(vector(basis, resolution: resolution, destination: destination)) }
            }
            for status in ["captured", "unavailable", "missing", "ambiguous", "unresolved", "external"] {
                let valid = candidate ? !["unresolved", "external"].contains(status) : status == resolution
                let changed = vector(basis, resolution: status)
                if valid { _ = try decode(changed) }
                else { reject { _ = try decode(changed) } }
            }
            // Saved readers repeat the same independently admitted contract
            // and row. No live source or package metadata lookup is needed.
            var reader = value; reader.removeValue(forKey: "links"); reader["relationship"] = row
            let receipt = try repeated(reader)
            precondition(receipt.matches(link))
            var changed = reader, claim = row; claim["destination"] = "#private"
            changed["relationship"] = claim; reject { _ = try repeated(changed) }
            for version in ["v13", "v14", "v15", "v16", "v17", "v18", "v19", "v20", "v21", "v23"] {
                var old = value, oldReader = reader
                old["resolver"] = "fcb-closed-catalog-imports-" + version
                oldReader["resolver"] = "fcb-closed-catalog-imports-" + version
                if ["v13", "v14"].contains(version) {
                    old.removeValue(forKey: "cpp_angle_include_policy")
                    oldReader.removeValue(forKey: "cpp_angle_include_policy")
                }
                reject { _ = try decode(old) }
                reject { _ = try repeated(oldReader) }
            }
        }
        // Empty inventories still account for source/config/importer loads.
        // Retained links add an independent bounded workspace census; EINTR
        // calls cannot be inferred from the much smaller byte allowance.
        for retained in [UInt64(0), 1] {
            var boundary = vector("javascript-workspace-export-candidate")
            if retained == 0 {
                boundary["links"] = [[String: Any]]()
                for key in ["links_seen", "retained_links", "matching_links"] { boundary[key] = "0" }
            }
            let maximum = (10 + 265 * retained) * AtlasSavedImportWire.maximumMemberReadCalls
            boundary["member_read_calls"] = String(maximum)
            let admitted = try decode(boundary), repeatedPage = try decode(boundary)
            precondition(admitted.readCalls == maximum && admitted.matchesInventory(repeatedPage))
            var changed = boundary; changed["member_read_calls"] = String(maximum - 1)
            let differentCoverage = try decode(changed)
            precondition(!admitted.matchesInventory(differentCoverage),
                "Repeated inventory pages must retain the accepted read-call coverage")
            var excess = boundary; excess["member_read_calls"] = String(maximum + 1)
            reject { _ = try decode(excess) }

            var legacy = boundary; legacy["resolver"] = "fcb-closed-catalog-imports-v21"
            if retained > 0 {
                var row = (legacy["links"] as! [[String: Any]])[0]
                row["resolution_basis"] = "javascript-package-target"; legacy["links"] = [row]
            }
            let legacyMaximum = (3 + retained) * AtlasSavedImportWire.maximumMemberReadCalls
            legacy["member_read_calls"] = String(legacyMaximum)
            let old = try decode(legacy)
            precondition(old.readCalls == legacyMaximum && !admitted.matchesInventory(old))
            legacy["member_read_calls"] = String(legacyMaximum + 1)
            reject { _ = try decode(legacy) }
        }
        // The larger call envelope leaves both global bytes and simultaneous
        // source residency at their existing bounds.
        var bounded = vector("javascript-workspace-export-candidate")
        bounded["member_bytes_read"] = "33554432"; bounded["peak_source_bytes"] = "1048576"
        let accepted = try decode(bounded)
        precondition(accepted.sourceBytes == 33_554_432 && accepted.peakSourceBytes == 1_048_576)
        var excess = bounded; excess["member_bytes_read"] = "33554433"
        reject { _ = try decode(excess) }
        excess = bounded; excess["peak_source_bytes"] = "1048577"
        reject { _ = try decode(excess) }
    }

    private static func packageWire(_ f: SavedImportFixture, identity: AtlasSavedIdentity) throws {
        let decode: ([String: Any]) throws -> AtlasSavedImports = {
            try AtlasSavedImports.decode(f.base.encode($0), identity: identity, generation: 1,
                direction: .all, member: nil, start: 0, limit: 64)
        }
        let atComponentLimit = Array(repeating: "a", count: 128).joined(separator: "/")
        let overComponentLimit = Array(repeating: "a", count: 129).joined(separator: "/")
        let targetFields = ["target_member", "target_file_id", "target_path", "target_revision", "target_digest", "target_bytes"]
        func vector(_ basis: String = "javascript-package-target",
            language: String = "typescript", kind: String = "javascript-import",
            destination: String = "@local/core") -> [String: Any] {
            var value = f.page(identity.owner, generation: 1), row = f.link(1)
            row["language"] = language; row["lexical_import_kind"] = kind
            row["destination"] = destination; row["resolution_basis"] = basis
            row["source_path"] = f.base.path(Array("app/main.ts".utf8), "app/main.ts")
            row["target_path"] = f.base.path(Array("core/index.ts".utf8), "core/index.ts")
            value["resolver"] = "fcb-closed-catalog-imports-v19"
            value["cpp_angle_include_policy"] = "project-root-and-include-exact-candidates-v1"
            value["links"] = [row]; value["next_offset"] = NSNull()
            for key in ["links_seen", "retained_links", "matching_links"] { value[key] = "1" }
            return value
        }
        let valid = vector(), reference = try decode(valid).links[0]
        for basis in AtlasSavedImportWire.cargoLibraryBases {
            var cargo = vector(basis, language: "rust", kind: "rust-use", destination: "cargo_api::Token")
            var row = (cargo["links"] as! [[String: Any]])[0]
            row["source_path"] = f.base.path(Array("tests/use_api.rs".utf8), "tests/use_api.rs")
            row["target_path"] = f.base.path(Array("src/lib.rs".utf8), "src/lib.rs")
            cargo["links"] = [row]
            cargo["resolver"] = "fcb-closed-catalog-imports-v20"
            let candidate = try decode(cargo).links[0]
            precondition(candidate.canOpenTarget)
            cargo["resolver"] = "fcb-closed-catalog-imports-v19"
            reject { _ = try decode(cargo) }
        }
        var previous = valid
        previous["resolver"] = "fcb-closed-catalog-imports-v18"
        _ = try decode(previous)
        for basis in AtlasSavedImportWire.packageCandidateBases {
            for language in ["javascript", "jsx", "typescript", "tsx"] {
                for kind in ["javascript-import", "javascript-export", "javascript-require", "javascript-dynamic-import"] {
                    let link = try decode(vector(basis, language: language, kind: kind)).links[0]
                    precondition(link.canOpenTarget && link.resolutionBasis == basis && link.language == language && link.kind == kind)
                    precondition(link.sourceMember == reference.sourceMember && link.sourceFile == reference.sourceFile
                        && link.sourceRevision == reference.sourceRevision && link.sourceDigest == reference.sourceDigest
                        && link.sourceBytes == reference.sourceBytes && link.sourceOccurrence == reference.sourceOccurrence
                        && link.evidence == reference.evidence && link.specifier == reference.specifier
                        && link.targetPath?.bytes == Array("core/index.ts".utf8))
                    precondition(link.resolutionLabel.contains("runtime binding is not resolved"))
                }
            }
            for resolution in ["unavailable", "missing", "ambiguous"] {
                var value = vector(basis), row = (value["links"] as! [[String: Any]])[0]
                row["resolution"] = resolution
                let absentTarget = resolution != "unavailable"
                for key in absentTarget ? targetFields : ["target_revision", "target_digest", "target_bytes"] {
                    row[key] = NSNull()
                }
                value["links"] = [row]
                let link = try decode(value).links[0]
                precondition(!link.canOpenTarget && link.evidence == reference.evidence)
                precondition(absentTarget ? link.targetMember == nil : link.targetMember == 3)
                if resolution == "missing" { precondition(link.resolutionLabel.contains("absent from the captured catalog")) }
                if resolution == "ambiguous" { precondition(link.resolutionLabel.contains("Several package source candidates")) }
            }
            for resolution in ["external", "unresolved"] {
                var value = vector(basis), row = (value["links"] as! [[String: Any]])[0]
                row["resolution"] = resolution
                for key in targetFields { row[key] = NSNull() }
                value["links"] = [row]; reject { _ = try decode(value) }
            }
        }
        for destination in ["plain-name", "pkg/sub", "@scope/pkg", "@scope/pkg/sub", "#internal", "#internal/sub",
            "@scope/.hidden", "#.hidden", atComponentLimit] {
            _ = try decode(vector(destination: destination))
        }
        for basis in AtlasSavedImportWire.packageBases {
            var value = vector(basis), row = (value["links"] as! [[String: Any]])[0]
            if AtlasSavedImportWire.packageUnresolvedBases.contains(basis) {
                row["resolution"] = "unresolved"
                for key in targetFields { row[key] = NSNull() }
                value["links"] = [row]
                let unresolved = try decode(value).links[0]
                precondition(!unresolved.canOpenTarget && unresolved.targetMember == nil)
                var forged = value, changed = row
                changed["target_member"] = "3"; changed["target_file_id"] = "4"
                changed["target_path"] = f.base.path(Array("core/index.ts".utf8), "core/index.ts")
                forged["links"] = [changed]; reject { _ = try decode(forged) }
            }
            _ = try decode(value)
            for (language, kind) in [("rust", "rust-use"), ("python", "python-import"), ("java", "java-import")] {
                var bad = value, changed = row
                changed["language"] = language; changed["lexical_import_kind"] = kind
                bad["links"] = [changed]; reject { _ = try decode(bad) }
            }
            for destination in ["", "./pkg", "../pkg", ".hidden", "/pkg", "@scope", "#", "#/pkg", "a//b", "a/../b",
                "a/./b", "a/", "node:fs", "a*b", "a?b", "a#b", "a%b", "a\\b", "a\nb", "a~b", "é", overComponentLimit] {
                var bad = value, changed = row; changed["destination"] = destination
                bad["links"] = [changed]; reject { _ = try decode(bad) }
            }
            var repeated = value; repeated.removeValue(forKey: "links"); repeated["relationship"] = row
            try AtlasSavedImportWire.validateContract(Data(f.base.encode(repeated).utf8))
            for version in ["v13", "v14", "v15", "v16", "v17", "v23"] {
                var old = value, oldReader = repeated
                old["resolver"] = "fcb-closed-catalog-imports-" + version
                oldReader["resolver"] = "fcb-closed-catalog-imports-" + version
                if ["v13", "v14"].contains(version) {
                    old.removeValue(forKey: "cpp_angle_include_policy")
                    oldReader.removeValue(forKey: "cpp_angle_include_policy")
                }
                reject { _ = try decode(old) }
                reject { try AtlasSavedImportWire.validateContract(Data(f.base.encode(oldReader).utf8)) }
            }
        }
        for key in ["compiler_resolved", "semantic_complete"] {
            var bad = valid; bad[key] = true; reject { _ = try decode(bad) }
        }
        var missingPolicy = valid; missingPolicy.removeValue(forKey: "cpp_angle_include_policy")
        reject { _ = try decode(missingPolicy) }
    }

    @MainActor static func main() async throws {
        try await shortestPathWorkflow()
        try await largeSourceReaders()
        let f = SavedImportFixture()
        let browser = AtlasSavedRepositoryModel(transport: f.transport)
        browser.open(path: "/saved/repository.fcbs", accessLease: nil)
        await wait("archive open") { !browser.busy }
        let identity = browser.info!.identity
        let decode: ([String: Any]) throws -> AtlasSavedImports = {
            try AtlasSavedImports.decode(f.base.encode($0), identity: identity, generation: 1,
                direction: .all, member: nil, start: 0, limit: 64)
        }
        let accepted = try decode(f.page(identity.owner, generation: 1))
        try cppWire(f, identity: identity)
        try cppProjectIncludeWire(f, identity: identity)
        try typescriptSourceWire(f, identity: identity)
        try typescriptConfigWire(f, identity: identity)
        try packageWire(f, identity: identity)
        try workspacePackageWire(f, identity: identity)
        try rustPathModuleWire(f, identity: identity)
        try goWire(f, identity: identity)
        try cargoDependencyWire(f, identity: identity)
        try cargoWorkspaceMetadataWire(f, identity: identity)
        try javaWire(f, identity: identity)
        try pythonAbsoluteWire(f, identity: identity)
        try javascriptLoadWire(f, identity: identity)
        try graphWire(f, identity: identity)
        precondition(accepted.complete && accepted.links[0].sourcePath.bytes == f.base.rawPath)
        precondition(accepted.links[0].canOpenTarget && !accepted.links[1].canOpenTarget)
        // Scripted host evidence for conventional inline modules keeps source
        // provenance; the Rust host fixtures perform the actual extraction.
        for (destination, kind, basis) in [
            ("child", "rust-module", "rust-module-file-candidate"),
            ("self::child::Thing", "rust-use", "rust-use-module-prefix-candidate"),
            ("super::child::Thing", "rust-use", "rust-use-module-prefix-candidate")
        ] {
            var nested = f.page(identity.owner, generation: 1), row = f.link(1)
            row["destination"] = destination; row["lexical_import_kind"] = kind; row["resolution_basis"] = basis
            row["target_path"] = f.base.path(Array("src/outer/child.rs".utf8), "src/outer/child.rs")
            nested["links"] = [row, f.link(2)]
            let candidate = try decode(nested).links[0], source = accepted.links[0]
            precondition(candidate.canOpenTarget && candidate.targetPath?.bytes == Array("src/outer/child.rs".utf8))
            precondition(candidate.sourceMember == source.sourceMember && candidate.sourceRevision == source.sourceRevision
                && candidate.sourceDigest == source.sourceDigest && candidate.sourcePath.bytes == source.sourcePath.bytes
                && candidate.evidence == source.evidence && candidate.specifier == source.specifier)
        }
        var interrupted = f.page(identity.owner, generation: 1); interrupted["member_read_calls"] = "1048576"
        let interruptedPage = try decode(interrupted)
        precondition(interruptedPage.readCalls > interruptedPage.sourceBytes, "interrupted snapshot attempts can exceed byte count")
        for (field, value) in [("owner", "99" as Any), ("compiler_resolved", true), ("source_members", "0"),
            ("member_bytes_read", "33554433"), ("retained_source_payload_bytes", "1"), ("next_offset", "1"),
            ("limit", "63"), ("import_generation", "2"), ("peak_source_bytes", "1048577"),
            ("max_member_source_bytes", "131072"),
            ("extractor", "franken-markdown-d6fbd1d5/import-statements-v9"),
            ("extraction_policy", "rust-file-includes-use-tree-js-literal-loads-python-cpp-go-java-v9"),
            ("resolver", "fcb-closed-catalog-imports-v11")] {
            var invalid = f.page(identity.owner, generation: 1); invalid[field] = value
            reject { _ = try decode(invalid) }
        }
        for (field, value) in [("source_revision", "3" as Any), ("source_digest", "wrong"),
            ("target_revision", NSNull()), ("language", "unknown"), ("link_id", 1), ("destination", ""),
            ("resolution_basis", "unsupported-specifier"),
            ("specifier_range", ["start": "201", "end": "207"]), ("evidence_range", ["start": "202", "end": "999"])] {
            var invalid = f.page(identity.owner, generation: 1), row = f.link(1)
            row[field] = value; invalid["links"] = [row, f.link(2)]
            reject { _ = try decode(invalid) }
        }
        var short = f.page(identity.owner, generation: 1)
        short["links"] = [f.link(1)]; short["next_offset"] = "1"
        let shortPage = try decode(short)
        precondition(shortPage.next == 1, "bounded JSON pages may contain fewer than limit rows")
        var unresolved = f.link(1)
        unresolved["language"] = "python"; unresolved["lexical_import_kind"] = "python-from"
        unresolved["resolution"] = "unresolved"; unresolved["resolution_basis"] = "unsupported-specifier"
        unresolved["destination"] = "invalid\0specifier"
        for field in ["target_member", "target_file_id", "target_revision", "target_digest", "target_path", "target_bytes"] {
            unresolved[field] = NSNull()
        }
        var lexical = f.page(identity.owner, generation: 1); lexical["links"] = [unresolved, f.link(2)]
        let lexicalPage = try decode(lexical)
        precondition(lexicalPage.links[0].destination.utf8.contains(0), "lexical spelling is not path authority")

        browser.prepareImports(); await wait("imports build") { !browser.busy }
        let first = browser.imports!, link = first.links[0]
        let source = try await browser.openImport(link, from: first, side: .evidence, readerTransport: f.base.readerTransport())
        precondition(source.member.id == 1 && source.reader.page?.start == 74 && source.reader.page?.identity.pathBytes == f.base.rawPath)
        let target = try await browser.openImport(link, from: first, side: .target, readerTransport: f.base.readerTransport())
        precondition(target.member.id == 3 && target.reader.page?.start == 0 && target.reader.page?.identity.encoding == "utf16be")
        try rustUseWire(f, identity: identity, source: source, target: target)
        f.corrupt("reader-many-calls")
        let retried = try await browser.openImport(link, from: first, side: .evidence, readerTransport: f.base.readerTransport())
        precondition(retried.reader.canPin); retried.reader.close()
        for fault in ["reader-generation", "reader-selection", "reader-row", "reader-owner", "reader-live", "reader-lost"] {
            f.corrupt(fault)
            do {
                _ = try await browser.openImport(link, from: first, side: .evidence, readerTransport: f.base.readerTransport())
                preconditionFailure("forged reader accepted: \(fault)")
            } catch {}
            precondition(source.reader.canPin && browser.importGeneration == first.generation)
        }
        browser.selectMember(browser.members!.items[3], from: identity, forImports: true)
        browser.loadImports(direction: .dependents); await wait("transitive dependents") { !browser.busy }
        precondition(browser.imports?.graph?.reachable == 1 && browser.imports?.links.first?.graphDepth == 1)
        let graphPage = browser.imports!
        let graphReader = try await browser.openImport(graphPage.links[0], from: graphPage, side: .evidence,
            readerTransport: f.base.readerTransport())
        precondition(graphReader.reader.canPin); graphReader.reader.close()
        browser.loadImports(direction: .cycle); await wait("selected import cycle") { !browser.busy }
        precondition(browser.imports?.links.isEmpty == true && browser.imports?.graph?.hasCycle == false)
        browser.loadImports(direction: .incoming); await wait("incoming page") { !browser.busy }
        precondition(browser.imports?.links.count == 1 && browser.imports?.links.first?.id == 1)
        let builds = f.calls.filter { $0.hasPrefix("prepare:") }.count
        browser.selectMember(browser.members!.items[4], from: identity, forImports: true)
        await wait("incoming unavailable target") { !browser.busy }
        precondition(browser.imports?.links.first?.id == 2 && browser.imports?.links.first?.canOpenTarget == false)
        precondition(f.calls.filter { $0.hasPrefix("prepare:") }.count == builds, "filtering must not rebuild")
        browser.searchInput = "ana"; browser.search(); await wait("independent text search") { !browser.busy }
        let query = browser.queryGeneration
        f.corrupt("lost"); browser.prepareImports(); await wait("lost build reconciliation") { !browser.busy }
        precondition(browser.importGeneration == 2 && browser.queryGeneration == query)
        f.corrupt("refused"); browser.prepareImports(); await wait("failed build reconciliation") { !browser.busy }
        precondition(browser.importGeneration == 2 && browser.queryGeneration == query)
        do {
            _ = try await browser.openImport(link, from: first, side: .evidence, readerTransport: f.base.readerTransport())
            preconditionFailure("old import generation navigated")
        } catch {}
        f.blockNextBuild(); browser.prepareImports()
        await wait("blocked build did not enter") { f.entered.wait(timeout: .now()) == .success }
        browser.cancel(); browser.prepareImports(); precondition(browser.busy)
        f.resume.signal(); await wait("canceled worker drain") { !browser.busy }
        precondition(browser.importGeneration == 4 && source.reader.canPin && target.reader.canPin)
        f.corrupt("unknown"); browser.prepareImports(); await wait("unknown import state") { !browser.busy }
        precondition(browser.imports == nil && browser.queryGeneration == query && source.reader.canPin)
        browser.reloadImports(); await wait("reload accepted inventory") { !browser.busy }
        precondition(browser.importGeneration == 5)
        f.corrupt("clear-lost"); browser.clearImports(); await wait("lost clear reconciliation") { !browser.busy }
        precondition(browser.importGeneration == nil && browser.imports == nil && browser.queryGeneration == query)
        browser.closeArchive()
        precondition(source.reader.canPin && target.reader.canPin && !f.base.calls.contains("LIVE-OPEN"))
        source.reader.close(); target.reader.close(); browser.close()
        let wideOrdinals: [UInt64] = [2, 3]
        for ordinal in wideOrdinals {
            let wide = SavedImportFixture(sourceOrdinal: ordinal)
            let wideBrowser = AtlasSavedRepositoryModel(transport: wide.transport)
            wideBrowser.open(path: "/saved/repository.fcbs", accessLease: nil)
            await wait("UTF16 archive") { !wideBrowser.busy }
            wideBrowser.prepareImports(); await wait("UTF16 imports") { !wideBrowser.busy }
            let page = wideBrowser.imports!
            let capture = try await wideBrowser.openImport(page.links[0], from: page, side: .evidence,
                readerTransport: wide.base.readerTransport())
            precondition(capture.member.id == ordinal && capture.reader.page?.identity.encoding == (ordinal == 2 ? "utf16le" : "utf16be"))
            precondition(capture.reader.page?.start == wide.evidenceStart - min(wide.evidenceStart, 128))
            wide.corrupt("reader-selection")
            do {
                _ = try await wideBrowser.openImport(page.links[0], from: page, side: .evidence, readerTransport: wide.base.readerTransport())
                preconditionFailure("misaligned UTF16 evidence selection accepted")
            } catch {}
            wideBrowser.closeArchive(); precondition(capture.reader.canPin)
            capture.reader.close(); wideBrowser.close()
        }
        print("AtlasSavedImportTests: strict lexical receipts, bounded pages, imported-by filters, independent generations, cancellation/recovery and saved source ownership passed")
    }
}
