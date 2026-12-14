import Foundation
import Dispatch

// fcb-qtb.2 / fcb-z0g6.2: production Desk wire,
// worker lifecycle and exact activation with injected immutable captures.
// These portable fixtures are not native AppKit or physical-Mac qualification.
private final class DeskSearchFixture: @unchecked Sendable {
    private struct Witness: Sendable {
        let start, end: UInt64
        let text, hex: String
    }
    private struct Capture: Sendable {
        let file: UInt64
        let label: String
        let bytes: UInt64
        let witnesses: [Witness]
        let unsupported: Bool
    }
    private struct Frozen: Sendable {
        let capture: Capture
        let panes: [UInt64]
    }
    private struct Query: Sendable {
        let scopeGeneration, scopeRevision: UInt64
        let mode: AtlasDeskSearchMode
        let caseSensitive: Bool
        let needle: String
        let sources: [Frozen]
        var generation, start: UInt64
    }
    private let lock = NSLock()
    private var revision: UInt64 = 1
    private var attempt: UInt64 = 1
    private var lastQuery: UInt64 = 0
    private var accepted: Query?
    private var panes: [UInt64] = [11, 12, 13, 14]
    private var active: UInt64? = 11
    private var positions: [UInt64: UInt64] = [:]
    private var selections: [UInt64: (UInt64, UInt64)] = [:]
    private var failBeforeAcceptance = false
    private var loseAfterAcceptance = false
    private var cancelAfterAcceptance = false
    private var canceled = false
    private var gate: (DispatchSemaphore, DispatchSemaphore)?
    private var requestCount = 0
    private var stateReads = 0
    private var failedStateReads = 0
    private var omitQueryMetadata = false
    private var activationCount = 0
    private var closes = 0
    private let supportsRegex: Bool
    init(supportsRegex: Bool = false) { self.supportsRegex = supportsRegex }
    private let owner: UInt64 = 44
    private let captures: [Capture] = [
        Capture(file: 1, label: "/checkpoint/one.rs", bytes: 12, witnesses: [
            Witness(start: 0, end: 2, text: "a1", hex: "6131"),
            Witness(start: 9, end: 11, text: "a1", hex: "6131")], unsupported: false),
        Capture(file: 2, label: "/checkpoint/two.rs", bytes: 10, witnesses: [
            Witness(start: 6, end: 10, text: "a1", hex: "61003100")], unsupported: false),
        Capture(file: 3, label: "/checkpoint/malformed.rs", bytes: 1, witnesses: [], unsupported: true)
    ]
    var transport: AtlasReadingDeskTransport {
        AtlasReadingDeskTransport(create: { [self] in owner }, run: { [self] in run($0, $1) },
            cancel: { [self] _ in locked { canceled = true }; return true },
            close: { [self] _ in locked { closes += 1 }; return true },
            retirementFailed: { fatalError("retirement refused") },
            search: AtlasDeskSearchTransport(begin: { [self] in begin($0, $1, $2, $3, $4, $5) },
                next: { [self] in next($0, $1, $2, $3) },
                activate: { [self] in activate($0, $1, $2, $3, $4) },
                clear: { [self] in clear($0, $1, $2) }, supportsRegex: supportsRegex))
    }
    func rejectNext() { locked { failBeforeAcceptance = true } }
    func failNextStateRead() { locked { failedStateReads += 1 } }
    func omitNextStateQueryMetadata() { locked { omitQueryMetadata = true } }
    func loseNextAcceptedReply() { locked { loseAfterAcceptance = true } }
    func cancelNextAcceptedReply() { locked { cancelAfterAcceptance = true } }
    func gateNext(entered: DispatchSemaphore, resume: DispatchSemaphore) { locked { gate = (entered, resume) } }
    var queries: Int { locked { requestCount } }
    var reconciliations: Int { locked { stateReads } }
    var activations: Int { locked { activationCount } }
    var closeCount: Int { locked { closes } }
    var currentState: String { locked { stateJSON() } }
    private func locked<Value>(_ work: () -> Value) -> Value { lock.lock(); defer { lock.unlock() }; return work() }
    private func capture(for pane: UInt64) -> Capture {
        captures[pane == 12 ? 1 : (pane == 14 ? 2 : 0)]
    }
    private func freeze() -> [Frozen] {
        var sources: [Frozen] = []
        for pane in panes {
            let capture = capture(for: pane)
            if let index = sources.firstIndex(where: { $0.capture.file == capture.file }) {
                sources[index] = Frozen(capture: capture, panes: sources[index].panes + [pane])
            } else { sources.append(Frozen(capture: capture, panes: [pane])) }
        }
        return sources
    }
    private func pauseIfRequested() {
        let waiting = locked { () -> (DispatchSemaphore, DispatchSemaphore)? in
            let waiting = gate; gate = nil; return waiting
        }
        waiting?.0.signal(); waiting?.1.wait()
    }
    private func begin(_ handle: UInt64, _ expected: UInt64, _ generation: UInt64,
        _ mode: AtlasDeskSearchMode, _ caseSensitive: Bool, _ needle: String) -> String? {
        pauseIfRequested()
        return locked {
            precondition(handle == owner && expected == revision && generation > lastQuery)
            lastQuery = generation; requestCount += 1
            if canceled { canceled = false; return error("DESK_CANCELED") }
            if failBeforeAcceptance { failBeforeAcceptance = false; return error("QUERY_SYNTAX_ERROR") }
            let query = Query(scopeGeneration: generation, scopeRevision: revision, mode: mode,
                caseSensitive: caseSensitive, needle: needle, sources: freeze(), generation: generation, start: 0)
            accepted = query
            let response = report(query)
            if loseAfterAcceptance { loseAfterAcceptance = false; return nil }
            if cancelAfterAcceptance { cancelAfterAcceptance = false; return error("DESK_CANCELED") }
            return response
        }
    }
    private func next(_ handle: UInt64, _ expected: UInt64, _ acceptedGeneration: UInt64, _ generation: UInt64) -> String? {
        locked {
            precondition(handle == owner && expected == revision && generation > lastQuery)
            guard var query = accepted, query.generation == acceptedGeneration else { return error("DESK_STALE_QUERY") }
            lastQuery = generation; requestCount += 1
            let all = query.sources.reduce(0) { $0 + $1.capture.witnesses.count }
            let emitted = min(2, max(0, all - Int(query.start)))
            guard Int(query.start) + emitted < all else { return error("DESK_NO_MORE_MATCHES") }
            query.start += UInt64(emitted); query.generation = generation
            accepted = query
            return report(query)
        }
    }
    private func activate(_ handle: UInt64, _ expected: UInt64, _ nextAttempt: UInt64,
        _ generation: UInt64, _ index: UInt64) -> String? {
        locked {
            precondition(handle == owner && expected == revision && nextAttempt > attempt)
            guard let query = accepted, query.generation == generation else { return error("DESK_STALE_QUERY") }
            let all = flattened(query)
            let global = Int(query.start + index)
            guard global < all.count, index < 2 else { return error("DESK_MISSING_HIT") }
            let (sourceIndex, _, witness) = all[global]
            let source = query.sources[sourceIndex]
            guard let pane = ([source.panes[0]] + panes).first(where: {
                panes.contains($0) && capture(for: $0).file == source.capture.file
            }) else { return error("DESK_STALE_QUERY") }
            revision = nextAttempt; attempt = nextAttempt; activationCount += 1
            active = pane; positions[pane] = witness.start; selections[pane] = (witness.start, witness.end)
            return stateJSON()
        }
    }
    private func clear(_ handle: UInt64, _ expected: UInt64, _ generation: UInt64) -> String? {
        locked {
            precondition(handle == owner && expected == revision)
            guard accepted?.generation == generation else { return error("DESK_STALE_QUERY") }
            accepted = nil
            var result = header("clear-capture-query")
            result["query_generation"] = String(generation)
            result["accepted_capture_query_generation"] = NSNull()
            return encode(result)
        }
    }
    private func run(_ handle: UInt64, _ request: AtlasDeskRequest) -> String? {
        locked {
            precondition(handle == owner)
            switch request {
            case .start: return stateJSON()
            case .state:
                stateReads += 1
                if failedStateReads > 0 { failedStateReads -= 1; return nil }
                if omitQueryMetadata {
                    omitQueryMetadata = false
                    var result = try! JSONSerialization.jsonObject(with: Data(stateJSON().utf8)) as! [String: Any]
                    result.removeValue(forKey: "accepted_capture_query_generation")
                    result.removeValue(forKey: "last_capture_query_attempt")
                    result.removeValue(forKey: "capture_query_retains_sources")
                    return encode(result)
                }
                return stateJSON()
            case .apply(let expected, let nextAttempt, let kind, let subject, _, _, _):
                precondition(expected == revision && nextAttempt > attempt)
                revision = nextAttempt; attempt = nextAttempt
                if kind == 8 {
                    panes.removeAll { $0 == subject }
                    if active == subject { active = panes.first }
                } else if kind == 0 { active = subject }
                else { preconditionFailure("unexpected mutation") }
                return stateJSON()
            case .window(let expected, let pane, let offset):
                precondition(expected == revision && panes.contains(pane))
                let source = capture(for: pane)
                var result = header("window")
                result.merge(location(pane)) { _, new in new }
                result["pane"] = String(pane)
                result["original_range"] = ["start": String(offset), "end": String(source.bytes)]
                result["text"] = source.file == 2 ? (offset == 0 ? "α a1" : "a1")
                    : (offset == 0 ? "a1 alpha a1\n" : "a1\n")
                result["text_kind"] = "logical-captured-text-not-shaped"
                result["line_semantics"] = "editor-rows"
                result["has_replacements"] = false; result["reaches_eof"] = true
                result["next_offset"] = NSNull(); result["rows"] = [["line": "1"]]
                return encode(result)
            default: return error("TEST_UNEXPECTED_REQUEST")
            }
        }
    }
    private func header(_ command: String) -> [String: Any] {
        ["schema": "fcb.reading-desk/1", "status": "ok", "owner": String(owner), "command": command,
         "model_revision": String(revision), "last_attempt": String(attempt),
         "additional_source_bytes_read": "0", "native_presented": false]
    }
    private func error(_ code: String) -> String {
        encode(["schema": "fcb.reading-desk/1", "status": "error", "owner": String(owner), "error": ["code": code]])
    }
    private func location(_ pane: UInt64) -> [String: Any] {
        let source = capture(for: pane)
        return ["file_id": String(source.file), "source_revision": String(source.file),
            "offset": String(positions[pane] ?? 0),
            "selection": selections[pane].map { ["start": String($0.0), "end": String($0.1)] } as Any? ?? NSNull()]
    }
    private func stateJSON() -> String {
        var result = header("state")
        result["persistence"] = "explicit-checkpoint"; result["autosave"] = false
        result["retained_sources"] = "3"; result["retained_source_bytes"] = "23"
        result["active_pane"] = active.map { String($0) } as Any? ?? NSNull()
        result["can_go_back"] = false; result["can_go_forward"] = false
        result["bookmarks"] = []; result["observations"] = []; result["observed_passages"] = []
        result["panes"] = panes.map { pane -> [String: Any] in
            var item = location(pane); item["pane"] = String(pane)
            item["label"] = capture(for: pane).label; item["pinned"] = false
            return item
        }
        result["accepted_capture_query_generation"] = accepted.map { String($0.generation) } as Any? ?? NSNull()
        result["last_capture_query_attempt"] = String(lastQuery)
        result["capture_query_retains_sources"] = accepted != nil
        return encode(result)
    }
    private func flattened(_ query: Query) -> [(Int, UInt64, Witness)] {
        query.sources.enumerated().flatMap { sourceIndex, source in
            source.capture.witnesses.enumerated().map { (sourceIndex, UInt64($0.offset + 1), $0.element) }
        }
    }
    private func report(_ query: Query) -> String {
        let all = flattened(query), count = all.count
        let end = min(count, Int(query.start) + 2)
        let rows = Int(query.start) < end ? Array(all[Int(query.start)..<end]) : []
        var result = header(query.start == 0 ? "find-captures" : "find-captures-next")
        result["query_generation"] = String(query.generation)
        result["scope_generation"] = String(query.scopeGeneration)
        result["scope_model_revision"] = String(query.scopeRevision)
        result["scope"] = "open-desk-captures"
        result["occurrence_basis"] = "observed-matches-in-frozen-source-order"
        result["mode"] = query.mode.wireMode(caseSensitive: query.caseSensitive)
        result["needle"] = query.needle; result["case_sensitive"] = query.caseSensitive
        result["count_all_matches"] = true; result["retained_limit"] = "64"
        result["max_scan_bytes"] = String(32 * 1024 * 1024)
        result["page_start_after"] = String(query.start)
        result["skipped_matches"] = String(min(query.start, UInt64(count)))
        result["next_start_after"] = end < count ? String(end) as Any : NSNull()
        result["has_more_matches"] = end < count
        let complete = query.sources.filter { !$0.capture.unsupported }.count
        result["search_complete"] = complete == query.sources.count
        result["match_count_complete"] = complete == query.sources.count
        result["rows_truncated"] = count > rows.count
        result["scan_bytes_read"] = String(query.sources.reduce(UInt64(0)) { $0 + $1.capture.bytes })
        result["scanned_bytes"] = String(query.sources.reduce(UInt64(0)) { $0 + ($1.capture.unsupported && query.mode != .regex ? 0 : $1.capture.bytes) })
        result["matches_seen"] = String(count); result["retained_hits"] = String(rows.count)
        let panes = query.sources.reduce(0) { $0 + $1.panes.count }
        result["pane_count"] = String(panes); result["source_count"] = String(query.sources.count)
        result["duplicate_panes"] = String(panes - query.sources.count)
        result["complete_sources"] = String(complete)
        result["unavailable_sources"] = String(query.sources.count - complete)
        result["unexamined_sources"] = "0"
        if query.mode == .expression {
            result["query_syntax"] = "fcb-bounded-expression/1"
            result["predicate_scope"] = "one-retained-capture"; result["primary_needle"] = "a1"
        } else if query.mode == .regex {
            result["requested_mode"] = "regex"; result["realized_mode"] = "decoded-text-regex"
            result["query_syntax"] = "fcb-bounded-regex/1"
            result["match_policy"] = "leftmost-longest-nonoverlapping"
            result["transition_limit"] = "67108864"; result["transitions"] = String(complete * 20)
            // The fixture supplies one known finite program; it does not
            // implement or infer the production Regex parser.
            let finite = query.needle == "a[0-9]{1,2}"
            result["regex_strategy"] = finite ? "finite-windowed" : "complete-capture"
            result["max_match_scalars"] = finite ? "3" as Any : NSNull()
            result["max_regex_source_bytes"] = finite ? "33554432" : "1048576"
            result["max_match_witness_bytes"] = "16384"
        }
        var preceding: UInt64 = 0
        result["sources"] = query.sources.enumerated().map { index, source -> [String: Any] in
            let capture = source.capture, seen = UInt64(capture.witnesses.count)
            let skipped = min(query.start > preceding ? query.start - preceding : 0, seen)
            preceding += seen
            var row: [String: Any] = ["source_index": String(index), "preferred_pane": String(source.panes[0]),
                "panes": source.panes.map { String($0) }, "file_id": String(capture.file),
                "source_revision": String(capture.file), "label": capture.label, "source_bytes": String(capture.bytes),
                "state": capture.unsupported ? "unsupported-text" : "complete-observed-input",
                "search_complete": !capture.unsupported, "match_count_complete": !capture.unsupported,
                "matches_seen": String(seen), "scanned_bytes": String(capture.unsupported && query.mode != .regex ? 0 : capture.bytes),
                "scan_bytes_read": String(capture.bytes), "skipped_matches": String(skipped),
                "retained_hits": String(rows.filter { $0.0 == index }.count),
                "unsupported_at": capture.unsupported && query.mode != .regex ? "0" as Any : NSNull(),
                "expression_qualified": query.mode == .expression && !capture.unsupported ? true as Any : NSNull()]
            if query.mode == .regex { row["transitions"] = capture.unsupported ? "0" : "20" }
            return row
        }
        result["hits"] = rows.enumerated().map { index, row -> [String: Any] in
            let source = query.sources[row.0], witness = row.2
            return ["hit": String(index), "source_index": String(row.0),
                "scope_occurrence_id": String(query.start + UInt64(index) + 1), "source_occurrence_id": String(row.1),
                "file_id": String(source.capture.file), "source_revision": String(source.capture.file),
                "preferred_pane": String(source.panes[0]),
                "original_range": ["start": String(witness.start), "end": String(witness.end)],
                "matched_text": witness.text, "original_hex": witness.hex]
        }
        return encode(result)
    }
    private func encode(_ object: [String: Any]) -> String {
        String(decoding: try! JSONSerialization.data(withJSONObject: object, options: [.sortedKeys]), as: UTF8.self)
    }
}

@main enum AtlasDeskSearchTests {
    @MainActor static func main() async throws {
        try decoder()
        try regexDecoder()
        try largeFiniteRegexDecoder()
        try await model()
        try await regexModel()
        print("Desk open-capture Find wire, frozen windows, exact activation and cancellation fixtures passed")
    }
    private static func rewritten(_ json: String, _ change: (inout [String: Any]) -> Void) throws -> String {
        var object = try JSONSerialization.jsonObject(with: Data(json.utf8)) as! [String: Any]
        change(&object)
        return String(decoding: try JSONSerialization.data(withJSONObject: object, options: [.sortedKeys]), as: UTF8.self)
    }
    private static func decoder() throws {
        let fixture = DeskSearchFixture(), transport = fixture.transport.search!
        let state = try AtlasDeskState.decode(fixture.currentState, handle: 44)
        let json = transport.begin(44, 1, 1, .literal, true, "a1")!
        let result = try AtlasDeskSearchPage.decode(json, state: state, generation: 1,
            query: "a1", mode: .literal, caseSensitive: true)
        precondition(result.sources.count == 3 && result.hits.count == 2 && result.totalMatches == 3)
        precondition(!result.complete && result.completeSources == 2 && result.unavailableSources == 1)
        precondition(result.nextStartAfter == 2 && result.sources[0].paneIDs == [11, 13])
        precondition(result.matchesOpenSources(in: state))
        let corruptions: [(inout [String: Any]) -> Void] = [
            { $0["scope"] = "current-files" }, { $0["needle"] = "A1" },
            { $0["case_sensitive"] = false }, { $0["count_all_matches"] = false },
            { $0["next_start_after"] = "64" }, { $0["search_complete"] = true },
            { $0["complete_sources"] = String(UInt64.max) },
            { $0["unavailable_sources"] = "0"; $0["unexamined_sources"] = "1" },
            { $0["additional_source_bytes_read"] = "1" },
            { object in
                var hits = object["hits"] as! [[String: Any]]
                hits[0]["file_id"] = "2"; object["hits"] = hits
            },
            { object in
                var hits = object["hits"] as! [[String: Any]]
                hits[0]["original_hex"] = "61"; object["hits"] = hits
            },
            { object in
                var hits = object["hits"] as! [[String: Any]]
                hits[0]["scope_occurrence_id"] = "2"; object["hits"] = hits
            },
            { object in
                var sources = object["sources"] as! [[String: Any]]
                sources[0]["panes"] = ["11", "12"]; object["sources"] = sources
            }
        ]
        for corrupt in corruptions {
            let changed = try rewritten(json, corrupt)
            do {
                _ = try AtlasDeskSearchPage.decode(changed, state: state, generation: 1,
                    query: "a1", mode: .literal, caseSensitive: true)
                preconditionFailure("Corrupted source/query authority was admitted")
            } catch AtlasReadingDeskError.invalidResponse { }
        }
        let stateAfter = try AtlasDeskState.decode(fixture.currentState, handle: 44)
        let laterJSON = transport.next(44, 1, 1, 2)!
        let later = try AtlasDeskSearchPage.decode(laterJSON, state: stateAfter, generation: 2,
            query: "a1", mode: .literal, caseSensitive: true, previous: result)
        precondition(later.pageStart == 2 && later.hits.count == 1 && later.nextStartAfter == nil)
        precondition(later.hits[0].original_range.start == 6 && later.hits[0].original_range.end == 10)
        precondition(later.hits[0].original_hex == "61003100" && later.scopeGeneration == 1)
        let missingStateAuthority = try rewritten(fixture.currentState) { $0.removeValue(forKey: "accepted_capture_query_generation") }
        do {
            _ = try AtlasDeskState.decode(missingStateAuthority, handle: 44)
            preconditionFailure("Missing accepted query authority was admitted")
        } catch AtlasReadingDeskError.invalidResponse { }
    }
    @MainActor private static func model() async throws {
        let fixture = DeskSearchFixture(), model = AtlasReadingDeskModel(transport: fixture.transport)
        model.start(); try await idle(model)
        precondition(model.supportsSearch && model.state?.panes.count == 4)
        precondition(!model.searchModes.contains(.regex), "Legacy transports do not advertise Regex")
        model.searchQuery = "a[0-9]"; model.searchMode = .regex
        precondition(!model.canFindOpenSources)
        model.findOpenSources(); precondition(fixture.queries == 0)
        model.searchMode = .literal
        model.searchQuery = "a1"; model.findOpenSources(); try await idle(model)
        precondition(model.searchPage?.generation == 1 && model.searchAuthorityVerified)
        precondition(model.searchPage?.hits.count == 2 && model.canFindNextWindow)
        model.apply(kind: 8, subject: 11); try await idle(model)
        precondition(model.searchPage?.matchesOpenSources(in: model.state) == false)
        precondition(model.canActivateSearchHit(generation: 1, index: 0))
        model.activateSearchHit(generation: 1, index: 0); try await idle(model)
        precondition(model.state?.activePane == 13, "An exact open alias replaces the closed preferred pane")
        precondition(model.state?.active?.location.selection?.start == 0)
        model.apply(kind: 8, subject: 13); try await idle(model)
        precondition(!model.canActivateSearchHit(generation: 1, index: 0))
        precondition(model.searchPage?.hits.count == 2, "Closed captures remain visible in the frozen result scope")
        model.findNextWindow(); try await idle(model)
        precondition(model.searchPage?.pageStart == 2 && model.searchPage?.scopeGeneration == 1)
        precondition(model.searchPage?.totalMatches == 3 && model.searchPage?.hits.count == 1)
        model.activateSearchHit(generation: 2, index: 0); try await idle(model)
        precondition(model.state?.activePane == 12 && model.page?.text == "a1")
        precondition(model.state?.active?.location.selection?.start == 6 && model.state?.active?.location.selection?.end == 10)
        let previous = model.searchPage!.generation
        fixture.rejectNext(); model.searchQuery = "invalid expression"; model.findOpenSources(); try await idle(model)
        precondition(model.searchPage?.generation == previous && model.searchAuthorityVerified)
        precondition(model.searchQuery == "invalid expression" && fixture.reconciliations > 0)
        fixture.loseNextAcceptedReply(); model.searchQuery = "a1"; model.findOpenSources(); try await idle(model)
        precondition(model.searchPage?.generation == previous && !model.searchAuthorityVerified)
        precondition(!model.canActivateSearchHit(generation: previous, index: 0))
        model.findOpenSources(); try await idle(model)
        precondition(model.searchAuthorityVerified && model.searchPage?.sources.count == 2)
        let accepted = model.searchPage!.generation
        let entered = DispatchSemaphore(value: 0), resume = DispatchSemaphore(value: 0)
        fixture.gateNext(entered: entered, resume: resume)
        model.findOpenSources(); try await enteredWorker(entered)
        model.cancel(); resume.signal(); try await idle(model)
        precondition(model.searchPage?.generation == accepted && model.searchAuthorityVerified)
        fixture.cancelNextAcceptedReply(); model.findOpenSources(); try await idle(model)
        precondition(model.searchPage?.generation == accepted && !model.searchAuthorityVerified,
            "A late canceled delivery cannot leave retired prior rows activatable")
        model.searchMode = .expression; model.searchQuery = #""a1" -missing"#
        model.findOpenSources(); try await idle(model)
        precondition(model.searchPage?.mode == .expression && model.searchAuthorityVerified)
        model.searchMode = .identifier; model.searchQuery = "a1"; model.searchCaseSensitive = false
        model.findOpenSources(); try await idle(model)
        precondition(model.searchPage?.mode == .identifier && model.searchPage?.caseSensitive == false)
        let beforeClear = model.searchPage!.generation
        fixture.failNextStateRead(); model.clearSearch(); try await idle(model)
        precondition(model.searchPage?.generation == beforeClear && !model.searchAuthorityVerified,
            "A failed fresh state read must not clear rows from an old cached state receipt")
        model.reload(); try await idle(model)
        precondition(model.searchAuthorityVerified)
        fixture.omitNextStateQueryMetadata(); model.reload(); try await idle(model)
        precondition(model.searchPage?.generation == beforeClear && !model.searchAuthorityVerified,
            "An older state wire cannot preserve newly accepted query authority")
        model.reload(); try await idle(model)
        precondition(model.searchAuthorityVerified)
        model.clearSearch(); try await idle(model)
        precondition(model.searchPage == nil && model.searchQuery == "a1")
        precondition(fixture.activations == 2, "Search never activates a source implicitly")
        model.close()
    }
    private static func regexDecoder() throws {
        let fixture = DeskSearchFixture(supportsRegex: true), transport = fixture.transport.search!
        let state = try AtlasDeskState.decode(fixture.currentState, handle: 44)
        let pattern = "a[0-9]+"
        let json = transport.begin(44, 1, 1, .regex, true, pattern)!
        let page = try AtlasDeskSearchPage.decode(json, state: state, generation: 1,
            query: pattern, mode: .regex, caseSensitive: true)
        precondition(page.totalMatches == 3 && page.hits.count == 2 && !page.complete)
        precondition(page.hits[0].matched_text == "a1" && page.query == pattern,
            "A verified Regex witness is matched source spelling, not the pattern text")
        precondition(page.sources[2].state == "unsupported-text" && page.sources[2].matches_seen.value == 0)
        let corruptions: [(inout [String: Any]) -> Void] = [
            { $0["query_syntax"] = "unbounded-regex" }, { $0["requested_mode"] = "literal" },
            { $0["match_policy"] = "overlapping" }, { $0["case_sensitive"] = false },
            { $0.removeValue(forKey: "transition_limit") }, { $0["transition_limit"] = "67108865" },
            { $0["transitions"] = "67108865" }, { $0["transitions"] = "39" },
            { $0["max_regex_source_bytes"] = "1048577" }, { $0["max_match_witness_bytes"] = "16385" },
            { $0.removeValue(forKey: "regex_strategy") }, { $0["regex_strategy"] = "guessed-width" },
            { $0["max_match_scalars"] = "3" },
            { $0["primary_needle"] = "a1" },
            { object in
                var sources = object["sources"] as! [[String: Any]]
                sources[0].removeValue(forKey: "transitions"); object["sources"] = sources
            },
            { object in
                var sources = object["sources"] as! [[String: Any]]
                sources[0]["transitions"] = String(UInt64.max); object["sources"] = sources
            },
            { object in
                var sources = object["sources"] as! [[String: Any]]
                sources[2]["unsupported_at"] = "0"; object["sources"] = sources
            },
            { object in
                var sources = object["sources"] as! [[String: Any]]
                sources[2]["state"] = "regex-source-limit"; object["sources"] = sources
            }
        ]
        for corrupt in corruptions {
            do {
                _ = try AtlasDeskSearchPage.decode(try rewritten(json, corrupt), state: state,
                    generation: 1, query: pattern, mode: .regex, caseSensitive: true)
                preconditionFailure("Corrupted Regex semantics or work accounting were admitted")
            } catch AtlasReadingDeskError.invalidResponse { }
        }
        let after = try AtlasDeskState.decode(fixture.currentState, handle: 44)
        let next = try AtlasDeskSearchPage.decode(transport.next(44, 1, 1, 2), state: after,
            generation: 2, query: pattern, mode: .regex, caseSensitive: true, previous: page)
        precondition(next.pageStart == 2 && next.scopeGeneration == 1 && next.nextStartAfter == nil)
        precondition(next.hits[0].original_range.start == 6 && next.hits[0].original_range.end == 10)
        precondition(next.hits[0].original_hex == "61003100")
    }
    private static func largeFiniteRegexDecoder() throws {
        let fixture = DeskSearchFixture(supportsRegex: true), transport = fixture.transport.search!
        let state = try AtlasDeskState.decode(fixture.currentState, handle: 44)
        let pattern = "a[0-9]{1,2}"
        let raw = transport.begin(44, 1, 1, .regex, true, pattern)!
        let sourceBytes: UInt64 = 2 * 1024 * 1024
        // Only the receipt is synthesized; Rust tests exercise the real large
        // bytes and verifier. Native must admit and preserve the late ranges.
        let json = try rewritten(raw) { object in
            var sources = object["sources"] as! [[String: Any]]
            for key in ["source_bytes", "scanned_bytes", "scan_bytes_read"] {
                sources[0][key] = String(sourceBytes)
            }
            object["sources"] = sources
            object["scanned_bytes"] = String(sourceBytes + 11)
            object["scan_bytes_read"] = String(sourceBytes + 11)
            var hits = object["hits"] as! [[String: Any]]
            hits[0]["original_range"] = ["start": String(sourceBytes - 8), "end": String(sourceBytes - 6)]
            hits[1]["original_range"] = ["start": String(sourceBytes - 3), "end": String(sourceBytes - 1)]
            object["hits"] = hits
        }
        let page = try AtlasDeskSearchPage.decode(json, state: state, generation: 1,
            query: pattern, mode: .regex, caseSensitive: true)
        precondition(page.sources[0].source_bytes.value == sourceBytes)
        precondition(page.hits[0].original_range.start == sourceBytes - 8)
        precondition(page.regexAdmission?.strategy == "finite-windowed"
            && page.regexAdmission?.maximumScalars == 3
            && page.regexAdmission?.sourceLimit == 32 * 1024 * 1024)
        let corruptions: [(inout [String: Any]) -> Void] = [
            { $0.removeValue(forKey: "max_match_scalars") },
            { $0["max_match_scalars"] = NSNull() }, { $0["max_match_scalars"] = "0" },
            { $0["max_match_scalars"] = "256" }, { $0["max_regex_source_bytes"] = "1048576" },
            { $0["max_regex_source_bytes"] = "33554433" },
            { object in
                object["regex_strategy"] = "complete-capture"
                object["max_match_scalars"] = NSNull()
                object["max_regex_source_bytes"] = "1048576"
            },
            { object in
                var sources = object["sources"] as! [[String: Any]]
                sources[2]["state"] = "decoded-limit"; object["sources"] = sources
            }
        ]
        for corrupt in corruptions {
            do {
                _ = try AtlasDeskSearchPage.decode(try rewritten(json, corrupt), state: state,
                    generation: 1, query: pattern, mode: .regex, caseSensitive: true)
                preconditionFailure("An invalid large-source Regex proof was admitted")
            } catch AtlasReadingDeskError.invalidResponse { }
        }
        let continuation = try rewritten(transport.next(44, 1, 1, 2)!) { object in
            var sources = object["sources"] as! [[String: Any]]
            for key in ["source_bytes", "scanned_bytes", "scan_bytes_read"] {
                sources[0][key] = String(sourceBytes)
            }
            object["sources"] = sources
            object["scanned_bytes"] = String(sourceBytes + 11)
            object["scan_bytes_read"] = String(sourceBytes + 11)
        }
        let next = try AtlasDeskSearchPage.decode(continuation, state: state, generation: 2,
            query: pattern, mode: .regex, caseSensitive: true, previous: page)
        precondition(next.regexAdmission == page.regexAdmission && next.pageStart == 2)
        do {
            _ = try AtlasDeskSearchPage.decode(try rewritten(continuation) { $0["max_match_scalars"] = "4" },
                state: state, generation: 2, query: pattern, mode: .regex, caseSensitive: true, previous: page)
            preconditionFailure("A continuation changed the accepted compiled-width proof")
        } catch AtlasReadingDeskError.invalidResponse { }
    }
    @MainActor private static func regexModel() async throws {
        let fixture = DeskSearchFixture(supportsRegex: true)
        let model = AtlasReadingDeskModel(transport: fixture.transport)
        model.start(); try await idle(model)
        precondition(model.searchModes.contains(.regex))
        model.searchMode = .regex; model.searchCaseSensitive = false; model.searchQuery = "a[0-9]+"
        model.findOpenSources(); try await idle(model)
        precondition(model.searchPage?.mode == .regex && model.searchPage?.caseSensitive == true)
        precondition(model.searchAuthorityVerified && model.searchPage?.totalMatches == 3)
        model.findNextWindow(); try await idle(model)
        precondition(model.searchPage?.pageStart == 2 && model.searchPage?.scopeGeneration == 1)
        model.activateSearchHit(generation: 2, index: 0); try await idle(model)
        precondition(model.state?.activePane == 12 && model.page?.text == "a1")
        precondition(model.state?.active?.location.selection?.start == 6 && model.state?.active?.location.selection?.end == 10)
        fixture.rejectNext(); model.searchQuery = "(?=a)"; model.findOpenSources(); try await idle(model)
        precondition(model.searchPage?.generation == 2 && model.searchAuthorityVerified)
        precondition(model.searchPage?.query == "a[0-9]+" && model.searchQuery == "(?=a)")
        fixture.loseNextAcceptedReply(); model.searchQuery = "a[0-9]+"; model.findOpenSources(); try await idle(model)
        precondition(model.searchPage?.generation == 2 && !model.searchAuthorityVerified)
        precondition(!model.canActivateSearchHit(generation: 2, index: 0))
        model.findOpenSources(); try await idle(model)
        precondition(model.searchAuthorityVerified && model.searchPage?.mode == .regex)
        model.clearSearch(); try await idle(model)
        precondition(model.searchPage == nil && model.searchQuery == "a[0-9]+")
        precondition(fixture.activations == 1)
        model.close()
    }
    @MainActor private static func idle(_ model: AtlasReadingDeskModel) async throws {
        for _ in 0..<4000 {
            if !model.busy { return }
            try await Task.sleep(nanoseconds: 1_000_000)
        }
        preconditionFailure("Desk worker did not drain")
    }
    @MainActor private static func enteredWorker(_ gate: DispatchSemaphore) async throws {
        for _ in 0..<4000 {
            if gate.wait(timeout: .now()) == .success { return }
            try await Task.sleep(nanoseconds: 1_000_000)
        }
        preconditionFailure("Find did not enter its worker")
    }
}
