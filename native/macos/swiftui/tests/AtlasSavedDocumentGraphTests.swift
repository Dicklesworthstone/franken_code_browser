import Foundation
import Dispatch

/// Injects only the saved transport. Production decoding, cancellation,
/// accepted-page state and exact independent reader handoffs remain in use.
/// These fixtures do not qualify Markdown extraction, the native ABI or UI.
private final class SavedDocumentGraphFixture: @unchecked Sendable {
    let base = SavedRepositoryFixture(headingVectors: true, sourceMemberOverride: .init(
        path: Array("dóc.md".utf8), display: "dóc.md",
        bytes: Array("[README](README.md) [again](README.md) [unavailable](unavailable.md)\n".utf8),
        digest: "3841ecdc1cd25c55264c97e26633a40f55ecf9120b658ded5f5487dc0193c2a3"))
    let entered = DispatchSemaphore(value: 0), resume = DispatchSemaphore(value: 0)
    private let lock = NSLock()
    private var generation: UInt64?
    private var fault: String?
    private var blocked = false
    private var shortGraphPages = false
    private var operations: [String] = []
    private func locked<T>(_ body: () -> T) -> T { lock.lock(); defer { lock.unlock() }; return body() }
    var calls: [String] { locked { operations } }
    func corrupt(_ name: String) { locked { fault = name } }
    func blockNext() { locked { blocked = true } }
    func shortenGraphPages() { locked { shortGraphPages = true } }
    func object(_ json: String?) -> [String: Any] {
        try! JSONSerialization.jsonObject(with: Data(json!.utf8)) as! [String: Any]
    }
    func link(_ id: UInt64) -> [String: Any] {
        if id == 1 { return base.linkObject(1) }
        let source: UInt64 = id == 5 ? 3 : 1
        let target: UInt64 = id == 5 ? 2 : (id == 4 ? 4 : 0)
        let from = base.members[Int(source)], to = base.members[Int(target)]
        return ["link_id": String(id), "source_member": String(source), "source_file_id": String(source + 1),
            "source_revision": String(source + 1), "source_digest": from.digest!,
            "source_path": base.path(from.path, from.display),
            "evidence_range": ["start": "0", "end": String(from.bytes!.count)],
            "source_link_id": String(id == 5 ? 1 : id - 1), "block_index": "0",
            "destination": to.display, "resolution": to.bytes == nil ? "unavailable" : "captured",
            "target_member": String(target), "target_path": base.path(to.path, to.display),
            "target_suffix": "", "fragment_resolution": "none", "fragment_slug": NSNull(), "target_range": NSNull()]
    }
    func page(_ owner: UInt64, generation: UInt64, direction: AtlasSavedDirection = .all,
        member: UInt64? = nil, start: UInt64 = 0, limit: UInt64 = 64,
        preparing: Bool = false, short: Bool = false) -> [String: Any] {
        var out = base.relationships(owner, generation: generation, preparing: preparing)
        let ids: [UInt64]
        var depths: [String: String] = [:]
        if direction.isGraph {
            switch (direction, member ?? UInt64.max) {
            case (.dependencies, 1): ids = [1, 2, 3, 5]; depths = ["0": "1", "1": "0", "3": "2"]
            case (.dependencies, 0): ids = [1, 5]; depths = ["0": "0", "3": "1"]
            case (.dependencies, 3): ids = [5]; depths = ["3": "0"]
            case (.dependents, 2): ids = [1, 2, 3, 5]; depths = ["0": "2", "1": "3", "3": "1"]
            case (.dependents, 3): ids = [1, 2, 3]; depths = ["0": "1", "1": "2"]
            case (.dependents, 0): ids = [2, 3]; depths = ["1": "1"]
            default: ids = []
            }
            var reachable = Set<UInt64>()
            for id in ids {
                let row = link(id)
                for key in ["source_member", "target_member"] {
                    let value = UInt64(row[key] as! String)!
                    if value != member { reachable.insert(value) }
                }
            }
            out.merge(["graph_projection": "captured-document-links-v1", "graph_nodes": "4", "graph_edges": "3",
                "graph_omitted_links": "1", "graph_reachable_files": String(reachable.count), "graph_has_cycle": false]) { _, next in next }
        } else {
            ids = [1, 2, 3, 4, 5].filter { id in
                let row = link(id)
                return direction == .all || (direction == .outgoing
                    ? row["source_member"] as? String == member.map(String.init)
                    : row["target_member"] as? String == member.map(String.init))
            }
        }
        let rows = Array(ids.dropFirst(Int(start)).prefix(Int(short ? min(limit, 1) : limit))).map { id -> [String: Any] in
            var row = link(id)
            if direction.isGraph { row["graph_depth"] = depths[row["source_member"] as! String]! }
            return row
        }
        out.merge(["direction": direction.rawValue, "filter_member": member.map { String($0) as Any } ?? NSNull(),
            "markdown_members": "5", "scanned_markdown_members": "3", "retained_links": "5", "links_seen": "5",
            "member_bytes_read": String([0, 1, 2, 3].map { base.members[$0].bytes!.count }.reduce(0, +)),
            "member_read_calls": "4", "offset": String(start), "limit": String(limit), "matching_links": String(ids.count),
            "links": rows, "next_offset": start + UInt64(rows.count) < UInt64(ids.count)
                ? String(start + UInt64(rows.count)) as Any : NSNull()]) { _, next in next }
        return out
    }
    func path(_ owner: UInt64, generation: UInt64, source: UInt64, target: UInt64,
        start: UInt64 = 0, limit: UInt64 = 64, short: Bool = false) -> [String: Any] {
        let ids: [UInt64]?
        switch (source, target) {
        case let (a, b) where a == b: ids = []
        case (1, 0): ids = [2]
        case (1, 3): ids = [2, 1]
        case (1, 2): ids = [2, 1, 5]
        case (0, 3): ids = [1]
        case (0, 2): ids = [1, 5]
        case (3, 2): ids = [5]
        default: ids = nil
        }
        let hops = UInt64(ids?.count ?? 0)
        let rows = Array((ids ?? []).dropFirst(Int(start)).prefix(Int(short ? min(limit, 1) : limit))).map(link)
        let from = base.members[Int(source)], to = base.members[Int(target)]
        var out = page(owner, generation: generation)
        out.removeValue(forKey: "filter_member")
        out.merge(["command": "relationships-path", "direction": "path",
            "path_policy": "unit-hop-bfs-ascending-file-id-first-occurrence-v1",
            "graph_projection": "captured-document-links-v1", "graph_nodes": "4", "graph_edges": "3", "graph_omitted_links": "1",
            "path_source_member": String(source), "path_target_member": String(target),
            "path_source_file_id": String(source + 1), "path_target_file_id": String(target + 1),
            "path_source_path": base.path(from.path, from.display), "path_target_path": base.path(to.path, to.display),
            "path_found": ids != nil, "path_hops": ids.map { String($0.count) as Any } ?? NSNull(),
            "offset": String(start), "limit": String(limit), "matching_links": String(hops), "links": rows,
            "next_offset": start + UInt64(rows.count) < hops ? String(start + UInt64(rows.count)) as Any : NSNull()
        ]) { _, next in next }
        return out
    }
    var transport: AtlasSavedTransport {
        let saved = base.savedTransport
        var result = AtlasSavedTransport(create: saved.create, run: { [self] owner, request in
            switch request {
            case .open, .info:
                guard let reply = saved.run(owner, request) else { return nil }
                return locked {
                    var out = object(reply)
                    out["accepted_relationship_generation"] = generation.map { String($0) as Any } ?? NSNull()
                    return base.encode(out)
                }
            case .prepareRelationships(let next, let links, let bytes):
                return locked {
                    precondition(links == 4096 && bytes == AtlasSavedWire.relationshipBytes && next > (generation ?? 0))
                    generation = next; operations.append("prepare:\(next)")
                    if fault == "prepare-lost" { fault = nil; return nil }
                    return base.encode(page(owner, generation: next, preparing: true))
                }
            case .relationships(let next, let direction, let member, let start, let limit):
                return locked {
                    guard generation == next, !direction.isGraph else { return nil }
                    operations.append("direct:\(next):\(direction.rawValue):\(start)")
                    return base.encode(page(owner, generation: next, direction: direction, member: member, start: start, limit: limit))
                }
            case .openRelationship(let reader, let next, let id, let side):
                guard locked({ generation == next && (1...5).contains(id) && (side == .evidence || id != 4) }) else { return nil }
                let row = link(id), ordinal = UInt64(row[side == .evidence ? "source_member" : "target_member"] as! String)!
                guard let reply = saved.run(owner, .openMember(reader: reader, member: ordinal)) else { return nil }
                var out = object(reply)
                out["command"] = "relationships-open-reader"; out["relationship_generation"] = String(next)
                out["link_id"] = String(id); out["side"] = side.rawValue
                out["evidence_precision"] = AtlasSavedWire.evidencePrecision
                for field in ["fragment_resolution", "fragment_slug", "target_range"] { out[field] = row[field] }
                let targetRange = row["target_range"] as? [String: String]
                let first = side == .target ? targetRange.flatMap { UInt64($0["start"]!) } ?? 0 : 0
                out["offset"] = String(first)
                out["selection"] = side == .evidence ? row["evidence_range"] : row["target_range"]
                out["window"] = object(base.readerTransport().window(reader, first > 128 ? first - 128 : 0, 16 * 1024))
                return locked { operations.append("open:\(next):\(id):\(side.rawValue)"); return base.encode(out) }
            default: return saved.run(owner, request)
            }
        }, cancel: saved.cancel, close: saved.close, retirementFailed: saved.retirementFailed, readerDomain: base.domain)
        result.documentationGraph = { [self] owner, request in
            let pause = locked { let value = blocked; blocked = false; return value }
            if pause { entered.signal(); precondition(resume.wait(timeout: .now() + .seconds(5)) == .success) }
            return locked {
                var out: [String: Any]
                switch request {
                case .page(let next, let direction, let member, let start, let limit):
                    guard next == generation, member < 4 else { return nil }
                    operations.append("graph:\(next):\(direction.rawValue):\(start)")
                    out = page(owner, generation: next, direction: direction, member: member,
                        start: start, limit: limit, short: shortGraphPages)
                case .path(let next, let source, let target, let start, let limit):
                    guard next == generation, source < 4, target < 4 else { return nil }
                    operations.append("path:\(next):\(source):\(target):\(start)")
                    out = path(owner, generation: next, source: source, target: target, start: start, limit: limit, short: true)
                }
                if let fault {
                    self.fault = nil
                    switch fault {
                    case "lost": return nil
                    case "policy": out["path_policy"] = "arbitrary-dfs"
                    case "generation": out["relationship_generation"] = "999"
                    case "join":
                        var rows = out["links"] as! [[String: Any]]
                        rows[0]["source_digest"] = String(repeating: "e", count: 64); out["links"] = rows
                    default: preconditionFailure("Unknown documentation fixture fault")
                    }
                }
                return base.encode(out)
            }
        }
        return result
    }
}

@main private enum AtlasSavedDocumentGraphTests {
    private static func reject(_ operation: () throws -> Void) {
        do { try operation(); preconditionFailure("Invalid documentation receipt was admitted") } catch {}
    }
    @MainActor private static func wait(_ message: String, _ ready: () -> Bool) async {
        for _ in 0..<2000 {
            if ready() { return }
            try? await Task.sleep(nanoseconds: 1_000_000)
        }
        preconditionFailure(message)
    }
    private static func wire(_ f: SavedDocumentGraphFixture, identity: AtlasSavedIdentity, members: [AtlasSavedMember]) throws {
        let parentWire = f.page(identity.owner, generation: 1, direction: .dependencies, member: 1)
        func page(_ value: [String: Any], direction: AtlasSavedDirection = .dependencies, member: UInt64 = 1) throws -> AtlasSavedRelationships {
            try AtlasSavedRelationships.decode(f.base.encode(value), identity: identity, generation: 1,
                direction: direction, member: member, start: 0, limit: 64)
        }
        let parent = try page(parentWire)
        precondition(parent.graph?.nodes == 4 && parent.graph?.edges == 3 && parent.graph?.omitted == 1 && parent.graph?.reachable == 3)
        precondition(parent.links.map(\.id) == [1, 2, 3, 5] && parent.links.map(\.graphDepth) == [1, 0, 0, 2])
        let incoming = try page(f.page(identity.owner, generation: 1, direction: .dependents, member: 2), direction: .dependents, member: 2)
        precondition(incoming.links.map(\.graphDepth) == [2, 3, 3, 1])
        let cycle = try page(f.page(identity.owner, generation: 1, direction: .cycle, member: 1), direction: .cycle)
        precondition(cycle.links.isEmpty && cycle.graph?.hasCycle == false && cycle.graph?.reachable == 0)
        for (key, value) in [("graph_projection", "captured-import-candidates-v1" as Any), ("graph_nodes", "0"),
            ("graph_edges", "5"), ("graph_omitted_links", "6"), ("graph_reachable_files", "4"),
            ("graph_has_cycle", "false"), ("offset", "1"), ("limit", "63"), ("filter_member", "0")] {
            var bad = parentWire; bad[key] = value; reject { _ = try page(bad) }
        }
        for key in ["graph_projection", "graph_nodes", "graph_edges", "graph_omitted_links", "graph_reachable_files", "graph_has_cycle", "offset", "limit"] {
            var bad = parentWire; bad.removeValue(forKey: key); reject { _ = try page(bad) }
        }
        var badDepth = parentWire, rows = parentWire["links"] as! [[String: Any]]
        rows[0]["graph_depth"] = "0"; badDepth["links"] = rows; reject { _ = try page(badDepth) }
        var unavailable = parentWire; unavailable["links"] = [f.link(4)]; reject { _ = try page(unavailable) }

        let source = try AtlasSavedDocumentPathFile(members[1]), target = try AtlasSavedDocumentPathFile(members[2])
        func route(_ value: [String: Any], start: UInt64 = 0) throws -> AtlasSavedDocumentPath {
            try AtlasSavedDocumentPath.decode(f.base.encode(value), parent: parent, source: source, target: target, start: start)
        }
        let routeWire = f.path(identity.owner, generation: 1, source: 1, target: 2)
        let path = try route(routeWire)
        precondition(path.found && path.hops == 3 && path.links.map(\.id) == [2, 1, 5])
        precondition(path.links[1].fragmentResolution == .resolved && path.links[1].targetRange?.start == 207)
        precondition(path.links.allSatisfy { $0.graphDepth == nil } && path.summary.contains("Markdown navigation"))
        let first = try route(f.path(identity.owner, generation: 1, source: 1, target: 2, short: true))
        let next = try route(f.path(identity.owner, generation: 1, source: 1, target: 2, start: 1, short: true), start: 1)
        try first.validateContinuation(next)
        precondition(first.next == 1 && next.next == 2 && path.matchesRoute(next))
        for key in ["path_policy", "path_source_member", "path_target_member", "path_source_file_id", "path_target_file_id",
            "path_source_path", "path_target_path", "path_found", "path_hops"] {
            var bad = routeWire; bad.removeValue(forKey: key); reject { _ = try route(bad) }
        }
        for (key, value) in [("command", "imports-path" as Any), ("relationship_generation", "2"),
            ("path_policy", "arbitrary-dfs"), ("path_source_member", "0"), ("path_target_file_id", "2"),
            ("path_hops", "03"), ("path_hops", 3), ("path_found", "true"), ("path_hops", "4"),
            ("graph_projection", "captured-import-candidates-v1"), ("graph_has_cycle", false),
            ("graph_reachable_files", "3"), ("filter_member", "1"), ("member_read_calls", "5"),
            ("source_limited_members", "1"), ("retained_source_payload_bytes", "1")] {
            var bad = routeWire; bad[key] = value; reject { _ = try route(bad) }
        }
        var reversed = routeWire; reversed["links"] = (routeWire["links"] as! [[String: Any]]).reversed().map { $0 }
        reject { _ = try route(reversed) }
        var wrongEvidence = routeWire, wrongRows = routeWire["links"] as! [[String: Any]]
        wrongRows[0]["source_digest"] = String(repeating: "e", count: 64); wrongEvidence["links"] = wrongRows
        reject { _ = try route(wrongEvidence) }
        let zero = try AtlasSavedDocumentPath.decode(f.base.encode(f.path(identity.owner, generation: 1, source: 1, target: 1)),
            parent: parent, source: source, target: source)
        precondition(zero.found && zero.hops == 0 && zero.links.isEmpty && zero.summary.contains("not evidence of a cycle"))
        let absent = try AtlasSavedDocumentPath.decode(f.base.encode(f.path(identity.owner, generation: 1, source: 2, target: 1)),
            parent: parent, source: target, target: source)
        precondition(!absent.found && absent.hops == nil && absent.links.isEmpty)
        reject { _ = try AtlasSavedDocumentPathFile(members[4]) }
    }

    @MainActor static func main() async throws {
        let legacyFixture = SavedRepositoryFixture(), legacy = AtlasSavedRepositoryModel(transport: legacyFixture.savedTransport)
        legacy.open(path: "/saved/repository.fcbs", accessLease: nil); await wait("Legacy archive") { !legacy.busy }
        legacy.prepareRelationships(); await wait("Legacy links") { !legacy.busy }
        legacy.selectMember(legacy.members!.items[0], from: legacy.info!.identity)
        let legacyID = legacy.relationships!.id, legacyCalls = legacyFixture.calls.count
        legacy.loadRelationships(direction: .dependencies)
        precondition(!legacy.documentationGraphAvailable && !legacy.busy && legacy.relationships?.id == legacyID
            && legacyFixture.calls.count == legacyCalls)
        legacy.close()

        let f = SavedDocumentGraphFixture(), model = AtlasSavedRepositoryModel(transport: f.transport)
        model.open(path: "/saved/repository.fcbs", accessLease: nil); await wait("Open graph archive") { !model.busy }
        let identity = model.info!.identity
        try wire(f, identity: identity, members: model.members!.items)
        model.prepareRelationships(); await wait("Build documentation inventory") { !model.busy }
        model.selectMember(model.members!.items[1], from: identity)
        model.loadRelationships(direction: .dependencies); await wait("Documentation dependencies") { !model.busy }
        let parent = model.relationships!, terminal = parent.links.first { $0.id == 5 }!
        model.explainDocumentationLink(terminal, from: parent); await wait("First path page") { !model.busy }
        let first = model.documentationPath!
        precondition(first.links.map(\.id) == [2] && first.next == 1 && model.documentationPathIsCurrent)
        for fault in ["lost", "policy", "generation"] {
            f.corrupt(fault); model.explainDocumentationLink(terminal, from: parent)
            await wait("Rejected path replacement") { !model.busy }
            precondition(model.documentationPath?.id == first.id && model.relationships?.id == parent.id)
        }
        f.corrupt("join"); model.loadDocumentationPathPage(start: 1); await wait("Changed source evidence") { !model.busy }
        precondition(model.documentationPath?.id == first.id && model.previousDocumentationPathStart == nil)
        model.loadDocumentationPathPage(start: 1); await wait("Second path page") { !model.busy }
        let second = model.documentationPath!
        precondition(second.links.map(\.id) == [1] && second.next == 2 && model.previousDocumentationPathStart == 0)
        let heading = try await model.openDocumentationPathStep(second.links[0], from: second, side: .target,
            readerTransport: f.base.readerTransport())
        precondition(heading.member.id == 3 && heading.reader.page?.start == 79 && heading.reader.canPin)
        f.blockNext(); model.loadDocumentationPathPage(start: 2)
        await wait("Path worker entered") { f.entered.wait(timeout: .now()) == .success }
        model.cancel(); precondition(model.busy && model.documentationPath?.id == second.id)
        f.resume.signal(); await wait("Canceled path drained") { !model.busy }
        precondition(model.documentationPath?.id == second.id && model.documentationPathIsCurrent)
        model.loadDocumentationPathPage(start: 2); await wait("Terminal path page") { !model.busy }
        precondition(model.documentationPath?.links.map(\.id) == [5] && model.documentationPath?.next == nil)
        model.loadDocumentationPathPage(start: model.previousDocumentationPathStart!); await wait("Previous middle page") { !model.busy }
        model.loadDocumentationPathPage(start: model.previousDocumentationPathStart!); await wait("Previous first page") { !model.busy }
        let restored = model.documentationPath!
        precondition(restored.start == 0 && restored.links.map(\.id) == [2] && model.previousDocumentationPathStart == nil)
        do {
            _ = try await model.openDocumentationPathStep(first.links[0], from: first, side: .evidence,
                readerTransport: f.base.readerTransport())
            preconditionFailure("A retired path page authorized a reader")
        } catch {}
        let source = try await model.openDocumentationPathStep(restored.links[0], from: restored, side: .evidence,
            readerTransport: f.base.readerTransport())
        precondition(source.member.id == 1 && source.reader.page?.originalHex == f.base.hex(f.base.members[1].bytes!))

        f.shortenGraphPages(); model.loadRelationships(direction: .dependencies); await wait("Short graph page") { !model.busy }
        precondition(model.documentationPath == nil && model.relationships?.links.map(\.id) == [1] && model.relationships?.next == 1)
        let short = model.relationships!
        f.corrupt("lost"); model.loadRelationships(direction: .dependencies, start: 1); await wait("Lost graph page") { !model.busy }
        precondition(model.relationships?.id == short.id && model.previousRelationshipStart == nil)
        model.loadRelationships(direction: .dependencies, start: 1); await wait("Next graph page") { !model.busy }
        precondition(model.relationships?.links.map(\.id) == [2] && model.previousRelationshipStart == 0)
        model.loadRelationships(direction: .dependencies, start: model.previousRelationshipStart!); await wait("Previous graph page") { !model.busy }
        precondition(model.relationships?.links.map(\.id) == [1] && model.previousRelationshipStart == nil)
        let requests = f.calls.count
        model.loadRelationships(direction: .dependencies, start: 64)
        precondition(!model.busy && f.calls.count == requests)
        model.selectMember(model.members!.items[4], from: identity)
        precondition(!model.busy && model.relationships == nil && !model.relationshipsAreCurrent)
        model.loadRelationships(direction: .dependencies)
        precondition(!model.busy && f.calls.count == requests, "An unavailable member became a graph root")
        model.selectMember(model.members!.items[1], from: identity); await wait("Restore captured graph root") { !model.busy }
        f.corrupt("prepare-lost"); model.prepareRelationships(); await wait("Recover accepted inventory") { !model.busy }
        precondition(model.relationshipGeneration == 2 && model.direction == .all && model.relationships?.generation == 2)
        model.loadRelationships(direction: .dependencies); await wait("Graph before close") { !model.busy }
        let finalParent = model.relationships!
        model.explainDocumentationLink(finalParent.links[0], from: finalParent); await wait("Path before close") { !model.busy }
        f.blockNext(); model.loadDocumentationPathPage(start: 1)
        await wait("Closing path entered") { f.entered.wait(timeout: .now()) == .success }
        model.close(); precondition(model.documentationPath == nil && !model.documentationPathIsCurrent)
        f.resume.signal(); await wait("Closed path drained") { !model.busy }
        precondition(source.reader.canPin && heading.reader.canPin && !f.base.calls.contains("LIVE-OPEN"))
        source.reader.offsetInput = "0"; source.reader.goToByte(); await wait("Independent source after archive close") { !source.reader.busy }
        precondition(source.reader.page?.originalHex == f.base.hex(f.base.members[1].bytes!))
        source.reader.close(); heading.reader.close()
        print("Saved documentation graph/path wire, partial coverage, actual-offset paging, exact heading/source readers, legacy capability and cancellation regressions passed")
    }
}
