import Foundation

/// Predetermined engine receipts exercise native proof admission and scheduling.
/// No fixture matcher, hash implementation or filesystem qualification is used.
private enum ObservedRegexWire {
    static let pattern = #"(?s:\0|(?:😀)?id[0-9]{1,3})"#
    static let digest = String(repeating: "b", count: 64)
    static let source = "é id1 😀id22 \0"
    static let entries: [(Int, String)] = [(3, "id1"), (7, "😀id22"), (16, "\0")]

    static func proof(_ pattern: String, history: Bool = false) -> [String: Any] {
        var out: [String: Any] = [
            "mode": "decoded-text-regex", "requested_mode": "regex", "realized_mode": "decoded-text-regex",
            "case_sensitive": true, "regex_pattern": pattern, "regex_syntax": "fcb-bounded-regex/1",
            "match_semantics": "leftmost-longest-nonoverlapping",
            "anchor_scope": history ? "original-search-observation" : "observed-stream"
        ]
        if history { out["regex_revalidated"] = false }
        return out
    }

    static func report(_ owner: UInt64, _ input: AtlasObservedReaderInput,
                       _ request: AtlasObservedReaderSearchRequest, observation: UInt64 = 2,
                       source: String = ObservedRegexWire.source, entries: [(Int, String)] = ObservedRegexWire.entries,
                       state: String = "complete-observed-input", work: UInt64? = nil) -> [String: Any] {
        let original = AtlasObservedReaderSearchRequest.originalBytes(source, encoding: request.encoding)
        let length = UInt64(original.count), bytes = min(length, request.maximumScanBytes)
        let seen = UInt64(entries.count), skipped = min(request.pageStartAfter, seen)
        let selected = entries.dropFirst(Int(skipped)).prefix(Int(request.maximumMatches))
        var retainedBytes: UInt64 = 0, contextBytes: UInt64 = 0
        let rows: [[String: Any]] = selected.enumerated().map { index, item in
            let (decodedStart, spelling) = item
            let prefix = String(bytes: Array(source.utf8)[..<decodedStart], encoding: .utf8)!
            let start = UInt64(AtlasObservedReaderSearchRequest.originalBytes(prefix, encoding: request.encoding).count)
            let encoded = AtlasObservedReaderSearchRequest.originalBytes(spelling, encoding: request.encoding)
            let end = start + UInt64(encoded.count)
            let before = start - min(start, AtlasRetainedSearchContext.beforeBytes)
            let after = end + min(length - end, AtlasRetainedSearchContext.afterBytes)
            let retained = Array(original[Int(before)..<Int(after)])
            let retainedText = ObservedReaderFixture.decodedOriginal(retained, encoding: request.encoding)
            let beforeText = ObservedReaderFixture.decodedOriginal(Array(original[Int(before)..<Int(start)]),
                encoding: request.encoding)
            retainedBytes += UInt64(encoded.count); contextBytes += after - before
            return ["index": String(index), "occurrence_id": String(skipped + UInt64(index) + 1),
                "original_range": ObservedReaderFixture.range(start, end), "witness_sha256": digest,
                "fixture_spelling": spelling, "context": [
                    "state": "retained", "requested_range": ObservedReaderFixture.range(before, after),
                    "original_range": ObservedReaderFixture.range(before, after),
                    "match_range": ObservedReaderFixture.range(start, end), "complete": true,
                    "original_hex": ObservedReaderFixture.hex(retained), "extent_sha256": digest,
                    "text": retainedText, "text_original_range": ObservedReaderFixture.range(before, after),
                    "match_decoded_range": ObservedReaderFixture.range(UInt64(beforeText.utf8.count),
                        UInt64(beforeText.utf8.count + spelling.utf8.count)),
                    "text_has_replacements": false, "text_unavailable_reason": NSNull()
                ]]
        }
        var out = ObservedReaderFixture.common(owner, input, "find")
        out.merge(proof(request.needle)) { _, next in next }
        out["query_generation"] = String(request.generation); out["search_observation"] = String(observation)
        out["needle"] = request.needle; out["literal_text"] = NSNull()
        out["literal_original_hex"] = NSNull(); out["literal_sha256"] = NSNull()
        out["encoding"] = request.encoding.rawValue; out["encoding_basis"] = "explicit-for-this-search"
        out["retention"] = "match-witnesses-and-bounded-context"
        out["context_before_bytes"] = "160"; out["context_after_bytes"] = "160"
        out["retained_context_bytes"] = String(contextBytes); out["retained_witness_bytes"] = String(retainedBytes)
        out["regex_transitions"] = String(work ?? min(request.maximumRegexWork, length == 0 ? 0 : 128))
        out["max_regex_work"] = String(request.maximumRegexWork)
        out["observed_length"] = String(length); out["final_observed_length"] = String(length)
        out["state"] = state; out["consistency"] = "unchanged-metadata-not-atomic"
        let complete = state == "complete-observed-input"
        out["input_complete"] = complete; out["search_complete"] = complete; out["match_count_complete"] = complete
        out["count_all_matches"] = request.countAllMatches
        out["max_matches"] = String(request.maximumMatches); out["max_scan_bytes"] = String(request.maximumScanBytes)
        out["max_read_calls"] = String(AtlasObservedReaderSearchLimits.readCalls)
        out["payload_bytes_read"] = String(bytes); out["scanned_input_bytes"] = String(bytes)
        out["read_calls"] = bytes == 0 ? "0" : "1"
        out["peak_input_buffer_bytes"] = String(min(bytes, AtlasObservedReaderSearchLimits.inputBufferBytes))
        out["additional_source_bytes_read"] = String(bytes); out["additional_read_calls"] = out["read_calls"]
        out["matches_seen"] = String(seen); out["retained_hits"] = String(rows.count)
        out["truncated"] = seen > UInt64(rows.count)
        out["unsupported_at"] = state == "unsupported-text" ? String(bytes - 1) as Any : NSNull()
        out["page_start_after"] = String(request.pageStartAfter); out["skipped_matches"] = String(skipped)
        out["page_has_more_matches"] = seen - skipped > UInt64(rows.count)
        out["hits"] = rows
        return out
    }

    static func witness(_ report: [String: Any], index: Int = 0) -> [String: Any] {
        var out = report
        out.removeValue(forKey: "needle")
        let row = (report["hits"] as! [[String: Any]])[index]
        let spelling = row["fixture_spelling"] as! String
        let encoding = AtlasObservedReaderEncoding(rawValue: report["encoding"] as! String)!
        out["command"] = "search-hit"
        for (key, value) in row { out[key] = value }
        out["text"] = spelling
        out["original_hex"] = ObservedReaderFixture.hex(
            AtlasObservedReaderSearchRequest.originalBytes(spelling, encoding: encoding))
        out["additional_source_bytes_read"] = "0"; out["additional_read_calls"] = "0"
        return out
    }
}

private final class ObservedRegexProbe: @unchecked Sendable {
    let lifetime = ObservedReaderProbe()
    private let lock = NSLock()
    private var inputs: [UInt64: AtlasObservedReaderInput] = [:]
    private var reports: [UInt64: [String: Any]] = [:]
    private var requests: [AtlasObservedReaderSearchRequest] = []
    private var observation: UInt64 = 100
    private var nextGate: ObservedReaderGate?
    private var hits = 0
    private func locked<T>(_ body: () -> T) -> T { lock.lock(); defer { lock.unlock() }; return body() }
    var findRequests: [AtlasObservedReaderSearchRequest] { locked { requests } }
    var hitCount: Int { locked { hits } }
    func blockNextReply(_ gate: ObservedReaderGate) { locked { nextGate = gate } }

    func transport(regexAvailable: Bool = true) -> AtlasObservedReaderTransport {
        let base = lifetime.transport
        var search = AtlasObservedReaderSearchTransport(find: { _, _, _ in
            preconditionFailure("Regex must not call a literal find ABI")
        }, hit: { owner, generation, index in try self.hit(owner, generation, index) },
        findPage: { _, _, _ in preconditionFailure("Regex must not call the numeric-mode page ABI") },
        findRegexPage: { owner, request, _ in try self.find(owner, request) })
        if !regexAvailable { search.findRegexPage = nil }
        return .init(create: base.create, open: { owner, input, flag in
            let reply = try base.open(owner, input, flag)
            self.locked { self.inputs[owner] = input }
            return reply
        }, info: base.info, window: base.window, retained: base.retained,
        copy: base.copy, cancel: base.cancel, close: base.close,
        retirementFailed: base.retirementFailed, search: search)
    }

    private func find(_ owner: UInt64, _ request: AtlasObservedReaderSearchRequest) throws -> String? {
        lock.lock()
        guard let input = inputs[owner] else { lock.unlock(); return nil }
        observation += 1; let id = observation, gate = nextGate
        nextGate = nil; requests.append(request)
        lock.unlock()
        precondition(request.mode == .regex && request.caseSensitive)
        let source = String(repeating: "id12    ", count: 260)
        let raw = ObservedRegexWire.report(owner, input, request, observation: id,
            source: source, entries: (0..<260).map { ($0 * 8, "id12") })
        locked { reports[owner] = raw }
        gate?.wait()
        return try ObservedReaderFixture.encode(raw)
    }

    private func hit(_ owner: UInt64, _ generation: UInt64, _ index: UInt64) throws -> String? {
        let report: [String: Any]? = locked {
            hits += 1
            guard let report = reports[owner], report["query_generation"] as? String == String(generation),
                  index < UInt64((report["hits"] as! [[String: Any]]).count) else { return nil }
            return report
        }
        guard let report else { return nil }
        return try ObservedReaderFixture.encode(ObservedRegexWire.witness(report, index: Int(index)))
    }
}

@main private enum AtlasObservedReaderRegexTests {
    private static let owner: UInt64 = UInt64.max - 37
    private static func input() throws -> AtlasObservedReaderInput {
        try .init(root: "/repo", relativePath: Array("large.txt".utf8))
    }
    private static func request(pattern: String = ObservedRegexWire.pattern,
                                encoding: AtlasObservedReaderEncoding = .utf8,
                                limit: UInt64 = 256, offset: UInt64 = 0,
                                work: UInt64 = 1024) throws -> AtlasObservedReaderSearchRequest {
        try .init(generation: 7, needle: pattern, encoding: encoding,
            maximumMatches: limit, maximumScanBytes: 4096, countAllMatches: true,
            caseSensitive: false, mode: .regex, pageStartAfter: offset, maximumRegexWork: work)
    }
    private static func decode(_ raw: [String: Any], _ request: AtlasObservedReaderSearchRequest) throws
        -> AtlasObservedReaderSearchReport {
        try .decode(ObservedReaderFixture.encode(raw), handle: owner, input: input(), request: request)
    }
    private static func rejects(_ label: String, _ body: () throws -> Void) {
        do { try body(); preconditionFailure("Accepted invalid regex receipt: " + label) }
        catch {}
    }
    @MainActor private static func wait(_ description: String, _ condition: @MainActor () -> Bool) async throws {
        for _ in 0..<4000 {
            if condition() { return }
            try await Task.sleep(for: .milliseconds(1))
        }
        preconditionFailure("Timed out: " + description)
    }

    private static func admissionAndVariableWitnesses() throws {
        let r = try request()
        precondition(r.caseSensitive && r.usesVariableWitnesses && r.wireMode == "decoded-text-regex")
        _ = try request(pattern: String(repeating: "é", count: 512), work: 0)
        _ = try request(work: AtlasObservedReaderSearchLimits.maximumRegexWork)
        for bad in ["", "a\0b", String(repeating: "é", count: 513)] {
            rejects("pattern byte admission") { _ = try request(pattern: bad) }
        }
        rejects("work admission") { _ = try request(work: AtlasObservedReaderSearchLimits.maximumRegexWork + 1) }
        let composed = try request(pattern: "é"), decomposed = try request(pattern: "e\u{301}")
        precondition(composed != decomposed)
        for encoding in [AtlasObservedReaderEncoding.utf8, .utf16le, .utf16be] {
            let encodedRequest = try request(encoding: encoding)
            let raw = ObservedRegexWire.report(owner, try input(), encodedRequest)
            let report = try decode(raw, encodedRequest)
            precondition(report.regex?.pattern == encodedRequest.needle && report.regex?.transitions == 128)
            precondition(report.regex?.maximumWork == 1024 && report.hits.count == 3)
            precondition(report.originalHex == nil && report.witnessSHA256 == nil)
            precondition(report.retainedWitnessBytes == (encoding == .utf8 ? 12 : 20))
            let ranges: [(UInt64, UInt64)] = encoding == .utf8 ? [(3, 6), (7, 15), (16, 17)]
                : [(4, 10), (12, 24), (26, 28)]
            for (index, hit) in report.hits.enumerated() {
                precondition(hit.range.start == ranges[index].0 && hit.range.end == ranges[index].1)
                let witnessRaw = ObservedRegexWire.witness(raw, index: index)
                let witness = try AtlasObservedReaderSearchWitness.decode(ObservedReaderFixture.encode(witnessRaw),
                    handle: owner, input: input(), report: report, target: report.target(for: hit))
                precondition(witness.text == ObservedRegexWire.entries[index].1 && witness.mode == .regex)
                precondition(witness.regex == report.regex && witness.context?.matchedSpelling == witness.text)
                if index == 2 { precondition(witness.text?.utf8.elementsEqual([0]) == true) }
                var bad = witnessRaw; bad["text"] = encodedRequest.needle
                rejects("pattern is not the matched spelling") {
                    _ = try AtlasObservedReaderSearchWitness.decode(ObservedReaderFixture.encode(bad),
                        handle: owner, input: input(), report: report, target: report.target(for: hit))
                }
            }
        }
        let pageRequest = try request(limit: 1, offset: 1)
        let page = try decode(ObservedRegexWire.report(owner, input(), pageRequest), pageRequest)
        precondition(page.hits[0].occurrence == 2 && page.retainedWitnessBytes == 8 && page.pageHasMoreMatches)
        let widest = String(repeating: "😀", count: 255)
        let widestRange = try AtlasObservedByteRange(start: 0, end: 1020)
        let oversizedRange = try AtlasObservedByteRange(start: 0, end: 1021)
        precondition(AtlasObservedReaderSearchRequest.validRegexWitnessText(widest,
            hex: ObservedReaderFixture.hex(Array(widest.utf8)), range: widestRange, encoding: .utf8))
        precondition(!AtlasObservedReaderSearchRequest.validRegexWitnessText(widest + "a",
            hex: ObservedReaderFixture.hex(Array((widest + "a").utf8)), range: oversizedRange, encoding: .utf8))
    }

    private static func atomicProofAndPartialWork() throws {
        let r = try request()
        let raw = ObservedRegexWire.report(owner, try input(), r)
        for key in ["needle", "requested_mode", "realized_mode", "regex_pattern", "regex_syntax",
                    "match_semantics", "anchor_scope", "regex_transitions", "max_regex_work",
                    "literal_text", "literal_original_hex", "literal_sha256", "retained_witness_bytes"] {
            var bad = raw; bad.removeValue(forKey: key)
            rejects("missing " + key) { _ = try decode(bad, r) }
        }
        let substitutions: [(String, Any)] = [
            ("needle", "other"), ("regex_pattern", "other"), ("regex_syntax", "foreign/1"),
            ("match_semantics", "leftmost-first"), ("anchor_scope", "original-search-observation"),
            ("regex_transitions", "1025"), ("regex_transitions", "01"), ("regex_transitions", 128),
            ("max_regex_work", "2048"), ("regex_revalidated", false), ("case_sensitive", false),
            ("literal_text", r.needle), ("literal_original_hex", "00"), ("literal_sha256", ObservedRegexWire.digest),
            ("retention", "literal-witnesses-and-bounded-context")
        ]
        for (key, value) in substitutions {
            var bad = raw; bad[key] = value
            rejects("mismatched " + key) { _ = try decode(bad, r) }
        }
        var noDigest = raw, rows = raw["hits"] as! [[String: Any]]
        rows[0].removeValue(forKey: "witness_sha256"); noDigest["hits"] = rows
        rejects("missing per-hit digest") { _ = try decode(noDigest, r) }
        var overlap = raw; rows = raw["hits"] as! [[String: Any]]
        rows[1]["original_range"] = ObservedReaderFixture.range(5, 13); overlap["hits"] = rows
        rejects("overlapping regex hits") { _ = try decode(overlap, r) }

        let zero = try request(work: 0)
        let stopped = try decode(ObservedRegexWire.report(owner, input(), zero,
            source: "a", entries: [], state: "work-limit", work: 0), zero)
        precondition(!stopped.searchComplete && !stopped.matchCountComplete && stopped.hits.isEmpty)
        precondition(stopped.state == "work-limit" && stopped.coverage.contains("0 of 0"))
        let empty = try decode(ObservedRegexWire.report(owner, input(), zero, source: "", entries: [], work: 0), zero)
        precondition(empty.searchComplete && empty.regex?.transitions == 0)
        let partial = ObservedRegexWire.report(owner, try input(), r, state: "work-limit", work: 1024)
        let retained = try decode(partial, r)
        precondition(retained.hits.count == 3)
        var unspent = partial; unspent["regex_transitions"] = "1023"
        rejects("unspent work reported exhausted") { _ = try decode(unspent, r) }
        let unsupported = ObservedRegexWire.report(owner, try input(), r,
            source: "id1 " + String(repeating: "x", count: 200), entries: [(0, "id1")], state: "unsupported-text")
        let prefix = try decode(unsupported, r)
        precondition(prefix.hits.count == 1 && !prefix.matchCountComplete && prefix.unsupportedAt != nil)
    }

    private static func freshContextDoesNotRevalidateRegex() throws {
        let r = try request(pattern: #"\bid22\b"#)
        let raw = ObservedRegexWire.report(owner, try input(), r, source: " id22 ", entries: [(1, "id22")])
        let report = try decode(raw, r), target = report.target(for: report.hits[0])
        let witness = try AtlasObservedReaderSearchWitness.decode(
            ObservedReaderFixture.encode(ObservedRegexWire.witness(raw)),
            handle: owner, input: input(), report: report, target: target)
        let pageRequest = try AtlasObservedReaderRequest(offset: 0, bytes: 64)
        // The next character changed: selected bytes still agree, but the
        // original right word boundary no longer holds in this new observation.
        let changed = " id22X"
        var context = ObservedReaderFixture.page(owner, try input(), 3, pageRequest,
            length: UInt64(changed.utf8.count), text: changed,
            originalHex: ObservedReaderFixture.hex(Array(changed.utf8)))
        context["command"] = "observe-hit"
        var hit = ObservedRegexWire.proof(r.needle, history: true)
        hit.merge([
            "query_generation": String(r.generation), "search_observation": "2", "page_start_after": "0",
            "hit_index": "0", "occurrence_id": "1", "original_range": ObservedReaderFixture.range(1, 5),
            "decoded_utf8_range": ObservedReaderFixture.range(1, 5), "witness_verified": true,
            "verification": "equal-original-bytes-in-new-observation", "token_boundaries_verified": false
        ]) { _, next in next }
        context["find_hit"] = hit
        let page = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(context),
            handle: owner, input: input(), request: pageRequest, hit: witness)
        let expected = AtlasObservedReaderSearchContext.regexMatchVerified(selection: NSRange(location: 1, length: 4))
        precondition(witness.verify(context: page) == expected && expected.message.contains("not rechecked"))
        precondition(page.findHit?.regex?.pattern == r.needle && page.findHit?.regex?.transitions == nil)
        precondition(page.findHit?.regex?.maximumWork == nil)
        let replay = try AtlasObservedReaderPage.decode(
            ObservedReaderFixture.encode(ObservedReaderFixture.retained(context)),
            handle: owner, input: input(), retained: page)
        precondition(replay.matches(page) && replay.findHit?.regex == page.findHit?.regex)
        var ordinary = context; ordinary["command"] = "window"; ordinary.removeValue(forKey: "find_hit")
        let current = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(ordinary),
            handle: owner, input: input(), request: pageRequest)
        precondition(witness.verify(context: current) == expected)
        let invalid: [(String, Any)] = [("regex_revalidated", true), ("anchor_scope", "observed-stream"),
            ("regex_pattern", "different"), ("regex_transitions", "128"), ("max_regex_work", "1024"),
            ("token_boundaries_verified", true), ("case_sensitive", false)]
        for (key, value) in invalid {
            var bad = context, badHit = hit; badHit[key] = value; bad["find_hit"] = badHit
            rejects("new observation cannot rewrite regex authority " + key) {
                _ = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(bad),
                    handle: owner, input: input(), request: pageRequest, hit: witness)
            }
        }
    }

    @MainActor private static func dedicatedDispatchAndWorkRevocation() async throws {
        let unavailable = ObservedRegexProbe()
        unavailable.lifetime.setContent("initial\n")
        let disabled = AtlasObservedReaderModel(transport: unavailable.transport(regexAvailable: false))
        disabled.pageBytes = 8
        disabled.open(.init(input: try input(), project: UUID(), access: nil))
        try await wait("reader without Regex transport") { !disabled.busy && disabled.page != nil }
        disabled.searchMode = .regex; disabled.searchText = #"id[0-9]{1,3}"#
        precondition(!disabled.supportsRegexSearch && !disabled.canSearch)
        disabled.find(); precondition(unavailable.findRequests.isEmpty)
        disabled.close()
        try await wait("unavailable reader retired") { unavailable.lifetime.closedCount == unavailable.lifetime.createCount }

        let probe = ObservedRegexProbe(), model = AtlasObservedReaderModel(transport: probe.transport())
        probe.lifetime.setContent("initial\n"); model.pageBytes = 8
        model.open(.init(input: try input(), project: UUID(), access: nil))
        try await wait("initial Regex reader") { !model.busy && model.page != nil }
        model.searchMode = .regex; model.searchText = #"id[0-9]{1,3}"#
        model.searchCaseSensitive = false; model.countAllSearchMatches = true; model.searchRegexWork = 1024
        precondition(model.supportsRegexSearch && model.canSearch && model.effectiveSearchCaseSensitive)
        model.find()
        try await wait("first Regex page") { !model.busy && model.searchAuthorized }
        let first = model.searchReport!, stale = first.target(for: first.hits[0])
        precondition(first.hits.count == 256 && first.matchesSeen == 260 && first.regex?.maximumWork == 1024)
        model.goToSearchOccurrence("258")
        try await wait("dedicated Regex rescan") {
            !model.busy && model.searchReport?.request.pageStartAfter == 256 && model.selectedSearchWitness != nil
        }
        let later = model.searchReport!
        precondition(later.hits.count == 4 && model.selectedSearchWitness?.target.hit.occurrence == 258)
        precondition(model.selectedSearchWitness?.regex == later.regex && model.selectedSearchWitness?.text == "id12")
        let hitCalls = probe.hitCount; model.selectSearchHit(stale)
        precondition(probe.hitCount == hitCalls)
        let gate = ObservedReaderGate(); probe.blockNextReply(gate); model.find()
        try await wait("Regex accepted before blocked delivery") { gate.entered }
        model.searchRegexWork = 2048
        precondition(model.searchReport == nil && !model.searchAuthorized && model.selectedSearchWitness == nil)
        gate.release(); model.find()
        try await wait("new work allowance accepted") {
            !model.busy && model.searchAuthorized && model.searchReport?.regex?.maximumWork == 2048
        }
        precondition(probe.findRequests.map(\.pageStartAfter) == [0, 256, 0, 0])
        precondition(probe.findRequests.map(\.maximumRegexWork) == [1024, 1024, 1024, 2048])
        precondition(probe.findRequests.allSatisfy { $0.mode == .regex && $0.caseSensitive })
        model.close()
        try await wait("Regex reader retired") { probe.lifetime.closedCount == probe.lifetime.createCount }
    }

    @MainActor static func main() async throws {
        try admissionAndVariableWitnesses()
        try atomicProofAndPartialWork()
        try freshContextDoesNotRevalidateRegex()
        try await dedicatedDispatchAndWorkRevocation()
        print("Observed-reader Regex proof and lifecycle regression sources passed")
    }
}
