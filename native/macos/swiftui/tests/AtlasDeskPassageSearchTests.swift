import Foundation
import Dispatch

// Production wire/model/lifecycle tests with explicit scripted search receipts.
// These fixtures do not qualify Rust matching, AppKit presentation or hardware.
private final class PassageSearchFixture: @unchecked Sendable {
    let owner: UInt64 = (1 << 54) + 3
    let base: UInt64 = (1 << 40) + 7
    private let lock = NSLock()
    private var revision: UInt64 = 1
    private var sequence: UInt64 = 1
    private var last: UInt64 = 0
    private var accepted: Query?
    private var removed = false
    private var reject = false
    private var lose = false
    private var loseClear = false
    private var canceled = false
    private var failedState = false
    private var gate: (DispatchSemaphore, DispatchSemaphore)?
    private var calls = 0
    private var reads = 0
    private var closes = 0
    var pageSize = 64
    var limited = false
    private struct Query {
        let generation, scopeGeneration, scopeRevision, start: UInt64
        let mode: AtlasDeskPassageSearchMode
        let exact: Bool
        let payload: [UInt8]
        let entries: [[String: Any]]
    }
    private func locked<T>(_ work: () -> T) -> T { lock.lock(); defer { lock.unlock() }; return work() }
    private func encode(_ value: [String: Any]) -> String {
        String(decoding: try! JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]), as: UTF8.self)
    }
    private func range(_ a: UInt64, _ b: UInt64) -> [String: String] { ["start": String(a), "end": String(b)] }
    private func header(_ command: String) -> [String: Any] {
        ["schema": "fcb.reading-desk/1", "status": "ok", "owner": String(owner), "command": command,
         "model_revision": String(revision), "last_attempt": String(revision), "additional_source_bytes_read": "0", "native_presented": false]
    }
    private func error(_ code: String) -> String {
        encode(["schema": "fcb.reading-desk/1", "status": "error", "owner": String(owner), "error": ["code": code]])
    }
    private func observation(_ raw: Bool) -> [String: Any] {
        let start = base + (raw ? 1000 : 0), count: UInt64 = raw ? 3 : 140
        return ["observation": raw ? "2" : "1", "origin_owner": String(owner + 1), "origin_file": raw ? "4" : "3",
            "origin_observation": "9", "path": raw ? "raw.bin" : "source.rs", "path_hex": raw ? "ff00" : "612e7273",
            "encoding": raw ? "unselected" : "utf16le", "consistency": "host-supplied-sequence",
            "extent_sha256": String(repeating: raw ? "b" : "a", count: 64), "captured_range": range(start, start + count),
            "observed_length": String(start + count + 100), "final_observed_length": NSNull(),
            "capture_kind": "observed-extent", "whole_file_immutable": false, "source_reopened": false]
    }
    private func passage(_ raw: Bool) -> [String: Any] {
        let start = base + (raw ? 1000 : 0), count: UInt64 = raw ? 3 : 140
        return ["passage": raw ? "12" : "11", "observation": raw ? "2" : "1", "update_sequence": String(sequence),
            "label": raw ? "Raw evidence" : "Text evidence", "body": sequence == 1 ? "Saved note" : "Changed note",
            "selection": range(start, start + count), "passage_kind": raw ? "original-bytes" : "decoded-text"]
    }
    private func entries() -> [[String: Any]] {
        (removed ? [true] : [false, true]).enumerated().map { index, raw in
            ["passage_index": String(index), "observation": observation(raw), "passage": passage(raw)]
        }
    }
    private func state() -> String {
        var value = header("state")
        value.merge(["persistence": "explicit-checkpoint", "autosave": false, "retained_sources": removed ? "1" : "2",
            "retained_source_bytes": removed ? "3" : "143", "panes": [], "bookmarks": [], "active_pane": NSNull(),
            "can_go_back": false, "can_go_forward": false, "observations": removed ? [observation(true)] : [observation(false), observation(true)],
            "observed_passages": removed ? [passage(true)] : [passage(false), passage(true)],
            "last_capture_query_attempt": "999", "accepted_capture_query_generation": NSNull(), "capture_query_retains_sources": false,
            "last_passage_query_attempt": String(last), "accepted_passage_query_generation": accepted.map { String($0.generation) } as Any? ?? NSNull()
        ]) { _, new in new }
        return encode(value)
    }
    private func raw(_ entry: [String: Any]) -> Bool {
        (entry["passage"] as! [String: Any])["passage_kind"] as! String == "original-bytes"
    }
    private func witnesses(_ query: Query) -> [[String: Any]] {
        var result: [[String: Any]] = []
        for (index, entry) in query.entries.enumerated() {
            if limited { continue }
            let isRaw = raw(entry)
            if query.mode == .text && isRaw { continue }
            let count = isRaw ? 2 : 70
            for n in 0..<count {
                let start = base + (isRaw ? 1000 + UInt64(n * 2) : UInt64(n * 2) + (query.mode == .bytes ? 1 : 0))
                let width: UInt64 = query.mode == .bytes ? 1 : 2
                result.append(["hit": "0", "passage_index": String(index), "scope_occurrence_id": String(result.count + 1),
                    "passage_occurrence_id": String(n + 1), "original_range": range(start, start + width),
                    "original_hex": query.mode == .bytes ? "00" : "6100",
                    "matched_text": query.mode == .bytes ? NSNull() : "a" as Any,
                    "text_range": query.mode == .bytes ? NSNull() : range(UInt64(n), UInt64(n + 1)) as Any])
            }
        }
        return result
    }
    private func report(_ query: Query, command: String) -> String {
        let all = witnesses(query), first = min(Int(query.start), all.count), end = min(all.count, first + pageSize)
        let hits = all[first..<end].enumerated().map { index, hit -> [String: Any] in
            var row = hit; row["hit"] = String(index); return row
        }
        var scanned: UInt64 = 0, excluded = 0, complete = 0, unavailable = 0
        let entries = query.entries.enumerated().map { index, entry -> [String: Any] in
            var value = entry
            let isRaw = raw(entry), ignored = query.mode == .text && isRaw
            let count = all.filter { $0["passage_index"] as! String == String(index) }.count
            let read = ignored || limited ? 0 : (isRaw ? 3 : (query.mode == .bytes ? 140 : 70))
            scanned += UInt64(read)
            let status = ignored ? "excluded-byte-passage" : (limited ? "scan-byte-limit" : "complete")
            if ignored { excluded += 1 } else if limited { unavailable += 1 } else { complete += 1 }
            value["state"] = status; value["search_complete"] = status == "complete"
            value["matches_seen"] = String(count); value["scanned_bytes"] = String(read)
            value["skipped_matches"] = String(all.prefix(first).filter { $0["passage_index"] as! String == String(index) }.count)
            value["retained_hits"] = String(hits.filter { $0["passage_index"] as! String == String(index) }.count)
            return value
        }
        var value = header(command)
        value.merge(["query_generation": String(query.generation), "scope_generation": String(query.scopeGeneration),
            "scope_model_revision": String(query.scopeRevision), "scope": "kept-passage-selections",
            "occurrence_basis": "passage-occurrences-in-frozen-order", "mode": query.mode.wireMode(caseSensitive: query.exact),
            "needle": query.mode == .bytes ? NSNull() : String(decoding: query.payload, as: UTF8.self) as Any,
            "needle_hex": query.mode == .bytes ? AtlasDeskPassageSearchTransport.hex(query.payload) as Any : NSNull(),
            "case_sensitive": query.exact, "count_all_matches": true, "retained_limit": "64", "max_scan_bytes": "33554432",
            "page_start_after": String(query.start), "skipped_matches": String(first), "scanned_bytes": String(scanned),
            "matches_seen": String(all.count), "retained_hits": String(hits.count), "passage_count": String(entries.count),
            "complete_passages": String(complete), "excluded_passages": String(excluded), "unavailable_passages": String(unavailable),
            "unexamined_passages": "0", "scan_input": query.mode == .bytes ? "original-bytes" : "decoded-utf8",
            "has_more_matches": end < all.count, "next_start_after": end < all.count && !hits.isEmpty ? String(end) as Any : NSNull(),
            "search_complete": !limited, "match_count_complete": !limited, "rows_truncated": all.count > hits.count,
            "passages": entries, "hits": hits]) { _, new in new }
        return encode(value)
    }
    var transport: AtlasReadingDeskTransport {
        AtlasReadingDeskTransport(create: { [self] in owner }, run: { [self] _, request in
            locked {
                if case .state = request { reads += 1; if failedState { failedState = false; return nil } }
                return state()
            }
        }, cancel: { [self] _ in locked { canceled = true }; return true },
        close: { [self] _ in locked { closes += 1 }; return true }, retirementFailed: { fatalError("retirement refused") },
        observed: AtlasDeskObservedTransport(domain: UUID(), keep: { _,_,_,_,_,_,_ in nil }, read: { _,_,_ in nil },
            edit: { _,_,_,_,_,_,_ in nil }, forget: { _,_,_,_,_ in nil }),
        passageSearch: AtlasDeskPassageSearchTransport(begin: { [self] _, expected, generation, mode, exact, payload in
            let wait = locked { () -> (DispatchSemaphore, DispatchSemaphore)? in let v = gate; gate = nil; return v }
            wait?.0.signal(); wait?.1.wait()
            return locked {
                precondition(expected == revision && generation > last)
                last = generation; calls += 1
                if canceled { canceled = false; return error("DESK_CANCELED") }
                if reject { reject = false; return error("QUERY_EMPTY") }
                let q = Query(generation: generation, scopeGeneration: generation, scopeRevision: revision,
                    start: 0, mode: mode, exact: exact, payload: payload, entries: entries())
                accepted = q
                if lose { lose = false; return nil }
                return report(q, command: "find-passages")
            }
        }, next: { [self] _, expected, generation, replacement in
            locked {
                guard expected == revision, let q = accepted, q.generation == generation else { return error("DESK_STALE_QUERY") }
                precondition(replacement > last); last = replacement; calls += 1
                let next = Query(generation: replacement, scopeGeneration: q.scopeGeneration, scopeRevision: q.scopeRevision,
                    start: q.start + UInt64(pageSize), mode: q.mode, exact: q.exact, payload: q.payload, entries: q.entries)
                accepted = next; return report(next, command: "find-passages-next")
            }
        }, read: { [self] _, expected, generation, index in
            locked { readHit(expected, generation, index) }
        }, clear: { [self] _, expected, generation in
            locked {
                guard expected == revision, accepted?.generation == generation else { return error("DESK_STALE_QUERY") }
                accepted = nil
                if loseClear { loseClear = false; return nil }
                var v = header("clear-passage-query"); v["query_generation"] = String(generation)
                v["accepted_passage_query_generation"] = NSNull(); return encode(v)
            }
        }))
    }
    private func readHit(_ expected: UInt64, _ generation: UInt64, _ index: UInt64) -> String {
        guard expected == revision, let q = accepted, q.generation == generation else { return error("DESK_STALE_QUERY") }
        let all = witnesses(q), offset = Int(q.start + index)
        guard offset < all.count, index < UInt64(pageSize) else { return error("DESK_MISSING_HIT") }
        var hit = all[offset]; hit["hit"] = String(index)
        let entry = q.entries[Int(hit["passage_index"] as! String)!], isRaw = raw(entry)
        let old = entry["passage"] as! [String: Any]
        guard old["update_sequence"] as! String == String(sequence), !(removed && !isRaw) else { return error("DESK_STALE_QUERY") }
        var v = header("read-passage-hit")
        v["query_generation"] = String(generation); v["match"] = hit
        v["observation"] = observation(isRaw); v["passage"] = passage(isRaw)
        v["passage_kind"] = isRaw ? "original-bytes" : "decoded-text"
        v["text"] = isRaw ? NSNull() : String(repeating: "a", count: 70) as Any
        v["contains_replacements"] = isRaw ? NSNull() : false as Any
        v["text_unavailable_reason"] = isRaw ? "original-bytes" as Any : NSNull()
        v["original_hex"] = isRaw ? "00ff00" : String(repeating: "6100", count: 70)
        v["capture_kind"] = "observed-extent"; v["whole_file_immutable"] = false; v["source_reopened"] = false
        return encode(v)
    }
    func edited() { locked { sequence += 1; revision += 1 } }
    func forgetText() { locked { removed = true; revision += 1 } }
    func rejectNext() { locked { reject = true } }
    func loseNext() { locked { lose = true } }
    func loseNextClear() { locked { loseClear = true } }
    func failStateRead() { locked { failedState = true } }
    func retireQuery() { locked { accepted = nil } }
    func gateNext(_ entered: DispatchSemaphore, _ resume: DispatchSemaphore) { locked { gate = (entered, resume) } }
    var queryCalls: Int { locked { calls } }
    var stateReads: Int { locked { reads } }
    var closeCount: Int { locked { closes } }
    var currentState: String { locked { state() } }
    var currentPage: String { locked { report(accepted!, command: "find-passages") } }
    func currentRead(_ index: UInt64 = 0) -> String { locked { readHit(revision, accepted!.generation, index) } }
}

@main private enum AtlasDeskPassageSearchTests {
    @MainActor private static func settle(_ model: AtlasReadingDeskModel) async {
        for _ in 0..<3000 {
            if !model.busy { return }
            try? await Task.sleep(for: .milliseconds(1))
        }
        preconditionFailure("Desk worker did not finish")
    }
    @MainActor private static func open(_ f: PassageSearchFixture) async -> AtlasReadingDeskModel {
        let model = AtlasReadingDeskModel(transport: f.transport)
        model.start(); await settle(model)
        precondition(model.state?.owner == f.owner && model.supportsPassageSearch && !model.supportsSearch)
        model.passageSearchQuery = "a"; model.findKeptPassages(); await settle(model)
        return model
    }
    private static func patch(_ json: String, _ edit: (inout [String: Any]) -> Void) -> String {
        var v = try! JSONSerialization.jsonObject(with: Data(json.utf8)) as! [String: Any]; edit(&v)
        return String(decoding: try! JSONSerialization.data(withJSONObject: v), as: UTF8.self)
    }
    @MainActor static func main() async throws {
        precondition(AtlasDeskPassageSearchTransport.payload("00 FF\n61", mode: .bytes) == [0, 255, 97])
        for value in ["", " ", "0", "0x00", "gg", String(repeating: "00", count: 1025)] {
            precondition(AtlasDeskPassageSearchTransport.payload(value, mode: .bytes) == nil)
        }
        precondition(AtlasDeskPassageSearchTransport.payload("a\0😀", mode: .text) == Array("a\0😀".utf8))
        let legacyFixture = PassageSearchFixture(), legacyTransport = legacyFixture.transport
        let legacy = AtlasReadingDeskModel(transport: AtlasReadingDeskTransport(create: legacyTransport.create,
            run: legacyTransport.run, cancel: legacyTransport.cancel, close: legacyTransport.close,
            retirementFailed: legacyTransport.retirementFailed, observed: legacyTransport.observed))
        legacy.start(); await settle(legacy); legacy.passageSearchQuery = "a"; legacy.findKeptPassages()
        precondition(!legacy.supportsPassageSearch && !legacy.canFindKeptPassages && legacyFixture.queryCalls == 0)
        legacy.close()
        let f = PassageSearchFixture(), model = await open(f)
        let first = model.passageSearchPage!
        precondition(first.generation == 1 && first.complete && first.hits.count == 64 && first.matchesSeen == 70
            && first.excludedPassages == 1 && first.nextStartAfter == 64)
        let text = try await model.readPassageSearchHit(generation: first.generation, index: 0)
        precondition(text.page.target.passage.kind == .text && text.before == "" && text.matched == "a"
            && text.after?.utf8.count == 69 && text.hit.original_range.start == f.base)
        model.findNextPassageWindow(); await settle(model)
        let next = model.passageSearchPage!
        precondition(next.hits.count == 6 && next.hits[0].passage_occurrence_id.value == 65
            && next.hits[0].original_range.start == f.base + 128 && next.nextStartAfter == nil)
        precondition(!model.canReadPassageSearchHit(generation: first.generation, index: 0))
        let later = try await model.readPassageSearchHit(generation: next.generation, index: 0)
        precondition(later.before?.utf8.count == 64 && later.after?.utf8.count == 5)
        model.passageSearchMode = .bytes; model.passageSearchQuery = "00"; model.findKeptPassages(); await settle(model)
        let raw = model.passageSearchPage!
        precondition(raw.complete && raw.matchesSeen == 72 && raw.excludedPassages == 0)
        let split = try await model.readPassageSearchHit(generation: raw.generation, index: 0)
        precondition(split.page.target.passage.kind == .text && split.byteWindow != nil && split.matched == nil
            && split.hit.original_range.start == f.base + 1 && split.hit.original_hex == "00")
        do {
            let malformed = patch(f.currentRead()) { value in
                var hit = value["match"] as! [String: Any]; hit["matched_text"] = ""; value["match"] = hit
            }
            _ = try AtlasDeskPassageSearchFocus.decode(malformed, state: model.state!, result: raw, hit: raw.hits[0])
            preconditionFailure("An empty text field replaced the required null for a byte match")
        } catch AtlasReadingDeskError.invalidResponse { }
        model.findNextPassageWindow(); await settle(model)
        let rawLater = model.passageSearchPage!
        let binary = try await model.readPassageSearchHit(generation: rawLater.generation, index: 6)
        precondition(binary.page.target.passage.kind == .bytes && binary.page.target.observation.encoding == "unselected"
            && binary.page.text == nil && binary.hit.original_range.start == f.base + 1000)
        f.edited(); model.reload(); await settle(model)
        precondition(!model.canReadPassageSearchHit(generation: rawLater.generation, index: 6))
        model.findKeptPassages(); await settle(model)
        let accepted = model.passageSearchPage!.generation
        f.rejectNext(); model.findKeptPassages(); await settle(model)
        precondition(model.passageSearchPage?.generation == accepted && model.passageSearchAuthorityVerified)
        let beforeLoss = f.queryCalls
        f.loseNext(); model.findKeptPassages(); await settle(model)
        precondition(f.queryCalls == beforeLoss + 1 && model.passageSearchPage?.generation == accepted
            && !model.passageSearchAuthorityVerified && f.stateReads > 0)
        model.findKeptPassages(); await settle(model)
        f.loseNext(); f.failStateRead(); model.findKeptPassages(); await settle(model)
        precondition(!model.passageSearchAuthorityVerified)
        model.reload(); await settle(model)
        precondition(!model.passageSearchAuthorityVerified)
        model.findKeptPassages(); await settle(model)
        f.loseNextClear(); model.clearPassageSearch(); await settle(model)
        precondition(model.passageSearchPage == nil && model.state?.observedPassages.count == 2)
        model.close()

        let short = PassageSearchFixture(); short.pageSize = 2
        let shortened = await open(short)
        precondition(shortened.passageSearchPage?.nextStartAfter == 2)
        shortened.findNextPassageWindow(); await settle(shortened)
        precondition(shortened.passageSearchPage?.hits[0].passage_occurrence_id.value == 3)
        short.forgetText(); shortened.reload(); await settle(shortened)
        precondition(!shortened.canReadPassageSearchHit(generation: shortened.passageSearchPage!.generation, index: 0))
        shortened.findKeptPassages(); await settle(shortened)
        precondition(shortened.passageSearchPage?.complete == true && shortened.passageSearchPage?.matchesSeen == 0
            && shortened.passageSearchPage?.excludedPassages == 1)
        shortened.close()

        let wire = PassageSearchFixture(), wireModel = await open(wire)
        let state = wireModel.state!, page = wireModel.passageSearchPage!
        let corruptions: [(inout [String: Any]) -> Void] = [
            { $0["scope"] = "open-desk-captures" }, { $0["additional_source_bytes_read"] = "1" },
            { $0["scanned_bytes"] = "1" }, { $0["needle_hex"] = "61" },
            { $0["excluded_passages"] = "0" }, { $0["query_generation"] = "01" },
            { value in var hits = value["hits"] as! [[String: Any]]; hits[0].removeValue(forKey: "matched_text"); value["hits"] = hits },
            { value in var hits = value["hits"] as! [[String: Any]]; hits[0]["original_range"] = ["start": "0", "end": "2"]; value["hits"] = hits },
            { value in var hits = value["hits"] as! [[String: Any]]; hits[0]["original_hex"] = "610"; value["hits"] = hits }
        ]
        for corrupt in corruptions {
            do {
                _ = try AtlasDeskPassageSearchPage.decode(patch(wire.currentPage, corrupt), state: state,
                    generation: page.generation, mode: .text, caseSensitive: true, payload: [97])
                preconditionFailure("Malformed passage search receipt accepted")
            } catch AtlasReadingDeskError.invalidResponse { }
        }
        do {
            let bad = patch(wire.currentRead()) { value in
                var hit = value["match"] as! [String: Any]; hit["text_range"] = ["start": "1", "end": "2"]; value["match"] = hit
            }
            _ = try AtlasDeskPassageSearchFocus.decode(bad, state: state, result: page, hit: page.hits[0])
            preconditionFailure("Wrong occurrence focus accepted")
        } catch AtlasReadingDeskError.invalidResponse { }
        wire.retireQuery()
        do {
            _ = try await wireModel.readPassageSearchHit(generation: page.generation, index: 0)
            preconditionFailure("A retired host query opened a saved hit")
        } catch AtlasReadingDeskError.engine(let code) { precondition(code == "DESK_STALE_QUERY") }
        precondition(!wireModel.passageSearchAuthorityVerified)
        wireModel.close()
        let lower = PassageSearchFixture(), lowerModel = await open(lower)
        lowerModel.passageSearchQuery = "A"; lowerModel.passageSearchCaseSensitive = false
        lowerModel.findKeptPassages(); await settle(lowerModel)
        precondition(lowerModel.passageSearchPage?.caseSensitive == false && lowerModel.passageSearchPage?.hits[0].text == "a")
        _ = try await lowerModel.readPassageSearchHit(generation: lowerModel.passageSearchPage!.generation, index: 0)
        lowerModel.close()
        let partial = PassageSearchFixture(); partial.limited = true
        let partialModel = await open(partial)
        precondition(partialModel.passageSearchPage?.complete == false && partialModel.passageSearchPage?.unavailablePassages == 1)
        partialModel.close()

        let draining = PassageSearchFixture(), drainingModel = await open(draining)
        let entered = DispatchSemaphore(value: 0), resume = DispatchSemaphore(value: 0)
        draining.gateNext(entered, resume); drainingModel.findKeptPassages()
        var didEnter = false
        for _ in 0..<3000 {
            if entered.wait(timeout: .now()) == .success { didEnter = true; break }
            try? await Task.sleep(for: .milliseconds(1))
        }
        precondition(didEnter, "Close-race fixture never entered the worker")
        drainingModel.close(); precondition(draining.closeCount == 0)
        resume.signal(); await settle(drainingModel)
        for _ in 0..<3000 {
            if draining.closeCount == 1 { break }
            try? await Task.sleep(for: .milliseconds(1))
        }
        precondition(draining.closeCount == 1 && drainingModel.passageSearchPage == nil)
        print("Kept-passage native wire, exact focus, paging and lifecycle regression sources passed")
    }
}
