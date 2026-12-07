import Foundation

/// Injected raw receipts exercise native admission and lifecycle only. The Rust
/// suites establish streaming matching, actual I/O limits and source mutation.
private enum ObservedRawFixture {
    static let bytes: [UInt8] = [0xef, 0xbb, 0xbf] + (0..<260).flatMap { _ in [UInt8(0), 0xff, 0x41] }
    static let offsets = (0..<260).map { UInt64(3 + $0 * 3) }
    static let digest = String(repeating: "b", count: 64)

    static func context(_ range: AtlasObservedByteRange, source: [UInt8], read: UInt64) -> [String: Any] {
        let length = UInt64(source.count)
        let start = range.start - min(range.start, 160), requestedEnd = range.end + min(length - range.end, 160)
        let end = min(requestedEnd, read)
        return ["state": "retained", "requested_range": ObservedReaderFixture.range(start, requestedEnd),
            "original_range": ObservedReaderFixture.range(start, end),
            "match_range": ObservedReaderFixture.range(range.start, range.end), "complete": end == requestedEnd,
            "original_hex": ObservedReaderFixture.hex(Array(source[Int(start)..<Int(end)])),
            "extent_sha256": String(repeating: "a", count: 64),
            "text": NSNull(), "text_original_range": NSNull(), "match_decoded_range": NSNull(),
            "text_has_replacements": NSNull(), "text_unavailable_reason": "raw-bytes"]
    }

    static func report(_ owner: UInt64, _ input: AtlasObservedReaderInput,
        _ request: AtlasObservedReaderSearchRequest, observation: UInt64 = 2,
        source: [UInt8] = ObservedRawFixture.bytes, matches: [UInt64] = ObservedRawFixture.offsets) throws -> [String: Any] {
        let raw = request.rawNeedle!, length = UInt64(source.count), read = min(length, request.maximumScanBytes)
        let available = matches.filter { $0 + UInt64(raw.count) <= read }
        let skipped = min(request.pageStartAfter, UInt64(available.count))
        let selected = Array(available.dropFirst(Int(skipped)).prefix(Int(request.maximumMatches)))
        let seen = request.countAllMatches ? UInt64(available.count)
            : min(UInt64(available.count), skipped + request.maximumMatches + 1)
        let more = seen - skipped > UInt64(selected.count)
        let state = !request.countAllMatches && more ? "match-limit" : read < length ? "byte-limit" : "complete-observed-input"
        let scanned = state == "match-limit" ? available[Int(seen - 1)] + UInt64(raw.count) : read
        var out = ObservedReaderFixture.common(owner, input, "find")
        out["query_generation"] = String(request.generation); out["search_observation"] = String(observation)
        out["encoding"] = request.encoding.rawValue; out["encoding_basis"] = "display-only-for-raw-search"
        out["mode"] = "raw-bytes"; out["requested_mode"] = "raw-bytes"; out["realized_mode"] = "raw-bytes"
        out["case_sensitive"] = true; out["needle"] = NSNull(); out["literal_text"] = NSNull()
        out["needle_hex"] = request.originalHex
        out["literal_original_hex"] = selected.isEmpty ? NSNull() : request.originalHex as Any
        out["literal_sha256"] = selected.isEmpty ? NSNull() : digest as Any
        out["retained_witness_bytes"] = String(selected.isEmpty ? 0 : raw.count)
        out["observed_length"] = String(length); out["final_observed_length"] = String(length)
        out["state"] = state; out["consistency"] = "unchanged-metadata-not-atomic"
        out["input_complete"] = state == "complete-observed-input"; out["search_complete"] = out["input_complete"]
        out["count_all_matches"] = request.countAllMatches; out["match_count_complete"] = out["search_complete"]
        out["max_matches"] = String(request.maximumMatches); out["max_scan_bytes"] = String(request.maximumScanBytes)
        out["max_read_calls"] = String(AtlasObservedReaderSearchLimits.readCalls)
        out["payload_bytes_read"] = String(read); out["scanned_input_bytes"] = String(scanned)
        out["read_calls"] = read == 0 ? "0" : "1"
        out["peak_input_buffer_bytes"] = String(min(read, AtlasObservedReaderSearchLimits.inputBufferBytes))
        out["additional_source_bytes_read"] = String(read); out["additional_read_calls"] = out["read_calls"]
        out["matches_seen"] = String(seen); out["retained_hits"] = String(selected.count)
        out["truncated"] = seen > UInt64(selected.count); out["unsupported_at"] = NSNull()
        out["page_start_after"] = String(request.pageStartAfter); out["skipped_matches"] = String(skipped)
        out["page_has_more_matches"] = more
        out["retention"] = "literal-witnesses-and-bounded-context"
        out["context_before_bytes"] = "160"; out["context_after_bytes"] = "160"
        var contextBytes: UInt64 = 0
        out["hits"] = try selected.enumerated().map { index, offset -> [String: Any] in
            let range = try AtlasObservedByteRange(start: offset, end: offset + UInt64(raw.count))
            let context = Self.context(range, source: source, read: read)
            let bounds = context["original_range"] as! [String: String]
            contextBytes += UInt64(bounds["end"]!)! - UInt64(bounds["start"]!)!
            return ["index": String(index), "occurrence_id": String(request.pageStartAfter + UInt64(index) + 1),
                "original_range": ObservedReaderFixture.range(range.start, range.end), "context": context]
        }
        out["retained_context_bytes"] = String(contextBytes)
        return out
    }

    static func witness(_ report: [String: Any], index: Int) -> [String: Any] {
        var out = report
        out["command"] = "search-hit"
        let row = (report["hits"] as! [[String: Any]])[index]
        for (key, value) in row { out[key] = value }
        out["text"] = NSNull(); out["original_hex"] = report["literal_original_hex"]
        out["witness_sha256"] = report["literal_sha256"]
        out["additional_source_bytes_read"] = "0"; out["additional_read_calls"] = "0"
        return out
    }

    static func page(_ owner: UInt64, _ input: AtlasObservedReaderInput, _ id: UInt64,
        witness: AtlasObservedReaderSearchWitness, request: AtlasObservedReaderRequest?,
        source: [UInt8] = ObservedRawFixture.bytes) throws -> [String: Any] {
        let captured = request == nil, length = UInt64(source.count)
        let context = witness.context!
        let selectedRequest: AtlasObservedReaderRequest
        if let request { selectedRequest = request }
        else {
            selectedRequest = try AtlasObservedReaderRequest(offset: context.originalRange.start,
                bytes: max(4, context.originalRange.count), encoding: witness.encoding)
        }
        let start = captured ? context.originalRange.start : selectedRequest.offset
        let end = captured ? context.originalRange.end : min(length, start + selectedRequest.bytes)
        let raw = captured ? context.originalHex : ObservedReaderFixture.hex(Array(source[Int(start)..<Int(end)]))
        var out = ObservedReaderFixture.page(owner, input, id, selectedRequest, length: length,
            text: "", originalHex: raw)
        out["command"] = captured ? "search-excerpt" : "observe-hit"
        out["text_kind"] = "original-bytes"; out["text"] = NSNull()
        out["has_replacements"] = NSNull(); out["text_unavailable_reason"] = "raw-bytes"
        out["visible_range"] = ObservedReaderFixture.range(start, end)
        out["first_physical_line"] = NSNull(); out["boundaries_adjusted"] = false
        let next: Any = start < end && end < length ? String(end) as Any : NSNull()
        out["next_offset"] = next
        out["byte_window"] = ["original_range": ObservedReaderFixture.range(start, end),
            "original_hex": raw, "next_offset": next] as [String: Any]
        let target = witness.target, skip = target.hit.occurrence - target.hit.index - 1
        out["find_hit"] = ["query_generation": String(target.generation), "search_observation": String(target.observation),
            "page_start_after": String(skip), "hit_index": String(target.hit.index), "occurrence_id": String(target.hit.occurrence),
            "original_range": ObservedReaderFixture.range(target.hit.range.start, target.hit.range.end),
            "decoded_utf8_range": NSNull(), "witness_verified": true,
            "verification": captured ? "retained-original-search-bytes" : "equal-original-bytes-in-new-observation",
            "mode": "raw-bytes", "requested_mode": "raw-bytes", "realized_mode": "raw-bytes",
            "case_sensitive": true, "token_boundaries_verified": false] as [String: Any]
        if captured {
            let bounds = ObservedReaderFixture.range(start, end)
            out["requested_visible_range"] = bounds; out["requested_capture_range"] = bounds
            out["captured_range"] = bounds; out["captured_bytes"] = String(end - start)
            out["consistency"] = "host-supplied-sequence"; out["whole_file_observed"] = false
            out["observation_source_bytes_read"] = "0"; out["observation_read_calls"] = "0"
            out["additional_source_bytes_read"] = "0"; out["additional_read_calls"] = "0"
            out["retained_search_context"] = ["query_generation": String(target.generation),
                "search_observation": String(target.observation), "page_start_after": String(skip),
                "hit_index": String(target.hit.index), "occurrence_id": String(target.hit.occurrence),
                "match_range": ObservedReaderFixture.range(target.hit.range.start, target.hit.range.end),
                "requested_range": ObservedReaderFixture.range(context.requestedRange.start, context.requestedRange.end),
                "original_range": bounds, "complete": context.complete] as [String: Any]
        }
        return out
    }
}

private final class ObservedRawProbe: @unchecked Sendable {
    let lifetime = ObservedReaderProbe()
    private let lock = NSLock()
    private var input: AtlasObservedReaderInput?
    private var observation: UInt64 = 1
    private var report: [String: Any]?
    private var pages: [UInt64: [String: Any]] = [:]
    private var requests: [AtlasObservedReaderSearchRequest] = []
    private var hits = 0, reads = 0, excerpts = 0, active = 0, peak = 0
    private var nextReply: ObservedReaderGate?
    private var nextHit: ObservedReaderGate?
    private var failing = false
    private func locked<T>(_ work: () throws -> T) rethrows -> T {
        lock.lock(); defer { lock.unlock() }; return try work()
    }
    var findRequests: [AtlasObservedReaderSearchRequest] { locked { requests } }
    var hitCount: Int { locked { hits } }
    var readCount: Int { locked { reads } }
    var excerptCount: Int { locked { excerpts } }
    var activeCount: Int { locked { active } }
    var peakCount: Int { locked { peak } }
    func blockReply(_ gate: ObservedReaderGate) { locked { nextReply = gate } }
    func blockHit(_ gate: ObservedReaderGate) { locked { nextHit = gate } }
    func failFind() { locked { failing = true } }

    var transport: AtlasObservedReaderTransport {
        let base = lifetime.transport
        var transport = AtlasObservedReaderTransport(create: base.create,
            open: { owner, input, flag in
                let value = try base.open(owner, input, flag)
                self.locked { self.input = input }
                return value
            }, info: base.info, window: base.window,
            retained: { owner, id in
                if let page = self.locked({ self.pages[id] }) {
                    return try ObservedReaderFixture.encode(ObservedReaderFixture.retained(page))
                }
                return try base.retained(owner, id)
            }, copy: base.copy, cancel: base.cancel, close: base.close, retirementFailed: base.retirementFailed)
        var search = AtlasObservedReaderSearchTransport(
            find: { _, _, _ in preconditionFailure("Raw Find entered a text transport") },
            hit: { owner, generation, index in try self.hit(owner, generation, index) })
        search.findBytesPage = { owner, request, _ in try self.find(owner, request) }
        search.observeHit = { owner, witness, request, _ in try self.page(owner, witness, request) }
        search.openExcerpt = { owner, witness, _ in try self.page(owner, witness, nil) }
        // Deliberately no text findPage: raw ordinal paging owns its capability.
        transport.search = search
        return transport
    }
    private func find(_ owner: UInt64, _ request: AtlasObservedReaderSearchRequest) throws -> String? {
        let state = locked { () -> (AtlasObservedReaderInput, UInt64, ObservedReaderGate?, Bool) in
            requests.append(request); active += 1; peak = max(peak, active); observation += 1
            let gate = nextReply, fail = failing; nextReply = nil; failing = false
            return (input!, observation, gate, fail)
        }
        defer { locked { active -= 1 } }
        if state.3 { return try ObservedReaderFixture.failure(owner, "OBSERVED_READER_SEARCH_FAILED") }
        let result = try ObservedRawFixture.report(owner, state.0, request, observation: state.1)
        locked { report = result } // Host replacement can precede canceled reply delivery.
        state.2?.wait()
        return try ObservedReaderFixture.encode(result)
    }
    private func hit(_ owner: UInt64, _ generation: UInt64, _ index: UInt64) throws -> String? {
        let state = locked { () -> ([String: Any]?, ObservedReaderGate?) in
            hits += 1; let gate = nextHit; nextHit = nil
            guard let report, report["query_generation"] as? String == String(generation),
                  index < UInt64((report["hits"] as! [[String: Any]]).count) else { return (nil, gate) }
            return (report, gate)
        }
        state.1?.wait()
        guard let report = state.0 else { return nil }
        return try ObservedReaderFixture.encode(ObservedRawFixture.witness(report, index: Int(index)))
    }
    private func page(_ owner: UInt64, _ witness: AtlasObservedReaderSearchWitness,
                      _ request: AtlasObservedReaderRequest?) throws -> String? {
        let state = locked { () -> (AtlasObservedReaderInput, UInt64) in
            observation += 1
            if request == nil { excerpts += 1 } else { reads += 1 }
            return (input!, observation)
        }
        let page = try ObservedRawFixture.page(owner, state.0, state.1, witness: witness, request: request)
        locked { pages[state.1] = page }
        return try ObservedReaderFixture.encode(page)
    }
}

@MainActor enum AtlasObservedReaderRawSearchTests {
    private static func reject(_ label: String, _ work: () throws -> Void) {
        do { try work(); preconditionFailure("Accepted invalid raw-search evidence: " + label) }
        catch { }
    }
    private static func wait(_ label: String, _ ready: () -> Bool) async throws {
        for _ in 0..<4_000 {
            if ready() { return }
            try await Task.sleep(for: .milliseconds(1))
        }
        preconditionFailure("Timed out: " + label)
    }
    private static func input() throws -> AtlasObservedReaderInput {
        try .init(root: "/repo", relativePath: Array("large.bin".utf8))
    }
    private static func request(_ needle: String = "00 ff", encoding: AtlasObservedReaderEncoding = .utf8,
                                start: UInt64 = 0, scan: UInt64 = 4096) throws -> AtlasObservedReaderSearchRequest {
        try .init(generation: 7, needle: needle, encoding: encoding, maximumScanBytes: scan,
            countAllMatches: true, caseSensitive: false, mode: .hexBytes, pageStartAfter: start)
    }
    private static func wire() throws {
        let sourceInput = try input()
        for encoding in AtlasObservedReaderEncoding.allCases {
            let query = try request("EF bb BF 00 FF c3 28", encoding: encoding)
            precondition(query.rawNeedle == [0xef, 0xbb, 0xbf, 0, 0xff, 0xc3, 0x28]
                && query.originalHex == "efbbbf00ffc328" && query.caseSensitive
                && query.needle == "EF bb BF 00 FF c3 28")
            _ = try request("00", encoding: encoding)
            _ = try request(String(repeating: "00", count: 1024), encoding: encoding)
            for bad in ["", "0", "0g", "00f", "é", "00\0ff", String(repeating: "00", count: 1025)] {
                reject("binary input grammar or length") { _ = try request(bad, encoding: encoding) }
            }
            let q = try request(encoding: encoding)
            let packet = try ObservedRawFixture.report(41, sourceInput, q)
            let report = try AtlasObservedReaderSearchReport.decode(ObservedReaderFixture.encode(packet),
                handle: 41, input: sourceInput, request: q)
            precondition(report.hits[0].range.start == 3 && report.hits[0].range.end == 5
                && report.matchesSeen == 260 && report.hits.count == 256 && report.pageHasMoreMatches)
            let target = report.target(for: report.hits[0])
            let witnessPacket = ObservedRawFixture.witness(packet, index: 0)
            let witness = try AtlasObservedReaderSearchWitness.decode(ObservedReaderFixture.encode(witnessPacket),
                handle: 41, input: sourceInput, report: report, target: target)
            precondition(witness.text == nil && witness.originalHex == "00ff"
                && witness.context?.text == nil && witness.context?.matchedTextRange == nil)
            let visible = try AtlasObservedReaderRequest(offset: 0, bytes: 9, encoding: encoding)
            let pagePacket = try ObservedRawFixture.page(41, sourceInput, 3, witness: witness, request: visible)
            let page = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(pagePacket),
                handle: 41, input: sourceInput, request: visible, hit: witness)
            try witness.validateVerifiedContext(page)
            precondition(page.isByteOnly && page.byteWindow?.originalHex.hasPrefix("efbbbf00ff") == true
                && page.findHit?.decodedRange == nil && page.verifiedSearchSelection == nil
                && witness.verify(context: page) == .verifiedBytes)
            var shortened = pagePacket
            let shortenedHex = ObservedReaderFixture.hex(Array(ObservedRawFixture.bytes.prefix(7)))
            shortened["captured_range"] = ObservedReaderFixture.range(0, 7)
            shortened["captured_bytes"] = "7"; shortened["requested_capture_filled"] = false
            shortened["final_observed_length"] = "7"; shortened["consistency"] = "short-read"
            shortened["observation_source_bytes_read"] = "7"; shortened["observation_read_calls"] = "2"
            shortened["additional_source_bytes_read"] = "7"; shortened["additional_read_calls"] = "2"
            shortened["visible_range"] = ObservedReaderFixture.range(0, 7)
            shortened["original_hex"] = shortenedHex; shortened["next_offset"] = "7"
            shortened["byte_window"] = ["original_range": ObservedReaderFixture.range(0, 7),
                "original_hex": shortenedHex, "next_offset": "7"] as [String: Any]
            let shortPage = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(shortened),
                handle: 41, input: sourceInput, request: visible, hit: witness)
            precondition(shortPage.isByteOnly && !shortPage.boundariesAdjusted
                && shortPage.observation.requestedVisible.end == 9
                && shortPage.observation.finalObservedLength == 7
                && shortPage.byteWindow?.end == 7 && shortPage.byteWindow?.nextOffset == 7
                && shortPage.byteWindow?.sliceHex(start: 3, end: 5) == "00ff"
                && witness.verify(context: shortPage) == .verifiedBytes,
                "A short raw read clips its admitted window without claiming decoder boundary adjustment")
            let excerptPacket = try ObservedRawFixture.page(41, sourceInput, 4, witness: witness, request: nil)
            let excerpt = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(excerptPacket),
                handle: 41, input: sourceInput, capturedHit: witness)
            try witness.validateVerifiedContext(excerpt)
            precondition(excerpt.isByteOnly && excerpt.byteWindow?.start == witness.context?.originalRange.start
                && excerpt.byteWindow?.end == witness.context?.originalRange.end
                && witness.verify(context: excerpt) == .capturedBytes)
            for (key, value) in [("needle_hex", "00fe" as Any), ("literal_text", "00ff" as Any),
                ("needle", "00ff" as Any), ("case_sensitive", false as Any),
                ("encoding_basis", "explicit-for-this-search" as Any), ("realized_mode", "exact-decoded-text" as Any)] {
                var bad = packet; bad[key] = value
                reject("raw query cannot be relabeled as decoded text") {
                    _ = try AtlasObservedReaderSearchReport.decode(ObservedReaderFixture.encode(bad),
                        handle: 41, input: sourceInput, request: q)
                }
            }
            for (key, value) in [("text", "\u{fffd}" as Any), ("original_hex", "00fe" as Any),
                ("additional_source_bytes_read", "1" as Any), ("occurrence_id", "2" as Any)] {
                var bad = witnessPacket; bad[key] = value
                reject("retained witness has exact bytes, identity and zero new I/O") {
                    _ = try AtlasObservedReaderSearchWitness.decode(ObservedReaderFixture.encode(bad),
                        handle: 41, input: sourceInput, report: report, target: target)
                }
            }
            var missingText = witnessPacket; missingText.removeValue(forKey: "text")
            reject("raw witness requires an explicit null text domain") {
                _ = try AtlasObservedReaderSearchWitness.decode(ObservedReaderFixture.encode(missingText),
                    handle: 41, input: sourceInput, report: report, target: target)
            }
            var mapped = pagePacket, hit = pagePacket["find_hit"] as! [String: Any]
            hit["decoded_utf8_range"] = ObservedReaderFixture.range(0, 1); mapped["find_hit"] = hit
            reject("raw hits cannot acquire invented Unicode coordinates") {
                _ = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(mapped),
                    handle: 41, input: sourceInput, request: visible, hit: witness)
            }
            var changed = pagePacket
            changed["original_hex"] = String(repeating: "00", count: 9)
            var window = changed["byte_window"] as! [String: Any]; window["original_hex"] = changed["original_hex"]
            changed["byte_window"] = window
            reject("new bytes cannot borrow an earlier raw witness") {
                _ = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(changed),
                    handle: 41, input: sourceInput, request: visible, hit: witness)
            }
            let bomQuery = try request("efbbbf", encoding: encoding)
            let bom = try AtlasObservedReaderSearchReport.decode(ObservedReaderFixture.encode(
                ObservedRawFixture.report(41, sourceInput, bomQuery, matches: [0])),
                handle: 41, input: sourceInput, request: bomQuery)
            precondition(bom.hits[0].range.start == 0 && bom.hits[0].range.end == 3,
                "Raw search includes the initial BOM independently of the display decoder")
        }
        let q = try request(), emptyPacket = try ObservedRawFixture.report(41, sourceInput, q, matches: [])
        let empty = try AtlasObservedReaderSearchReport.decode(ObservedReaderFixture.encode(emptyPacket),
            handle: 41, input: sourceInput, request: q)
        precondition(empty.hits.isEmpty && empty.matchCountComplete)
        var missing = emptyPacket; missing.removeValue(forKey: "needle_hex")
        reject("even an empty result attests the exact binary query") {
            _ = try AtlasObservedReaderSearchReport.decode(ObservedReaderFixture.encode(missing),
                handle: 41, input: sourceInput, request: q)
        }
        let limited = try request(scan: 32)
        let partial = try AtlasObservedReaderSearchReport.decode(ObservedReaderFixture.encode(
            ObservedRawFixture.report(41, sourceInput, limited)), handle: 41, input: sourceInput, request: limited)
        precondition(partial.state == "byte-limit" && !partial.matchCountComplete
            && partial.unsupportedAt == nil && !partial.hits.isEmpty)
    }

    private static func model() async throws {
        let probe = ObservedRawProbe(), reader = AtlasObservedReaderModel(transport: probe.transport)
        reader.pageBytes = 4
        reader.open(.init(input: try input(), project: UUID(), access: nil))
        try await wait("raw reader opened") { !reader.busy && reader.page != nil }
        reader.searchMode = .hexBytes; reader.searchText = "00 ff"; reader.countAllSearchMatches = true
        reader.searchCaseSensitive = false
        precondition(reader.supportsRawByteSearch && reader.canSearch)
        reader.find()
        try await wait("raw scan accepted") { !reader.busy && reader.searchAuthorized }
        let first = reader.searchReport!, oldTarget = first.target(for: first.hits[0])
        precondition(first.request.caseSensitive && first.request.rawNeedle == [0, 255] && reader.canNextSearchPage)
        reader.selectSearchHit(oldTarget)
        try await wait("raw witness selected") { !reader.busy && reader.selectedSearchWitness != nil }
        precondition(reader.selectedSearchWitness?.text == nil && reader.selectedSearchWitness?.originalHex == "00ff"
            && probe.readCount == 0 && probe.lifetime.copyCount == 0)
        reader.goToVerifiedMatch()
        try await wait("raw hit activated") { !reader.busy && reader.page?.isByteOnly == true }
        precondition(reader.source == nil && reader.searchSelection == nil && reader.currentByteSelection?.start == 3
            && reader.currentByteSelection?.end == 5)
        let selected = reader.currentByteSelection!
        precondition(reader.selectedOriginalHex(selectionID: selected.id) == "00ff" && probe.readCount == 1
            && probe.lifetime.copyCount == 0 && !reader.canCopySelection)
        reader.openSearchExcerpt()
        try await wait("captured raw excerpt opened") { !reader.busy && reader.page?.findHit?.isCapturedExcerpt == true }
        let captured = reader.page!
        precondition(reader.source == nil && probe.readCount == 1 && probe.excerptCount == 1)
        reader.goToSearchOccurrence("258")
        try await wait("later raw ordinal selected") {
            !reader.busy && reader.selectedSearchWitness?.target.hit.occurrence == 258
        }
        let later = reader.searchReport!
        precondition(later.request.pageStartAfter == 256 && later.hits.count == 4
            && later.request.generation > first.request.generation && later.observation > first.observation
            && reader.selectedSearchWitness?.target.hit.index == 1 && reader.page?.matches(captured) == true)
        let hitCalls = probe.hitCount
        reader.selectSearchHit(oldTarget)
        precondition(probe.hitCount == hitCalls, "A raw row cannot borrow an index from a replacement query")
        reader.previousSearchPage()
        try await wait("raw first page rescanned") { !reader.busy && reader.searchReport?.request.pageStartAfter == 0 }
        precondition(probe.findRequests.map(\.pageStartAfter) == [0, 256, 0],
            "Raw ordinal pages must use the binary transport even when text paging is unavailable")

        let accepted = reader.searchReport!, page = reader.page!
        probe.failFind(); reader.find()
        try await wait("refused raw replacement settled") { !reader.busy }
        precondition(!reader.searchAuthorized && reader.searchReport?.request == accepted.request
            && reader.page?.matches(page) == true)
        let gate = ObservedReaderGate(); probe.blockReply(gate); reader.find()
        try await wait("raw replacement waiting for delivery") { gate.entered }
        reader.cancel()
        precondition(!reader.searchAuthorized && reader.page?.matches(page) == true)
        gate.release(); reader.find()
        try await wait("new raw generation after cancellation") {
            !reader.busy && reader.searchAuthorized && probe.activeCount == 0
        }
        precondition(reader.searchReport!.request.generation > accepted.request.generation + 2 && probe.peakCount == 1)
        let newest = reader.searchReport!, target = newest.target(for: newest.hits[0])
        let hitGate = ObservedReaderGate(); probe.blockHit(hitGate); reader.selectSearchHit(target)
        try await wait("old raw witness delivery blocked") { hitGate.entered }
        reader.searchText = "00 FF" // Same bytes, different draft still revokes the earlier callback.
        hitGate.release()
        try await wait("old raw witness drained") { !reader.busy }
        await Task.yield()
        precondition(reader.selectedSearchWitness == nil && !reader.searchAuthorized && reader.page?.matches(page) == true)
        reader.back()
        try await wait("raw history restored") { !reader.busy && reader.page?.findHit?.isCapturedExcerpt == false }
        reader.forward()
        try await wait("captured raw history restored") { !reader.busy && reader.page?.matches(captured) == true }
        precondition(reader.source == nil && reader.currentByteSelection != nil && probe.readCount == 1
            && reader.selectedSearchWitness == nil,
            "History must restore captured raw bytes after query revocation without rereading a path")
        // Restart Find from the restored byte selection, including NUL and a
        // malformed UTF-8 byte. No text selection, copy or pathname reopen occurs.
        let current = reader.currentByteSelection!
        let callsBeforeSelectionFind = probe.findRequests.count
        reader.searchMode = .text; reader.searchText = "unrelated"
        precondition(reader.canFindSelectedBytes)
        precondition(!reader.findSelectedBytes(selectionID: selected.id))
        precondition(probe.findRequests.count == callsBeforeSelectionFind && reader.searchMode == .text)
        precondition(reader.findSelectedBytes(selectionID: current.id))
        try await wait("selected raw bytes searched") { !reader.busy && reader.searchAuthorized }
        precondition(reader.searchMode == .hexBytes && reader.searchText == "00ff"
            && probe.findRequests.count == callsBeforeSelectionFind + 1
            && probe.findRequests.last?.rawNeedle == [0, 255]
            && probe.findRequests.last?.pageStartAfter == 0 && probe.findRequests.last?.caseSensitive == true
            && probe.lifetime.createCount == 1 && probe.lifetime.copyCount == 0 && probe.readCount == 1)
        reader.close()
        try await wait("raw reader retired") { probe.lifetime.closedCount == probe.lifetime.createCount }

        let legacyProbe = ObservedReaderProbe()
        var legacyTransport = legacyProbe.transport
        legacyTransport.search = .init(
            find: { _, _, _ in preconditionFailure("Unsupported raw Find crossed the text transport") },
            hit: { _, _, _ in nil })
        let legacy = AtlasObservedReaderModel(transport: legacyTransport)
        legacy.pageBytes = 4
        legacy.open(.init(input: try input(), project: UUID(), access: nil))
        try await wait("legacy search reader opened") { !legacy.busy && legacy.page != nil }
        legacy.searchText = "00ff"; legacy.searchMode = .hexBytes
        precondition(!legacy.supportsRawByteSearch && !legacy.canSearch)
        legacy.find()
        precondition(!legacy.busy && legacy.searchReport == nil && legacy.source != nil)
        legacy.close()
        try await wait("legacy search reader retired") { legacyProbe.closedCount == legacyProbe.createCount }
    }

    static func run() async throws {
        try wire()
        try await model()
    }
}
