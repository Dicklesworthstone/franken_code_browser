import Foundation

/// Injected wire/model evidence only. These fixtures do not replace the Rust
/// streaming tests or claim native rendering/large-workspace qualification.
private enum ObservedSearchFixture {
    static func report(_ owner: UInt64, _ input: AtlasObservedReaderInput,
        _ request: AtlasObservedReaderSearchRequest, observation: UInt64 = 2,
        length: UInt64 = 64, offsets: [UInt64] = [4], state: String = "complete-observed-input",
        consistency: String = "unchanged-metadata-not-atomic", matchesSeen: UInt64? = nil,
        spellings: [String]? = nil) -> [String: Any] {
        var out = ObservedReaderFixture.common(owner, input, "find")
        let bytes = min(length, request.maximumScanBytes)
        let literals = spellings ?? Array(repeating: request.needle, count: offsets.count)
        precondition(literals.count == offsets.count)
        out["query_generation"] = String(request.generation); out["search_observation"] = String(observation)
        out["encoding"] = request.encoding.rawValue; out["encoding_basis"] = "explicit-for-this-search"
        out["mode"] = request.wireMode; out["case_sensitive"] = request.caseSensitive
        if request.mode == .occurrences {
            out["requested_mode"] = "occurrences"; out["realized_mode"] = "whole-token-occurrences"
            out["evidence_level"] = "whole-token-text-candidate"; out["includes_comments_and_literals"] = true
            out["compiler_resolved"] = false; out["semantic_complete"] = false
        }
        out["retention"] = "literal-witnesses-only"; out["literal_text"] = request.needle
        out["literal_original_hex"] = offsets.isEmpty ? NSNull() : request.originalHex as Any
        out["literal_sha256"] = offsets.isEmpty ? NSNull() : String(repeating: "b", count: 64) as Any
        if !request.caseSensitive {
            out["literal_original_hex"] = NSNull(); out["literal_sha256"] = NSNull()
            out["retained_witness_bytes"] = String(literals.reduce(0) {
                $0 + AtlasObservedReaderSearchRequest.originalBytes($1, encoding: request.encoding).count
            })
        }
        out["observed_length"] = String(length); out["final_observed_length"] = String(length)
        out["state"] = state; out["consistency"] = consistency
        out["input_complete"] = state == "complete-observed-input"
        out["search_complete"] = state == "complete-observed-input" && consistency == "unchanged-metadata-not-atomic"
        out["count_all_matches"] = request.countAllMatches
        out["match_count_complete"] = out["search_complete"]
        out["max_matches"] = String(request.maximumMatches); out["max_scan_bytes"] = String(request.maximumScanBytes)
        out["max_read_calls"] = String(AtlasObservedReaderSearchLimits.readCalls)
        out["payload_bytes_read"] = String(bytes); out["scanned_input_bytes"] = String(bytes)
        out["read_calls"] = bytes == 0 ? "0" : "1"
        out["peak_input_buffer_bytes"] = String(min(bytes, AtlasObservedReaderSearchLimits.inputBufferBytes))
        let seen = matchesSeen ?? (request.pageStartAfter + UInt64(offsets.count + (state == "match-limit" ? 1 : 0)))
        out["matches_seen"] = String(seen)
        out["retained_hits"] = String(offsets.count); out["truncated"] = seen > UInt64(offsets.count)
        let skipped = min(request.pageStartAfter, seen)
        out["page_start_after"] = String(request.pageStartAfter); out["skipped_matches"] = String(skipped)
        out["page_has_more_matches"] = seen - skipped > UInt64(offsets.count)
        out["unsupported_at"] = NSNull()
        out["additional_source_bytes_read"] = String(bytes); out["additional_read_calls"] = out["read_calls"]
        out["hits"] = offsets.enumerated().map { index, start in
            let literalBytes = UInt64(AtlasObservedReaderSearchRequest.originalBytes(literals[index], encoding: request.encoding).count)
            var row: [String: Any] = ["index": String(index), "occurrence_id": String(request.pageStartAfter + UInt64(index) + 1),
                "original_range": ObservedReaderFixture.range(start, start + literalBytes)]
            if !request.caseSensitive {
                row["witness_sha256"] = String(repeating: index % 2 == 0 ? "b" : "c", count: 64)
                row["fixture_spelling"] = literals[index]
            }
            return row
        }
        return out
    }
    static func witness(_ report: [String: Any], index: Int = 0) -> [String: Any] {
        var out = report; out["command"] = "search-hit"
        let hits = report["hits"] as! [[String: Any]]
        for (key, value) in hits[index] { out[key] = value }
        out["text"] = report["literal_text"]; out["original_hex"] = report["literal_original_hex"]
        out["witness_sha256"] = report["literal_sha256"]
        if report["case_sensitive"] as? Bool == false {
            let spelling = hits[index]["fixture_spelling"] as! String
            let encoding = AtlasObservedReaderEncoding(rawValue: report["encoding"] as! String)!
            out["text"] = spelling
            out["original_hex"] = ObservedReaderFixture.hex(AtlasObservedReaderSearchRequest.originalBytes(spelling, encoding: encoding))
            out["witness_sha256"] = hits[index]["witness_sha256"]
        }
        out["additional_source_bytes_read"] = "0"; out["additional_read_calls"] = "0"
        return out
    }

    static func withContext(_ report: [String: Any], source: String,
        encoding: AtlasObservedReaderEncoding) -> [String: Any] {
        let bytes = AtlasObservedReaderSearchRequest.originalBytes(source, encoding: encoding)
        precondition(bytes.count <= 160 && report["state"] as? String == "complete-observed-input")
        var out = report, rows = report["hits"] as! [[String: Any]]
        for index in rows.indices {
            let range = rows[index]["original_range"] as! [String: String]
            let start = Int(range["start"]!)!, end = Int(range["end"]!)!
            let before = ObservedReaderFixture.decodedOriginal(Array(bytes[..<start]), encoding: encoding)
            let matched = ObservedReaderFixture.decodedOriginal(Array(bytes[start..<end]), encoding: encoding)
            rows[index]["context"] = ["state": "retained", "complete": true,
                "requested_range": ObservedReaderFixture.range(0, UInt64(bytes.count)),
                "original_range": ObservedReaderFixture.range(0, UInt64(bytes.count)), "match_range": range,
                "original_hex": ObservedReaderFixture.hex(bytes), "text": source,
                "text_original_range": ObservedReaderFixture.range(0, UInt64(bytes.count)),
                "match_decoded_range": ObservedReaderFixture.range(UInt64(before.utf8.count), UInt64(before.utf8.count + matched.utf8.count)),
                "text_has_replacements": false, "text_unavailable_reason": NSNull()] as [String: Any]
        }
        out["hits"] = rows
        out["retention"] = "literal-witnesses-and-bounded-context"
        out["context_before_bytes"] = "160"; out["context_after_bytes"] = "160"
        out["retained_context_bytes"] = String(bytes.count * rows.count)
        return out
    }

    static func capturedPage(_ owner: UInt64, _ input: AtlasObservedReaderInput,
        _ id: UInt64, report: [String: Any], index: Int = 0) throws -> [String: Any] {
        let row = (report["hits"] as! [[String: Any]])[index]
        let context = row["context"] as! [String: Any]
        let captured = context["original_range"] as! [String: String]
        let visible = context["text_original_range"] as! [String: String]
        let start = UInt64(captured["start"]!)!, end = UInt64(captured["end"]!)!
        let visibleStart = UInt64(visible["start"]!)!, visibleEnd = UInt64(visible["end"]!)!
        let length = UInt64(report["observed_length"] as! String)!
        let guardedStart = start == 0 ? 0 : start + 4, guardedEnd = end == length ? end : end - 4
        let request = try AtlasObservedReaderRequest(offset: guardedStart, bytes: max(4, end - start),
            encoding: AtlasObservedReaderEncoding(rawValue: report["encoding"] as! String)!)
        let raw = Array((context["original_hex"] as! String).utf8)
        let hex = String(decoding: raw[Int(visibleStart - start) * 2..<Int(visibleEnd - start) * 2], as: UTF8.self)
        var page = ObservedReaderFixture.page(owner, input, id, request, length: length,
            text: context["text"] as! String, originalHex: hex)
        page["command"] = "search-excerpt"
        page["requested_visible_range"] = ObservedReaderFixture.range(guardedStart, guardedEnd)
        page["requested_capture_range"] = captured; page["captured_range"] = captured
        page["captured_bytes"] = String(end - start); page["visible_range"] = visible
        page["boundaries_adjusted"] = visible != ObservedReaderFixture.range(guardedStart, guardedEnd)
        page["has_replacements"] = context["text_has_replacements"]
        page["consistency"] = "host-supplied-sequence"; page["whole_file_observed"] = false
        page["next_offset"] = visibleEnd < length ? String(visibleEnd) as Any : NSNull()
        page["observation_source_bytes_read"] = "0"; page["observation_read_calls"] = "0"
        page["additional_source_bytes_read"] = "0"; page["additional_read_calls"] = "0"
        var navigation: [String: Any] = ["query_generation": report["query_generation"]!,
            "search_observation": report["search_observation"]!, "page_start_after": report["page_start_after"]!,
            "hit_index": row["index"]!, "occurrence_id": row["occurrence_id"]!,
            "original_range": row["original_range"]!, "decoded_utf8_range": context["match_decoded_range"]!,
            "witness_verified": true, "verification": "retained-original-search-bytes",
            "mode": report["mode"]!, "case_sensitive": report["case_sensitive"]!,
            "token_boundaries_verified": report["mode"] as? String == "whole-token-occurrences"]
        for key in ["requested_mode", "realized_mode", "evidence_level", "includes_comments_and_literals",
                    "compiler_resolved", "semantic_complete"] { navigation[key] = report[key] }
        page["find_hit"] = navigation
        page["retained_search_context"] = ["query_generation": report["query_generation"]!,
            "search_observation": report["search_observation"]!, "page_start_after": report["page_start_after"]!,
            "hit_index": row["index"]!, "occurrence_id": row["occurrence_id"]!, "match_range": row["original_range"]!,
            "requested_range": context["requested_range"]!, "original_range": captured, "complete": context["complete"]!]
        return page
    }
}

private final class ObservedSearchProbe: @unchecked Sendable {
    let lifetime = ObservedReaderProbe()
    private let verifiedNavigation: Bool
    private let paging: Bool
    private let capturesContext: Bool
    private let lock = NSLock()
    private var inputs: [UInt64: AtlasObservedReaderInput] = [:]
    private var revisions: [UInt64: UInt64] = [:]
    private var reports: [UInt64: [String: Any]] = [:]
    private var pages: [UInt64: [UInt64: [String: Any]]] = [:]
    private var content = "old\n"
    private var nextFindGate: ObservedReaderGate?, nextHitGate: ObservedReaderGate?, nextWindowGate: ObservedReaderGate?
    private var nextFindReplyGate: ObservedReaderGate?
    private var nextExcerptGate: ObservedReaderGate?
    private var findFailure = false, staleFind = false, staleWindow = false
    private var hitFailure = false, wrongHit = false
    private var verifiedFailure = false, malformedNeighbor = false
    private var active = 0, mostActive = 0, windows = 0, hits = 0
    private var verifiedJumps = 0
    private var excerptOpens = 0, excerptFailure = false
    private var generations: [UInt64] = []
    private var startAfters: [UInt64] = []

    init(verifiedNavigation: Bool = false, paging: Bool = true, capturesContext: Bool = false) {
        self.verifiedNavigation = verifiedNavigation; self.paging = paging; self.capturesContext = capturesContext
    }

    var transport: AtlasObservedReaderTransport {
        let base = lifetime.transport
        let verified: (@Sendable (UInt64, AtlasObservedReaderSearchWitness, AtlasObservedReaderRequest,
            AtlasSearchCancellation) throws -> String?)?
        if verifiedNavigation {
            verified = { owner, witness, request, _ in
                try self.verifiedJump(owner, witness, request)
            }
        } else {
            verified = nil
        }
        let paged: (@Sendable (UInt64, AtlasObservedReaderSearchRequest,
            AtlasSearchCancellation) throws -> String?)?
        if paging {
            paged = { owner, request, _ in
                try self.find(owner, request)
            }
        } else {
            paged = nil
        }
        let excerpt: (@Sendable (UInt64, AtlasObservedReaderSearchWitness,
            AtlasSearchCancellation) throws -> String?)?
        if capturesContext {
            excerpt = { owner, witness, _ in
                try self.openExcerpt(owner, witness)
            }
        } else {
            excerpt = nil
        }
        return .init(create: base.create,
            open: { owner, input, flag in
                let reply = try base.open(owner, input, flag)
                self.recordOpen(owner, input)
                return reply
            }, info: base.info,
            window: { owner, request, _ in try self.window(owner, request) },
            retained: { owner, observation in try self.retained(owner, observation) },
            copy: { owner, observation, start, end in try self.copy(owner, observation, start, end) },
            cancel: base.cancel, close: base.close, retirementFailed: base.retirementFailed,
            search: .init(find: { owner, request, _ in try self.find(owner, request) },
                hit: { owner, generation, index in try self.hit(owner, generation, index) },
                observeHit: verified, findPage: paged, openExcerpt: excerpt),
            resolveSelection: { owner, observation, start, end in
                try self.selection(owner, observation, start, end)
            })
    }
    private func recordOpen(_ owner: UInt64, _ input: AtlasObservedReaderInput) {
        lock.lock(); defer { lock.unlock() }; inputs[owner] = input; revisions[owner] = 0
    }
    func setContent(_ value: String) { lock.lock(); content = value; lock.unlock() }
    func blockFind(_ gate: ObservedReaderGate) { lock.lock(); nextFindGate = gate; lock.unlock() }
    func blockFindReply(_ gate: ObservedReaderGate) { lock.lock(); nextFindReplyGate = gate; lock.unlock() }
    func blockHit(_ gate: ObservedReaderGate) { lock.lock(); nextHitGate = gate; lock.unlock() }
    func blockWindow(_ gate: ObservedReaderGate) { lock.lock(); nextWindowGate = gate; lock.unlock() }
    func blockExcerpt(_ gate: ObservedReaderGate) { lock.lock(); nextExcerptGate = gate; lock.unlock() }
    func failExcerpt() { lock.lock(); excerptFailure = true; lock.unlock() }
    func failFind() { lock.lock(); findFailure = true; lock.unlock() }
    func failHit() { lock.lock(); hitFailure = true; lock.unlock() }
    func returnWrongHit() { lock.lock(); wrongHit = true; lock.unlock() }
    func failVerifiedJump() { lock.lock(); verifiedFailure = true; lock.unlock() }
    func useMalformedNeighbor() { lock.lock(); malformedNeighbor = true; lock.unlock() }
    func duplicateFindObservation() { lock.lock(); staleFind = true; lock.unlock() }
    func duplicateWindowObservation() { lock.lock(); staleWindow = true; lock.unlock() }
    var activeCount: Int { lock.lock(); defer { lock.unlock() }; return active }
    var maximumActive: Int { lock.lock(); defer { lock.unlock() }; return mostActive }
    var windowCount: Int { lock.lock(); defer { lock.unlock() }; return windows }
    var hitCount: Int { lock.lock(); defer { lock.unlock() }; return hits }
    var verifiedJumpCount: Int { lock.lock(); defer { lock.unlock() }; return verifiedJumps }
    var excerptOpenCount: Int { lock.lock(); defer { lock.unlock() }; return excerptOpens }
    var findGenerations: [UInt64] { lock.lock(); defer { lock.unlock() }; return generations }
    var findStartAfters: [UInt64] { lock.lock(); defer { lock.unlock() }; return startAfters }
    private func finish() { lock.lock(); active -= 1; lock.unlock() }
    private func revision(_ owner: UInt64) -> UInt64 {
        let next = (revisions[owner] ?? 0) + 1; revisions[owner] = next; return next
    }
    private func window(_ owner: UInt64, _ request: AtlasObservedReaderRequest) throws -> String? {
        lock.lock()
        guard let input = inputs[owner] else { lock.unlock(); return nil }
        let bytes = AtlasObservedReaderSearchRequest.originalBytes(content, encoding: request.encoding)
        let id = revision(owner), stale = staleWindow, gate = nextWindowGate
        staleWindow = false; nextWindowGate = nil; windows += 1; active += 1; mostActive = max(mostActive, active)
        lock.unlock(); defer { finish() }; gate?.wait()
        guard request.offset <= UInt64(bytes.count) else {
            return try ObservedReaderFixture.failure(owner, "OBSERVED_READER_OFFSET")
        }
        let end = Int(min(UInt64(bytes.count), request.offset + request.bytes))
        let selected = Array(bytes[Int(request.offset)..<end])
        let encoding: String.Encoding = switch request.encoding {
        case .utf8: .utf8
        case .utf16le: .utf16LittleEndian
        case .utf16be: .utf16BigEndian
        }
        let text = String(bytes: selected, encoding: encoding) ?? ""
        let page = ObservedReaderFixture.page(owner, input, stale ? id - 1 : id, request,
            length: UInt64(bytes.count), text: text, originalHex: ObservedReaderFixture.hex(selected))
        lock.lock(); pages[owner, default: [:]][id] = page; lock.unlock()
        return try ObservedReaderFixture.encode(page)
    }
    private func find(_ owner: UInt64, _ request: AtlasObservedReaderSearchRequest) throws -> String? {
        lock.lock()
        guard let input = inputs[owner] else { lock.unlock(); return nil }
        let id = revision(owner), fail = findFailure, stale = staleFind, gate = nextFindGate, text = content
        let replyGate = nextFindReplyGate
        findFailure = false; staleFind = false; nextFindGate = nil; nextFindReplyGate = nil
        generations.append(request.generation); startAfters.append(request.pageStartAfter)
        active += 1; mostActive = max(mostActive, active)
        lock.unlock(); defer { finish() }; gate?.wait()
        if fail { return try ObservedReaderFixture.failure(owner, "OBSERVED_READER_SEARCH_FAILED") }
        let bytes = AtlasObservedReaderSearchRequest.originalBytes(text, encoding: request.encoding)
        let needle = AtlasObservedReaderSearchRequest.originalBytes(request.needle, encoding: request.encoding)
        // Scheduling fixtures need only ASCII case changes. Unicode expansion
        // and original-byte span evidence are explicitly authored below; this
        // injected probe is not a second implementation of the shared matcher.
        if !request.caseSensitive {
            precondition(text.unicodeScalars.allSatisfy { $0.value < 128 }
                && request.needle.unicodeScalars.allSatisfy { $0.value < 128 })
        }
        let haystack = request.caseSensitive ? bytes : bytes.map { (65...90).contains($0) ? $0 + 32 : $0 }
        let sought = request.caseSensitive ? needle : needle.map { (65...90).contains($0) ? $0 + 32 : $0 }
        let count = min(bytes.count, Int(request.maximumScanBytes))
        var allOffsets: [UInt64] = []
        if count >= needle.count {
            for offset in 0...(count - needle.count) where haystack[offset..<(offset + needle.count)].elementsEqual(sought) {
                allOffsets.append(UInt64(offset))
                if !request.countAllMatches, UInt64(allOffsets.count) > request.pageStartAfter,
                   UInt64(allOffsets.count) - request.pageStartAfter > request.maximumMatches { break }
            }
        }
        let state: String
        let skipped = min(request.pageStartAfter, UInt64(allOffsets.count))
        if !request.countAllMatches && UInt64(allOffsets.count) - skipped > request.maximumMatches {
            state = "match-limit"
        } else { state = count == bytes.count ? "complete-observed-input" : "byte-limit" }
        let retained = Array(allOffsets.dropFirst(Int(skipped)).prefix(Int(request.maximumMatches)))
        let seen = UInt64(allOffsets.count)
        var report = ObservedSearchFixture.report(owner, input, request, observation: stale ? id - 1 : id,
            length: UInt64(bytes.count), offsets: retained, state: state, matchesSeen: seen,
            spellings: retained.map { ObservedReaderFixture.decodedOriginal(
                Array(bytes[Int($0)..<(Int($0) + needle.count)]), encoding: request.encoding) })
        if capturesContext { report = ObservedSearchFixture.withContext(report, source: text, encoding: request.encoding) }
        lock.lock(); reports[owner] = report; lock.unlock()
        replyGate?.wait()
        return try ObservedReaderFixture.encode(report)
    }

    private func openExcerpt(_ owner: UInt64, _ witness: AtlasObservedReaderSearchWitness) throws -> String? {
        lock.lock()
        guard let input = inputs[owner], let report = reports[owner],
              report["query_generation"] as? String == String(witness.target.generation) else {
            lock.unlock(); return try ObservedReaderFixture.failure(owner, "OBSERVED_READER_STALE_QUERY")
        }
        let id = revision(owner), gate = nextExcerptGate, fail = excerptFailure
        nextExcerptGate = nil; excerptFailure = false; excerptOpens += 1
        active += 1; mostActive = max(mostActive, active)
        lock.unlock(); defer { finish() }; gate?.wait()
        if fail { return try ObservedReaderFixture.failure(owner, "OBSERVED_READER_SEARCH_CONTEXT_UNAVAILABLE") }
        // Only the accepted report supplies bytes here. A later live edit or
        // query cannot supply the excerpt for this captured operation.
        let page = try ObservedSearchFixture.capturedPage(owner, input, id, report: report,
            index: Int(witness.target.hit.index))
        lock.lock(); pages[owner, default: [:]][id] = page; lock.unlock()
        return try ObservedReaderFixture.encode(page)
    }

    private func verifiedJump(_ owner: UInt64, _ witness: AtlasObservedReaderSearchWitness,
                              _ request: AtlasObservedReaderRequest) throws -> String? {
        lock.lock()
        guard let input = inputs[owner], let report = reports[owner],
              report["query_generation"] as? String == String(witness.target.generation) else {
            lock.unlock(); return try ObservedReaderFixture.failure(owner, "OBSERVED_READER_STALE_QUERY")
        }
        let id = revision(owner), text = content, fail = verifiedFailure, malformed = malformedNeighbor
        verifiedFailure = false; verifiedJumps += 1
        lock.unlock()
        if fail { return try ObservedReaderFixture.failure(owner, "OBSERVED_READER_SEARCH_HIT_CHANGED") }
        var bytes = AtlasObservedReaderSearchRequest.originalBytes(text, encoding: request.encoding)
        if malformed && request.encoding == .utf8 && !bytes.isEmpty { bytes[0] = 0xff }
        let hit = witness.target.hit.range
        guard request.offset <= hit.start, hit.end <= UInt64(bytes.count),
              ObservedReaderFixture.hex(Array(bytes[Int(hit.start)..<Int(hit.end)])) == witness.originalHex else {
            return try ObservedReaderFixture.failure(owner, "OBSERVED_READER_SEARCH_HIT_CHANGED")
        }
        let end = Int(min(UInt64(bytes.count), request.offset + request.bytes))
        guard hit.end <= UInt64(end) else { return try ObservedReaderFixture.failure(owner, "OBSERVED_READER_SEARCH_HIT_CHANGED") }
        let selected = Array(bytes[Int(request.offset)..<end])
        let encoding: String.Encoding = switch request.encoding {
        case .utf8: .utf8
        case .utf16le: .utf16LittleEndian
        case .utf16be: .utf16BigEndian
        }
        let decoded = request.encoding == .utf8 ? String(decoding: selected, as: UTF8.self)
            : (String(bytes: selected, encoding: encoding) ?? "")
        let prefix = Array(bytes[Int(request.offset)..<Int(hit.start)])
        let decodedPrefix = request.encoding == .utf8 ? String(decoding: prefix, as: UTF8.self)
            : (String(bytes: prefix, encoding: encoding) ?? "")
        let decodedStart = UInt64(decodedPrefix.utf8.count)
        var page = ObservedReaderFixture.page(owner, input, id, request, length: UInt64(bytes.count),
            text: decoded, originalHex: ObservedReaderFixture.hex(selected))
        page["command"] = "observe-hit"; page["has_replacements"] = malformed
        page["find_hit"] = ["query_generation": String(witness.target.generation),
            "search_observation": String(witness.target.observation), "hit_index": String(witness.target.hit.index),
            "page_start_after": report["page_start_after"] as! String,
            "occurrence_id": String(witness.target.hit.occurrence), "original_range": ObservedReaderFixture.range(hit.start, hit.end),
            "decoded_utf8_range": ObservedReaderFixture.range(decodedStart, decodedStart + UInt64(witness.text!.utf8.count)),
            "witness_verified": true, "verification": "equal-original-bytes-in-new-observation"]
        if witness.mode == .occurrences {
            var navigation = page["find_hit"] as! [String: Any]
            navigation["mode"] = "whole-token-occurrences"; navigation["case_sensitive"] = witness.caseSensitive
            navigation["requested_mode"] = "occurrences"; navigation["realized_mode"] = "whole-token-occurrences"
            navigation["evidence_level"] = "whole-token-text-candidate"; navigation["includes_comments_and_literals"] = true
            navigation["compiler_resolved"] = false; navigation["semantic_complete"] = false
            navigation["token_boundaries_verified"] = true
            page["find_hit"] = navigation
        }
        lock.lock(); pages[owner, default: [:]][id] = page; lock.unlock()
        return try ObservedReaderFixture.encode(page)
    }
    private func hit(_ owner: UInt64, _ generation: UInt64, _ index: UInt64) throws -> String? {
        lock.lock()
        guard let report = reports[owner], report["query_generation"] as? String == String(generation),
              let rows = report["hits"] as? [[String: Any]], index < UInt64(rows.count) else {
            lock.unlock(); return try ObservedReaderFixture.failure(owner, "OBSERVED_READER_STALE_QUERY")
        }
        let gate = nextHitGate, fail = hitFailure, wrong = wrongHit
        nextHitGate = nil; hitFailure = false; wrongHit = false
        hits += 1; active += 1; mostActive = max(mostActive, active)
        lock.unlock(); defer { finish() }; gate?.wait()
        if fail { return try ObservedReaderFixture.failure(owner, "OBSERVED_READER_SEARCH_FAILED") }
        let returnedIndex = wrong ? (Int(index) + 1) % rows.count : Int(index)
        return try ObservedReaderFixture.encode(ObservedSearchFixture.witness(report, index: returnedIndex))
    }
    private func retained(_ owner: UInt64, _ observation: UInt64) throws -> String? {
        lock.lock(); defer { lock.unlock() }
        guard let page = pages[owner]?[observation] else { return nil }
        return try ObservedReaderFixture.encode(ObservedReaderFixture.retained(page))
    }
    private func copy(_ owner: UInt64, _ observation: UInt64, _ start: UInt64, _ end: UInt64) throws -> String? {
        lock.lock(); defer { lock.unlock() }
        guard let page = pages[owner]?[observation],
              let range = page["visible_range"] as? [String: String],
              range == ObservedReaderFixture.range(start, end) else { return nil }
        return try ObservedReaderFixture.encode(ObservedReaderFixture.copy(page))
    }
    private func selection(_ owner: UInt64, _ observation: UInt64, _ start: UInt64, _ end: UInt64) throws -> String? {
        lock.lock(); defer { lock.unlock() }
        guard let page = pages[owner]?[observation], let text = page["text"] as? String,
              let encoding = AtlasObservedReaderEncoding(rawValue: page["encoding"] as! String),
              let visible = page["visible_range"] as? [String: String],
              let base = UInt64(visible["start"]!), start < end, end <= UInt64(text.utf8.count),
              let prefix = String(bytes: Array(text.utf8).prefix(Int(start)), encoding: .utf8),
              let selected = String(bytes: Array(text.utf8)[Int(start)..<Int(end)], encoding: .utf8) else { return nil }
        let originalStart = base + UInt64(AtlasObservedReaderSearchRequest.originalBytes(prefix, encoding: encoding).count)
        let original = AtlasObservedReaderSearchRequest.originalBytes(selected, encoding: encoding)
        return try ObservedReaderFixture.encode(ObservedReaderFixture.selection(page, utf8Start: start, utf8End: end,
            originalStart: originalStart, originalEnd: originalStart + UInt64(original.count), text: selected,
            originalHex: ObservedReaderFixture.hex(original)))
    }
}

@main private enum AtlasObservedReaderSearchTests {
    @MainActor private static func wait(_ description: String, _ condition: @MainActor () -> Bool) async throws {
        for _ in 0..<4000 {
            if condition() { return }
            try await Task.sleep(for: .milliseconds(1))
        }
        preconditionFailure("Timed out: " + description)
    }
    private static func rejects(_ label: String, _ operation: () throws -> Void) {
        do { try operation(); preconditionFailure("Accepted invalid search receipt: " + label) }
        catch { }
    }
    private static func wireTests() throws {
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.txt".utf8))
        let owner = UInt64.max - 7
        let request = try AtlasObservedReaderSearchRequest(generation: UInt64.max - 8, needle: "old", encoding: .utf8)
        for needle in ["", "bad\0query", String(repeating: "é", count: 2049)] {
            rejects("needle bounds") { _ = try AtlasObservedReaderSearchRequest(generation: 1, needle: needle, encoding: .utf8) }
        }
        for generation in [UInt64(0)] {
            rejects("zero generation") { _ = try AtlasObservedReaderSearchRequest(generation: generation, needle: "x", encoding: .utf8) }
        }
        for bytes in [UInt64(0), (UInt64(1) << 32) + 1] {
            rejects("scan bounds") { _ = try AtlasObservedReaderSearchRequest(generation: 1, needle: "x", encoding: .utf8, maximumScanBytes: bytes) }
        }
        for matches in [UInt64(0), 257] {
            rejects("match bounds") { _ = try AtlasObservedReaderSearchRequest(generation: 1, needle: "x", encoding: .utf8, maximumMatches: matches) }
        }
        let composed = try AtlasObservedReaderSearchRequest(generation: 1, needle: "é", encoding: .utf8)
        let decomposed = try AtlasObservedReaderSearchRequest(generation: 1, needle: "e\u{301}", encoding: .utf8)
        precondition(composed != decomposed, "Exact query equality must not normalize spelling")

        let base = ObservedSearchFixture.report(owner, input, request)
        func decode(_ value: [String: Any]) throws -> AtlasObservedReaderSearchReport {
            try .decode(ObservedReaderFixture.encode(value), handle: owner, input: input, request: request)
        }
        let report = try decode(base)
        precondition(report.request.generation == UInt64.max - 8 && report.identity.owner == owner)
        precondition(report.searchComplete && report.hits.count == 1 && report.originalHex == "6f6c64")
        let changes: [(String, Any)] = [
            ("owner", "1"), ("file_id", "2"), ("command", "window"), ("schema", "fcb.observed-reader/2"),
            ("source_revision", "2"), ("capture_sha256", String(repeating: "a", count: 64)),
            ("whole_file_immutable", true), ("native_presented", true), ("query_generation", "01"),
            ("query_generation", 1), ("search_observation", "0"), ("encoding", "utf16le"),
            ("encoding_basis", "autodetected"), ("retention", "complete-file"), ("state", "pending"),
            ("mode", "regex"), ("case_sensitive", false), ("literal_text", "OLD"),
            ("input_complete", false), ("search_complete", false), ("consistency", "atomic"),
            ("final_observed_length", "65"), ("max_matches", "255"), ("max_scan_bytes", "8"),
            ("max_read_calls", "4096"), ("payload_bytes_read", "65"), ("scanned_input_bytes", "65"),
            ("read_calls", "0"), ("peak_input_buffer_bytes", "65"), ("additional_source_bytes_read", "0"),
            ("additional_read_calls", "0"), ("matches_seen", "2"), ("retained_hits", "2"),
            ("truncated", true), ("unsupported_at", "0"), ("literal_original_hex", "4f4c44"),
            ("literal_sha256", String(repeating: "B", count: 64)),
        ]
        for (key, value) in changes {
            var bad = base; bad[key] = value
            rejects(key) { _ = try decode(bad) }
        }
        let badRows: [[String: Any]] = [
            ["index": "1", "occurrence_id": "1", "original_range": ObservedReaderFixture.range(4, 7)],
            ["index": "0", "occurrence_id": "2", "original_range": ObservedReaderFixture.range(4, 7)],
            ["index": "0", "occurrence_id": "1", "original_range": ObservedReaderFixture.range(63, 66)],
            ["index": "0", "occurrence_id": "1", "original_range": ObservedReaderFixture.range(4, 8)],
        ]
        for badRow in badRows {
            var bad = base; bad["hits"] = [badRow]
            rejects("row range/ordinal") { _ = try decode(bad) }
        }
        let target = report.target(for: report.hits[0])
        let witnessJSON = ObservedSearchFixture.witness(base)
        let witness = try AtlasObservedReaderSearchWitness.decode(ObservedReaderFixture.encode(witnessJSON),
            handle: owner, input: input, report: report, target: target)
        precondition(witness.originalHex == request.originalHex && witness.text == "old")
        for (key, value) in [("query_generation", "2"), ("search_observation", "3"), ("index", "1"),
            ("occurrence_id", "2"), ("original_hex", "6e6577"), ("text", "new"),
            ("witness_sha256", String(repeating: "c", count: 64)), ("additional_source_bytes_read", "1"),
            ("additional_read_calls", "1")] {
            var bad = witnessJSON; bad[key] = value
            rejects("witness " + key) {
                _ = try AtlasObservedReaderSearchWitness.decode(ObservedReaderFixture.encode(bad),
                    handle: owner, input: input, report: report, target: target)
            }
        }

        for encoding in AtlasObservedReaderEncoding.allCases {
            let unicode = try AtlasObservedReaderSearchRequest(generation: 7, needle: "é😀\u{feff}", encoding: encoding)
            let json = ObservedSearchFixture.report(owner, input, unicode)
            let decoded = try AtlasObservedReaderSearchReport.decode(ObservedReaderFixture.encode(json),
                handle: owner, input: input, request: unicode)
            precondition(decoded.originalHex == unicode.originalHex && decoded.hits[0].range.start == 4)
        }
        let capped = try AtlasObservedReaderSearchRequest(generation: 8, needle: "old", encoding: .utf8, maximumScanBytes: 8)
        let partial = ObservedSearchFixture.report(owner, input, capped, length: 64, offsets: [0], state: "byte-limit")
        let limited = try AtlasObservedReaderSearchReport.decode(ObservedReaderFixture.encode(partial),
            handle: owner, input: input, request: capped)
        precondition(!limited.searchComplete && !limited.inputComplete && limited.countLabel.contains("partial"))
        for consistency in ["changed-during-read", "metadata-unavailable"] {
            var changed = base; changed["consistency"] = consistency; changed["search_complete"] = false
            changed["match_count_complete"] = false
            let accepted = try decode(changed)
            precondition(accepted.inputComplete && !accepted.searchComplete && accepted.finalObservedLength == 64)
        }
        let empty = try decode(ObservedSearchFixture.report(owner, input, request, offsets: []))
        precondition(empty.hits.isEmpty && empty.originalHex == nil && empty.searchComplete)
        var unsupported = ObservedSearchFixture.report(owner, input, request, offsets: [], state: "unsupported-text")
        unsupported["unsupported_at"] = "5"
        let unsupportedReport = try decode(unsupported)
        precondition(unsupportedReport.hits.isEmpty)
        let one = try AtlasObservedReaderSearchRequest(generation: 8, needle: "old", encoding: .utf8, maximumMatches: 1)
        let truncated = try AtlasObservedReaderSearchReport.decode(ObservedReaderFixture.encode(
            ObservedSearchFixture.report(owner, input, one, offsets: [0], state: "match-limit")),
            handle: owner, input: input, request: one)
        precondition(truncated.matchesSeen == 2 && truncated.countLabel.contains("At least 2"))

        let countedRequest = try AtlasObservedReaderSearchRequest(generation: 9, needle: "old",
            encoding: .utf8, maximumMatches: 1, countAllMatches: true)
        let countedJSON = ObservedSearchFixture.report(owner, input, countedRequest,
            offsets: [0], matchesSeen: 4)
        let counted = try AtlasObservedReaderSearchReport.decode(ObservedReaderFixture.encode(countedJSON),
            handle: owner, input: input, request: countedRequest)
        precondition(counted.searchComplete && counted.matchCountComplete && counted.matchesSeen == 4
            && counted.hits.count == 1 && counted.countLabel.contains("4 matches"))
        var forgedCount = countedJSON; forgedCount["match_count_complete"] = false
        rejects("count completeness") {
            _ = try AtlasObservedReaderSearchReport.decode(ObservedReaderFixture.encode(forgedCount),
                handle: owner, input: input, request: countedRequest)
        }

        let atZero = ObservedSearchFixture.report(owner, input, request, length: 4, offsets: [0])
        let zeroReport = try decode(atZero), zeroTarget = zeroReport.target(for: zeroReport.hits[0])
        let zeroWitness = try AtlasObservedReaderSearchWitness.decode(ObservedReaderFixture.encode(ObservedSearchFixture.witness(atZero)),
            handle: owner, input: input, report: zeroReport, target: zeroTarget)
        let pageRequest = try AtlasObservedReaderRequest(offset: 0, bytes: 4)
        func context(_ text: String, observation: UInt64 = 3, replacement: Bool = false) throws -> AtlasObservedReaderPage {
            var json = ObservedReaderFixture.page(owner, input, observation, pageRequest, length: 4, text: text)
            json["has_replacements"] = replacement
            return try .decode(ObservedReaderFixture.encode(json), handle: owner, input: input, request: pageRequest)
        }
        let verifiedContext = try zeroWitness.verify(context: context("old\n"))
        let changedContext = try zeroWitness.verify(context: context("new\n"))
        let staleContext = try zeroWitness.verify(context: context("old\n", observation: 2))
        let replacementContext = try zeroWitness.verify(context: context("old\n", replacement: true))
        precondition(verifiedContext == .verified(selection: NSRange(location: 0, length: 3)))
        precondition(changedContext == .changed)
        precondition(staleContext == .unavailable)
        precondition(replacementContext == .verified(selection: nil))

        let verifiedRequest = try AtlasObservedReaderRequest(offset: 0, bytes: 16)
        var verifiedJSON = ObservedReaderFixture.page(owner, input, 3, verifiedRequest, length: 4, text: "old\n")
        verifiedJSON["command"] = "observe-hit"
        let receipt: [String: Any] = ["query_generation": String(request.generation), "search_observation": "2",
            "hit_index": "0", "occurrence_id": "1", "original_range": ObservedReaderFixture.range(0, 3),
            "decoded_utf8_range": ObservedReaderFixture.range(0, 3), "witness_verified": true,
            "verification": "equal-original-bytes-in-new-observation"]
        verifiedJSON["find_hit"] = receipt
        func decodeVerifiedPage(_ value: [String: Any]) throws -> AtlasObservedReaderPage {
            try .decode(ObservedReaderFixture.encode(value), handle: owner, input: input,
                request: verifiedRequest, hit: zeroWitness)
        }
        let verifiedPage = try decodeVerifiedPage(verifiedJSON)
        precondition(verifiedPage.verifiedSearchSelection == NSRange(location: 0, length: 3))
        for (key, value) in [("query_generation", "1" as Any), ("search_observation", "1" as Any),
            ("hit_index", "1" as Any), ("decoded_utf8_range", ObservedReaderFixture.range(0, 4) as Any),
            ("witness_verified", false as Any)] {
            var forged = verifiedJSON, changed = receipt
            changed[key] = value; forged["find_hit"] = changed
            rejects("verified hit " + key) { _ = try decodeVerifiedPage(forged) }
        }
        var ordinary = verifiedJSON; ordinary["command"] = "window"
        rejects("ordinary window cannot claim a verified hit") {
            _ = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(ordinary),
                handle: owner, input: input, request: verifiedRequest)
        }
        let retainedVerified = ObservedReaderFixture.retained(verifiedJSON)
        let replay = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(retainedVerified),
            handle: owner, input: input, retained: verifiedPage)
        precondition(replay.matches(verifiedPage))
        var alteredReplay = retainedVerified, alteredReceipt = receipt
        alteredReceipt["query_generation"] = "1"; alteredReplay["find_hit"] = alteredReceipt
        rejects("retained hit provenance changed") {
            _ = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(alteredReplay),
                handle: owner, input: input, retained: verifiedPage)
        }
    }

    @MainActor private static func modelTests() async throws {
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.txt".utf8))
        let probe = ObservedSearchProbe(), model = AtlasObservedReaderModel(transport: probe.transport)
        model.pageBytes = 4
        model.open(.init(input: input, project: UUID(), access: nil))
        try await wait("initial page") { model.page != nil && !model.busy }
        model.searchText = "old"; model.find()
        try await wait("first search") { model.searchReport != nil && !model.busy }
        let first = model.searchReport!, firstTarget = first.target(for: first.hits[0])
        precondition(first.observation > model.page!.observation.id && probe.windowCount == 1)
        model.selectSearchHit(firstTarget)
        try await wait("retained literal") { model.selectedSearchWitness != nil && !model.busy }
        precondition(probe.windowCount == 1 && model.selectedSearchWitness?.text == "old")
        let pageID = model.page!.observation.id
        probe.failFind(); model.find()
        try await wait("failed replacement") { !model.busy }
        precondition(model.searchReport?.request.generation == first.request.generation)
        precondition(model.selectedSearchWitness?.target == firstTarget && model.page?.observation.id == pageID)
        precondition(!model.canSelectSearchHit && !model.canReadSearchContext,
            "A failed replacement cannot prove the host still owns the visible query")
        model.readSearchContext()
        precondition(probe.windowCount == 1 && model.searchCoverage?.contains("read-only") == true)
        model.find()
        try await wait("accepted replacement restores authority") { model.searchAuthorized && !model.busy }
        let refreshed = model.searchReport!
        model.selectSearchHit(refreshed.target(for: refreshed.hits[0]))
        try await wait("refreshed retained literal") { model.selectedSearchWitness != nil && !model.busy }

        model.readSearchContext()
        try await wait("new context") { !model.busy }
        precondition(model.searchSelection == NSRange(location: 0, length: 3))
        precondition(model.page!.observation.id > first.observation)
        probe.setContent("new\n"); model.readSearchContext()
        try await wait("changed context") { !model.busy }
        precondition(model.searchContext == .changed && model.searchSelection == nil)
        precondition(model.page?.text == "new\n" && model.selectedSearchWitness?.text == "old")

        let retainedID = model.page!.observation.id
        probe.duplicateWindowObservation(); model.readSearchContext()
        try await wait("stale context observation") { !model.busy }
        precondition(model.page?.observation.id == retainedID && model.searchSelection == nil)
        let oldCalls = probe.hitCount
        model.searchText = "new"
        precondition(model.searchReport == nil && model.selectedSearchWitness == nil && model.searchSelection == nil)
        model.selectSearchHit(firstTarget)
        precondition(probe.hitCount == oldCalls, "A stale row index cannot select in another query")

        let gate = ObservedReaderGate(); probe.blockFind(gate); model.find()
        try await wait("blocked obsolete find") { gate.entered }
        let windowsDuringFind = probe.windowCount
        precondition(!model.canContinuePrevious && !model.canContinueNext
            && !model.turnPage(.next, source: model.source!, navigation: model.navigation)
            && model.searching && model.busy && probe.windowCount == windowsDuringFind,
            "Continuous paging cannot cancel Find or queue a competing range read")
        model.searchText = "different"
        precondition(!model.busy && model.searchReport == nil)
        gate.release()
        try await wait("obsolete find drain") { probe.activeCount == 0 }
        await Task.yield()
        precondition(model.searchReport == nil, "Late successful Find may not resurrect edited query targets")

        model.searchText = "new"; model.find()
        try await wait("new query") { model.searchReport != nil && !model.busy }
        let current = model.searchReport!, target = current.target(for: current.hits[0])
        let hitGate = ObservedReaderGate(); probe.blockHit(hitGate); model.selectSearchHit(target)
        try await wait("blocked witness") { hitGate.entered }
        model.encoding = .utf16le
        precondition(model.searchReport == nil && model.selectedSearchWitness == nil)
        hitGate.release()
        try await wait("witness drain") { probe.activeCount == 0 }
        await Task.yield()
        precondition(model.selectedSearchWitness == nil)

        model.encoding = .utf8; model.find()
        try await wait("restore searchable query") { model.searchReport != nil && !model.busy }
        let acceptedGeneration = model.searchReport!.request.generation
        let pageGate = ObservedReaderGate(); probe.blockFind(pageGate); model.find()
        try await wait("find before page replacement") { pageGate.entered }
        model.observe(offset: 0); await Task.yield(); pageGate.release()
        try await wait("replacement range") { !model.busy && probe.activeCount == 0 }
        precondition(model.searchReport?.request.generation == acceptedGeneration)
        precondition(model.page?.text == "new\n" && probe.maximumActive == 1)

        let queueGate = ObservedReaderGate(); probe.blockFind(queueGate); model.find()
        try await wait("bounded active find") { queueGate.entered }
        let before = probe.findGenerations.count
        model.find(); await Task.yield(); model.find(); await Task.yield(); queueGate.release()
        try await wait("latest queued find") { !model.busy && probe.activeCount == 0 }
        precondition(probe.findGenerations.count == before + 1 && probe.maximumActive == 1)

        let oldPage = model.page!.observation.id
        let beforeDuplicate = model.searchReport!.request.generation
        probe.duplicateFindObservation(); model.find()
        try await wait("duplicate accepted revision") { !model.busy }
        precondition(model.page?.observation.id == oldPage && model.searchReport?.request.generation == beforeDuplicate)
        let beforeReopen = model.info!.identity.owner
        probe.lifetime.failOpen(); model.reopenCurrentFile()
        precondition(model.searchReport == nil && model.selectedSearchWitness == nil)
        try await wait("failed reopen") { !model.busy }
        precondition(model.info?.identity.owner == beforeReopen && model.page?.observation.id == oldPage)
        model.reopenCurrentFile()
        try await wait("successful reopen") { !model.busy && model.info?.identity.owner != beforeReopen }
        precondition(model.searchReport == nil && model.page?.observation.id == 1)
        model.countAllSearchMatches = true
        precondition(model.searchReport == nil, "Changing count policy revokes accepted Find evidence")
        model.searchText = "new"; model.find()
        try await wait("counted model Find") { model.searchReport != nil && !model.busy }
        precondition(model.searchReport?.request.countAllMatches == true
            && model.searchReport?.matchCountComplete == true)
        model.close()
        try await wait("owners retire") { probe.lifetime.closedCount == probe.lifetime.createCount }
    }

    @MainActor private static func transactionalHitSelectionTests() async throws {
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.txt".utf8))
        let probe = ObservedSearchProbe(capturesContext: true), original = "pre old post old end\n"
        probe.setContent(original)
        let model = AtlasObservedReaderModel(transport: probe.transport)
        model.pageBytes = 4
        model.open(.init(input: input, project: UUID(), access: nil))
        try await wait("transactional hit reader") { model.page != nil && !model.busy }
        let initial = model.page!
        model.searchText = "old"; model.find()
        try await wait("transactional hit Find") { model.searchAuthorized && !model.busy }
        let report = model.searchReport!, first = report.target(for: report.hits[0])
        let second = report.target(for: report.hits[1])
        model.nextSearchHit()
        try await wait("transactional first hit") { model.selectedSearchWitness?.target == first && !model.busy }
        model.readSearchContext()
        try await wait("accepted hit context") { !model.busy }
        let acceptedPage = model.page!, acceptedSource = model.source!, navigation = model.navigation
        let context = model.searchContext, selection = model.searchSelection
        let windows = probe.windowCount, finds = probe.findGenerations.count
        precondition(context == .verified(selection: NSRange(location: 4, length: 3))
            && selection == NSRange(location: 4, length: 3) && model.canBack && !model.canForward)

        @MainActor func acceptedUnchanged() {
            precondition(model.selectedSearchWitness?.target == first
                && model.selectedSearchWitness?.context?.displayText == original,
                "An unaccepted hit must not erase the previous occurrence or retained excerpt")
            precondition(model.searchContext == context && model.searchSelection == selection
                && model.navigation == navigation && model.source === acceptedSource
                && model.page!.matches(acceptedPage),
                "Pending, failed and canceled hit lookups must preserve the accepted source and highlight")
            precondition(model.searchAuthorized && model.searchReport?.admits(first) == true
                && probe.windowCount == windows && probe.findGenerations.count == finds,
                "Read-only hit navigation must neither rescan nor replace query authority")
        }

        let failure = ObservedReaderGate()
        probe.blockHit(failure); probe.failHit(); model.nextSearchHit()
        try await wait("failed hit lookup entered") { failure.entered }
        acceptedUnchanged()
        precondition(!model.canNextSearchHit && !model.canPreviousSearchHit && !model.canCopySearchWitness)
        let pendingCalls = probe.hitCount
        model.nextSearchHit(); model.previousSearchHit()
        precondition(probe.hitCount == pendingCalls, "Pending navigation must not queue extra occurrence lookups")
        failure.release()
        try await wait("failed hit lookup finished") { !model.busy && probe.activeCount == 0 }
        acceptedUnchanged()
        precondition(model.canNextSearchHit && model.canPreviousSearchHit && model.canBack && !model.canForward)

        // Both occurrences spell the same literal. The reply must still match
        // the requested occurrence identity and exact original range.
        probe.returnWrongHit(); model.nextSearchHit()
        try await wait("wrong occurrence rejected") { !model.busy }
        acceptedUnchanged()

        let canceled = ObservedReaderGate()
        probe.blockHit(canceled); model.nextSearchHit()
        try await wait("canceled hit lookup entered") { canceled.entered }
        acceptedUnchanged()
        model.cancel()
        acceptedUnchanged()
        canceled.release()
        try await wait("canceled hit lookup drained") { probe.activeCount == 0 }
        await Task.yield()
        acceptedUnchanged()

        // Retry advances once from the accepted first occurrence. It uses the
        // original retained bytes even after current file content has changed.
        probe.setContent("xxx new xxxx new xxx\n")
        let success = ObservedReaderGate()
        probe.blockHit(success); model.nextSearchHit()
        try await wait("replacement hit lookup entered") { success.entered }
        acceptedUnchanged()
        success.release()
        try await wait("replacement hit accepted") { model.selectedSearchWitness?.target == second && !model.busy }
        precondition(model.searchContext == nil && model.searchSelection == nil
            && model.source === acceptedSource && model.page!.matches(acceptedPage)
            && model.retainedSearchContextCopy(hex: false) == original
            && model.canBack && !model.canForward,
            "Only an accepted new occurrence clears the previous hit context; it does not replace the page or history")

        model.previousSearchHit()
        try await wait("previous accepted occurrence") { model.selectedSearchWitness?.target == first && !model.busy }
        let obsolete = ObservedReaderGate()
        probe.blockHit(obsolete); model.nextSearchHit()
        try await wait("obsolete hit lookup entered") { obsolete.entered }
        model.searchText = "new"
        precondition(model.searchReport == nil && model.selectedSearchWitness == nil
            && !model.canNextSearchHit && !model.canPreviousSearchHit)
        obsolete.release()
        try await wait("obsolete hit lookup drained") { probe.activeCount == 0 }
        await Task.yield()
        precondition(model.selectedSearchWitness == nil && model.page!.matches(acceptedPage),
            "Editing a query must revoke old hit authority even when a previous occurrence was accepted")

        model.back()
        try await wait("history before hit navigation") { !model.busy }
        precondition(model.page!.matches(initial) && model.canForward)
        model.forward()
        try await wait("history after hit navigation") { !model.busy }
        precondition(model.page!.matches(acceptedPage) && model.canBack && !model.canForward
            && probe.windowCount == windows && probe.findGenerations.count == finds
            && probe.excerptOpenCount == 0 && probe.verifiedJumpCount == 0 && probe.maximumActive == 1)
        model.close()
        try await wait("transactional hit owner retired") { probe.lifetime.closedCount == probe.lifetime.createCount }
    }

    @MainActor private static func cancellationLifetimeTests() async throws {
        let probe = ObservedSearchProbe(), model = AtlasObservedReaderModel(transport: probe.transport)
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.txt".utf8))
        model.pageBytes = 4
        model.open(.init(input: input, project: UUID(), access: ObservedReaderGrant(probe.lifetime, "search")))
        try await wait("grant opening") { model.page != nil && !model.busy }
        let gate = ObservedReaderGate(); probe.blockFind(gate)
        model.searchText = "old"; model.find()
        try await wait("entered scan") { gate.entered }
        let accepted = model.page!.observation.id
        model.cancel()
        precondition(!model.busy && model.page?.observation.id == accepted && model.searchReport == nil)
        model.close()
        precondition(!probe.lifetime.hasReleased("search") && probe.lifetime.closedCount == 0,
            "Closing UI cannot release the grant while the entered scan still uses its descriptor")
        gate.release()
        try await wait("grant scan drain") { probe.lifetime.hasReleased("search") && probe.lifetime.closedCount == 1 }
        precondition(model.closed && model.searchReport == nil && model.page == nil)
        model.open(.init(input: input, project: UUID(), access: nil))
        try await wait("reopen after canceled scan") { model.page != nil && !model.busy }
        precondition(model.searchReport == nil)
        model.close()
        try await wait("last owner retires") { probe.lifetime.closedCount == 2 }
    }

    @MainActor private static func verifiedNavigationTests() async throws {
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.txt".utf8))
        let probe = ObservedSearchProbe(verifiedNavigation: true)
        probe.setContent("old\nterm\nend\n")
        let model = AtlasObservedReaderModel(transport: probe.transport)
        model.pageBytes = 4
        model.open(.init(input: input, project: UUID(), access: nil))
        try await wait("verified navigation initial page") { model.page != nil && !model.busy }
        let initial = model.page!
        model.searchText = "term"; model.find()
        try await wait("verified navigation query") { model.searchReport != nil && !model.busy }
        model.nextSearchHit()
        try await wait("verified navigation witness") { model.selectedSearchWitness != nil && !model.busy }
        precondition(model.canGoToVerifiedMatch)
        model.goToVerifiedMatch()
        try await wait("verified new context") { !model.busy }
        let accepted = model.page!
        precondition(accepted.findHit != nil && accepted.observation.id > model.searchReport!.observation
            && model.searchSelection == NSRange(location: 4, length: 4) && probe.verifiedJumpCount == 1)
        let windows = probe.windowCount
        model.back(); try await wait("verified context back") { !model.busy }
        precondition(model.page!.matches(initial) && model.searchSelection == nil)
        model.forward(); try await wait("verified context forward") { !model.busy }
        precondition(model.page!.matches(accepted) && model.searchSelection == NSRange(location: 4, length: 4)
            && probe.windowCount == windows && probe.verifiedJumpCount == 1,
            "History restores the accepted verified selection without a new source read")

        probe.failVerifiedJump(); model.goToVerifiedMatch()
        try await wait("failed verified jump") { !model.busy }
        precondition(model.page!.matches(accepted) && model.searchSelection == NSRange(location: 4, length: 4)
            && model.notice.contains("match or its token boundaries changed"))
        probe.setContent("old\nxxxx\nend\n"); model.goToVerifiedMatch()
        try await wait("changed verified bytes") { !model.busy }
        precondition(model.page!.matches(accepted) && model.selectedSearchWitness?.text == "term",
            "Changed live bytes cannot replace accepted history or the old retained literal")

        // Ordinary current-context reading intentionally remains independent:
        // it may display the new bytes while disclosing the changed match.
        model.readSearchContext(); try await wait("explicit changed context") { !model.busy }
        precondition(model.page?.text == "old\nxxxx\nend\n" && model.searchContext == .changed)
        model.back(); try await wait("recover verified history") { !model.busy }
        precondition(model.page!.matches(accepted) && model.searchSelection == NSRange(location: 4, length: 4))

        probe.setContent("old\nterm\nend\n"); probe.useMalformedNeighbor(); model.goToVerifiedMatch()
        try await wait("verified match beside malformed bytes") { !model.busy }
        precondition(model.page?.hasReplacements == true && model.page?.text.hasPrefix("\u{fffd}") == true
            && model.page?.findHit?.decodedRange?.start == 6
            && model.searchSelection == NSRange(location: 4, length: 4),
            "An exact engine receipt selects the unaffected match despite malformed neighboring bytes")
        let earlierPage = model.page!
        let retainedNavigation = model.navigation
        model.searchText = "end"
        precondition(model.page!.matches(earlierPage) && model.searchSelection == NSRange(location: 4, length: 4)
            && model.navigation == retainedNavigation && model.searchContext == nil && model.externalContext == nil
            && model.searchReport == nil && !model.canGoToVerifiedMatch,
            "Editing Find revokes query authority without erasing the independently verified page selection")
        model.find()
        try await wait("another query before retained history") { model.searchReport != nil && !model.busy }
        model.nextSearchHit(); try await wait("another query witness") { model.selectedSearchWitness != nil && !model.busy }
        model.goToVerifiedMatch(); try await wait("another query verified page") { !model.busy }
        precondition(model.searchSelection == NSRange(location: 9, length: 3) && model.searchContext != nil)
        model.back(); try await wait("earlier query verified page") { !model.busy }
        precondition(model.page!.matches(earlierPage) && model.searchSelection == NSRange(location: 4, length: 4)
            && model.selectedSearchWitness?.text == "end" && model.searchContext == nil
            && model.verifiedPageNotice?.contains("earlier Find") == true,
            "Historical verified selection retains its provenance without claiming the current query's context")
        model.close(); try await wait("verified owner retirement") { probe.lifetime.closedCount == probe.lifetime.createCount }
    }

    @MainActor private static func canceledReplacementAuthorityTests() async throws {
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.txt".utf8))
        let probe = ObservedSearchProbe(verifiedNavigation: true)
        let model = AtlasObservedReaderModel(transport: probe.transport)
        model.pageBytes = 4
        model.open(.init(input: input, project: UUID(), access: nil))
        try await wait("replacement authority opening") { model.page != nil && !model.busy }
        model.searchText = "old"; model.find()
        try await wait("replacement authority query") { model.searchReport != nil && !model.busy }
        model.nextSearchHit(); try await wait("replacement authority witness") { model.selectedSearchWitness != nil && !model.busy }
        model.goToVerifiedMatch(); try await wait("replacement authority page") { !model.busy }
        let accepted = model.searchReport!, target = accepted.target(for: accepted.hits[0]), page = model.page!
        let gate = ObservedReaderGate(); probe.blockFindReply(gate); model.find()
        try await wait("host committed replacement before delivery") { gate.entered }
        model.cancel()
        precondition(!model.busy && !model.searchAuthorized && !model.canSelectSearchHit
            && !model.canReadSearchContext && !model.canGoToVerifiedMatch
            && model.searchReport?.request == accepted.request && model.page!.matches(page)
            && model.selectedSearchWitness?.text == "old")
        let hits = probe.hitCount, windows = probe.windowCount, verified = probe.verifiedJumpCount
        model.selectSearchHit(target); model.nextSearchHit(); model.previousSearchHit()
        model.readSearchContext(); model.goToVerifiedMatch()
        precondition(probe.hitCount == hits && probe.windowCount == windows && probe.verifiedJumpCount == verified,
            "A canceled reply cannot revive old-query hit or context actions after host replacement")
        gate.release()
        model.back(); try await wait("history after canceled replacement") { !model.busy }
        model.forward(); try await wait("verified history after canceled replacement") { !model.busy }
        precondition(model.page!.matches(page) && model.searchSelection == NSRange(location: 0, length: 3)
            && model.searchReport?.request == accepted.request && !model.searchAuthorized)
        model.find(); try await wait("new accepted receipt restores actions") { model.searchAuthorized && !model.busy }
        precondition(model.searchReport?.request.generation == accepted.request.generation + 2 && model.canSelectSearchHit)
        model.close(); try await wait("replacement authority retirement") { probe.lifetime.closedCount == probe.lifetime.createCount }
    }

    @MainActor static func main() async throws {
        try capturedPageWireTests()
        try await capturedPageModelTests()
        try retainedContextWireTests()
        try await retainedContextModelTests()
        try pagingWireTests()
        try await pagingModelTests()
        try await occurrenceNumberNavigation()
        try await pagingReplacementAuthorityTests()
        try occurrenceWireTests()
        try await occurrenceModelTests()
        try wireTests()
        try lowercaseWireTests()
        try await modelTests()
        try await transactionalHitSelectionTests()
        try await lowercaseModelTests()
        try await cancellationLifetimeTests()
        try await verifiedNavigationTests()
        try await canceledReplacementAuthorityTests()
        try await AtlasObservedReaderRawSearchTests.run()
        print("Observed-reader exact Find wire, retained literal, fresh context, stale delivery, queue and grant lifetime fixtures passed.")
    }
}


private extension AtlasObservedReaderSearchTests {
    static func capturedPageWireTests() throws {
        let owner: UInt64 = 77
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.txt".utf8))
        let modes: [(AtlasObservedReaderSearchMode, Bool, String, String)] = [
            (.text, true, "é🦀", "é🦀"), (.text, false, "σ", "Σ"),
            (.occurrences, true, "needle", "needle"), (.occurrences, false, "k", "K")]
        for encoding in AtlasObservedReaderEncoding.allCases {
            for (mode, sensitive, needle, spelling) in modes {
                let secondPrefix = "pre " + spelling + "\r\npost "
                let source = secondPrefix + spelling + "\n"
                let bytes = AtlasObservedReaderSearchRequest.originalBytes(source, encoding: encoding)
                let start = UInt64(AtlasObservedReaderSearchRequest.originalBytes("pre ", encoding: encoding).count)
                let second = UInt64(AtlasObservedReaderSearchRequest.originalBytes(secondPrefix, encoding: encoding).count)
                let request = try AtlasObservedReaderSearchRequest(generation: 3, needle: needle, encoding: encoding,
                    caseSensitive: sensitive, mode: mode)
                let reportValue = ObservedSearchFixture.withContext(ObservedSearchFixture.report(owner, input, request,
                    observation: 9, length: UInt64(bytes.count), offsets: [start, second], spellings: [spelling, spelling]),
                    source: source, encoding: encoding)
                let report = try AtlasObservedReaderSearchReport.decode(ObservedReaderFixture.encode(reportValue),
                    handle: owner, input: input, request: request)
                let witness = try AtlasObservedReaderSearchWitness.decode(
                    ObservedReaderFixture.encode(ObservedSearchFixture.witness(reportValue)), handle: owner,
                    input: input, report: report, target: report.target(for: report.hits[0]))
                let value = try ObservedSearchFixture.capturedPage(owner, input, 10, report: reportValue)
                func decode(_ value: [String: Any]) throws -> AtlasObservedReaderPage {
                    try .decode(ObservedReaderFixture.encode(value), handle: owner, input: input, capturedHit: witness)
                }
                let page = try decode(value)
                precondition(page.text == source && page.originalHex == ObservedReaderFixture.hex(bytes)
                    && page.observation.sourceBytesRead == 0 && page.observation.readCalls == 0
                    && page.observation.retainedSearchContext?.searchObservation == report.observation
                    && page.verifiedSearchSelection == NSRange(location: 4, length: (spelling as NSString).length))
                precondition(witness.verify(context: page) == .captured(selection: page.verifiedSearchSelection))
                let restored = try AtlasObservedReaderPage.decode(
                    ObservedReaderFixture.encode(ObservedReaderFixture.retained(value)),
                    handle: owner, input: input, retained: page)
                precondition(restored.matches(page))
                let copy = try AtlasObservedReaderCopy.decode(ObservedReaderFixture.encode(ObservedReaderFixture.copy(value)),
                    handle: owner, input: input, page: page)
                precondition(copy.originalHex == page.originalHex)
                let selectionRequest = try AtlasObservedReaderSelectionRequest(page: page,
                    nativeRange: (source as NSString).range(of: "post"))
                let prefix = "pre " + spelling + "\r\n"
                let originalStart = UInt64(AtlasObservedReaderSearchRequest.originalBytes(prefix, encoding: encoding).count)
                let original = AtlasObservedReaderSearchRequest.originalBytes("post", encoding: encoding)
                let selected = try AtlasObservedReaderSelection.decode(ObservedReaderFixture.encode(
                    ObservedReaderFixture.selection(value, utf8Start: selectionRequest.utf8Start,
                        utf8End: selectionRequest.utf8End, originalStart: originalStart,
                        originalEnd: originalStart + UInt64(original.count), text: "post",
                        originalHex: ObservedReaderFixture.hex(original))), input: input, request: selectionRequest)
                precondition(selected.text == "post" && selected.originalRange.start == originalStart
                    && selected.withLocationText.contains("\"search_observation\":\"9\"")
                    && selected.withLocationText.contains("\"retained_search_context\""))

                let changes: [(String, Any)] = [("observation", "9"), ("consistency", "unchanged-metadata-not-atomic"),
                    ("whole_file_observed", true), ("observation_source_bytes_read", "1"),
                    ("observation_read_calls", "1"), ("additional_source_bytes_read", "1"),
                    ("retained_search_context", NSNull()), ("text", source.replacingOccurrences(of: "post", with: "new!")),
                    ("original_hex", (page.originalHex.hasPrefix("00") ? "ff" : "00") + page.originalHex.dropFirst(2))]
                for (key, replacement) in changes {
                    var bad = value; bad[key] = replacement
                    rejects("captured page " + key) { _ = try decode(bad) }
                }
                for (key, replacement) in [("query_generation", "4"), ("search_observation", "8"),
                    ("page_start_after", "1"), ("hit_index", "1"), ("occurrence_id", "2")] {
                    var bad = value, origin = bad["retained_search_context"] as! [String: Any]
                    origin[key] = replacement; bad["retained_search_context"] = origin
                    rejects("captured origin " + key) { _ = try decode(bad) }
                }
                var mixed = value, navigation = mixed["find_hit"] as! [String: Any]
                navigation["decoded_utf8_range"] = ObservedReaderFixture.range(UInt64(secondPrefix.utf8.count),
                    UInt64(secondPrefix.utf8.count + spelling.utf8.count))
                mixed["find_hit"] = navigation
                rejects("same literal at a different captured location") { _ = try decode(mixed) }
                mixed = value; navigation = mixed["find_hit"] as! [String: Any]
                navigation["verification"] = "equal-original-bytes-in-new-observation"; mixed["find_hit"] = navigation
                rejects("fresh verification on retained bytes") { _ = try decode(mixed) }
                mixed = value; mixed["command"] = "observe-hit"
                rejects("captured receipt on a fresh-read action") {
                    _ = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(mixed), handle: owner,
                        input: input, request: page.observation.request, hit: witness)
                }
            }
        }
        // Independent history copies can exceed total source I/O, but must be
        // explicitly accounted for within the bounded retained-page allowance.
        var info = ObservedReaderFixture.info(owner, input)
        info["retained_observations"] = ["10", "11"]
        info["payload_bytes_read"] = "20"; info["read_calls"] = "1"
        info["retained_payload_bytes"] = "40"; info["retained_copied_bytes"] = "40"
        let accepted = try AtlasObservedReaderInfo.decode(ObservedReaderFixture.encode(info), handle: owner, input: input)
        precondition(accepted.retainedBytes == 40 && accepted.copiedBytes == 40 && accepted.sourceBytesRead == 20)
        for replacement in ["0", "41", String(UInt64.max)] {
            var bad = info; bad["retained_copied_bytes"] = replacement
            rejects("copied page accounting " + replacement) {
                _ = try AtlasObservedReaderInfo.decode(ObservedReaderFixture.encode(bad), handle: owner, input: input)
            }
        }
    }

    @MainActor static func capturedPageModelTests() async throws {
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.txt".utf8))
        let probe = ObservedSearchProbe(capturesContext: true)
        let original = "pre old post old end\n"
        probe.setContent(original)
        let model = AtlasObservedReaderModel(transport: probe.transport)
        model.pageBytes = 4; model.open(.init(input: input, project: UUID(), access: nil))
        try await wait("captured history reader open") { model.page != nil && !model.busy }
        let initial = model.page!, windows = probe.windowCount
        model.searchText = "old"; model.find()
        try await wait("captured history Find") { model.searchAuthorized && !model.busy }
        model.nextSearchHit()
        try await wait("captured history witness") { model.selectedSearchWitness != nil && !model.busy }
        precondition(model.canOpenSearchExcerpt)
        probe.failExcerpt(); model.openSearchExcerpt()
        try await wait("unavailable captured page") { !model.busy }
        precondition(model.page!.matches(initial) && !model.canBack)
        probe.setContent("xxx new xxxx new xxx\n")
        model.openSearchExcerpt()
        try await wait("captured page opened after source edit") { model.page?.findHit?.isCapturedExcerpt == true && !model.busy }
        let captured = model.page!
        precondition(captured.text == original && probe.windowCount == windows && model.canBack
            && model.searchSelection == NSRange(location: 4, length: 3)
            && model.searchContext == .captured(selection: model.searchSelection)
            && model.verifiedPageNotice?.contains("no current file bytes were read") == true)
        model.updateTextSelection(source: model.source!, navigation: model.navigation, range: NSRange(location: 8, length: 4))
        try await wait("selection outside captured match") { model.textSelection?.text == "post" }
        precondition(model.textSelection!.originalRange.start == 8
            && model.textSelection!.withLocationText.contains("\"retained_search_context\""))

        model.searchText = "new"; model.find()
        try await wait("new Find replaces original query") { model.searchAuthorized && !model.busy }
        precondition(model.page!.matches(captured) && model.selectedSearchWitness == nil
            && model.searchSelection == captured.verifiedSearchSelection && !model.canOpenSearchExcerpt)
        let hex = await model.copyOriginalHex()
        precondition(hex == captured.originalHex && probe.windowCount == windows)
        model.back(); try await wait("back from captured page") { model.page?.observation == initial.observation && !model.busy }
        model.forward(); try await wait("captured page replay after query replacement") { model.page?.observation == captured.observation && !model.busy }
        precondition(model.page!.matches(captured) && model.searchSelection == captured.verifiedSearchSelection
            && probe.windowCount == windows)

        model.nextSearchHit(); try await wait("replacement witness for cancellation") { model.selectedSearchWitness != nil && !model.busy }
        let canceled = ObservedReaderGate(); probe.blockExcerpt(canceled); model.openSearchExcerpt()
        try await wait("captured opening entered") { canceled.entered }
        model.cancel(); canceled.release()
        try await wait("canceled captured opening drained") { probe.activeCount == 0 }
        precondition(model.page!.matches(captured) && model.canBack && !model.canForward)
        let stale = ObservedReaderGate(); probe.blockExcerpt(stale); model.openSearchExcerpt()
        try await wait("obsolete captured opening entered") { stale.entered }
        model.searchText = "different"; stale.release()
        try await wait("obsolete captured opening drained") { probe.activeCount == 0 }
        precondition(model.page!.matches(captured) && !model.canOpenSearchExcerpt && model.canBack && !model.canForward
            && probe.windowCount == windows && probe.maximumActive == 1 && probe.excerptOpenCount == 4)
        model.close(); try await wait("captured history lifetime retired") { probe.lifetime.closedCount == probe.lifetime.createCount }

        let legacy = AtlasObservedReaderModel(transport: ObservedSearchProbe().transport)
        precondition(!legacy.canOpenSearchExcerpt)
        legacy.close()
    }

    static func retainedContextWireTests() throws {
        let owner: UInt64 = 77
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.txt".utf8))
        for (encoding, needle, spelling, sensitive) in [
            (AtlasObservedReaderEncoding.utf8, "é🦀\r\n", "é🦀\r\n", true),
            (.utf16le, "é🦀\r\n", "é🦀\r\n", true), (.utf16be, "é🦀\r\n", "é🦀\r\n", true),
            (.utf8, "σ", "Σ", false), (.utf16be, "σ", "Σ", false),
        ] {
            let request = try AtlasObservedReaderSearchRequest(generation: 1, needle: needle,
                encoding: encoding, caseSensitive: sensitive)
            let source = "pre " + spelling + " post"
            let length = UInt64(AtlasObservedReaderSearchRequest.originalBytes(source, encoding: encoding).count)
            let offset = UInt64(AtlasObservedReaderSearchRequest.originalBytes("pre ", encoding: encoding).count)
            let value = ObservedSearchFixture.withContext(ObservedSearchFixture.report(owner, input, request,
                length: length, offsets: [offset], spellings: [spelling]), source: source, encoding: encoding)
            let report = try AtlasObservedReaderSearchReport.decode(ObservedReaderFixture.encode(value),
                handle: owner, input: input, request: request)
            let witness = try AtlasObservedReaderSearchWitness.decode(ObservedReaderFixture.encode(ObservedSearchFixture.witness(value)),
                handle: owner, input: input, report: report, target: report.target(for: report.hits[0]))
            precondition(report.retainedContextBytes == length && witness.context?.complete == true)
            precondition(witness.context?.displayText?.utf8.elementsEqual(source.utf8) == true)
            precondition(witness.context?.parts?.match.utf8.elementsEqual(spelling.utf8) == true)
            precondition(witness.context!.containsWitness(witness.originalHex, at: witness.target.hit.range))
        }

        let request = try AtlasObservedReaderSearchRequest(generation: 2, needle: "old", encoding: .utf8)
        let source = "pre old post"
        let value = ObservedSearchFixture.withContext(ObservedSearchFixture.report(owner, input, request,
            length: 12, offsets: [4]), source: source, encoding: .utf8)
        func report(_ value: [String: Any]) throws -> AtlasObservedReaderSearchReport {
            try .decode(ObservedReaderFixture.encode(value), handle: owner, input: input, request: request)
        }
        let accepted = try report(value), selected = ObservedSearchFixture.witness(value)
        func witness(_ value: [String: Any]) throws -> AtlasObservedReaderSearchWitness {
            try .decode(ObservedReaderFixture.encode(value), handle: owner, input: input,
                report: accepted, target: accepted.target(for: accepted.hits[0]))
        }
        for key in ["context_before_bytes", "context_after_bytes", "retained_context_bytes"] {
            var bad = value; bad.removeValue(forKey: key)
            rejects("missing retained context authority " + key) { _ = try report(bad) }
        }
        for (key, replacement) in [("retention", "literal-witnesses-only"), ("context_before_bytes", "159"),
            ("context_after_bytes", "161"), ("retained_context_bytes", "0"), ("retained_context_bytes", "13")] {
            var bad = value; bad[key] = replacement
            rejects("invalid context admission " + key) { _ = try report(bad) }
        }
        let changes: [(String, Any)] = [
            ("state", "current"), ("complete", false), ("original_hex", "00"),
            ("text", "pre new post"), ("text_has_replacements", NSNull()),
            ("text_unavailable_reason", "encoding-unavailable"),
            ("match_range", ObservedReaderFixture.range(5, 8)),
            ("match_decoded_range", ObservedReaderFixture.range(0, 3)),
            ("requested_range", ObservedReaderFixture.range(0, 13)),
            ("original_range", ObservedReaderFixture.range(1, 12)),
            ("text_original_range", ObservedReaderFixture.range(1, 12)),
        ]
        for (key, replacement) in changes {
            var bad = selected, context = selected["context"] as! [String: Any]
            context[key] = replacement; bad["context"] = context
            rejects("mismatched retained context " + key) { _ = try witness(bad) }
        }
        for key in ["text", "text_original_range", "match_decoded_range", "text_has_replacements", "text_unavailable_reason"] {
            var bad = selected, context = selected["context"] as! [String: Any]
            context.removeValue(forKey: key); bad["context"] = context
            rejects("missing explicit excerpt field " + key) { _ = try witness(bad) }
        }
        var missing = selected; missing.removeValue(forKey: "context")
        rejects("promised excerpt missing on selection") { _ = try witness(missing) }
        var changedIdentity = selected; changedIdentity["search_observation"] = "3"
        rejects("context from another observation") { _ = try witness(changedIdentity) }
        var changedCount = selected; changedCount["retained_context_bytes"] = "11"
        rejects("context count differs from accepted report") { _ = try witness(changedCount) }
        var replacements = selected, replacementContext = selected["context"] as! [String: Any]
        replacementContext["text_has_replacements"] = true; replacements["context"] = replacementContext
        let rawOnly = try witness(replacements)
        precondition(rawOnly.context?.displayText == nil && rawOnly.context?.parts == nil)
        precondition(rawOnly.context?.originalHex == ObservedReaderFixture.hex(Array(source.utf8)))

        let partialRequest = try AtlasObservedReaderSearchRequest(generation: 3, needle: "old",
            encoding: .utf8, maximumScanBytes: 7)
        var partial = ObservedSearchFixture.report(owner, input, partialRequest,
            length: 12, offsets: [4], state: "byte-limit")
        partial["retention"] = "literal-witnesses-and-bounded-context"
        partial["context_before_bytes"] = "160"; partial["context_after_bytes"] = "160"
        partial["retained_context_bytes"] = "7"
        let partialReport = try AtlasObservedReaderSearchReport.decode(ObservedReaderFixture.encode(partial),
            handle: owner, input: input, request: partialRequest)
        var partialHit = ObservedSearchFixture.witness(partial)
        partialHit["context"] = ["state": "retained", "complete": false,
            "requested_range": ObservedReaderFixture.range(0, 12), "original_range": ObservedReaderFixture.range(0, 7),
            "match_range": ObservedReaderFixture.range(4, 7), "original_hex": "707265206f6c64",
            "text": NSNull(), "text_original_range": NSNull(), "match_decoded_range": NSNull(),
            "text_has_replacements": NSNull(), "text_unavailable_reason": "insufficient-scalar-context"] as [String: Any]
        let clipped = try AtlasObservedReaderSearchWitness.decode(ObservedReaderFixture.encode(partialHit),
            handle: owner, input: input, report: partialReport, target: partialReport.target(for: partialReport.hits[0]))
        precondition(clipped.context?.complete == false && clipped.context?.displayText == nil)
        precondition(clipped.context?.originalHex == "707265206f6c64" && clipped.text == "old")
    }

    @MainActor static func retainedContextModelTests() async throws {
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.txt".utf8))
        let probe = ObservedSearchProbe(capturesContext: true)
        let original = "pre old post old end\n"
        probe.setContent(original)
        let model = AtlasObservedReaderModel(transport: probe.transport)
        model.pageBytes = 4; model.open(.init(input: input, project: UUID(), access: nil))
        try await wait("context reader open") { model.page != nil && !model.busy }
        let page = model.page!, windows = probe.windowCount
        model.searchText = "old"; model.find()
        try await wait("context search") { model.searchReport != nil && !model.busy }
        precondition(model.searchReport!.hits.count == 2 && model.retainedSearchContextCopy(hex: false) == nil)
        model.nextSearchHit()
        try await wait("first retained excerpt") { model.selectedSearchWitness != nil && !model.busy }
        let observation = model.selectedSearchWitness!.target.observation
        precondition(model.canCopySearchWitness && model.retainedSearchContextCopy(hex: false) == original)
        precondition(model.retainedSearchContextCopy(hex: true) == ObservedReaderFixture.hex(Array(original.utf8)))
        probe.setContent("xxx new xxxx new xxx\n")
        model.nextSearchHit()
        try await wait("next retained excerpt") { model.selectedSearchWitness?.target.hit.index == 1 && !model.busy }
        precondition(model.selectedSearchWitness?.context?.parts?.match == "old")
        precondition(model.selectedSearchWitness?.target.observation == observation)
        precondition(model.retainedSearchContextCopy(hex: false) == original && probe.windowCount == windows && model.page!.matches(page))
        model.previousSearchHit()
        try await wait("previous retained excerpt") { model.selectedSearchWitness?.target.hit.index == 0 && !model.busy }
        precondition(model.retainedSearchContextCopy(hex: false) == original && probe.windowCount == windows)
        let gate = ObservedReaderGate(); probe.blockFindReply(gate); model.find()
        try await wait("context replacement waiting") { gate.entered }
        model.cancel()
        precondition(!model.canCopySearchWitness && model.retainedSearchContextCopy(hex: false) == nil
            && model.retainedSearchContextCopy(hex: true) == nil)
        gate.release(); try await wait("context replacement drained") { probe.activeCount == 0 }
        probe.setContent("pre old NEW! old end\n"); model.find()
        try await wait("new context accepted") { model.searchAuthorized && !model.busy }
        model.nextSearchHit()
        try await wait("new context selected") { model.selectedSearchWitness != nil && !model.busy }
        precondition(model.retainedSearchContextCopy(hex: false) == "pre old NEW! old end\n")
        let hitGate = ObservedReaderGate(); probe.blockHit(hitGate); model.nextSearchHit()
        try await wait("obsolete context selection") { hitGate.entered }
        model.searchText = "different"; hitGate.release()
        try await wait("obsolete context selection drained") { probe.activeCount == 0 }
        precondition(model.selectedSearchWitness == nil && !model.canCopySearchWitness)
        model.close()
        precondition(model.retainedSearchContextCopy(hex: true) == nil)
        try await wait("context reader closed") { probe.lifetime.closedCount == probe.lifetime.createCount }
    }

    @MainActor static func pagingModelTests() async throws {
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.txt".utf8))
        let probe = ObservedSearchProbe(verifiedNavigation: true)
        probe.setContent(String(repeating: "old\n", count: 300))
        let model = AtlasObservedReaderModel(transport: probe.transport)
        model.pageBytes = 4
        model.open(.init(input: input, project: UUID(), access: nil))
        try await wait("paged reader opening") { model.page != nil && !model.busy }
        model.searchText = "old"; model.find()
        try await wait("first capped Find page") { model.searchAuthorized && !model.busy }
        let first = model.searchReport!, staleTarget = first.target(for: first.hits[0])
        precondition(first.hits.count == 256 && first.matchesSeen == 257
            && model.canNextSearchPage && !model.canPreviousSearchPage)
        model.previousSearchHit()
        try await wait("partial inventory begins with first retained hit") { model.selectedSearchWitness != nil && !model.busy }
        precondition(model.selectedSearchWitness?.target.hit.occurrence == 1 && !model.canPreviousSearchHit)
        let firstCalls = probe.hitCount
        model.previousSearchHit()
        precondition(probe.hitCount == firstCalls && !model.busy, "An incomplete prefix must not wrap backward")
        model.selectSearchHit(first.target(for: first.hits[255]))
        try await wait("last retained first-page hit") { !model.busy }
        let lastCalls = probe.hitCount
        precondition(model.canNextSearchHit)
        model.nextSearchHit()
        precondition(!model.searchAuthorized && model.searchReport?.request == first.request)
        try await wait("fresh later match page") { model.searchAuthorized && !model.busy }
        let later = model.searchReport!
        precondition(model.selectedSearchWitness?.target == later.target(for: later.hits[0])
            && probe.hitCount == lastCalls + 1 && model.notice.contains("Rescanned"))
        precondition(later.request.pageStartAfter == 256 && later.request.generation > first.request.generation
            && later.observation > first.observation && later.hits.count == 44
            && later.hits.first?.occurrence == 257 && later.hits.last?.occurrence == 300
            && later.matchCountComplete && !later.pageHasMoreMatches
            && model.canPreviousSearchPage && !model.canNextSearchPage
            && probe.findStartAfters == [0, 256])
        let beforeStale = probe.hitCount
        model.selectSearchHit(staleTarget)
        precondition(probe.hitCount == beforeStale, "The old page cannot lend its local row index to this observation")
        model.selectSearchHit(later.target(for: later.hits[43]))
        try await wait("last later-page hit") { !model.busy }
        precondition(!model.canNextSearchHit, "A complete later page still omits earlier matches and cannot wrap")
        model.selectSearchHit(later.target(for: later.hits[0]))
        try await wait("first later-page witness") { !model.busy }
        precondition(model.canPreviousSearchHit && model.selectedSearchWitness?.target.hit.occurrence == 257)
        model.goToVerifiedMatch()
        try await wait("later-page verified navigation") { !model.busy }
        let verified = model.page!
        precondition(verified.findHit?.pageStartAfter == 256 && verified.findHit?.occurrence == 257
            && model.searchSelection == NSRange(location: 1024, length: 3))
        model.previousSearchHit()
        try await wait("fresh previous match page") { model.searchAuthorized && !model.busy }
        precondition(model.searchReport?.request.pageStartAfter == 0
            && model.searchReport!.observation > verified.observation.id
            && model.selectedSearchWitness?.target.hit.occurrence == 256)
        let windows = probe.windowCount, jumps = probe.verifiedJumpCount
        model.back(); try await wait("back before later-page navigation") { !model.busy }
        model.forward(); try await wait("replay later-page verified history") { !model.busy }
        precondition(model.page!.matches(verified) && model.searchSelection == NSRange(location: 1024, length: 3)
            && probe.windowCount == windows && probe.verifiedJumpCount == jumps
            && model.verifiedPageNotice?.contains("earlier Find") == true)

        probe.setContent("x\n" + String(repeating: "old\n", count: 300))
        model.nextSearchHit()
        try await wait("rescan reflects live edits") { model.searchAuthorized && !model.busy }
        precondition(model.searchReport?.hits.first?.occurrence == 257
            && model.searchReport?.hits.first?.range.start == 1026
            && model.selectedSearchWitness?.target.hit.range.start == 1026
            && model.page!.matches(verified), "A new result page must not merge old ranges or mutate retained history")
        model.previousSearchHit()
        try await wait("earlier page before live truncation") { model.searchAuthorized && !model.busy }
        probe.setContent(String(repeating: "old\n", count: 4))
        model.nextSearchHit()
        try await wait("later page after live truncation") { model.searchAuthorized && !model.busy }
        precondition(model.searchReport?.request.pageStartAfter == 256 && model.searchReport?.matchesSeen == 4
            && model.searchReport?.skippedMatches == 4 && model.searchReport?.hits.isEmpty == true
            && !model.canNextSearchPage && model.canPreviousSearchHit && model.selectedSearchWitness == nil)
        model.previousSearchHit()
        try await wait("complete inventory after rescan") { model.searchAuthorized && !model.busy }
        let complete = model.searchReport!
        precondition(complete.containsCompleteMatchInventory && complete.hits.count == 4
            && model.selectedSearchWitness?.target.hit.occurrence == 4)
        model.selectSearchHit(complete.target(for: complete.hits[3]))
        try await wait("complete inventory last hit") { !model.busy }
        model.nextSearchHit(); try await wait("complete inventory forward wrap") { !model.busy }
        precondition(model.selectedSearchWitness?.target.hit.occurrence == 1)
        model.previousSearchHit(); try await wait("complete inventory backward wrap") { !model.busy }
        precondition(model.selectedSearchWitness?.target.hit.occurrence == 4)
        model.searchScanBytes = 8; model.find()
        try await wait("byte-limited result prefix") { model.searchAuthorized && !model.busy }
        let limited = model.searchReport!
        precondition(limited.hits.count == 2 && !limited.matchCountComplete && !model.canNextSearchPage)
        model.selectSearchHit(limited.target(for: limited.hits[1]))
        try await wait("last byte-limited hit") { !model.busy }
        precondition(!model.canNextSearchHit && probe.maximumActive == 1)
        model.close()
        try await wait("paged owner retirement") { probe.lifetime.closedCount == probe.lifetime.createCount }

        let legacyProbe = ObservedSearchProbe(paging: false)
        legacyProbe.setContent(String(repeating: "old\n", count: 300))
        let legacy = AtlasObservedReaderModel(transport: legacyProbe.transport)
        legacy.open(.init(input: input, project: UUID(), access: nil))
        try await wait("legacy reader opening") { legacy.page != nil && !legacy.busy }
        legacy.searchText = "old"; legacy.find()
        try await wait("legacy first-page query") { legacy.searchAuthorized && !legacy.busy }
        let queries = legacyProbe.findGenerations.count
        precondition(legacy.searchReport?.pageHasMoreMatches == true && !legacy.supportsSearchPages
            && !legacy.canNextSearchPage && !legacy.canPreviousSearchPage)
        let legacyPage = legacy.searchReport!
        legacy.selectSearchHit(legacyPage.target(for: legacyPage.hits[255]))
        try await wait("last match with legacy transport") { !legacy.busy }
        precondition(!legacy.canNextSearchHit)
        legacy.nextSearchHit()
        legacy.nextSearchPage(); legacy.previousSearchPage()
        precondition(legacyProbe.findGenerations.count == queries && !legacy.busy)
        legacy.close()
        try await wait("legacy page owner retirement") { legacyProbe.lifetime.closedCount == legacyProbe.lifetime.createCount }
    }

    @MainActor static func occurrenceNumberNavigation() async throws {
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.txt".utf8))
        let probe = ObservedSearchProbe(), model = AtlasObservedReaderModel(transport: probe.transport)
        probe.setContent(String(repeating: "old ", count: 1_000))
        model.open(.init(input: input, project: UUID(), access: nil))
        try await wait("ordinal reader opens") { model.page != nil && !model.busy }
        model.searchText = "old"; model.find()
        try await wait("ordinal query opens") { model.searchAuthorized && !model.busy }
        let original = model.page!, first = model.searchReport!
        for invalid in ["", "0", "-1", "1.5", "18446744073709551616"] {
            precondition(!model.canGoToSearchOccurrence(invalid))
            model.goToSearchOccurrence(invalid)
        }
        model.goToSearchOccurrence("25")
        try await wait("ordinal on current page") { !model.busy }
        precondition(model.selectedSearchWitness?.target.hit.occurrence == 25 && probe.findStartAfters == [0])

        // Jump over two entire result pages. Only one new scan may run.
        model.goToSearchOccurrence("901")
        try await wait("distant ordinal selected") { !model.busy }
        let distant = model.searchReport!
        precondition(probe.findStartAfters == [0, 768] && model.selectedSearchWitness?.target.hit.occurrence == 901 &&
            model.selectedSearchWitness?.target.hit.index == 132 && distant.observation > first.observation &&
            model.page!.matches(original) && !model.canGoToSearchOccurrence("1001"))
        model.goToSearchOccurrence("12")
        try await wait("direct earlier ordinal") { !model.busy }
        precondition(model.selectedSearchWitness?.target.hit.occurrence == 12 && probe.findStartAfters == [0, 768, 0])

        // The occurrence may disappear while this fresh scan is requested.
        probe.setContent(String(repeating: "old ", count: 800))
        model.goToSearchOccurrence("901")
        try await wait("absent ordinal after live truncation") { !model.busy }
        precondition(model.searchReport?.matchesSeen == 800 && model.searchReport?.hits.count == 32 &&
            model.selectedSearchWitness == nil && model.notice.contains("800 matches"))
        model.goToSearchOccurrence("790")
        try await wait("select available ordinal in shortened source") { !model.busy }
        precondition(model.selectedSearchWitness?.target.hit.occurrence == 790)

        let gate = ObservedReaderGate(); probe.blockHit(gate)
        model.goToSearchOccurrence("10")
        try await wait("rescan accepted, selected witness pending") { gate.entered }
        precondition(model.searchReport?.request.pageStartAfter == 0 && !model.canGoToSearchOccurrence("10"))
        model.searchText = "changed"; gate.release()
        try await wait("obsolete ordinal witness drained") { probe.activeCount == 0 }
        precondition(model.selectedSearchWitness == nil && model.searchReport == nil && model.page!.matches(original))
        precondition(probe.maximumActive == 1)
        model.close()
        try await wait("ordinal reader retirement") { probe.lifetime.closedCount == probe.lifetime.createCount }
    }

    @MainActor static func pagingReplacementAuthorityTests() async throws {
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.txt".utf8))
        let probe = ObservedSearchProbe(verifiedNavigation: true)
        probe.setContent(String(repeating: "old\n", count: 300))
        let model = AtlasObservedReaderModel(transport: probe.transport)
        model.open(.init(input: input, project: UUID(), access: nil))
        try await wait("page authority opening") { model.page != nil && !model.busy }
        model.searchText = "old"; model.find()
        try await wait("page authority first query") { model.searchAuthorized && !model.busy }
        let first = model.searchReport!
        model.selectSearchHit(first.target(for: first.hits[255]))
        try await wait("page authority retained witness") { model.selectedSearchWitness != nil && !model.busy }
        let accepted = model.searchReport!, witness = model.selectedSearchWitness!, page = model.page!
        let gate = ObservedReaderGate(); probe.blockFindReply(gate); model.nextSearchHit()
        try await wait("host replaces query before page reply") { gate.entered }
        model.cancel()
        precondition(!model.searchAuthorized && !model.canSelectSearchHit && !model.canNextSearchPage
            && !model.canPreviousSearchPage && !model.canGoToVerifiedMatch
            && model.searchReport?.request == accepted.request && model.selectedSearchWitness?.target == witness.target
            && model.page!.matches(page))
        let hitCalls = probe.hitCount, findCalls = probe.findGenerations.count
        model.nextSearchHit(); model.previousSearchHit(); model.nextSearchPage(); model.previousSearchPage()
        model.goToVerifiedMatch()
        precondition(probe.hitCount == hitCalls && probe.findGenerations.count == findCalls)
        gate.release()
        try await wait("canceled page reply drains") { probe.activeCount == 0 }
        await Task.yield()
        precondition(!model.searchAuthorized && model.searchReport?.request == accepted.request)
        model.find()
        try await wait("new receipt restores page authority") { model.searchAuthorized && !model.busy }
        let restored = model.searchReport!
        probe.failFind(); model.nextSearchPage()
        try await wait("failed rescan preserves read-only report") { !model.busy }
        precondition(!model.searchAuthorized && model.searchReport?.request == restored.request && !model.canNextSearchPage)
        model.find()
        try await wait("restore query before input edit") { model.searchAuthorized && !model.busy }
        let obsolete = ObservedReaderGate(); probe.blockFindReply(obsolete); model.nextSearchPage()
        try await wait("page delivery pending before edit") { obsolete.entered }
        model.searchText = "new"
        precondition(model.searchReport == nil && model.selectedSearchWitness == nil && !model.searchAuthorized)
        obsolete.release()
        try await wait("edited page reply drains") { probe.activeCount == 0 }
        await Task.yield()
        precondition(model.searchReport == nil && !model.searchAuthorized && probe.maximumActive == 1)
        model.close()
        try await wait("page authority owner retirement") { probe.lifetime.closedCount == probe.lifetime.createCount }
    }

    static func pagingWireTests() throws {
        let owner: UInt64 = 0xfedcba9876543210
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.txt".utf8))
        func decode(_ wire: [String: Any], _ request: AtlasObservedReaderSearchRequest) throws -> AtlasObservedReaderSearchReport {
            try .decode(ObservedReaderFixture.encode(wire), handle: owner, input: input, request: request)
        }
        for encoding in AtlasObservedReaderEncoding.allCases {
            for (mode, sensitive, needle, spellings) in [
                (AtlasObservedReaderSearchMode.text, true, "old", ["old", "old"]),
                (.text, false, "k", ["K", "K"]),
                (.occurrences, true, "old", ["old", "old"]),
                (.occurrences, false, "k", ["K", "K"]),
            ] {
                for counted in [false, true] {
                    let request = try AtlasObservedReaderSearchRequest(generation: 10, needle: needle,
                        encoding: encoding, maximumMatches: 2, countAllMatches: counted,
                        caseSensitive: sensitive, mode: mode, pageStartAfter: 2)
                    let wire = ObservedSearchFixture.report(owner, input, request, offsets: [8, 16],
                        state: counted ? "complete-observed-input" : "match-limit",
                        matchesSeen: counted ? 8 : 5, spellings: spellings)
                    let report = try decode(wire, request)
                    precondition(report.hits.map(\.index) == [0, 1] && report.hits.map(\.occurrence) == [3, 4]
                        && report.skippedMatches == 2 && report.pageHasMoreMatches
                        && !report.containsCompleteMatchInventory && report.matchCountComplete == counted
                        && report.countLabel.contains("occurrences 3–4") && report.coverage.contains("new observation"))
                    for index in 0..<2 {
                        let witnessJSON = ObservedSearchFixture.witness(wire, index: index)
                        let target = report.target(for: report.hits[index])
                        let witness = try AtlasObservedReaderSearchWitness.decode(ObservedReaderFixture.encode(witnessJSON),
                            handle: owner, input: input, report: report, target: target)
                        precondition(witness.text == spellings[index] && witness.target.hit.occurrence == UInt64(index + 3))
                        for (key, badValue) in [("page_start_after", "0" as Any), ("skipped_matches", "1" as Any),
                            ("page_has_more_matches", false as Any), ("occurrence_id", String(index + 1) as Any)] {
                            var bad = witnessJSON; bad[key] = badValue
                            rejects("paged witness " + key) {
                                _ = try AtlasObservedReaderSearchWitness.decode(ObservedReaderFixture.encode(bad),
                                    handle: owner, input: input, report: report, target: target)
                            }
                        }
                    }
                }
            }
        }

        let request = try AtlasObservedReaderSearchRequest(generation: 10, needle: "old", encoding: .utf8,
            maximumMatches: 2, pageStartAfter: 2)
        let firstRequest = try AtlasObservedReaderSearchRequest(generation: 10, needle: "old", encoding: .utf8,
            maximumMatches: 2)
        precondition(request != firstRequest, "Page position is part of the frozen query")
        let wire = ObservedSearchFixture.report(owner, input, request, offsets: [8, 16], state: "match-limit", matchesSeen: 5)
        for (key, value) in [("page_start_after", "0" as Any), ("page_start_after", "02" as Any),
            ("page_start_after", 2 as Any), ("skipped_matches", "1" as Any),
            ("page_has_more_matches", false as Any), ("truncated", false as Any)] {
            var bad = wire; bad[key] = value
            rejects("page proof " + key) { _ = try decode(bad, request) }
        }
        let pageKeys = ["page_start_after", "skipped_matches", "page_has_more_matches"]
        for key in pageKeys {
            var missing = wire; missing.removeValue(forKey: key)
            rejects("incomplete page proof " + key) { _ = try decode(missing, request) }
            var null = wire; null[key] = NSNull()
            rejects("null page proof " + key) { _ = try decode(null, request) }
        }
        var absent = wire
        for key in pageKeys { absent.removeValue(forKey: key) }
        rejects("later page cannot use a legacy receipt") { _ = try decode(absent, request) }
        var legacy = ObservedSearchFixture.report(owner, input, firstRequest, offsets: [0])
        for key in pageKeys { legacy.removeValue(forKey: key) }
        let legacyReport = try decode(legacy, firstRequest)
        precondition(legacyReport.containsCompleteMatchInventory && !legacyReport.pageHasMoreMatches)
        _ = try AtlasObservedReaderSearchWitness.decode(ObservedReaderFixture.encode(ObservedSearchFixture.witness(legacy)),
            handle: owner, input: input, report: legacyReport, target: legacyReport.target(for: legacyReport.hits[0]))
        let paged = try decode(wire, request)
        var absentWitness = ObservedSearchFixture.witness(wire)
        for key in pageKeys { absentWitness.removeValue(forKey: key) }
        rejects("later-page witness cannot omit its page proof") {
            _ = try AtlasObservedReaderSearchWitness.decode(ObservedReaderFixture.encode(absentWitness), handle: owner,
                input: input, report: paged, target: paged.target(for: paged.hits[0]))
        }

        let finalRequest = try AtlasObservedReaderSearchRequest(generation: 11, needle: "old", encoding: .utf8,
            maximumMatches: 2, pageStartAfter: 4)
        let finalPage = try decode(ObservedSearchFixture.report(owner, input, finalRequest,
            offsets: [20], matchesSeen: 5), finalRequest)
        precondition(finalPage.matchCountComplete && finalPage.hits[0].occurrence == 5
            && !finalPage.pageHasMoreMatches && !finalPage.containsCompleteMatchInventory,
            "Skipped earlier rows make truncation true without implying a later result page")
        let beyondRequest = try AtlasObservedReaderSearchRequest(generation: 12, needle: "old", encoding: .utf8,
            pageStartAfter: UInt64.max)
        let beyond = try decode(ObservedSearchFixture.report(owner, input, beyondRequest,
            offsets: [], matchesSeen: 5), beyondRequest)
        precondition(beyond.skippedMatches == 5 && beyond.matchesSeen == 5 && beyond.hits.isEmpty
            && beyond.matchCountComplete && !beyond.pageHasMoreMatches && beyond.countLabel.contains("5 matches"))
        let limitedRequest = try AtlasObservedReaderSearchRequest(generation: 13, needle: "old", encoding: .utf8,
            maximumScanBytes: 8, countAllMatches: true, pageStartAfter: 256)
        let limited = try decode(ObservedSearchFixture.report(owner, input, limitedRequest,
            offsets: [], state: "byte-limit", matchesSeen: 2), limitedRequest)
        precondition(limited.skippedMatches == 2 && limited.hits.isEmpty && !limited.pageHasMoreMatches
            && !limited.matchCountComplete && limited.countLabel.contains("At least 2"))
        var malformed = ObservedSearchFixture.report(owner, input, limitedRequest,
            offsets: [], state: "unsupported-text", matchesSeen: 0)
        malformed["unsupported_at"] = "3"
        let unsupported = try decode(malformed, limitedRequest)
        precondition(unsupported.matchesSeen == 0)
        malformed["matches_seen"] = "2"; malformed["skipped_matches"] = "2"; malformed["truncated"] = true
        rejects("malformed input revokes skipped tentative counts too") { _ = try decode(malformed, limitedRequest) }

        // Verified navigation and retained history preserve both global
        // occurrence and result-page position without rereading old context.
        let selectedJSON = ObservedSearchFixture.report(owner, input, request, length: 12, offsets: [8], matchesSeen: 3)
        let selectedReport = try decode(selectedJSON, request)
        let witness = try AtlasObservedReaderSearchWitness.decode(ObservedReaderFixture.encode(ObservedSearchFixture.witness(selectedJSON)),
            handle: owner, input: input, report: selectedReport, target: selectedReport.target(for: selectedReport.hits[0]))
        let windowRequest = try AtlasObservedReaderRequest(offset: 0, bytes: 32)
        var pageJSON = ObservedReaderFixture.page(owner, input, 3, windowRequest, length: 12, text: "old old old\n")
        pageJSON["command"] = "observe-hit"
        let navigation: [String: Any] = ["query_generation": "10", "search_observation": "2",
            "page_start_after": "2", "hit_index": "0", "occurrence_id": "3",
            "original_range": ObservedReaderFixture.range(8, 11), "decoded_utf8_range": ObservedReaderFixture.range(8, 11),
            "witness_verified": true, "verification": "equal-original-bytes-in-new-observation"]
        pageJSON["find_hit"] = navigation
        let page = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(pageJSON), handle: owner,
            input: input, request: windowRequest, hit: witness)
        precondition(page.findHit?.pageStartAfter == 2 && page.verifiedSearchSelection == NSRange(location: 8, length: 3))
        let replayJSON = ObservedReaderFixture.retained(pageJSON)
        let replay = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(replayJSON),
            handle: owner, input: input, retained: page)
        precondition(replay.matches(page))
        for (key, value) in [("page_start_after", "0"), ("page_start_after", String(UInt64.max)),
            ("occurrence_id", "1"), ("hit_index", "2")] {
            var badPage = pageJSON, badNavigation = navigation; badNavigation[key] = value; badPage["find_hit"] = badNavigation
            rejects("paged verified navigation " + key) {
                _ = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(badPage), handle: owner,
                    input: input, request: windowRequest, hit: witness)
            }
        }
        var missingPage = pageJSON, missingNavigation = navigation
        missingNavigation.removeValue(forKey: "page_start_after"); missingPage["find_hit"] = missingNavigation
        rejects("later-page navigation cannot masquerade as legacy page zero") {
            _ = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(missingPage), handle: owner,
                input: input, request: windowRequest, hit: witness)
        }
    }

    static func lowercaseWireTests() throws {
        let owner: UInt64 = 0xfedcba9876543210
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.txt".utf8))
        for mode in [AtlasObservedReaderSearchMode.text, .occurrences] {
            for encoding in AtlasObservedReaderEncoding.allCases {
                let request = try AtlasObservedReaderSearchRequest(generation: 1, needle: "k", encoding: encoding, caseSensitive: false, mode: mode)
                let exact = try AtlasObservedReaderSearchRequest(generation: 1, needle: "k", encoding: encoding, mode: mode)
                precondition(request != exact && !request.caseSensitive)
                let wire = ObservedSearchFixture.report(owner, input, request, offsets: [4, 8, 12], spellings: ["k", "K", "K"])
                func decode(_ value: [String: Any], selected: AtlasObservedReaderSearchRequest? = nil) throws -> AtlasObservedReaderSearchReport {
                    try .decode(ObservedReaderFixture.encode(value), handle: owner, input: input, request: selected ?? request)
                }
                let report = try decode(wire)
                let bytes = ["k", "K", "K"].reduce(0) {
                    $0 + AtlasObservedReaderSearchRequest.originalBytes($1, encoding: encoding).count
                }
                precondition(report.originalHex == nil && report.witnessSHA256 == nil && report.retainedWitnessBytes == UInt64(bytes))
                for (index, spelling) in ["k", "K", "K"].enumerated() {
                    let hit = report.hits[index], target = report.target(for: hit)
                    let witness = try AtlasObservedReaderSearchWitness.decode(
                        ObservedReaderFixture.encode(ObservedSearchFixture.witness(wire, index: index)),
                        handle: owner, input: input, report: report, target: target)
                    precondition(witness.text!.utf8.elementsEqual(spelling.utf8)
                        && witness.sha256 == hit.witnessSHA256 && witness.originalHex.utf8.count / 2 == Int(hit.range.count))
                }
                var invalid = wire; invalid["literal_original_hex"] = request.originalHex
                rejects("one literal cannot prove all lowercase spellings") { _ = try decode(invalid) }
                invalid = wire; invalid["literal_sha256"] = String(repeating: "b", count: 64)
                rejects("global lowercase witness digest") { _ = try decode(invalid) }
                invalid = wire; invalid["retained_witness_bytes"] = String(bytes + 1)
                rejects("lowercase witness bytes must count every retained occurrence") { _ = try decode(invalid) }
                invalid = wire; invalid.removeValue(forKey: "retained_witness_bytes")
                rejects("missing lowercase witness accounting") { _ = try decode(invalid) }
                invalid = wire; var rows = invalid["hits"] as! [[String: Any]]
                rows[0].removeValue(forKey: "witness_sha256"); invalid["hits"] = rows
                rejects("missing occurrence witness digest") { _ = try decode(invalid) }
                rejects("lowercase receipt delivered to an exact request") { _ = try decode(wire, selected: exact) }
                var wrongHit = ObservedSearchFixture.witness(wire)
                wrongHit["witness_sha256"] = report.hits[1].witnessSHA256
                rejects("different occurrence witness") {
                    _ = try AtlasObservedReaderSearchWitness.decode(ObservedReaderFixture.encode(wrongHit),
                        handle: owner, input: input, report: report, target: report.target(for: report.hits[0]))
                }
                wrongHit = ObservedSearchFixture.witness(wire); wrongHit.removeValue(forKey: "mode")
                rejects("missing lowercase hit policy") {
                    _ = try AtlasObservedReaderSearchWitness.decode(ObservedReaderFixture.encode(wrongHit),
                        handle: owner, input: input, report: report, target: report.target(for: report.hits[0]))
                }
                if encoding != .utf8 {
                    invalid = wire; rows = invalid["hits"] as! [[String: Any]]
                    rows[0]["original_range"] = ObservedReaderFixture.range(5, 7); invalid["hits"] = rows
                    rejects("misaligned lowercase UTF16 source span") { _ = try decode(invalid) }
                }
            }
        }

        let expanded = try AtlasObservedReaderSearchRequest(generation: 2, needle: "\u{307}", encoding: .utf8, caseSensitive: false)
        var coincident = ObservedSearchFixture.report(owner, input, expanded, offsets: [4, 4], spellings: ["İ", "İ"])
        var rows = coincident["hits"] as! [[String: Any]]
        rows[1]["witness_sha256"] = rows[0]["witness_sha256"]; coincident["hits"] = rows
        let projected = try AtlasObservedReaderSearchReport.decode(ObservedReaderFixture.encode(coincident),
            handle: owner, input: input, request: expanded)
        precondition(projected.hits.count == 2 && projected.hits[0].range == projected.hits[1].range
            && projected.hits[0].occurrence != projected.hits[1].occurrence && projected.retainedWitnessBytes == 4)
        let witness = try AtlasObservedReaderSearchWitness.decode(ObservedReaderFixture.encode(ObservedSearchFixture.witness(coincident)),
            handle: owner, input: input, report: projected, target: projected.target(for: projected.hits[0]))
        precondition(witness.text == "İ" && witness.originalHex == "c4b0")

        let counted = try AtlasObservedReaderSearchRequest(generation: 3, needle: "k", encoding: .utf8,
            maximumMatches: 3, countAllMatches: true, caseSensitive: false)
        let full = ObservedSearchFixture.report(owner, input, counted, offsets: [4, 8, 12],
            matchesSeen: 12, spellings: ["k", "K", "K"])
        let total = try AtlasObservedReaderSearchReport.decode(ObservedReaderFixture.encode(full),
            handle: owner, input: input, request: counted)
        precondition(total.matchCountComplete && total.matchesSeen == 12 && total.hits.count == 3 && total.retainedWitnessBytes == 5)

        // Fresh context verifies the ORIGINAL spelling, not just whether the
        // current bytes still satisfy the insensitive query.
        let query = try AtlasObservedReaderSearchRequest(generation: 4, needle: "k", encoding: .utf8, caseSensitive: false)
        let original = ObservedSearchFixture.report(owner, input, query, offsets: [4], spellings: ["K"])
        let report = try AtlasObservedReaderSearchReport.decode(ObservedReaderFixture.encode(original), handle: owner, input: input, request: query)
        let kept = try AtlasObservedReaderSearchWitness.decode(ObservedReaderFixture.encode(ObservedSearchFixture.witness(original)),
            handle: owner, input: input, report: report, target: report.target(for: report.hits[0]))
        let request = try AtlasObservedReaderRequest(offset: 0, encoding: .utf8)
        for (text, changed) in [("....K\n", false), ("....k\n", true)] {
            let receipt = ObservedReaderFixture.page(owner, input, 3, request,
                length: UInt64(text.utf8.count), text: text, originalHex: ObservedReaderFixture.hex(Array(text.utf8)))
            let page = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(receipt),
                handle: owner, input: input, request: request)
            precondition(kept.verify(context: page) == (changed ? .changed : .verified(selection: NSRange(location: 4, length: 1))))
        }
    }

    @MainActor static func lowercaseModelTests() async throws {
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.txt".utf8))
        let probe = ObservedSearchProbe(); probe.setContent("OLD old\n")
        let model = AtlasObservedReaderModel(transport: probe.transport)
        model.open(.init(input: input, project: UUID(), access: nil))
        try await wait("lowercase reader opened") { !model.busy && model.page != nil }
        precondition(model.searchCaseSensitive)
        model.searchText = "old"; model.searchCaseSensitive = false; model.find()
        try await wait("lowercase Find report") { !model.busy && model.searchAuthorized }
        let report = model.searchReport!, target = report.target(for: report.hits[0])
        precondition(report.hits.count == 2 && !report.request.caseSensitive && report.retainedWitnessBytes == 6)
        model.selectSearchHit(target); try await wait("original uppercase spelling") { !model.busy && model.selectedSearchWitness != nil }
        precondition(model.selectedSearchWitness?.text == "OLD")
        model.readSearchContext(); try await wait("new lowercase query context") { !model.busy }
        precondition(model.searchContext == .verified(selection: NSRange(location: 0, length: 3)))
        probe.setContent("old old\n"); model.readSearchContext(); try await wait("changed spelling in current context") { !model.busy }
        precondition(model.searchContext == .changed && model.searchSelection == nil && model.selectedSearchWitness?.text == "OLD")
        model.searchCaseSensitive = true
        precondition(model.searchReport == nil && model.selectedSearchWitness == nil && !model.canSelectSearchHit)
        let hits = probe.hitCount; model.selectSearchHit(target); precondition(probe.hitCount == hits)

        model.searchCaseSensitive = false
        let gate = ObservedReaderGate(); probe.blockFindReply(gate); model.find()
        try await wait("entered lowercase result delivery") { gate.entered }
        model.searchCaseSensitive = true
        precondition(!model.busy && model.searchReport == nil && !model.searchAuthorized)
        gate.release(); try await wait("obsolete lowercase query drained") { probe.activeCount == 0 }
        await Task.yield(); precondition(model.searchReport == nil && model.selectedSearchWitness == nil)
        model.find(); try await wait("exact Find after policy change") { !model.busy && model.searchAuthorized }
        precondition(model.searchReport?.request.caseSensitive == true && probe.maximumActive == 1)

        probe.setContent(String(repeating: "OLD ", count: 300))
        model.searchCaseSensitive = false; model.countAllSearchMatches = true; model.find()
        try await wait("count beyond retained lowercase rows") { !model.busy && model.searchAuthorized }
        precondition(model.searchReport?.matchCountComplete == true && model.searchReport?.matchesSeen == 300
            && model.searchReport?.hits.count == 256 && model.searchReport?.retainedWitnessBytes == 256 * 3)
        model.close(); try await wait("lowercase Find owner retirement") { probe.lifetime.closedCount == probe.lifetime.createCount }
    }
}


private extension AtlasObservedReaderSearchTests {
    static func occurrenceWireTests() throws {
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.rs".utf8))
        let owner: UInt64 = 41
        let request = try AtlasObservedReaderSearchRequest(generation: 7, needle: "name",
            encoding: .utf8, countAllMatches: true, mode: .occurrences)
        precondition(request.mode == .occurrences && request.wireMode == "whole-token-occurrences")
        let lowercase = try AtlasObservedReaderSearchRequest(generation: 7, needle: "name",
            encoding: .utf8, countAllMatches: true, caseSensitive: false, mode: .occurrences)
        precondition(!lowercase.caseSensitive && lowercase != request)
        rejects("oversized identifier") {
            _ = try AtlasObservedReaderSearchRequest(generation: 1, needle: String(repeating: "a", count: 1025),
                encoding: .utf8, mode: .occurrences)
        }
        let raw = ObservedSearchFixture.report(owner, input, request, observation: 8,
            length: 20, offsets: [4, 12], matchesSeen: 2)
        let report = try AtlasObservedReaderSearchReport.decode(ObservedReaderFixture.encode(raw),
            handle: owner, input: input, request: request)
        precondition(report.matchCountComplete && report.matchesSeen == 2 && report.coverage.contains("compiler"))
        for field in ["requested_mode", "realized_mode", "evidence_level",
                      "includes_comments_and_literals", "compiler_resolved", "semantic_complete"] {
            var bad = raw; bad.removeValue(forKey: field)
            rejects("missing occurrence evidence " + field) {
                _ = try AtlasObservedReaderSearchReport.decode(ObservedReaderFixture.encode(bad),
                    handle: owner, input: input, request: request)
            }
        }
        var literal = raw; literal["mode"] = "exact-decoded-text"
        rejects("literal relabeled as occurrences") {
            _ = try AtlasObservedReaderSearchReport.decode(ObservedReaderFixture.encode(literal),
                handle: owner, input: input, request: request)
        }
        let target = report.target(for: report.hits[0]), rawWitness = ObservedSearchFixture.witness(raw)
        let witness = try AtlasObservedReaderSearchWitness.decode(ObservedReaderFixture.encode(rawWitness),
            handle: owner, input: input, report: report, target: target)
        precondition(witness.mode == .occurrences && witness.text == "name")
        var semantic = rawWitness; semantic["compiler_resolved"] = true
        rejects("compiler claim on spelling witness") {
            _ = try AtlasObservedReaderSearchWitness.decode(ObservedReaderFixture.encode(semantic),
                handle: owner, input: input, report: report, target: target)
        }

        let contextRequest = try AtlasObservedReaderRequest(offset: 0, bytes: 64)
        var context = ObservedReaderFixture.page(owner, input, 9, contextRequest, length: 9, text: "    name ")
        let ordinary = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(context),
            handle: owner, input: input, request: contextRequest)
        precondition(witness.verify(context: ordinary) == .tokenBoundariesUnverified,
            "Equal bytes alone cannot prove current identifier boundaries")
        context["command"] = "observe-hit"
        var hit: [String: Any] = ["query_generation": "7", "search_observation": "8", "hit_index": "0",
            "occurrence_id": "1", "original_range": ObservedReaderFixture.range(4, 8),
            "decoded_utf8_range": ObservedReaderFixture.range(4, 8), "witness_verified": true,
            "verification": "equal-original-bytes-in-new-observation", "mode": "whole-token-occurrences",
            "case_sensitive": true, "token_boundaries_verified": true, "requested_mode": "occurrences",
            "realized_mode": "whole-token-occurrences", "evidence_level": "whole-token-text-candidate",
            "includes_comments_and_literals": true, "compiler_resolved": false, "semantic_complete": false]
        context["find_hit"] = hit
        let verified = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(context),
            handle: owner, input: input, request: contextRequest, hit: witness)
        precondition(verified.verifiedSearchSelection == NSRange(location: 4, length: 4))
        hit["token_boundaries_verified"] = false; context["find_hit"] = hit
        rejects("unverified identifier boundary") {
            _ = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(context),
                handle: owner, input: input, request: contextRequest, hit: witness)
        }
        hit.removeValue(forKey: "token_boundaries_verified"); context["find_hit"] = hit
        rejects("missing identifier boundary proof") {
            _ = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(context),
                handle: owner, input: input, request: contextRequest, hit: witness)
        }
    }

    @MainActor static func occurrenceModelTests() async throws {
        // This scheduling fixture uses already-separated names. Shared Rust
        // tests own identifier grammar and neighbor/buffer boundary correctness.
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.rs".utf8))
        let probe = ObservedSearchProbe(verifiedNavigation: true); probe.setContent("NAME name\n")
        let model = AtlasObservedReaderModel(transport: probe.transport)
        model.open(.init(input: input, project: UUID(), access: nil))
        try await wait("occurrence reader opened") { !model.busy && model.page != nil }
        model.searchText = "name"; model.searchCaseSensitive = false; model.searchMode = .occurrences
        model.countAllSearchMatches = true; model.find()
        try await wait("occurrences accepted") { !model.busy && model.searchAuthorized }
        let report = model.searchReport!, target = report.target(for: report.hits[0])
        precondition(report.request.mode == .occurrences && !report.request.caseSensitive
            && report.request.countAllMatches && report.matchesSeen == 2)
        model.selectSearchHit(target)
        try await wait("occurrence witness") { !model.busy && model.selectedSearchWitness != nil }
        precondition(model.selectedSearchWitness?.text == "NAME")
        model.readSearchContext()
        try await wait("unqualified fresh context") { !model.busy }
        precondition(model.searchContext == .tokenBoundariesUnverified && model.searchSelection == nil)
        model.goToVerifiedMatch()
        try await wait("verified identifier page") { !model.busy }
        precondition(model.page?.findHit?.tokenBoundariesVerified == true
            && model.page?.findHit?.caseSensitive == false
            && model.searchSelection == NSRange(location: 0, length: 4))
        let verifiedPage = model.page!.observation
        model.searchMode = .text
        precondition(model.searchReport == nil && model.selectedSearchWitness == nil && !model.searchAuthorized)
        precondition(model.page?.observation == verifiedPage && model.page?.findHit?.tokenBoundariesVerified == true,
            "Changing query mode does not rewrite a retained verified page")
        model.selectSearchHit(target); precondition(model.selectedSearchWitness == nil)
        model.find()
        try await wait("literal after occurrences") { !model.busy && model.searchAuthorized }
        precondition(model.searchReport?.request.mode == .text && model.searchReport?.request.caseSensitive == false)
        let gate = ObservedReaderGate(); probe.blockFindReply(gate)
        model.searchMode = .occurrences; model.find()
        try await wait("occurrence result waiting") { gate.entered }
        model.searchMode = .text
        precondition(model.searchReport == nil && !model.searchAuthorized)
        gate.release(); try await wait("obsolete occurrence drained") { probe.activeCount == 0 }
        await Task.yield(); precondition(model.searchReport == nil)
        model.close(); try await wait("occurrence owner retired") { probe.lifetime.closedCount == probe.lifetime.createCount }
    }
}
