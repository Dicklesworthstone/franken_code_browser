import Foundation
import Dispatch

/// Fixed raw-query envelopes exercise the production decoder, model and
/// retained-reader worker. Rust tests own byte scanning and index equivalence;
/// these vectors never substitute a Swift search engine for those paths.
private final class SavedRawSearchFixture: @unchecked Sendable {
    enum Vector { case binary, utf8, utf16le, utf16be, bomOnly, many }
    enum Fault { case rejected, lost, blocked }
    struct Scan: Sendable {
        let generation: UInt64
        let hex: String
        let counting: Bool
        let maximum, offset: UInt64
        let scope: AtlasSavedStructureScope
        let index: UInt64?
        let pin: String?
    }
    let base: SavedRepositoryFixture
    let vector: Vector
    let entered = DispatchSemaphore(value: 0), resume = DispatchSemaphore(value: 0)
    private let lock = NSLock()
    private var accepted: [UInt64: Scan] = [:]
    private var scans: [Scan] = []
    private var fault: Fault?
    private var resultFault: String?
    private var readerFault: String?
    private var blockReader = false
    init(_ vector: Vector = .binary) {
        self.vector = vector
        let bytes: [UInt8], digest: String, encoding: String
        switch vector {
        case .binary:
            bytes = [0, 255, 0, 255, 97, 110, 97, 110, 97]; encoding = "unsupported"
            digest = "42e9a43a334f8f1a2623ee945e39a1275e4b19610110c5a7c69f6fbdd294edde"
        case .utf8:
            bytes = [239, 187, 191, 240, 159, 146, 161, 255, 0]; encoding = "utf8"
            digest = "b79e52390d6c6c12e7e357b5712221d66d10cf995f7572f9535c1400bc6d7449"
        case .utf16le:
            bytes = [255, 254, 61, 216, 161, 220, 65, 0]; encoding = "utf16le"
            digest = "3b882fa2ae17273bd1a188402552f610ed06e5ad4cac4c8901dd2c55b9f72c36"
        case .utf16be:
            bytes = [254, 255, 216, 61, 220, 161, 0, 65]; encoding = "utf16be"
            digest = "48886da7210ab602517879f44794ccdf8ac427018531e5131fc8d3ad4971728a"
        case .bomOnly:
            bytes = [255, 254]; encoding = "utf16le"
            digest = "b3d510ef04275ca8e698e5b3cbb0ece3949ef9252f0cdc839e9ee347409a2209"
        case .many:
            bytes = Array(repeating: 0, count: 4101); encoding = "unsupported"
            digest = "ddb1bba753bce82c94ad297044a01b1bdebc4d906d4911ff0db510a76e38218a"
        }
        base = SavedRepositoryFixture(sourceMemberOverride: .init(
            path: Array("src/raw-".utf8) + [255] + Array(".bin".utf8), display: "src/raw-\\xff.bin",
            bytes: bytes, digest: digest, encoding: encoding))
    }
    private func locked<T>(_ work: () -> T) -> T { lock.lock(); defer { lock.unlock() }; return work() }
    var calls: [Scan] { locked { scans } }
    var memberScope: AtlasSavedStructureScope { .member(base.members[1].path) }
    func failNext(_ value: Fault) { locked { fault = value } }
    func changeNextResults(_ field: String) { locked { resultFault = field } }
    func changeNextReader(_ field: String) { locked { readerFault = field } }
    func blockNextReader() { locked { blockReader = true } }
    func offsets(_ hex: String) -> [UInt64] {
        switch (vector, hex) {
        case (.binary, "00ff"): return [0, 2]
        case (.binary, "ff00"): return [1]
        case (.binary, "616e61"): return [4, 6]
        case (.utf8, "efbbbf"): return [0]
        case (.utf8, "9f92"): return [4]
        case (.utf8, "ff00"): return [7]
        case (.utf16le, "fffe"), (.utf16be, "feff"): return [0]
        case (.bomOnly, "fe"): return [1]
        case (.utf16le, "d8"), (.utf16be, "3d"): return [3]
        case (.many, "00"): return (0..<4101).map { UInt64($0) }
        default: return []
        }
    }
    func scan(generation: UInt64 = 1, hex: String = "00ff", counting: Bool = false,
        maximum: UInt64 = 4096, offset: UInt64 = 0, scope: AtlasSavedStructureScope? = nil,
        index: UInt64? = nil, pin: String? = nil) -> Scan {
        Scan(generation: generation, hex: hex, counting: counting, maximum: maximum, offset: offset,
            scope: scope ?? memberScope, index: index, pin: pin)
    }
    private func addScope(_ scope: AtlasSavedStructureScope, to out: inout [String: Any]) {
        let members = base.members.filter { scope.includes($0.path) }
        out["scope"] = scope == .archive ? "whole-saved-archive" : scope.code == 1 ? "saved-directory" : "saved-member"
        out["scope_path_hex"] = base.hex(scope.path)
        out["scope_known_members"] = String(members.count)
        out["scope_captured_members"] = String(members.filter { $0.bytes != nil }.count)
        out["scope_membership_complete"] = scope.code == 2 ? members.count == 1 : true
    }
    func page(_ owner: UInt64 = 40, scan: Scan, start: UInt64 = 0, limit: UInt64 = 64,
        searching: Bool = false) -> [String: Any] {
        let offsets = scan.scope.includes(base.members[1].path) ? offsets(scan.hex) : []
        let total = UInt64(offsets.count), skipped = min(scan.offset, total)
        let retained = min(scan.maximum, total - skipped)
        let seen = scan.counting ? total : min(total, skipped + retained + 1)
        let more = seen > skipped + retained
        let selected = base.members.filter { scan.scope.includes($0.path) }
        let sourceBytes = selected.compactMap(\.bytes).reduce(0) { $0 + $1.count }
        let captured = selected.filter { $0.bytes != nil }.count, unavailable = selected.count - captured
        let complete = unavailable == 0 && (scan.scope.code != 2 || selected.count == 1) && (scan.counting || !more)
        let end = min(retained, start + limit)
        var out = base.header(owner, searching ? "search" : "results")
        addScope(scan.scope, to: &out)
        let member = base.members[1]
        out.merge([
            "query_generation": String(scan.generation), "needle": NSNull(), "needle_hex": scan.hex,
            "needle_bytes": String(scan.hex.utf8.count / 2), "mode": "exact-raw-bytes", "case_sensitive": true,
            "index_generation": scan.index.map { String($0) as Any } ?? NSNull(),
            "index_pin": scan.pin.map { $0 as Any } ?? NSNull(), "index_used": scan.index != nil,
            "index_policy": scan.index == nil ? "direct-verified-member-scan" : "exact-compatible-postings",
            "search_complete": complete, "count_all_matches": scan.counting, "matches_seen_exact": complete,
            "max_matches": String(scan.maximum), "retained_hits": String(retained), "matches_seen": String(seen),
            "matching_files": seen > 0 ? "1" : "0", "retained_matching_files": retained > 0 ? "1" : "0",
            "truncated": seen > retained, "result_offset": String(scan.offset), "skipped_matches": String(skipped),
            "has_more_matches": more, "next_match_offset": more && retained > 0 ? String(skipped + retained) as Any : NSNull(),
            "unavailable_files": String(unavailable), "unsupported_files": "0", "member_bytes_read": String(sourceBytes),
            "member_read_calls": String(captured), "scanned_bytes": String(sourceBytes),
            "peak_source_bytes": String(selected.compactMap(\.bytes).map(\.count).max() ?? 0),
            "index_eliminated_files": "0", "fallback_files": scan.index == nil ? "0" : String(captured),
            "posting_entries_visited": "0", "retained_source_payload_bytes": "0",
            "hits": (start..<end).map { position -> [String: Any] in
                let at = offsets[Int(skipped + position)]
                return ["hit_id": String(position + 1), "member": "1", "file_id": "2", "source_revision": "2",
                    "source_digest": member.digest!, "path": base.path(member.path, member.display),
                    "original_range": ["start": String(at), "end": String(at + UInt64(scan.hex.utf8.count / 2))]]
            },
            "next_offset": end < retained ? String(end) as Any : NSNull()
        ]) { _, new in new }
        return out
    }
    var transport: AtlasSavedTransport {
        let upstream = base.savedTransport
        return AtlasSavedTransport(create: upstream.create, run: { [self] owner, request in
            switch request {
            case .rawSearchWindow(let generation, let needle, let counting, let maximum, let offset, let scope):
                let info = try! AtlasSavedInfo.decode(upstream.run(owner, .info), handle: owner,
                    expectedPath: Array("/saved/repository.fcbs".utf8))
                let scan = self.scan(generation: generation, hex: base.hex(needle), counting: counting,
                    maximum: maximum, offset: offset, scope: scope, index: info.index?.generation, pin: info.index?.pin)
                let fault = locked { () -> Fault? in
                    scans.append(scan); let value = self.fault; self.fault = nil; return value
                }
                if case .rejected? = fault { return nil }
                if case .blocked? = fault { entered.signal(); precondition(resume.wait(timeout: .now() + .seconds(5)) == .success) }
                locked { accepted[owner] = scan }
                if case .lost? = fault { return nil }
                return base.encode(page(owner, scan: scan, searching: true))
            case .info:
                guard let reply = upstream.run(owner, request) else { return nil }
                guard let scan = locked({ accepted[owner] }) else { return reply }
                var out = try! JSONSerialization.jsonObject(with: Data(reply.utf8)) as! [String: Any]
                out["accepted_query_generation"] = String(scan.generation)
                return base.encode(out)
            case .results(let generation, let start, let limit):
                guard let scan = locked({ accepted[owner] }) else { return upstream.run(owner, request) }
                guard generation == scan.generation else { return nil }
                var out = page(owner, scan: scan, start: start, limit: limit)
                let fault = locked { () -> String? in let value = resultFault; resultFault = nil; return value }
                if let fault {
                    if fault == "mode" {
                        out["mode"] = "exact-decoded-literal"; out["needle"] = scan.hex
                        out.removeValue(forKey: "needle_hex"); out.removeValue(forKey: "needle_bytes")
                    } else if fault == "pin" { out["index_pin"] = String(repeating: "b", count: 64) }
                    else { out["scope_path_hex"] = base.hex(Array("other.bin".utf8)) }
                }
                return base.encode(out)
            case .openHit(let reader, let generation, let hit):
                guard let scan = locked({ accepted[owner] }) else { return upstream.run(owner, request) }
                guard generation == scan.generation, hit > 0 else { return nil }
                let offsets = offsets(scan.hex), position = scan.offset + hit - 1
                guard position < UInt64(offsets.count) else { return nil }
                let paused = locked { let value = blockReader; blockReader = false; return value }
                if paused { entered.signal(); precondition(resume.wait(timeout: .now() + .seconds(5)) == .success) }
                guard let reply = upstream.run(owner, .openMember(reader: reader, member: 1)) else { return nil }
                var out = try! JSONSerialization.jsonObject(with: Data(reply.utf8)) as! [String: Any]
                let start = offsets[Int(position)], end = start + UInt64(scan.hex.utf8.count / 2)
                let context = start - min(start, 132), bytes = max(4, min(UInt64(base.members[1].bytes!.count), end + 132) - context)
                guard let window = base.readerTransport().window(reader, context, bytes) else { return nil }
                out["window"] = try! JSONSerialization.jsonObject(with: Data(window.utf8))
                addScope(scan.scope, to: &out)
                var selected: [String: Any] = ["query_generation": String(generation), "hit_id": String(hit),
                    "mode": "exact-raw-bytes", "case_sensitive": true, "text": NSNull(),
                    "domain": "original-source-bytes", "original_range": ["start": String(start), "end": String(end)],
                    "needle_hex": scan.hex, "original_hex": scan.hex,
                    "index_generation": scan.index.map { String($0) as Any } ?? NSNull(),
                    "index_pin": scan.pin.map { $0 as Any } ?? NSNull(),
                    "index_policy": scan.index == nil ? "direct-verified-member-scan" : "exact-compatible-postings"]
                let fault = locked { () -> String? in let value = readerFault; readerFault = nil; return value }
                if let fault {
                    switch fault {
                    case "lost": return nil
                    case "text": selected["text"] = "decoded"
                    case "text-missing": selected.removeValue(forKey: "text")
                    case "needle": selected["needle_hex"] = "0000"
                    case "hex": selected["original_hex"] = "0000"
                    case "mode": selected["mode"] = "exact-decoded-literal"
                    case "case": selected["case_sensitive"] = false
                    case "generation": selected["query_generation"] = String(generation + 1)
                    case "index": selected["index_generation"] = "99"
                    case "pin": selected["index_pin"] = String(repeating: "b", count: 64)
                    case "policy": selected["index_policy"] = "ascii-case-variants-with-source-fallback"
                    case "scope": out["scope_path_hex"] = base.hex(Array("another.bin".utf8))
                    default: out["source_digest"] = String(repeating: "e", count: 64)
                    }
                }
                out["selection"] = selected
                return base.encode(out)
            case .clearResults:
                _ = locked { accepted.removeValue(forKey: owner) }
                return upstream.run(owner, request)
            case .search, .countedSearch, .matchingSearch, .searchWindow, .scopedSearchWindow:
                let result = upstream.run(owner, request)
                if result != nil { _ = locked { accepted.removeValue(forKey: owner) } }
                return result
            default: return upstream.run(owner, request)
            }
        }, cancel: upstream.cancel, close: upstream.close, retirementFailed: upstream.retirementFailed,
            readerDomain: upstream.readerDomain)
    }
}

enum AtlasSavedRawSearchTests {
    @MainActor private static func wait(_ label: String, _ condition: () -> Bool) async {
        for _ in 0..<2000 {
            if condition() { return }
            try? await Task.sleep(nanoseconds: 1_000_000)
        }
        preconditionFailure(label)
    }
    private static func rejected(_ label: String, _ work: () throws -> Void) {
        do { try work(); preconditionFailure(label) } catch { }
    }
    @MainActor private static func prepared(_ f: SavedRawSearchFixture, hex: String = "00ff",
        count: Bool = false) async -> AtlasSavedRepositoryModel {
        let model = AtlasSavedRepositoryModel(transport: f.transport)
        model.open(path: "/saved/repository.fcbs", accessLease: nil)
        await wait("raw fixture archive did not open") { !model.busy }
        model.searchMode = .hexBytes; model.structureScope = f.memberScope
        model.searchInput = hex; model.countAllMatches = count; model.search()
        await wait("raw search did not finish") { !model.busy }
        precondition(model.searchPage?.isRaw == true && model.searchIsCurrent)
        return model
    }
    @MainActor static func run() async throws {
        try admissionAndWireContracts()
        try await rawReadersKeepExactBytesWithoutTextClaims()
        try await pagesWindowsAndIndexProofStayFrozen()
        try await lostFailedAndCanceledSearchesDoNotReplay()
        await forgedReadersAndCanceledHandoffsRetire()
    }
    private static func admissionAndWireContracts() throws {
        precondition(AtlasSavedSearchWire.rawNeedle("00 FF\t61\n") == [0, 255, 97])
        precondition(AtlasSavedSearchWire.rawNeedleHex("00 FF\t61\n") == "00ff61")
        precondition(AtlasSavedSearchWire.rawNeedle(String(repeating: "ff", count: 1024))?.count == 1024)
        for input in ["", " ", "f", "f f", "0x00", "gg", "00\0", "00\u{a0}ff", "ＦＦ", String(repeating: "ff", count: 1025)] {
            precondition(AtlasSavedSearchWire.rawNeedle(input) == nil, "invalid hex draft was admitted")
        }
        let f = SavedRawSearchFixture()
        let identity = try AtlasSavedInfo.decode(f.base.encode(f.base.info(40)), handle: 40,
            expectedPath: Array("/saved/repository.fcbs".utf8)).identity
        let scan = f.scan(counting: true), valid = f.page(scan: scan)
        func decode(_ object: [String: Any], raw: Bool? = true) throws -> AtlasSavedSearchPage {
            try AtlasSavedSearchPage.decode(f.base.encode(object), identity: identity, generation: 1,
                needle: "00ff", start: 0, limit: 64, countAllMatches: true, scope: f.memberScope, rawBytes: raw)
        }
        let page = try decode(valid)
        precondition(page.complete && page.seen == 2 && page.hits.map(\.start) == [0, 2] && page.needle == "00ff")
        rejected("raw receipt satisfied a text request") { _ = try decode(valid, raw: false) }
        for field in ["needle", "needle_hex", "needle_bytes", "mode", "case_sensitive", "index_policy",
                      "index_used", "count_all_matches", "max_matches", "matches_seen_exact", "result_offset",
                      "skipped_matches", "next_match_offset", "has_more_matches"] {
            var bad = valid; bad.removeValue(forKey: field)
            rejected("raw receipt omitted \(field)") { _ = try decode(bad) }
        }
        for (field, value) in [("needle", "00ff"), ("needle_hex", "00FF"), ("needle_bytes", "1"),
                               ("needle_hex", "00f"), ("mode", "exact-decoded-literal"),
                               ("index_policy", "ascii-case-variants-with-source-fallback"), ("unsupported_files", "1")] {
            var bad = valid; bad[field] = value
            rejected("raw receipt admitted wrong \(field)") { _ = try decode(bad) }
        }
        var bad = valid; bad["case_sensitive"] = false
        rejected("raw receipt admitted lowercase policy") { _ = try decode(bad) }
        bad = valid
        for field in ["scope", "scope_path_hex", "scope_known_members", "scope_captured_members", "scope_membership_complete"] {
            bad.removeValue(forKey: field)
        }
        rejected("raw receipt inferred an omitted scope") { _ = try decode(bad) }
        var rows = valid["hits"] as! [[String: Any]]
        rows[0]["original_range"] = ["start": "0", "end": "1"]; bad = valid; bad["hits"] = rows
        rejected("raw hit changed byte length") { _ = try decode(bad) }
        let probe = try AtlasSavedSearchPage.decode(f.base.encode(f.page(scan: f.scan(counting: true, maximum: 0))),
            identity: identity, generation: 1, needle: "00ff", start: 0, limit: 64, rawBytes: true)
        precondition(probe.counting.exact && probe.retained == 0 && probe.seen == 2 && probe.window.next == nil)
    }
    @MainActor private static func rawReadersKeepExactBytesWithoutTextClaims() async throws {
        for (vector, needles) in [(SavedRawSearchFixture.Vector.binary, ["00ff", "ff00", "616e61"]),
            (.utf8, ["efbbbf", "9f92", "ff00"]), (.utf16le, ["fffe", "d8"]), (.utf16be, ["feff", "3d"])] {
            let f = SavedRawSearchFixture(vector), model = await prepared(f, hex: needles[0])
            var readers: [AtlasSavedReaderCapture] = []
            for hex in needles {
                model.searchInput = hex; model.search()
                await wait("raw vector did not search") { !model.busy }
                let page = model.searchPage!, hit = page.hits[0]
                let reader = try await model.openHit(hit, from: page, readerTransport: f.base.readerTransport())
                precondition(reader.match?.originalHex == hex && reader.match?.kind == .originalBytes)
                precondition(reader.match?.start == hit.start && reader.match?.end == hit.end && reader.canUseMatch)
                precondition(reader.reader.page?.selection == nil && reader.reader.page?.identity.encoding == f.base.members[1].encoding)
                if hex == "efbbbf" || hex == "fffe" || hex == "feff" {
                    precondition(reader.reader.page!.start >= hit.end, "BOM bytes must not be fabricated as visible decoded text")
                }
                let original = f.base.hex(f.base.members[1].bytes![Int(hit.start)..<Int(hit.end)])
                precondition(original == reader.match!.originalHex)
                readers.append(reader)
            }
            let last = readers.last!, witness = last.match!
            var corrupt = witness.originalHex; corrupt.replaceSubrange(corrupt.startIndex..<corrupt.index(corrupt.startIndex, offsetBy: 2), with: "7f")
            rejected("raw witness ignored visible-byte disagreement") {
                try AtlasSavedMatchEvidence(identity: witness.identity, start: witness.start, end: witness.end,
                    originalHex: corrupt, kind: .originalBytes).validate(last.reader.page!)
            }
            model.clearSearch(); await wait("raw clear did not drain") { !model.busy }
            precondition(model.searchPage == nil && model.queryGeneration == nil)
            model.closeArchive()
            for reader in readers {
                precondition(reader.canUseMatch && reader.reader.canPin)
                let handle = try await reader.withMatchReader { $0 }
                precondition(handle == reader.reader.page!.identity.owner)
                reader.reader.close()
            }
            precondition(!f.base.calls.contains("LIVE-OPEN"))
            model.close()
        }
        let bom = SavedRawSearchFixture(.bomOnly), model = await prepared(bom, hex: "fe")
        let page = model.searchPage!
        let reader = try await model.openHit(page.hits[0], from: page, readerTransport: bom.base.readerTransport())
        precondition(reader.reader.page!.start == 2 && reader.reader.page!.end == 2 && reader.reader.page!.text.isEmpty)
        precondition(reader.match!.start == 1 && reader.match!.end == 2 && reader.match!.originalHex == "fe" && reader.canUseMatch)
        reader.reader.close(); model.close()
    }
    @MainActor private static func pagesWindowsAndIndexProofStayFrozen() async throws {
        let f = SavedRawSearchFixture(.many), model = await prepared(f, hex: "00", count: true)
        let first = model.searchPage!
        precondition(first.complete && first.seen == 4101 && first.retained == 4096 && first.window.next == 4096)
        model.loadSearchResults(start: 64, from: first)
        await wait("raw metadata page did not load") { !model.busy }
        precondition(model.searchPage!.start == 64 && model.searchPage!.hits[0].start == 64 && f.calls.count == 1)
        let before = model.searchPage!
        f.changeNextResults("mode"); model.loadSearchResults(start: 128, from: before)
        await wait("changed raw result mode did not finish") { !model.busy }
        precondition(model.searchPage!.start == 64 && model.searchPage!.isRaw)
        model.searchMode = .literal
        precondition(!model.searchIsCurrent)
        model.searchMode = .hexBytes; model.searchInput = " 00\n"; model.searchCaseSensitive = false
        precondition(model.searchIsCurrent, "hex formatting and an irrelevant text option must not change the byte query")
        model.loadSearchWindow(offset: 4096, from: before)
        await wait("later raw window did not finish") { !model.busy }
        let last = model.searchPage!
        precondition(last.window.offset == 4096 && last.hits.count == 5 && last.hits[0].start == 4096)
        precondition(last.complete && last.seen == 4101 && last.retained == 5 && f.calls.count == 2)
        model.loadSearchWindow(offset: 0, from: last)
        await wait("first raw window did not return") { !model.busy }
        precondition(model.searchPage!.window.offset == 0 && f.calls.count == 3)
        model.close()

        let indexed = SavedRawSearchFixture(), owner = await prepared(indexed)
        let pin = String(repeating: "a", count: 64)
        owner.indexPinInput = pin; owner.attachIndex(path: "/saved/index.fcbd", pin: pin, accessLease: nil)
        await wait("raw index did not attach") { !owner.busy }
        owner.search(); await wait("indexed raw search did not finish") { !owner.busy }
        let page = owner.searchPage!
        precondition(page.indexGeneration == 1 && page.indexPin == pin)
        owner.detachIndex(); await wait("raw index did not detach") { !owner.busy }
        let reader = try await owner.openHit(page.hits[0], from: page, readerTransport: indexed.base.readerTransport())
        if case .rawHit(_, _, _, _, let generation, let retainedPin) = reader.origin {
            precondition(generation == 1 && retainedPin == pin)
        } else { preconditionFailure("raw reader lost its query mode") }
        owner.searchMode = .expression; owner.searchInput = "ana +banana"; owner.search()
        await wait("independent expression did not finish") { !owner.busy }
        precondition(owner.expressionGeneration == 1 && owner.queryGeneration == page.generation)
        owner.searchMode = .literal; owner.searchInput = "ana"; owner.search()
        await wait("text replacement did not finish") { !owner.busy }
        precondition(owner.searchPage?.isRaw == false && reader.canUseMatch && owner.expressionGeneration == 1)
        reader.reader.close(); owner.close()
    }
    @MainActor private static func lostFailedAndCanceledSearchesDoNotReplay() async throws {
        let f = SavedRawSearchFixture(), model = await prepared(f)
        let first = model.searchPage!
        let reader = try await model.openHit(first.hits[0], from: first, readerTransport: f.base.readerTransport())
        f.failNext(.rejected); model.searchInput = "ff00"; model.search()
        await wait("rejected raw search did not recover") { !model.busy }
        precondition(model.searchPage!.generation == first.generation && model.searchPage!.needle == "00ff" && !model.searchIsCurrent)
        f.failNext(.lost); model.search()
        await wait("lost raw search did not recover") { !model.busy }
        precondition(model.searchPage!.needle == "ff00" && model.searchIsCurrent && f.calls.count == 3)
        let old = model.searchPage!
        model.structureScope = .directory(Array("other".utf8)); precondition(!model.searchIsCurrent)
        model.loadSearchResults(start: 0, from: old)
        precondition(!model.busy)
        model.structureScope = f.memberScope; model.searchInput = "616e61"; f.failNext(.blocked); model.search()
        await wait("raw search did not enter") { f.entered.wait(timeout: .now()) == .success }
        model.cancel(); precondition(model.busy && !model.canOperate)
        f.resume.signal(); await wait("canceled raw search did not drain") { !model.busy }
        precondition(model.searchPage!.needle == "616e61" && model.searchPage!.isRaw && f.calls.count == 4)
        precondition(reader.canUseMatch && reader.match!.originalHex == "00ff")
        model.searchInput = "f f"; let count = f.calls.count; model.search()
        precondition(!model.busy && f.calls.count == count)
        reader.reader.close(); model.close()
    }
    @MainActor private static func forgedReadersAndCanceledHandoffsRetire() async {
        for field in ["text", "text-missing", "needle", "hex", "mode", "case", "generation",
                      "index", "pin", "policy", "scope", "digest", "lost"] {
            let f = SavedRawSearchFixture(), model = await prepared(f), page = model.searchPage!
            f.changeNextReader(field)
            do {
                _ = try await model.openHit(page.hits[0], from: page, readerTransport: f.base.readerTransport())
                preconditionFailure("forged raw reader \(field) was admitted")
            } catch { }
            await wait("forged raw reader did not retire") { f.base.calls.contains("reader-close:100") }
            precondition(model.searchPage!.hasSameSummary(as: page) && model.searchIsCurrent)
            model.close()
        }
        for close in [false, true] {
            let f = SavedRawSearchFixture(), model = await prepared(f), page = model.searchPage!
            f.blockNextReader()
            let task = Task { try await model.openHit(page.hits[0], from: page, readerTransport: f.base.readerTransport()) }
            await wait("raw handoff did not enter") { f.entered.wait(timeout: .now()) == .success }
            if close { model.close() } else { task.cancel(); model.cancel() }
            precondition(!f.base.calls.contains("reader-close:100"), "destination retired before entered native work drained")
            f.resume.signal()
            do { _ = try await task.value; preconditionFailure("canceled raw reader was published") } catch { }
            await wait("canceled raw reader did not retire") { f.base.calls.contains("reader-close:100") }
            if !close { precondition(model.searchPage!.hasSameSummary(as: page)); model.close() }
        }
    }
}
