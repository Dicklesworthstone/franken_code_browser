import Foundation

/// Injected receipts exercise production admission and scheduling. They do not
/// substitute for engine streaming/encoding/filesystem tests or native shaping.
private enum StreamFixture {
    static let root = "/canonical-project"
    static let start: UInt64 = 2 * 1024 * 1024
    static let length: UInt64 = 4 * 1024 * 1024
    static func json(_ value: [String: Any]) throws -> String { try ObservedReaderFixture.encode(value) }
    static func path(_ bytes: [UInt8]) -> [String: String] {
        ["encoding": "unix-bytes", "hex": ObservedReaderFixture.hex(bytes), "display": "escaped native path"]
    }
    static func catalog(_ owner: UInt64) -> [String: Any] {
        ["schema": "fcb.atlas-session/1", "status": "ok", "command": "info", "owner": String(owner),
         "source_manifest": "1", "layout_revision": "1", "root_path": path(Array(root.utf8)),
         "catalogued_files": "1", "workspace_files": "1", "discovery_complete": true,
         "scope": "all", "retention": "frozen-catalog-and-spatial-index"]
    }
    static func common(_ owner: UInt64, _ generation: UInt64, _ command: String) -> [String: Any] {
        ["schema": "fcb.atlas-stream-search/1", "status": "ok", "command": command,
         "owner": String(owner), "source_manifest": "1", "layout_revision": "1",
         "query_generation": String(generation), "last_attempt": String(generation),
         "root_path": path(Array(root.utf8)), "scope": "catalogued-whole-files",
         "strategy": "streaming-whole-file", "mode": "exact-decoded-literal",
         "capture_kind": "literal-witnesses-only", "source_observation": "per-file-streams-not-atomic-workspace",
         "catalogued_files": "1", "discovery_policy": "product-defaults/no-rule-files-v1", "excluded_entries": "2"]
    }
    static func scope(_ request: AtlasWorkspaceStreamRequest, catalogued: UInt64 = 1,
        eligible: UInt64 = 1, missing: UInt64 = 0) -> [String: Any] {
        var value: [String: Any] = [
            "search_scope": request.fileScope.wireKind,
            "scope_extensions": request.fileScope.extensions ?? "",
            "scope_filenames": request.fileScope.filenames ?? "",
            "scope_path_kind": request.pathScope.kind.rawValue,
            "scope_path": request.pathScope.isVisible ? "" : request.pathScope.path,
            "scope_path_hex": request.pathScope.pathHex, "case_sensitive": request.caseSensitive,
            "eligible_files": String(eligible), "excluded_files": String(catalogued - eligible)]
        if request.pathScope.isVisible {
            value["scope_region_sha256"] = request.pathScope.visibleIdentity!
            value["scope_region_files"] = String(request.pathScope.visibleCount!)
            value["scope_region_path_bytes"] = String(request.pathScope.path.split(separator: ",").reduce(0) { $0 + $1.utf8.count / 2 })
            value["scope_region_catalogued_files"] = String(UInt64(request.pathScope.visibleCount!) - missing)
            value["scope_region_missing_files"] = String(missing)
        }
        return value
    }
    static func report(_ owner: UInt64, _ generation: UInt64, _ request: AtlasWorkspaceStreamRequest,
                       count: Int = 40, encoding suppliedEncoding: AtlasObservedReaderEncoding? = nil,
                       spellings: [String]? = nil, primaryNeedle: String? = nil) -> [String: Any] {
        var value = common(owner, generation, "search")
        let encoding = suppliedEncoding ?? request.encoding.observed ?? .utf8
        // An explicit fixture oracle supplies parsed evidence; Swift does not
        // duplicate the production expression parser, even in this test seam.
        precondition(request.mode != .expression || primaryNeedle != nil)
        let primary = primaryNeedle ?? request.needle
        let literals = spellings ?? (request.mode == .regex
            ? (0..<count).map { $0.isMultiple(of: 2) ? "old" : "olds" }
            : Array(repeating: primary, count: count))
        precondition(literals.count == count)
        let bytes = request.rawNeedle ?? AtlasObservedReaderSearchRequest.originalBytes(primary, encoding: encoding)
        value["mode"] = request.mode.wireMode(caseSensitive: request.caseSensitive)
        if request.mode == .expression {
            value["expression"] = request.needle; value["primary_needle"] = primary
            value["query_syntax"] = "fcb-bounded-expression/1"
            value["predicate_scope"] = "same-observed-stream"
            value["path_filter_domain"] = "root-relative-utf8-or-escaped-search-key"
            value["expression_scope_files"] = "1"; value["expression_excluded_files"] = "0"
            value["terminal"] = true; value["selection_available"] = true
            value["page_start_after"] = "0"; value["skipped_matches"] = "0"
            value["page_has_more_matches"] = false
        }
        if request.mode == .occurrences {
            value["evidence_level"] = "whole-token-text-candidate"
            value["includes_comments_and_literals"] = true
            value["compiler_resolved"] = false; value["semantic_complete"] = false
            value["count_all_matches"] = request.countAllMatches
            value["match_count_complete"] = true
            value["retained_matching_files"] = count == 0 ? "0" : "1"
            value["terminal"] = true; value["selection_available"] = true
        }
        if request.mode == .regex {
            value["regex_pattern"] = request.needle; value["regex_syntax"] = "fcb-bounded-regex/1"
            value["match_semantics"] = "leftmost-longest-nonoverlapping"; value["anchor_scope"] = "observed-stream"
            value["max_regex_work"] = String(request.maximumRegexWork)
            value["regex_transitions"] = String(min(request.maximumRegexWork, UInt64(count * 8)))
            value["count_all_matches"] = request.countAllMatches; value["match_count_complete"] = true
            value["retained_matching_files"] = count == 0 ? "0" : "1"
            value["terminal"] = true; value["selection_available"] = true
            value["page_start_after"] = String(request.pageStartAfter); value["skipped_matches"] = "0"
            value["page_has_more_matches"] = false
        }
        value["needle"] = primary; value["discovery_complete"] = true
        value["search_complete"] = true; value["truncated"] = false; value["stop_reason"] = NSNull()
        value["files_examined"] = "1"; value["files_unexamined"] = "0"
        value["incomplete_files"] = "0"; value["unavailable_files"] = "0"
        value["unsupported_files"] = "0"; value["failed_files"] = "0"
        value["matching_files"] = count == 0 ? "0" : "1"
        value["retained_hits"] = String(count); value["matches_seen"] = String(count)
        value["payload_bytes_read"] = String(length); value["scanned_input_bytes"] = String(length)
        value["read_calls"] = "256"; value["interrupted_read_calls"] = "0"
        value["peak_input_buffer_bytes"] = "16384"
        value["retained_witness_bytes"] = String(!request.usesVariableWitnesses ? (count == 0 ? 0 : bytes.count)
            : literals.reduce(0) { $0 + AtlasObservedReaderSearchRequest.originalBytes($1, encoding: encoding).count })
        value["limits"] = ["max_matches": String(request.maximumMatches),
            "max_scan_bytes": String(request.maximumScanBytes), "max_read_calls": String(request.maximumReadCalls)]
        value["hits"] = (0..<count).map { index -> [String: Any] in
            let original = request.rawNeedle ?? AtlasObservedReaderSearchRequest.originalBytes(literals[index], encoding: encoding)
            let distance = index * (request.rawNeedle == nil ? request.mode == .regex ? 2048 : 8 : 2048)
            return ["index": String(index), "occurrence_id": String(index + 1), "file_id": "1", "node_ordinal": "5",
             "source_revision": String(generation), "path": path([0x73, 0x72, 0x63, 0x2f, 0xff, 0x2e, 0x74, 0x78, 0x74]),
             "original_range": ObservedReaderFixture.range(start + UInt64(distance), start + UInt64(distance + original.count)),
             "encoding": request.rawNeedle == nil ? encoding.rawValue : "raw-bytes", "observed_length": String(length), "final_observed_length": String(length),
             "consistency": "unchanged-metadata-not-atomic", "file_state": "complete-observed-input", "file_complete": true,
             "witness_sha256": String(repeating: !request.usesVariableWitnesses || index % 2 == 0 ? "b" : "c", count: 64),
             "fixture_spelling": literals[index]]
        }
        // Keep default receipts legacy to exercise backward compatibility.
        if request.mode != .text || !request.fileScope.isAll || !request.pathScope.isWorkspace || !request.caseSensitive {
            value.merge(scope(request), uniquingKeysWith: { _, next in next })
        }
        if request.countAllMatches {
            value = counted(value, matches: UInt64(count), matchingFiles: count == 0 ? 0 : 1)
        }
        if let bytes = request.rawNeedle {
            value["needle"] = NSNull(); value["needle_hex"] = ObservedReaderFixture.hex(bytes)
            value["needle_bytes"] = String(bytes.count)
            value["count_all_matches"] = request.countAllMatches; value["match_count_complete"] = true
            value["retained_matching_files"] = count == 0 ? "0" : "1"
            value["page_start_after"] = String(request.pageStartAfter); value["skipped_matches"] = "0"
            value["page_has_more_matches"] = false
            value["terminal"] = true; value["selection_available"] = true
            value = withContext(value)
        }
        return request.mode == .regex ? withContext(value) : value
    }
    /// One live-file observation containing total matching occurrences. Window
    /// ordinals are regenerated on each call and never appended to old evidence.
    static func matchWindow(_ owner: UInt64, _ generation: UInt64, _ request: AtlasWorkspaceStreamRequest,
        total: UInt64 = 600, primaryNeedle: String? = nil) -> [String: Any] {
        let skipped = min(request.pageStartAfter, total)
        let retained = min(request.maximumMatches, total - skipped)
        let seen = request.countAllMatches ? total : min(total, skipped + retained + 1)
        let more = seen - skipped > retained, complete = request.countAllMatches || !more
        var value = report(owner, generation, request, count: Int(retained), primaryNeedle: primaryNeedle)
        value["page_start_after"] = String(request.pageStartAfter)
        value["skipped_matches"] = String(skipped); value["page_has_more_matches"] = more
        value["matches_seen"] = String(seen); value["truncated"] = seen > retained
        value["count_all_matches"] = request.countAllMatches; value["match_count_complete"] = complete
        value["matching_files"] = seen == 0 ? "0" : "1"
        value["retained_matching_files"] = retained == 0 ? "0" : "1"
        value["search_complete"] = complete
        value["stop_reason"] = complete ? NSNull() : "match-limit" as Any
        value["incomplete_files"] = complete ? "0" : "1"
        value["terminal"] = true; value["selection_available"] = true
        var rows = value["hits"] as! [[String: Any]]
        for index in rows.indices {
            rows[index]["occurrence_id"] = String(request.pageStartAfter + UInt64(index) + 1)
            rows[index]["file_state"] = complete ? "complete-observed-input" : "match-limit"
            rows[index]["file_complete"] = complete
        }
        value["hits"] = rows
        return value
    }
    static func counted(_ report: [String: Any], matches: UInt64, matchingFiles: UInt64) -> [String: Any] {
        var value = report
        value["count_all_matches"] = true
        value["match_count_complete"] = report["search_complete"]
        value["retained_matching_files"] = report["retained_matching_files"] ?? report["matching_files"]
        value["matching_files"] = String(matchingFiles); value["matches_seen"] = String(matches)
        value["truncated"] = matches > UInt64(report["retained_hits"] as! String)!
        if let start = report["page_start_after"] as? String {
            let skipped = min(UInt64(start)!, matches)
            value["skipped_matches"] = String(skipped)
            value["page_has_more_matches"] = matches - skipped > UInt64(report["retained_hits"] as! String)!
        }
        return value
    }
    static func page(_ report: [String: Any], offset: Int = 0) -> [String: Any] {
        var value = report
        let hits = report["hits"] as! [[String: Any]], end = min(hits.count, offset + 32)
        value["command"] = offset == 0 ? "search" : "page"
        value["page_offset"] = String(offset); value["page_count"] = String(end - offset)
        value["hits"] = Array(hits[offset..<end])
        value["next_offset"] = end < hits.count ? String(end) as Any : NSNull()
        return value
    }
    /// Explicit source bytes supply the fixture oracle. The production engine
    /// tests separately exercise the circular history and actual file reads.
    static func withContext(_ report: [String: Any], followingBytes: Int? = nil, digest: String? = nil) -> [String: Any] {
        if report["mode"] as? String == "exact-raw-bytes" {
            return rawContext(report, followingBytes: followingBytes, digest: digest)
        }
        var value = report, rows = report["hits"] as! [[String: Any]]
        var total = 0
        for index in rows.indices {
            let row = rows[index], range = row["original_range"] as! [String: String]
            let start = UInt64(range["start"]!)!, end = UInt64(range["end"]!)!
            let length = UInt64(row["observed_length"] as! String)!
            let encoding = AtlasObservedReaderEncoding(rawValue: row["encoding"] as! String)!
            let unit = encoding == .utf8 ? 1 : 2
            let beforeBytes = Int(min(start, 160)), requestedAfter = Int(min(length - end, 160))
            let afterBytes = min(followingBytes ?? requestedAfter, requestedAfter)
            precondition(beforeBytes % unit == 0 && afterBytes % unit == 0)
            let literal = row["fixture_spelling"] as? String ?? report["needle"] as! String
            let before = String(repeating: "p", count: beforeBytes / unit)
            let after = String(repeating: "s", count: afterBytes / unit)
            let original = AtlasObservedReaderSearchRequest.originalBytes(before + literal + after, encoding: encoding)
            let originalStart = start - UInt64(beforeBytes), originalEnd = end + UInt64(afterBytes)
            precondition(UInt64(original.count) == originalEnd - originalStart)
            total += original.count
            var context: [String: Any] = ["state": "retained",
                "requested_range": ObservedReaderFixture.range(originalStart, end + UInt64(requestedAfter)),
                "original_range": ObservedReaderFixture.range(originalStart, originalEnd),
                "match_range": ObservedReaderFixture.range(start, end),
                "complete": afterBytes == requestedAfter, "original_hex": ObservedReaderFixture.hex(original),
                "text": NSNull(), "text_original_range": NSNull(), "match_decoded_range": NSNull(),
                "text_has_replacements": NSNull(), "text_unavailable_reason": "insufficient-scalar-context"]
            let leftGuard = originalStart == 0 ? 0 : 4, rightGuard = originalEnd == length ? 0 : 4
            if beforeBytes >= leftGuard && afterBytes >= rightGuard {
                let prefix = String(before.dropFirst(leftGuard / unit))
                let text = prefix + literal + String(after.dropLast(rightGuard / unit))
                context["text"] = text
                context["text_original_range"] = ObservedReaderFixture.range(originalStart + UInt64(leftGuard),
                    originalEnd - UInt64(rightGuard))
                context["match_decoded_range"] = ObservedReaderFixture.range(UInt64(prefix.utf8.count),
                    UInt64(prefix.utf8.count + literal.utf8.count))
                context["text_has_replacements"] = false; context["text_unavailable_reason"] = NSNull()
            }
            if let digest { context["extent_sha256"] = digest }
            rows[index]["context"] = context
        }
        value["hits"] = rows; value["capture_kind"] = report["mode"] as? String == "decoded-text-regex"
            ? "match-witnesses-with-context" : "literal-witnesses-with-context"
        value["retained_context_bytes"] = String(total)
        var limits = value["limits"] as! [String: String]
        limits["context_before_bytes"] = "160"; limits["context_after_bytes"] = "160"
        value["limits"] = limits
        return value
    }
    static func rawContext(_ report: [String: Any], followingBytes: Int? = nil, digest: String? = nil) -> [String: Any] {
        var value = report, rows = report["hits"] as! [[String: Any]]
        let needle = value["needle_hex"] as! String
        var total: UInt64 = 0
        for index in rows.indices {
            let range = rows[index]["original_range"] as! [String: String]
            let start = UInt64(range["start"]!)!, end = UInt64(range["end"]!)!
            let length = UInt64(rows[index]["observed_length"] as! String)!
            let before = min(start, 160), after = min(length - end, 160)
            let suffix = min(after, UInt64(followingBytes ?? 160))
            let original = ObservedReaderFixture.range(start - before, end + suffix)
            rows[index]["context"] = [
                "state": "retained", "requested_range": ObservedReaderFixture.range(start - before, end + after),
                "original_range": original, "match_range": range, "complete": suffix == after,
                "original_hex": String(repeating: "00", count: Int(before)) + needle + String(repeating: "00", count: Int(suffix)),
                "extent_sha256": digest ?? String(repeating: "a", count: 64),
                "text": NSNull(), "text_original_range": NSNull(), "match_decoded_range": NSNull(),
                "text_has_replacements": NSNull(), "text_unavailable_reason": "encoding-unavailable"] as [String: Any]
            total += before + end - start + suffix
        }
        value["hits"] = rows; value["capture_kind"] = "literal-witnesses-with-context"
        value["retained_context_bytes"] = String(total)
        var limits = value["limits"] as! [String: String]
        limits["context_before_bytes"] = "160"; limits["context_after_bytes"] = "160"
        value["limits"] = limits
        return value
    }
    static func witness(_ report: [String: Any], index: Int) -> [String: Any] {
        var value = report; value["command"] = "hit"
        if report["mode"] as? String == "decoded-text-regex" { value["regex_revalidated"] = false }
        var row = (report["hits"] as! [[String: Any]])[index]
        if report["mode"] as? String == "exact-raw-bytes" {
            row["text"] = NSNull(); row["original_hex"] = report["needle_hex"]
        } else {
            let text = row["fixture_spelling"] as? String ?? report["needle"] as! String
            let encoding = AtlasObservedReaderEncoding(rawValue: row["encoding"] as! String)!
            row["text"] = text
            row["original_hex"] = ObservedReaderFixture.hex(AtlasObservedReaderSearchRequest.originalBytes(text, encoding: encoding))
        }
        value["hit"] = row; value.removeValue(forKey: "hits")
        value["additional_source_bytes_read"] = "0"; value["additional_read_calls"] = "0"
        return value
    }
    /// A stopped input retains only already-proved rows. Its metadata length
    /// does not establish EOF, and a short surrounding excerpt stays partial.
    static func userStopped(_ report: [String: Any]) -> [String: Any] {
        var value = report, rows = report["hits"] as! [[String: Any]]
        value["search_complete"] = false; value["stop_reason"] = "user-stopped"
        value["count_all_matches"] = report["count_all_matches"] ?? false
        value["match_count_complete"] = false
        value["retained_matching_files"] = report["retained_matching_files"] ?? report["matching_files"]
        value["incomplete_files"] = "1"; value["terminal"] = true; value["selection_available"] = true
        if report["more"] != nil { value["more"] = false }
        for index in rows.indices { rows[index]["file_state"] = "user-stopped"; rows[index]["file_complete"] = false }
        value["hits"] = rows
        return withContext(value, followingBytes: 8, digest: String(repeating: "a", count: 64))
    }
}

private enum StreamProgressFixture {
    static func catalog(_ owner: UInt64) -> [String: Any] {
        var value = StreamFixture.catalog(owner)
        value["catalogued_files"] = "2"; value["workspace_files"] = "2"
        return value
    }
    /// The first file has finalized matches; read accounting also includes one
    /// chunk of a second unfinished file, whose matches are deliberately absent.
    static func report(_ owner: UInt64, _ generation: UInt64, _ request: AtlasWorkspaceStreamRequest,
        stopped: Bool, count: Int = 40, examined: UInt64 = 1,
        payload: UInt64 = StreamFixture.length + 16_384, primaryNeedle: String? = nil) -> [String: Any] {
        var value = StreamFixture.report(owner, generation, request, count: count, primaryNeedle: primaryNeedle)
        value["catalogued_files"] = "2"; value["terminal"] = true; value["selection_available"] = true
        value["files_examined"] = stopped ? String(examined) : "2"
        value["files_unexamined"] = stopped ? String(2 - examined) : "0"
        value["search_complete"] = !stopped; value["stop_reason"] = stopped ? "user-stopped" as Any : NSNull()
        if request.countAllMatches || request.mode == .occurrences || request.mode == .hexBytes || request.mode == .regex { value["match_count_complete"] = !stopped }
        let bytes = stopped ? payload : 2 * StreamFixture.length
        value["payload_bytes_read"] = String(bytes); value["scanned_input_bytes"] = String(bytes)
        value["read_calls"] = String((bytes + 16_383) / 16_384)
        value["peak_input_buffer_bytes"] = String(min(bytes, 16_384))
        if request.mode != .text || !request.fileScope.isAll || !request.pathScope.isWorkspace || !request.caseSensitive {
            value.merge(StreamFixture.scope(request, catalogued: 2, eligible: 2),
                uniquingKeysWith: { _, next in next })
        }
        if request.mode == .expression { value["expression_scope_files"] = "2" }
        return value
    }
    static func progress(_ owner: UInt64, _ generation: UInt64, _ request: AtlasWorkspaceStreamRequest,
        sequence: UInt64, count: Int = 40, examined: UInt64 = 1,
        payload: UInt64 = StreamFixture.length + 16_384, primaryNeedle: String? = nil) -> [String: Any] {
        var value = report(owner, generation, request, stopped: true, count: count, examined: examined,
            payload: payload, primaryNeedle: primaryNeedle)
        value["stop_reason"] = NSNull(); value["terminal"] = false; value["selection_available"] = false
        value["progress_sequence"] = String(sequence)
        value = StreamFixture.page(value)
        value["command"] = "progress"
        return value
    }
}

/// Progressive membership deliberately exceeds the atlas cap. Captured
/// literal evidence remains identical while discovery totals grow.
private enum CatalogStreamFixture {
    static func report(_ owner: UInt64, _ generation: UInt64, _ request: AtlasWorkspaceStreamRequest,
        revision: UInt64 = 3, discovered: UInt64 = 25_001, pending: UInt64 = 0,
        terminal: Bool = true, stopped: Bool = false, count: Int = 40) -> [String: Any] {
        var value = StreamFixture.report(owner, generation, request, count: count,
            primaryNeedle: request.mode == .expression ? "old" : nil)
        for key in ["source_manifest", "layout_revision", "last_attempt"] { value.removeValue(forKey: key) }
        value["schema"] = "fcb.catalog-stream/1"
        value["requested_encoding"] = request.mode == .hexBytes ? NSNull() : request.encoding.rawValue as Any
        value["discovery_policy"] = request.discoveryPolicy.wireName
        if request.discoveryPolicy.includesExcluded {
            value["rule_files_enabled"] = false; value["rule_policy"] = NSNull()
        }
        value["scope"] = "progressively-discovered-whole-files"
        value["membership"] = "progressive-observation"; value["ordering"] = "provisional-discovery-order"
        value["revision"] = String(revision); value["progress_sequence"] = String(revision)
        value["catalogued_files"] = String(discovered); value["pending_catalogued_files"] = String(pending)
        value["files_examined"] = String(discovered - pending); value["files_unexamined"] = "0"
        value["discovery_more"] = !terminal || stopped
        value["discovery_complete"] = terminal && !stopped
        value["search_complete"] = terminal && !stopped; value["match_count_complete"] = terminal && !stopped
        value["terminal"] = terminal; value["selection_available"] = terminal; value["more"] = !terminal
        value["retained_selection_available"] = count > 0
        value["count_all_matches"] = request.countAllMatches
        value["retained_matching_files"] = count == 0 ? "0" : "1"
        value["stop_reason"] = stopped ? "user-stopped" as Any : NSNull()
        value["page_start_after"] = String(request.pageStartAfter); value["skipped_matches"] = "0"
        value["page_has_more_matches"] = false
        value.merge(StreamFixture.scope(request, catalogued: discovered - pending, eligible: discovered - pending),
            uniquingKeysWith: { _, next in next })
        if request.mode == .expression {
            value["expression_scope_files"] = String(discovered - pending); value["expression_excluded_files"] = "0"
        }
        var rows = value["hits"] as! [[String: Any]]
        for index in rows.indices { rows[index].removeValue(forKey: "node_ordinal"); rows[index]["file_id"] = "20001" }
        value["hits"] = rows
        return value
    }
    static func page(_ value: [String: Any], offset: Int = 0) -> [String: Any] {
        var page = StreamFixture.page(value, offset: offset); page["command"] = "page"; return page
    }
    static func progress(_ value: [String: Any]) -> [String: Any] {
        var page = Self.page(value); page["command"] = "advance"; return page
    }
    static func matchWindow(_ owner: UInt64, _ generation: UInt64,
        _ request: AtlasWorkspaceStreamRequest) -> [String: Any] {
        let window = StreamFixture.matchWindow(owner, generation, request,
            primaryNeedle: request.mode == .expression ? "old" : nil)
        var value = Self.report(owner, generation, request, count: 0)
        for key in ["retained_hits", "matches_seen", "matching_files", "retained_matching_files", "retained_witness_bytes",
            "page_start_after", "skipped_matches", "page_has_more_matches", "truncated", "search_complete",
            "match_count_complete", "stop_reason", "incomplete_files", "regex_transitions",
            "retained_context_bytes"] { value[key] = window[key] }
        var rows = window["hits"] as! [[String: Any]]
        for index in rows.indices { rows[index].removeValue(forKey: "node_ordinal"); rows[index]["file_id"] = "20001" }
        value["hits"] = rows; value["retained_selection_available"] = !rows.isEmpty
        return value
    }
}

/// Cursor fixture for the individually scheduled production model. The Rust
/// regression owns actual file reads; this fixture checks host sequencing and
/// exact revision/provenance validation, with one deliberately blocked batch.
private final class StreamIncrementalProbe: @unchecked Sendable {
    private let lock = NSLock()
    private var next: UInt64 = 900
    private var requests: [UInt64: AtlasWorkspaceStreamRequest] = [:]
    private var reports: [UInt64: [String: Any]] = [:]
    private var gate: ObservedReaderGate?
    private var pageGate: ObservedReaderGate?
    private var poisonRow: Int?
    private var keepsActivePrefix = false
    private var opens = 0, advances = 0, hits = 0, cancels = 0, stops = 0
    private var completedAdvances = 0
    private func locked<T>(_ work: () throws -> T) rethrows -> T {
        lock.lock(); defer { lock.unlock() }; return try work()
    }
    var openCount: Int { locked { opens } }
    var advanceCount: Int { locked { advances } }
    var completedAdvanceCount: Int { locked { completedAdvances } }
    var hitCount: Int { locked { hits } }
    var cancelCount: Int { locked { cancels } }
    var stopCount: Int { locked { stops } }
    func blockNextAdvance(_ gate: ObservedReaderGate) { locked { self.gate = gate } }
    func blockNextPage(_ gate: ObservedReaderGate) { locked { pageGate = gate } }
    func poisonNextAdvance(at row: Int = 0) { locked { poisonRow = row } }
    func keepActivePrefixOnStop() { locked { keepsActivePrefix = true } }
    private func retainActivePrefix(_ report: [String: Any], owner: UInt64, generation: UInt64,
        request: AtlasWorkspaceStreamRequest) -> [String: Any] {
        var value = report
        value["files_examined"] = String(UInt64(value["files_examined"] as! String)! + 1)
        value["files_unexamined"] = "0"; value["incomplete_files"] = "1"
        // Required/excluded expression terms need the rest of the file. The
        // active observation contributes coverage, but cannot publish matches.
        guard request.mode != .expression else { return value }
        var prefix = StreamFixture.report(owner, generation, request, count: 1,
            spellings: request.mode == .regex ? ["olds"] : nil)
        var row = (prefix["hits"] as! [[String: Any]])[0]
        let range = row["original_range"] as! [String: String]
        let width = UInt64(range["end"]!)! - UInt64(range["start"]!)!
        row["original_range"] = ObservedReaderFixture.range(0, width)
        row["file_id"] = "20002"; row.removeValue(forKey: "node_ordinal")
        row["path"] = StreamFixture.path(Array("src/active.txt".utf8))
        prefix["hits"] = [row]; prefix = StreamFixture.userStopped(prefix)
        row = (prefix["hits"] as! [[String: Any]])[0]
        var rows = value["hits"] as! [[String: Any]]
        row["index"] = String(rows.count); rows.append(row); value["hits"] = rows
        for key in ["retained_hits", "matches_seen", "matching_files", "retained_matching_files",
            "retained_witness_bytes", "retained_context_bytes"] {
            value[key] = String(UInt64(value[key] as! String)! + UInt64(prefix[key] as! String)!)
        }
        return value
    }
    var transport: AtlasWorkspaceStreamTransport {
        .init(create: { self.locked { self.next += 1; return self.next } },
            open: { _, _, _ in nil }, search: { _, _, _ in nil }, page: { _, _, _, _ in nil },
            hit: { _, _, _ in nil }, clear: { _ in nil },
            cancel: { _ in self.locked { self.cancels += 1 }; return true }, close: { _ in true }, retirementFailed: {},
            catalogSearch: .init(search: { _, _, _, _, _, _, _ in
                preconditionFailure("Incremental UI reentered the whole-query worker")
            }, page: { owner, generation, revision, offset, count in
                let gate = self.locked { let gate = self.pageGate; self.pageGate = nil; return gate }
                gate?.wait()
                return try self.locked {
                    let report = self.reports[owner]!
                    precondition(report["query_generation"] as? String == String(generation)
                        && report["revision"] as? String == String(revision) && count == 32)
                    return try StreamFixture.json(CatalogStreamFixture.page(report, offset: Int(offset)))
                }
            }, hit: { owner, generation, revision, index in
                try self.locked {
                    let report = self.reports[owner]!
                    precondition(report["query_generation"] as? String == String(generation)
                        && report["revision"] as? String == String(revision))
                    self.hits += 1
                    return try StreamFixture.json(StreamFixture.witness(report, index: Int(index)))
                }
            }, incremental: .init(open: { owner, _, generation, request in
                try self.locked {
                    precondition(self.requests[owner] == nil)
                    self.opens += 1; self.requests[owner] = request
                    var report = CatalogStreamFixture.report(owner, generation, request, revision: 1,
                        discovered: 0, terminal: false, count: 0)
                    for key in ["payload_bytes_read", "scanned_input_bytes", "read_calls", "peak_input_buffer_bytes"] {
                        report[key] = "0"
                    }
                    report = StreamFixture.withContext(report)
                    self.reports[owner] = report
                    var page = CatalogStreamFixture.page(report); page["command"] = "info"
                    return try StreamFixture.json(page)
                }
            }, advance: { owner, generation, revision, steps in
                precondition(!Thread.isMainThread && steps == 16)
                let gate = self.locked { let gate = self.gate; self.gate = nil; self.advances += 1; return gate }
                gate?.wait()
                return try self.locked {
                    precondition(self.reports[owner]?["revision"] as? String == String(revision))
                    let request = self.requests[owner]!
                    var report = CatalogStreamFixture.report(owner, generation, request, revision: revision + 1,
                        discovered: revision == 1 ? 20_002 : 25_001, pending: revision == 1 ? 1 : 0,
                        terminal: revision != 1)
                    if let row = self.poisonRow {
                        self.poisonRow = nil
                        var rows = report["hits"] as! [[String: Any]]
                        if row == 0 { rows[row]["source_revision"] = String(generation + 1) }
                        else {
                            let original = rows[row]["original_range"] as! [String: String]
                            rows[row]["original_range"] = ObservedReaderFixture.range(
                                UInt64(original["start"]!)! + 1, UInt64(original["end"]!)! + 1)
                        }
                        report["hits"] = rows
                    }
                    report = StreamFixture.withContext(report)
                    if self.keepsActivePrefix && revision == 1 {
                        report["catalogued_files"] = "20003"; report["eligible_files"] = "20002"
                        report["files_unexamined"] = "1"
                        report["payload_bytes_read"] = String(StreamFixture.length + 16_384)
                        report["scanned_input_bytes"] = String(StreamFixture.length + 16_384)
                        report["read_calls"] = "257"
                        if request.mode == .expression { report["expression_scope_files"] = "20002" }
                        if request.mode == .regex { report["regex_transitions"] = "328" }
                    }
                    self.reports[owner] = report
                    var page = CatalogStreamFixture.page(report); page["command"] = "advance"
                    self.completedAdvances += 1
                    return try StreamFixture.json(page)
                }
            }, stop: { owner, generation in
                try self.locked {
                    var report = self.reports[owner]!
                    precondition(report["query_generation"] as? String == String(generation))
                    self.stops += 1
                    if self.keepsActivePrefix {
                        report = self.retainActivePrefix(report, owner: owner, generation: generation,
                            request: self.requests[owner]!)
                    }
                    let revision = UInt64(report["revision"] as! String)! + 1
                    report["revision"] = String(revision); report["progress_sequence"] = String(revision)
                    report["terminal"] = true; report["selection_available"] = true; report["more"] = false
                    report["stop_reason"] = "user-stopped"
                    self.reports[owner] = report
                    var page = CatalogStreamFixture.page(report); page["command"] = "stop"
                    return try StreamFixture.json(page)
                }
            })), supportsExplicitEncoding: true)
    }
}

private final class StreamProbe: @unchecked Sendable {
    private let expressionPrimary: String?
    init(expressionPrimary: String? = nil) { self.expressionPrimary = expressionPrimary }
    private let lock = NSLock()
    private var nextOwner: UInt64 = 100
    private var generations: [UInt64: UInt64] = [:]
    private var reports: [UInt64: [String: Any]] = [:]
    private var searchGate: ObservedReaderGate?, hitGate: ObservedReaderGate?, pageGate: ObservedReaderGate?
    private var badSearch = false, badPage = false, badOpen = false, staleSearch = false
    private var matchWindows = false
    private var retainedContext = false
    private var searches = 0, hits = 0, pages = 0, active = 0, mostActive = 0, created = 0
    private var closed = Set<UInt64>(), released = Set<String>()
    private var closeAllowed = true, retirementFailures = 0
    private var progressGate: ObservedReaderGate?, badProgress = false, burstProgress = false
    private var stoppedRequests = 0, stoppedWithCancellation = false, cancelCalls = 0
    private func locked<T>(_ work: () throws -> T) rethrows -> T {
        lock.lock(); defer { lock.unlock() }; return try work()
    }
    var transport: AtlasWorkspaceStreamTransport {
        .init(create: { self.locked { self.nextOwner += 1; self.created += 1; return self.nextOwner } },
            open: { owner, _, _ in try self.open(owner) },
            search: { owner, request, _ in try self.search(owner, request) },
            page: { owner, generation, start, count in try self.page(owner, generation, start, count) },
            hit: { owner, generation, index in try self.hit(owner, generation, index) },
            clear: { owner in try self.clear(owner) }, cancel: { _ in self.locked { self.cancelCalls += 1 }; return true },
            close: { owner in self.locked { guard self.closeAllowed else { return false }; self.closed.insert(owner); return true } },
            retirementFailed: { self.locked { self.retirementFailures += 1 } })
    }
    var progressiveTransport: AtlasWorkspaceStreamTransport {
        let base = transport
        return .init(create: base.create,
            open: { owner, _, _ in try StreamFixture.json(StreamProgressFixture.catalog(owner)) },
            search: base.search, page: base.page, hit: base.hit, clear: base.clear,
            cancel: base.cancel, close: base.close, retirementFailed: base.retirementFailed,
            progressiveSearch: { owner, request, flag, stop, publish in
                try self.progressiveSearch(owner, request, flag, stop, publish)
            })
    }
    var catalogTransport: AtlasWorkspaceStreamTransport {
        let base = transport
        return .init(create: base.create,
            open: { _, _, _ in preconditionFailure("Progressive readiness must not discover a frozen atlas") },
            search: base.search, page: base.page, hit: base.hit, clear: base.clear,
            cancel: base.cancel, close: base.close, retirementFailed: base.retirementFailed,
            catalogSearch: .init(search: { owner, root, generation, request, flag, stop, publish in
                precondition(root == StreamFixture.root || root == "/selected-alias/")
                return try self.catalogSearch(owner, generation, request, flag, stop, publish)
            }, page: { owner, generation, revision, start, count in
                precondition(revision == 3)
                return try self.page(owner, generation, start, count)
            }, hit: { owner, generation, revision, index in
                precondition(revision == 3)
                return try self.hit(owner, generation, index)
            }), supportsDiscoveryPolicy: true, supportsExplicitEncoding: true)
    }
    func blockProgress(_ gate: ObservedReaderGate) { locked { progressGate = gate } }
    func poisonProgress() { locked { badProgress = true } }
    func burstNextProgress() { locked { burstProgress = true } }
    var stopCount: Int { locked { stoppedRequests } }
    var stopCanceledWork: Bool { locked { stoppedWithCancellation } }
    var cancelCount: Int { locked { cancelCalls } }
    func enableMatchWindows() { locked { matchWindows = true } }
    func enableRetainedContext() { locked { retainedContext = true } }
    private func retainContext(_ report: [String: Any]) -> [String: Any] {
        locked { retainedContext } ? StreamFixture.withContext(report, digest: String(repeating: "a", count: 64)) : report
    }
    func blockSearch(_ gate: ObservedReaderGate) { locked { searchGate = gate } }
    func blockHit(_ gate: ObservedReaderGate) { locked { hitGate = gate } }
    func blockPage(_ gate: ObservedReaderGate) { locked { pageGate = gate } }
    func failSearch() { locked { badSearch = true } }
    func failPage() { locked { badPage = true } }
    func failOpen() { locked { badOpen = true } }
    func repeatGeneration() { locked { staleSearch = true } }
    func allowClose(_ allow: Bool) { locked { closeAllowed = allow } }
    func releaseGrant(_ label: String) { locked { _ = released.insert(label) } }
    func hasReleased(_ label: String) -> Bool { locked { released.contains(label) } }
    var searchCount: Int { locked { searches } }
    var hitCount: Int { locked { hits } }
    var pageCount: Int { locked { pages } }
    var activeCount: Int { locked { active } }
    var maximumActive: Int { locked { mostActive } }
    var createCount: Int { locked { created } }
    var closedCount: Int { locked { closed.count } }
    var failureCount: Int { locked { retirementFailures } }
    private func enter() { locked { active += 1; mostActive = max(mostActive, active) } }
    private func leave() { locked { active -= 1 } }
    private func open(_ owner: UInt64) throws -> String {
        let fails = locked { let result = badOpen; badOpen = false; return result }
        if fails { throw AtlasWorkspaceStreamError.engine("OPEN_FAILED") }
        return try StreamFixture.json(StreamFixture.catalog(owner))
    }
    private func search(_ owner: UInt64, _ request: AtlasWorkspaceStreamRequest) throws -> String {
        enter(); defer { leave() }
        let (gate, fails, stale, generation, windows) = locked {
            let result = (searchGate, badSearch, staleSearch, (generations[owner] ?? 0) + 1, matchWindows)
            searchGate = nil; badSearch = false; staleSearch = false
            searches += 1; generations[owner] = result.3
            return result
        }
        gate?.wait()
        var report = windows
            ? StreamFixture.matchWindow(owner, stale ? generation - 1 : generation, request,
                primaryNeedle: request.mode == .expression ? expressionPrimary : nil)
            : StreamFixture.report(owner, stale ? generation - 1 : generation, request,
                count: request.countAllMatches ? 256 : 40,
                primaryNeedle: request.mode == .expression ? expressionPrimary : nil)
        if request.countAllMatches && !windows { report = StreamFixture.counted(report, matches: 2_000, matchingFiles: 1) }
        report = retainContext(report)
        locked { reports[owner] = report }
        if fails { report["scope"] = "visible-only" } // Backend already replaced before bad delivery.
        return try StreamFixture.json(StreamFixture.page(report))
    }
    private func progressiveSearch(_ owner: UInt64, _ request: AtlasWorkspaceStreamRequest,
        _ flag: AtlasSearchCancellation, _ stop: AtlasWorkspaceStreamStop,
        _ publish: @Sendable (String) -> Void) throws -> String {
        enter(); defer { leave() }
        let (gate, poisoned, burst, stale, generation) = locked {
            let result = (progressGate, badProgress, burstProgress, staleSearch, (generations[owner] ?? 0) + 1)
            progressGate = nil; badProgress = false; burstProgress = false; staleSearch = false
            searches += 1; generations[owner] = result.4
            return result
        }
        publish(try StreamFixture.json(StreamProgressFixture.progress(owner, generation, request,
            sequence: 1, count: 0, examined: 0, payload: 16_384,
            primaryNeedle: request.mode == .expression ? expressionPrimary : nil)))
        for sequence in UInt64(2)...UInt64(burst ? 128 : 2) {
            var progress = StreamProgressFixture.progress(owner, generation, request, sequence: sequence,
                count: request.countAllMatches ? 256 : 40,
                primaryNeedle: request.mode == .expression ? expressionPrimary : nil)
            if request.countAllMatches { progress = StreamFixture.counted(progress, matches: 1_000, matchingFiles: 1) }
            if poisoned { progress["scope"] = "visible-only" }
            publish(try StreamFixture.json(progress))
            if flag.isCanceled { throw AtlasWorkspaceStreamError.canceled }
        }
        gate?.wait()
        locked {
            if stop.isRequested { stoppedRequests += 1; stoppedWithCancellation = stoppedWithCancellation || flag.isCanceled }
        }
        guard !flag.isCanceled else { throw AtlasWorkspaceStreamError.canceled }
        var report = StreamProgressFixture.report(owner, stale ? generation - 1 : generation, request,
            stopped: stop.isRequested, count: request.countAllMatches ? 256 : 40,
            primaryNeedle: request.mode == .expression ? expressionPrimary : nil)
        if request.countAllMatches {
            report = StreamFixture.counted(report, matches: stop.isRequested ? 1_000 : 2_000,
                matchingFiles: stop.isRequested ? 1 : 2)
        }
        report = retainContext(report)
        locked { reports[owner] = report }
        return try StreamFixture.json(StreamFixture.page(report))
    }
    private func catalogSearch(_ owner: UInt64, _ generation: UInt64, _ request: AtlasWorkspaceStreamRequest,
        _ flag: AtlasSearchCancellation, _ stop: AtlasWorkspaceStreamStop,
        _ publish: @Sendable (String) -> Void) throws -> String {
        enter(); defer { leave() }
        let (gate, poisoned, windows) = locked {
            precondition(generations[owner] == nil, "A progressive query handle must never reopen")
            generations[owner] = generation; searches += 1
            let result = (progressGate, badProgress, matchWindows); progressGate = nil; badProgress = false
            return result
        }
        if windows {
            let value = retainContext(CatalogStreamFixture.matchWindow(owner, generation, request))
            locked { reports[owner] = value }
            return try StreamFixture.json(CatalogStreamFixture.page(value))
        }
        for (revision, discovered) in [(UInt64(1), UInt64(20_001)), (2, 25_001)] {
            var value = CatalogStreamFixture.report(owner, generation, request, revision: revision,
                discovered: discovered, pending: 1, terminal: false)
            if poisoned { value["pending_catalogued_files"] = String(discovered + 1) }
            value = retainContext(value)
            publish(try StreamFixture.json(CatalogStreamFixture.progress(value)))
            guard !flag.isCanceled else { throw AtlasWorkspaceStreamError.canceled }
        }
        gate?.wait()
        guard !flag.isCanceled else { throw AtlasWorkspaceStreamError.canceled }
        let value = retainContext(CatalogStreamFixture.report(owner, generation, request,
            pending: stop.isRequested ? 1 : 0, stopped: stop.isRequested))
        locked { reports[owner] = value }
        return try StreamFixture.json(CatalogStreamFixture.page(value))
    }
    private func page(_ owner: UInt64, _ generation: UInt64, _ start: UInt64, _ count: UInt64) throws -> String {
        enter(); defer { leave() }
        let (gate, fails, report) = locked {
            let result = (pageGate, badPage, reports[owner]!); pageGate = nil; badPage = false; pages += 1
            return result
        }
        gate?.wait(); precondition(count == 32 && report["query_generation"] as? String == String(generation))
        var value = StreamFixture.page(report, offset: Int(start))
        if fails { value["query_generation"] = String(generation + 1) }
        return try StreamFixture.json(value)
    }
    private func hit(_ owner: UInt64, _ generation: UInt64, _ index: UInt64) throws -> String {
        enter(); defer { leave() }
        let (gate, report) = locked { let result = (hitGate, reports[owner]!); hitGate = nil; hits += 1; return result }
        gate?.wait(); precondition(report["query_generation"] as? String == String(generation))
        return try StreamFixture.json(StreamFixture.witness(report, index: Int(index)))
    }
    private func clear(_ owner: UInt64) throws -> String {
        let generation = locked { generations[owner, default: 0] += 1; reports[owner] = nil; return generations[owner]! }
        var value = StreamFixture.common(owner, generation, "clear")
        value["retained_hits"] = "0"; value["retained_witness_bytes"] = "0"
        return try StreamFixture.json(value)
    }
}

/// A receiver fixture models only the Desk protocol. Source extraction and
/// actual live-file mutation are exercised by the Rust bridge regressions.
private final class StreamDeskFixture: @unchecked Sendable {
    let domain = UUID()
    let owner: UInt64 = 0x8000000000000021
    private let lock = NSLock()
    private var target: AtlasDeskStreamImport?
    private var context: AtlasRetainedSearchContext?
    private var revision: UInt64 = 0, attempt: UInt64 = 0
    private var passages: [[String: Any]] = []
    private var lost = false, refuse = false
    private var gate: ObservedReaderGate?
    private var mutations = 0, stateReads = 0
    var mutationCount: Int { locked { mutations } }
    var reconciliationCount: Int { locked { stateReads } }
    func snapshot() -> String { locked { state() } }
    func configure(_ target: AtlasDeskStreamImport, context: AtlasRetainedSearchContext) {
        locked { self.target = target; self.context = context }
    }
    func loseReply() { locked { lost = true } }
    func refuseNext() { locked { refuse = true } }
    func blockNextKeep(_ gate: ObservedReaderGate) { locked { self.gate = gate } }
    private func locked<T>(_ work: () -> T) -> T { lock.lock(); defer { lock.unlock() }; return work() }
    private func json(_ object: [String: Any]) -> String { try! StreamFixture.json(object) }
    private func header(_ command: String) -> [String: Any] {
        ["schema": "fcb.reading-desk/1", "status": "ok", "command": command, "owner": String(owner),
         "model_revision": String(revision), "last_attempt": String(attempt),
         "additional_source_bytes_read": "0", "native_presented": false]
    }
    private func observation() -> [String: Any] {
        let target = self.target!.observation
        return ["observation": "1", "origin_owner": String(target.originOwner), "origin_file": String(target.originFile),
            "origin_observation": String(target.originObservation), "path": "escaped retained source",
            "path_hex": target.pathHex, "encoding": target.encoding, "consistency": target.consistency,
            "extent_sha256": target.extentSHA256,
            "captured_range": ObservedReaderFixture.range(target.capturedRange.start, target.capturedRange.end),
            "observed_length": String(target.observedLength),
            "final_observed_length": target.finalObservedLength.map(String.init) as Any? ?? NSNull(),
            "capture_kind": "observed-extent", "whole_file_immutable": false, "source_reopened": false]
    }
    private func state() -> String {
        var out = header("state")
        out["panes"] = [[String: Any]](); out["bookmarks"] = [[String: Any]](); out["active_pane"] = NSNull()
        out["retained_sources"] = passages.isEmpty ? "0" : "1"
        out["retained_source_bytes"] = passages.isEmpty ? "0" : String(target!.observation.capturedRange.count)
        out["can_go_back"] = false; out["can_go_forward"] = false
        out["persistence"] = "explicit-checkpoint"; out["autosave"] = false
        out["observations"] = passages.isEmpty ? [] : [observation()]
        out["observed_passages"] = passages
        return json(out)
    }
    var transport: AtlasReadingDeskTransport {
        .init(create: { self.owner }, run: { handle, request in
            self.locked {
                precondition(handle == self.owner)
                switch request {
                case .start: return self.state()
                case .state: self.stateReads += 1; return self.state()
                default: return nil
                }
            }
        }, cancel: { _ in true }, close: { _ in true }, retirementFailed: { },
        observed: .init(domain: domain, keep: { _, _, _, _, _, _, _ in
            preconditionFailure("Stream excerpts must use their own registry")
        }, read: { handle, expected, id in
            self.locked {
                guard handle == self.owner, expected == self.revision, let target = self.target, let context = self.context,
                      let passage = self.passages.first(where: { $0["passage"] as? String == String(id) }) else { return nil }
                let selected = target.observation.selection, captured = target.observation.capturedRange
                let raw = Array(context.originalHex.utf8)
                let start = Int(selected.start - captured.start) * 2, end = Int(selected.end - captured.start) * 2
                var out = self.header("observed-passage")
                out["observation"] = self.observation(); out["passage"] = passage
                out["passage_kind"] = target.observation.kind.rawValue
                if target.observation.kind == .bytes {
                    out["text"] = NSNull(); out["contains_replacements"] = NSNull()
                    out["text_unavailable_reason"] = "original-bytes"
                } else {
                    out["text"] = context.displayText!; out["contains_replacements"] = false
                    out["text_unavailable_reason"] = NSNull()
                }
                out["original_hex"] = String(decoding: raw[start..<end], as: UTF8.self)
                out["capture_kind"] = "observed-extent"
                out["whole_file_immutable"] = false; out["source_reopened"] = false
                return self.json(out)
            }
        }, edit: { _, _, _, _, _, _, _ in nil }, forget: { _, _, _, _, _ in nil }),
        stream: .init(domain: domain, keep: { handle, expected, next, owner, family, generation, revision, index in
            self.keep(handle, expected, next, owner, family, generation, revision, index, kind: .text)
        }, keepBytes: { handle, expected, next, owner, family, generation, revision, index in
            self.keep(handle, expected, next, owner, family, generation, revision, index, kind: .bytes)
        }))
    }
    private func keep(_ handle: UInt64, _ expected: UInt64, _ next: UInt64, _ owner: UInt64,
        _ family: UInt64, _ generation: UInt64, _ revision: UInt64, _ index: UInt64,
        kind: AtlasDeskPassageKind) -> String? {
        precondition(!Thread.isMainThread)
        let gate = locked { let value = self.gate; self.gate = nil; return value }
        gate?.wait()
        return locked {
            guard handle == self.owner, expected == self.revision, next > self.attempt, let target else { return nil }
            precondition(owner == target.observation.originOwner && family == target.family
                && generation == target.generation && revision == target.revision && index == target.index
                && target.observation.kind == kind)
            attempt = next
            if refuse { refuse = false; return state() }
            let selected = target.observation.selection
            passages.append(["passage": String(passages.count + 1), "observation": "1", "update_sequence": "1",
                "label": "Kept excerpt", "body": "", "selection": ObservedReaderFixture.range(selected.start, selected.end),
                "passage_kind": kind.rawValue])
            self.revision = next; mutations += 1
            if lost { lost = false; return nil }
            return state()
        }
    }
}

private final class StreamGrant {
    let probe: StreamProbe
    let label: String
    init(_ probe: StreamProbe, _ label: String) { self.probe = probe; self.label = label }
    deinit { probe.releaseGrant(label) }
}

private final class StreamContextProbe: @unchecked Sendable {
    private let lock = NSLock()
    private var inputs: [UInt64: AtlasObservedReaderInput] = [:]
    private var next: UInt64 = 500, offsets: [UInt64] = []
    private var changed = false
    var requestedOffsets: [UInt64] { lock.lock(); defer { lock.unlock() }; return offsets }
    func change() { lock.lock(); changed = true; lock.unlock() }
    var transport: AtlasObservedReaderTransport {
        .init(create: { self.create() }, open: { owner, input, _ in try self.open(owner, input) },
            info: { _ in nil }, window: { owner, request, _ in try self.window(owner, request) },
            retained: { _, _ in nil }, copy: { _, _, _, _ in nil }, cancel: { _ in true }, close: { _ in true }, retirementFailed: {})
    }
    private func create() -> UInt64 { lock.lock(); defer { lock.unlock() }; next += 1; return next }
    private func open(_ owner: UInt64, _ input: AtlasObservedReaderInput) throws -> String {
        lock.lock(); inputs[owner] = input; lock.unlock()
        return try StreamFixture.json(ObservedReaderFixture.info(owner, input))
    }
    private func window(_ owner: UInt64, _ request: AtlasObservedReaderRequest) throws -> String {
        lock.lock(); let input = inputs[owner]!, changed = self.changed; offsets.append(request.offset); lock.unlock()
        let prefix = Int(StreamFixture.start - request.offset)
        let literal = changed ? "new" : "old"
        let text = String(repeating: "x", count: prefix) + literal + String(repeating: "y", count: Int(request.bytes) - prefix - 3)
        return try StreamFixture.json(ObservedReaderFixture.page(owner, input, 1, request,
            length: StreamFixture.length, text: text))
    }
}

@main private enum AtlasWorkspaceStreamTests {
    static func main() async throws {
        try wireTests()
        try scopeWireTests()
        try countedWireTests()
        try matchWindowWireTests()
        try lowercaseWireTests()
        try retainedContextWireTests()
        try occurrenceWireTests()
        try expressionWireTests()
        try expressionWindowWireTests()
        try progressWireTests()
        try catalogWireTests()
        try encodingWireTests()
        try regexWireTests()
        try regexProgressWireTests()
        try await regexModelTests()
        try stoppedPrefixWireTests()
        try await stoppedPrefixModelTests()
        try await encodingModelTests()
        try discoveryPolicyWireTests()
        try retainedCatalogScopeWireTests()
        try await retainedCatalogScopeModelTests()
        try await catalogModelTests()
        try pausedCatalogWireTests()
        try await pausedCatalogModelTests()
        try await discoveryPolicyModelTests()
        try await countedModelTests()
        try await lowercaseModelTests()
        try await occurrenceModelTests()
        try await expressionModelTests()
        try await expressionWindowModelTests()
        try await progressModelTests()
        try await modelTests()
        try await matchWindowModelTests()
        try await scopedModelTests()
        try await lifetimeTests()
        try streamExcerptWireTests()
        try await streamExcerptDeskTests()
        try await streamByteExcerptDeskTests()
        try rawByteWireTests()
        try rawCurrentObservationTests()
        try await rawByteModelTests()
        print("Workspace stream wire/model/context fixtures passed; no native presentation qualification claimed")
    }

    private static func stoppedPrefixWireTests() throws {
        let owner: UInt64 = 93, generation: UInt64 = 11
        for progressive in [false, true] {
            for mode in AtlasWorkspaceStreamMode.allCases {
                for encoding in [AtlasObservedReaderEncoding.utf8, .utf16le, .utf16be]
                    where mode != .hexBytes || encoding == .utf8 {
                    let query = mode == .regex ? "(?:\\0x|olds?)" : mode == .hexBytes ? "00ff00"
                        : mode == .expression ? "old required -forbidden" : "old"
                    let request = try AtlasWorkspaceStreamRequest(needle: query, countAllMatches: true, mode: mode,
                        encoding: progressive && mode != .hexBytes
                            ? AtlasWorkspaceStreamEncoding(rawValue: encoding.rawValue)! : .automatic)
                    let catalog: AtlasWorkspaceStreamCatalog
                    if progressive { catalog = try .ready(owner: owner, root: StreamFixture.root) }
                    else { catalog = try .decode(StreamFixture.json(StreamFixture.catalog(owner)), owner: owner) }
                    var value = StreamFixture.report(owner, generation, request, count: 2, encoding: encoding,
                        spellings: mode == .regex ? ["\u{0}x", "olds"] : nil,
                        primaryNeedle: mode == .expression ? "old" : nil)
                    if progressive {
                        let metadata = CatalogStreamFixture.report(owner, generation, request, discovered: 20_001, count: 2)
                        for (key, replacement) in metadata where !["hits", "retained_context_bytes", "retained_witness_bytes"].contains(key) {
                            value[key] = replacement
                        }
                        for key in ["source_manifest", "layout_revision", "last_attempt"] { value.removeValue(forKey: key) }
                        var rows = value["hits"] as! [[String: Any]]
                        for index in rows.indices { rows[index].removeValue(forKey: "node_ordinal"); rows[index]["file_id"] = "20001" }
                        value["hits"] = rows
                    }
                    value = StreamFixture.userStopped(value)
                    func decode(_ value: [String: Any]) throws -> AtlasWorkspaceStreamReport {
                        let page = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(progressive
                            ? CatalogStreamFixture.page(value) : StreamFixture.page(value)), catalog: catalog,
                            root: catalog.root, request: request, requireTerminal: true)
                        return try .init(summary: page.summary, hits: page.hits)
                    }
                    if mode == .expression {
                        rejects("stopped expression file cannot establish required/excluded terms") { _ = try decode(value) }
                        continue
                    }
                    let report = try decode(value), target = report.target(for: report.hits[0])
                    precondition(report.summary.stop == "user-stopped" && report.hits.count == 2
                        && !report.summary.complete && !report.summary.matchCountComplete
                        && report.hits.allSatisfy { $0.state == "user-stopped" && !$0.complete && $0.context?.complete == false })
                    let witness = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(StreamFixture.witness(value, index: 0)),
                        report: report, root: catalog.root, target: target)
                    precondition(witness.context?.containsWitness(witness.originalHex, at: target.hit.range) == true)
                    precondition(AtlasWorkspaceStreamWitness.fromExcerpt(target, summary: report.summary)?.originalHex == witness.originalHex)
                    let kept = AtlasDeskStreamImport(witness: witness, revision: report.summary.revision, kind: .bytes)
                    precondition(kept != nil && kept?.observation.kind == .bytes)
                    if mode == .regex {
                        precondition(witness.text == "\u{0}x")
                        let edge = StreamFixture.withContext(value, followingBytes: 0, digest: String(repeating: "a", count: 64))
                        let edgeReport = try decode(edge), edgeTarget = edgeReport.target(for: edgeReport.hits[0])
                        let edgeWitness = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(StreamFixture.witness(edge, index: 0)),
                            report: edgeReport, root: catalog.root, target: edgeTarget)
                        precondition(edgeWitness.text == witness.text && edgeWitness.originalHex == witness.originalHex
                            && edgeWitness.context?.displayText == nil
                            && AtlasWorkspaceStreamWitness.fromExcerpt(edgeTarget, summary: edgeReport.summary) == nil
                            && AtlasDeskStreamImport(witness: edgeWitness, revision: edgeReport.summary.revision, kind: .bytes) != nil)
                    }
                    for reason in [NSNull() as Any, "byte-limit" as Any] {
                        var forged = value; forged["stop_reason"] = reason
                        if reason is String { forged["payload_bytes_read"] = String(request.maximumScanBytes) }
                        rejects("stopped file without the matching global stop") { _ = try decode(forged) }
                    }
                    var complete = value
                    complete["incomplete_files"] = "0"
                    rejects("stopped file omitted from incomplete accounting") { _ = try decode(complete) }
                    var eof = value, rows = value["hits"] as! [[String: Any]]
                    rows[0]["file_complete"] = true; eof["hits"] = rows
                    rejects("soft stop fabricated EOF") { _ = try decode(eof) }
                }
            }
        }
    }

    @MainActor private static func stoppedPrefixModelTests() async throws {
        for mode in AtlasWorkspaceStreamMode.allCases {
            let probe = StreamIncrementalProbe(), gate = ObservedReaderGate()
            let deskFixture = StreamDeskFixture()
            probe.keepActivePrefixOnStop(); probe.blockNextAdvance(gate)
            let query = mode == .regex ? "olds?" : mode == .hexBytes ? "00ff00"
                : mode == .expression ? "old required -forbidden" : "old"
            var transport = probe.transport; transport.domain = deskFixture.domain
            let model = AtlasWorkspaceStreamModel(transport: transport, query: query, mode: mode)
            if mode != .hexBytes { model.encoding = .utf16le }
            model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 98, access: nil)); model.search()
            try await wait("active file entered before soft stop") { gate.entered }
            model.pause(); gate.release()
            try await wait("active file paused with prior finalized rows") { !model.busy && model.canContinue }
            let paused = model.report!
            precondition(paused.hits.count == 40 && paused.summary.unexaminedFiles == 1
                && paused.summary.incompleteFiles == 0 && probe.stopCount == 0)
            model.stopAndKeep()
            try await wait("active prefix retained at soft stop") { !model.busy && model.reportAuthorized }
            let stopped = model.report!
            precondition(stopped.summary.identity == paused.summary.identity && stopped.summary.revision == 3
                && stopped.summary.stop == "user-stopped" && stopped.summary.incompleteFiles == 1
                && stopped.summary.unexaminedFiles == 0 && !stopped.summary.complete && !stopped.summary.matchCountComplete
                && stopped.summary.payloadBytes == paused.summary.payloadBytes && stopped.summary.readCalls == paused.summary.readCalls
                && Array(stopped.hits.prefix(40)) == paused.hits && probe.openCount == 1
                && probe.advanceCount == 1 && probe.stopCount == 1 && probe.cancelCount == 0 && !model.canContinue)
            if mode == .expression {
                precondition(stopped.hits.count == 40 && stopped.hits.allSatisfy { $0.complete })
            } else {
                precondition(stopped.hits.count == 41 && stopped.summary.matchingFiles == 2)
                let target = stopped.target(for: stopped.hits[40])
                precondition(target.hit.state == "user-stopped" && !target.hit.complete && target.hit.context?.complete == false)
                model.select(target)
                try await wait("stopped active witness remains selectable") { !model.busy && model.witnessForRetention?.target == target }
                let witness = model.witnessForRetention!
                precondition(model.displayedWitness?.originalHex == witness.originalHex
                    && witness.context?.containsWitness(witness.originalHex, at: target.hit.range) == true)
                let kept = AtlasDeskStreamImport(witness: witness, revision: stopped.summary.revision, kind: .bytes)!
                precondition(kept.observation.kind == .bytes)
                let owner = try await model.withRetainedWitness(target: target, revision: stopped.summary.revision) { $0 }
                precondition(owner == stopped.summary.identity.owner && probe.advanceCount == 1 && probe.stopCount == 1)
                deskFixture.configure(kept, context: witness.context!)
                let desk = AtlasReadingDeskModel(transport: deskFixture.transport)
                let hits = probe.hitCount
                precondition(desk.canKeepStreamExcerpt(reader: model, kind: .bytes)
                    && desk.keepStreamExcerpt(reader: model, kind: .bytes) != nil)
                try await wait("stopped active excerpt kept in Reading Desk") { !desk.busy && desk.state?.observedPassages.count == 1 }
                let saved = desk.keptStreamExcerpt(kept, excluding: [])!
                let excerpt = try await desk.readObservedPassage(saved)
                precondition(excerpt.originalHex == witness.context?.originalHex && probe.hitCount == hits
                    && probe.advanceCount == 1 && probe.stopCount == 1 && probe.cancelCount == 0)
                desk.close()
            }
            model.close()
        }
    }

    private static func regexWireTests() throws {
        let owner: UInt64 = 0xfedcba9876543210, generation: UInt64 = 0x8000000100000007
        let pattern = "(?:é|😀|\\0x|word)"
        let zero = try AtlasWorkspaceStreamRequest(needle: pattern, caseSensitive: false, mode: .regex, maximumRegexWork: 0)
        let bounded = try AtlasWorkspaceStreamRequest(needle: pattern, mode: .regex)
        precondition(zero.caseSensitive && zero.maximumRegexWork == 0 && zero != bounded)
        rejects("Regex work above the engine allowance") {
            _ = try AtlasWorkspaceStreamRequest(needle: pattern, mode: .regex,
                maximumRegexWork: AtlasWorkspaceStreamLimits.maximumRegexWork + 1)
        }
        for encoding in [AtlasObservedReaderEncoding.utf8, .utf16le, .utf16be] {
            for progressive in [false, true] {
                let request = try AtlasWorkspaceStreamRequest(needle: pattern, mode: .regex)
                let catalog: AtlasWorkspaceStreamCatalog
                if progressive { catalog = try .ready(owner: owner, root: StreamFixture.root) }
                else { catalog = try .decode(StreamFixture.json(StreamFixture.catalog(owner)), owner: owner) }
                let spellings = ["é", "😀", "\u{0}x", "word"]
                var value = StreamFixture.report(owner, generation, request, count: spellings.count,
                    encoding: encoding, spellings: spellings)
                if progressive {
                    let metadata = CatalogStreamFixture.report(owner, generation, request, count: spellings.count)
                    for (key, replacement) in metadata where !["hits", "retained_context_bytes", "retained_witness_bytes"].contains(key) {
                        value[key] = replacement
                    }
                    value.removeValue(forKey: "source_manifest"); value.removeValue(forKey: "layout_revision")
                    value.removeValue(forKey: "last_attempt")
                    var rows = value["hits"] as! [[String: Any]]
                    for index in rows.indices { rows[index].removeValue(forKey: "node_ordinal"); rows[index]["file_id"] = "20001" }
                    value["hits"] = rows
                }
                func decode(_ object: [String: Any]) throws -> AtlasWorkspaceStreamReport {
                    let page = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(progressive
                        ? CatalogStreamFixture.page(object) : StreamFixture.page(object)), catalog: catalog,
                        root: catalog.root, request: request, requireTerminal: true)
                    return try .init(summary: page.summary, hits: page.hits)
                }
                let report = try decode(value)
                let expectedBytes = spellings.reduce(0) { $0 + AtlasObservedReaderSearchRequest.originalBytes($1, encoding: encoding).count }
                precondition(report.summary.witnessBytes == UInt64(expectedBytes)
                    && report.summary.regex?.pattern == pattern && report.summary.regex?.transitions == 32)
                for index in spellings.indices {
                    let target = report.target(for: report.hits[index]), wire = StreamFixture.witness(value, index: index)
                    let witness = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(wire), report: report,
                        root: catalog.root, target: target)
                    precondition(witness.text == spellings[index] && witness.target.hit.encoding == encoding
                        && witness.context?.containsWitness(witness.originalHex, at: target.hit.range) == true)
                    let excerpt = AtlasWorkspaceStreamWitness.fromExcerpt(target, summary: report.summary)
                    precondition(excerpt?.text == witness.text && excerpt?.originalHex == witness.originalHex)
                    for replacement in [true as Any, NSNull()] {
                        var bad = wire; bad["regex_revalidated"] = replacement
                        rejects("fresh Regex claim or absent witness policy") {
                            _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(bad), report: report,
                                root: catalog.root, target: target)
                        }
                    }
                }
                for key in ["regex_pattern", "regex_syntax", "match_semantics", "anchor_scope", "max_regex_work", "regex_transitions"] {
                    var bad = value; bad.removeValue(forKey: key)
                    rejects("missing Regex identity \(key)") { _ = try decode(bad) }
                }
                for (key, replacement) in [("regex_pattern", "different" as Any), ("regex_syntax", "unknown" as Any),
                    ("match_semantics", "first-alternative" as Any), ("anchor_scope", "viewport" as Any),
                    ("regex_transitions", "0" as Any), ("max_regex_work", "0" as Any),
                    ("regex_transitions", String(request.maximumRegexWork + 1) as Any),
                    ("capture_kind", "literal-witnesses-with-context" as Any), ("case_sensitive", false as Any)] {
                    var bad = value; bad[key] = replacement
                    rejects("substituted Regex proof \(key)") { _ = try decode(bad) }
                }
                var overlap = value, rows = value["hits"] as! [[String: Any]]
                rows[1] = rows[0]; rows[1]["index"] = "1"; rows[1]["occurrence_id"] = "2"
                overlap["hits"] = rows
                rejects("overlapping Regex match order") { _ = try decode(overlap) }
                var omittedContext = value
                rows = value["hits"] as! [[String: Any]]; rows[0].removeValue(forKey: "context")
                omittedContext["hits"] = rows
                rejects("Regex match without captured context") { _ = try decode(omittedContext) }

                // Malformed later input does not erase matches proved earlier
                // in the same stream. Admit their original bytes/context while
                // keeping the file and total count explicitly incomplete.
                var partial = value
                partial["search_complete"] = false; partial["match_count_complete"] = false
                partial["incomplete_files"] = "1"; partial["unsupported_files"] = "1"
                rows = value["hits"] as! [[String: Any]]
                for index in rows.indices { rows[index]["file_state"] = "unsupported-text"; rows[index]["file_complete"] = false }
                partial["hits"] = rows
                let prefix = try decode(partial)
                precondition(prefix.hits.count == spellings.count && prefix.summary.unsupportedFiles == 1
                    && !prefix.summary.complete && !prefix.summary.matchCountComplete
                    && prefix.hits.allSatisfy { !$0.complete })
                let prefixTarget = prefix.target(for: prefix.hits[2])
                let prefixWitness = try AtlasWorkspaceStreamWitness.decode(
                    StreamFixture.json(StreamFixture.witness(partial, index: 2)), report: prefix,
                    root: catalog.root, target: prefixTarget)
                precondition(prefixWitness.text == "\u{0}x"
                    && prefixWitness.context?.containsWitness(prefixWitness.originalHex, at: prefixTarget.hit.range) == true)
                var falseComplete = partial
                falseComplete["unsupported_files"] = "0"; falseComplete["incomplete_files"] = "0"
                falseComplete["search_complete"] = true; falseComplete["match_count_complete"] = true
                rejects("unsupported Regex prefix reported as complete input") { _ = try decode(falseComplete) }

                // The aggregate work stop has an exact exhausted allowance;
                // a retained prefix must not hide an inconsistent cutoff.
                partial["unsupported_files"] = "0"; partial["stop_reason"] = "regex-work-limit"
                partial["regex_transitions"] = String(request.maximumRegexWork)
                for index in rows.indices { rows[index]["file_state"] = "work-limit" }
                partial["hits"] = rows
                let exhausted = try decode(partial)
                precondition(exhausted.summary.regex?.transitions == request.maximumRegexWork && !exhausted.summary.complete)
                partial["regex_transitions"] = String(request.maximumRegexWork - 1)
                rejects("work cutoff before admitted allowance was exhausted") { _ = try decode(partial) }
            }
        }
        // The engine's maximum finite width is independent of the pattern's
        // byte count. A short pattern may prove a 1020-byte UTF-8 spelling.
        let request = try AtlasWorkspaceStreamRequest(needle: "😀{255}", mode: .regex)
        let catalog = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(StreamFixture.catalog(owner)), owner: owner)
        let value = StreamFixture.report(owner, generation, request, count: 1,
            spellings: [String(repeating: "😀", count: 255)])
        let page = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(value)),
            catalog: catalog, root: catalog.root, request: request)
        let report = try AtlasWorkspaceStreamReport(summary: page.summary, hits: page.hits)
        let witness = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(StreamFixture.witness(value, index: 0)),
            report: report, root: catalog.root, target: report.target(for: report.hits[0]))
        precondition(witness.text.unicodeScalars.count == 255 && report.summary.witnessBytes == 1020)
        let oversized = StreamFixture.report(owner, generation, request, count: 1,
            spellings: [String(repeating: "😀", count: 256)])
        rejects("Regex witness outside the admitted maximum width") {
            _ = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(oversized)),
                catalog: catalog, root: catalog.root, request: request)
        }
    }

    private static func regexProgressWireTests() throws {
        let owner: UInt64 = 91, generation: UInt64 = 7
        let request = try AtlasWorkspaceStreamRequest(needle: "olds?", countAllMatches: true,
            mode: .regex, maximumRegexWork: 640)
        let catalog = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(StreamProgressFixture.catalog(owner)), owner: owner)
        let firstWire = StreamProgressFixture.progress(owner, generation, request, sequence: 1, count: 2)
        let first = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(firstWire), catalog: catalog, request: request)
        var nextWire = StreamProgressFixture.progress(owner, generation, request, sequence: 2, count: 2)
        nextWire["regex_transitions"] = "640"
        let next = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(nextWire), catalog: catalog,
            request: request, previous: first)
        precondition(next.summary.regex?.transitions == 640 && !next.summary.matchCountComplete)
        var regressed = nextWire; regressed["regex_transitions"] = "15"
        rejects("cumulative Regex work regressed") {
            _ = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(regressed), catalog: catalog,
                request: request, previous: first)
        }
        var limited = StreamProgressFixture.report(owner, generation, request, stopped: true, count: 2)
        limited["stop_reason"] = "regex-work-limit"; limited["regex_transitions"] = "640"
        limited["incomplete_files"] = "1"; limited["files_examined"] = "2"; limited["files_unexamined"] = "0"
        let page = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(limited)),
            catalog: catalog, root: catalog.root, request: request, requireTerminal: true)
        try next.validateTerminal(page)
        let report = try AtlasWorkspaceStreamReport(summary: page.summary, hits: page.hits)
        precondition(report.summary.stop == "regex-work-limit" && !report.summary.complete
            && !report.summary.matchCountComplete && report.summary.coverage.contains("confirmed prefix matches"))
        _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(StreamFixture.witness(limited, index: 1)),
            report: report, root: catalog.root, target: report.target(for: report.hits[1]))
        var partialFile = limited, rows = limited["hits"] as! [[String: Any]]
        for index in rows.indices { rows[index]["file_state"] = "work-limit"; rows[index]["file_complete"] = false }
        partialFile["hits"] = rows
        let partialPage = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(partialFile)),
            catalog: catalog, root: catalog.root, request: request, requireTerminal: true)
        let partialReport = try AtlasWorkspaceStreamReport(summary: partialPage.summary, hits: partialPage.hits)
        _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(StreamFixture.witness(partialFile, index: 1)),
            report: partialReport, root: catalog.root, target: partialReport.target(for: partialReport.hits[1]))

        let zeroRequest = try AtlasWorkspaceStreamRequest(needle: "old", mode: .regex, maximumRegexWork: 0)
        let oneFile = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(StreamFixture.catalog(owner)), owner: owner)
        var empty = StreamFixture.report(owner, generation, zeroRequest, count: 0)
        empty["search_complete"] = false; empty["match_count_complete"] = false
        empty["stop_reason"] = "regex-work-limit"; empty["incomplete_files"] = "1"
        for key in ["payload_bytes_read", "scanned_input_bytes", "read_calls", "peak_input_buffer_bytes"] { empty[key] = "0" }
        let zeroPage = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(empty)),
            catalog: oneFile, root: oneFile.root, request: zeroRequest)
        precondition(zeroPage.hits.isEmpty && zeroPage.summary.regex?.transitions == 0 && !zeroPage.summary.complete)
        let forged = StreamFixture.report(owner, generation, zeroRequest, count: 1)
        rejects("match reported without any Regex work") {
            _ = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(forged)),
                catalog: oneFile, root: oneFile.root, request: zeroRequest)
        }
    }

    @MainActor private static func regexModelTests() async throws {
        let probe = StreamProbe(); probe.enableMatchWindows()
        let model = AtlasWorkspaceStreamModel(transport: probe.catalogTransport, query: "olds?",
            countAllMatches: true, mode: .regex)
        model.encoding = .utf16be; model.regexWork = 256 * 1024 * 1024
        model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 91, access: nil))
        model.search(); try await wait("Regex first inventory") { !model.busy && model.reportAuthorized }
        let first = model.report!, oldTarget = first.target(for: first.hits[1])
        model.select(oldTarget); try await wait("variable Regex witness") { !model.busy && model.witness != nil }
        precondition(model.witness?.text == "olds" && model.witness?.originalHex == "006f006c00640073"
            && first.summary.matchesSeen == 600 && first.summary.request.maximumRegexWork == 256 * 1024 * 1024)
        model.scanLater(); try await wait("Regex later inventory") { !model.busy && model.reportAuthorized }
        let later = model.report!
        precondition(later.summary.request.pageStartAfter == 256 && later.summary.request.encoding == .utf16be
            && later.summary.request.maximumRegexWork == first.summary.request.maximumRegexWork
            && later.summary.identity != first.summary.identity && !later.admits(oldTarget))
        let target = later.target(for: later.hits[0])
        model.select(target); try await wait("later Regex exact witness") { !model.busy && model.witness != nil }
        let retained = model.witness!
        model.regexWork = AtlasWorkspaceStreamLimits.regexWork
        precondition(model.report?.summary.identity == later.summary.identity && model.witness?.target == retained.target
            && model.witness?.originalHex == retained.originalHex
            && !model.reportAuthorized && !model.canReadCurrentContext && !model.canScanLater)
        model.queryText = "old+"; probe.failPage(); model.search()
        try await wait("rejected Regex replacement") { !model.busy }
        precondition(model.report?.summary.identity == later.summary.identity && model.witness?.target == retained.target
            && model.witness?.originalHex == retained.originalHex && !model.canSelect)
        model.close(); try await wait("Regex owners retired") { probe.closedCount == probe.createCount }

        // An edit during an entered batch revokes its authority. Its delayed
        // response cannot replace the earlier paused, read-only evidence.
        for edit in 0..<3 {
            let cursor = StreamIncrementalProbe(), firstGate = ObservedReaderGate()
            cursor.blockNextAdvance(firstGate)
            let model = AtlasWorkspaceStreamModel(transport: cursor.transport, query: "olds?", mode: .regex)
            model.encoding = .utf16le
            model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 92, access: nil))
            model.search(); try await wait("Regex batch entered") { firstGate.entered }
            model.pause(); firstGate.release()
            try await wait("Regex batch paused") { !model.busy && model.canContinue }
            let accepted = model.report!, held = ObservedReaderGate()
            cursor.blockNextAdvance(held); model.resume()
            try await wait("Regex continuation entered") { held.entered }
            if edit == 0 { model.regexWork = AtlasWorkspaceStreamLimits.maximumRegexWork }
            else if edit == 1 { model.encoding = .utf16be }
            else { model.mode = .text }
            held.release(); try await wait("edited Regex batch drained") { cursor.completedAdvanceCount == 2 }
            await Task.yield()
            precondition(model.report?.summary.identity == accepted.summary.identity
                && model.report?.summary.revision == accepted.summary.revision && !model.reportAuthorized
                && !model.canContinue && cursor.openCount == 1 && cursor.cancelCount == 1)
            model.close()
        }

        // A current observation proves only the matched original bytes. Changed
        // neighbors must not turn this into a fresh anchor/boundary assertion.
        for encoding in [AtlasObservedReaderEncoding.utf8, .utf16le, .utf16be] {
            let input = try AtlasObservedReaderInput(root: StreamFixture.root, relativePath: Array("current.txt".utf8))
            let unit: UInt64 = encoding == .utf8 ? 1 : 2
            let original = AtlasObservedReaderSearchRequest.originalBytes("old", encoding: encoding)
            let external = try AtlasObservedReaderExternalMatch(input: input, range: .init(start: unit, end: 4 * unit),
                encoding: encoding, text: "old", originalHex: ObservedReaderFixture.hex(original), regexWitness: true)
            let request = try external.request()
            func context(_ text: String) throws -> AtlasObservedReaderPage {
                let bytes = AtlasObservedReaderSearchRequest.originalBytes(text, encoding: encoding)
                let value = ObservedReaderFixture.page(52, input, 1, request, length: UInt64(bytes.count),
                    text: text, originalHex: ObservedReaderFixture.hex(bytes))
                return try .decode(ObservedReaderFixture.encode(value), handle: 52, input: input, request: request)
            }
            let unchanged = try context("xoldy"), changed = try context("xnewy")
            precondition(external.verify(context: unchanged) == .regexMatchVerified(selection: NSRange(location: 1, length: 3)))
            precondition(external.verify(context: changed) == .changed)
        }
    }

    private static func rawByteWireTests() throws {
        let owner: UInt64 = 0xfedcba9876543210, generation: UInt64 = 0x8000000100000007
        let canonical = try AtlasWorkspaceStreamRequest(needle: " 00\tFF\n80\r41 ", caseSensitive: false, mode: .hexBytes)
        let compact = try AtlasWorkspaceStreamRequest(needle: "00ff8041", mode: .hexBytes)
        precondition(canonical.rawNeedle == [0, 255, 128, 65] && canonical.needle == "00ff8041" && canonical.caseSensitive)
        precondition(canonical == compact)
        for invalid in ["", " ", "0", "0 0", "0x00", "ff:g0", "gg", "00\u{0}ff", "00\u{00a0}ff",
            String(repeating: "00", count: 1025), String(repeating: " ", count: 4097)] {
            rejects("raw hex draft") { _ = try AtlasWorkspaceStreamRequest(needle: invalid, mode: .hexBytes) }
        }
        let maximum = try AtlasWorkspaceStreamRequest(needle: String(repeating: "FF ", count: 1024), mode: .hexBytes)
        precondition(maximum.rawNeedle?.count == 1024)
        // These independent byte vectors include NUL, BOM-only source,
        // invalid UTF-8 and unaligned UTF-16 units. No decoder is inferred.
        let vectors: [[UInt8]] = [[0, 255, 0], [0xef, 0xbb, 0xbf], [0xff, 0xfe], [0x80], [0, 0xd8], [0xde, 0xad, 0xbe, 0xef]]
        for bytes in vectors {
            for progressive in [false, true] {
                let request = try AtlasWorkspaceStreamRequest(needle: ObservedReaderFixture.hex(bytes),
                    maximumMatches: 1, mode: .hexBytes)
                let catalog: AtlasWorkspaceStreamCatalog
                if progressive { catalog = try .ready(owner: owner, root: StreamFixture.root) }
                else { catalog = try .decode(StreamFixture.json(StreamFixture.catalog(owner)), owner: owner) }
                var value = progressive ? CatalogStreamFixture.report(owner, generation, request, count: 1)
                    : StreamFixture.report(owner, generation, request, count: 1)
                var rows = value["hits"] as! [[String: Any]]
                rows[0]["original_range"] = ObservedReaderFixture.range(0, UInt64(bytes.count))
                rows[0]["observed_length"] = String(bytes.count); rows[0]["final_observed_length"] = String(bytes.count)
                value["hits"] = rows
                value = StreamFixture.rawContext(value)
                let wire = progressive ? CatalogStreamFixture.page(value) : StreamFixture.page(value)
                let page = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(wire), catalog: catalog,
                    root: catalog.root, request: request, requireTerminal: true)
                let report = try AtlasWorkspaceStreamReport(summary: page.summary, hits: page.hits)
                let target = report.target(for: report.hits[0])
                let witnessWire = StreamFixture.witness(value, index: 0)
                let witness = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(witnessWire),
                    report: report, root: catalog.root, target: target)
                precondition(witness.isRaw && witness.text.isEmpty && witness.originalHex == ObservedReaderFixture.hex(bytes))
                precondition(witness.target.hit.encoding == nil && witness.context?.displayText == nil)
                precondition(witness.context?.originalHex == witness.originalHex && witness.context?.complete == true)
                precondition(AtlasWorkspaceStreamWitness.fromExcerpt(target, summary: report.summary)?.originalHex == witness.originalHex)
                precondition(AtlasDeskStreamImport(witness: witness, revision: report.summary.revision) == nil)
                let retainedBytes = AtlasDeskStreamImport(witness: witness, revision: report.summary.revision, kind: .bytes)!
                precondition(retainedBytes.observation.encoding == "unselected"
                    && retainedBytes.observation.kind == .bytes
                    && retainedBytes.observation.selection.start == 0
                    && retainedBytes.observation.selection.count == UInt64(bytes.count))
                for key in ["needle", "needle_hex", "needle_bytes", "case_sensitive", "count_all_matches",
                    "match_count_complete", "retained_matching_files", "page_start_after", "skipped_matches",
                    "page_has_more_matches", "search_scope", "scope_path_hex"] {
                    var bad = wire; bad.removeValue(forKey: key)
                    rejects("missing raw proof \(key)") {
                        _ = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(bad), catalog: catalog,
                            root: catalog.root, request: request, requireTerminal: true)
                    }
                }
                for (key, replacement) in [("needle", "bytes" as Any), ("needle_hex", "00" as Any),
                    ("needle_bytes", "01" as Any), ("case_sensitive", false as Any),
                    ("mode", "exact-decoded-literal" as Any), ("capture_kind", "literal-witnesses-only" as Any)] {
                    var bad = wire; bad[key] = replacement
                    rejects("substituted raw proof \(key)") {
                        _ = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(bad), catalog: catalog,
                            root: catalog.root, request: request, requireTerminal: true)
                    }
                }
                for defect in ["text", "encoding", "witness", "context", "decoded-context", "digest"] {
                    var bad = witnessWire, row = bad["hit"] as! [String: Any]
                    var context = row["context"] as! [String: Any]
                    switch defect {
                    case "text": row["text"] = "invented spelling"
                    case "encoding": row["encoding"] = "utf8"
                    case "witness": row["original_hex"] = String(repeating: "01", count: bytes.count)
                    case "context": context["original_hex"] = String(repeating: "01", count: bytes.count)
                    case "decoded-context": context["text"] = "invented spelling"
                    default: context.removeValue(forKey: "extent_sha256")
                    }
                    row["context"] = context; bad["hit"] = row
                    rejects("raw \(defect) mismatch") {
                        _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(bad), report: report,
                            root: catalog.root, target: target)
                    }
                }
            }
        }
        // An odd offset and a bounded partial suffix remain valid byte evidence.
        let request = try AtlasWorkspaceStreamRequest(needle: "00ff", maximumMatches: 2,
            countAllMatches: true, mode: .hexBytes, pageStartAfter: 257)
        let catalog = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(StreamFixture.catalog(owner)), owner: owner)
        var value = StreamFixture.matchWindow(owner, generation, request, total: 600)
        var rows = value["hits"] as! [[String: Any]]
        for index in rows.indices {
            rows[index]["original_range"] = ObservedReaderFixture.range(UInt64(16383 + index * 2), UInt64(16385 + index * 2))
        }
        value["hits"] = rows; value = StreamFixture.rawContext(value, followingBytes: 0)
        let page = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(value)),
            catalog: catalog, root: catalog.root, request: request)
        precondition(page.summary.matchesSeen == 600 && page.summary.skippedMatches == 257 && page.summary.nextStartAfter == 259)
        precondition(page.hits[0].range.start == 16383 && page.hits[0].context?.complete == false)
        let beyond = try AtlasWorkspaceStreamRequest(needle: "00", maximumMatches: 2, mode: .hexBytes,
            pageStartAfter: 9_007_199_254_740_993)
        let empty = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(
            StreamFixture.matchWindow(owner, generation, beyond, total: 5))), catalog: catalog, root: catalog.root, request: beyond)
        precondition(empty.hits.isEmpty && empty.summary.skippedMatches == 5 && empty.summary.complete)
    }

    private static func rawCurrentObservationTests() throws {
        let input = try AtlasObservedReaderInput(root: StreamFixture.root, relativePath: Array("binary.bin".utf8))
        let range = try AtlasObservedByteRange(start: 1, end: 3)
        let witness = try AtlasObservedReaderExternalMatch(input: input, range: range, originalHex: "00ff")
        let request = try witness.request()
        var source = ObservedReaderFixture.page(51, input, 1, request, length: 4,
            text: "A\u{0}�B", originalHex: "4100ff42")
        source["has_replacements"] = true
        func page(_ value: [String: Any]) throws -> AtlasObservedReaderPage {
            try .decode(ObservedReaderFixture.encode(value), handle: 51, input: input, request: request)
        }
        let unchanged = try page(source)
        precondition(witness.verify(context: unchanged) == .verified(selection: nil))
        source["original_hex"] = "4100fe42"
        let changed = try page(source)
        precondition(witness.verify(context: changed) == .changed)
        let bom = try AtlasObservedReaderExternalMatch(input: input,
            range: .init(start: 0, end: 3), originalHex: "efbbbf")
        var empty = ObservedReaderFixture.page(51, input, 2, request, length: 3, text: "", originalHex: "")
        empty["visible_range"] = ObservedReaderFixture.range(3, 3)
        empty["boundaries_adjusted"] = true; empty["first_physical_line"] = NSNull()
        let unavailable = try page(empty)
        precondition(bom.verify(context: unavailable) == .unavailable)
        rejects("raw current range beyond witness limit") {
            _ = try AtlasObservedReaderExternalMatch(input: input, range: .init(start: 0, end: 1025),
                originalHex: String(repeating: "00", count: 1025))
        }
    }

    @MainActor private static func rawByteModelTests() async throws {
        let probe = StreamProbe(); probe.enableMatchWindows()
        let model = AtlasWorkspaceStreamModel(transport: probe.transport, query: "00 FF 00", mode: .hexBytes)
        model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 80, access: nil))
        try await wait("raw catalog ready") { model.canSearch }
        model.search()
        try await wait("raw first window") { !model.busy && model.report?.hits.count == 256 }
        let first = model.report!, target = first.target(for: first.hits[0])
        precondition(first.summary.request.needle == "00ff00" && model.canScanLater)
        model.select(target)
        try await wait("raw witness selected") { !model.busy && model.witness?.isRaw == true }
        let retained = model.witness!
        model.scanLater()
        try await wait("raw later window") { !model.busy && model.report?.summary.request.pageStartAfter == 256 }
        precondition(model.report?.summary.identity != first.summary.identity
            && model.report?.summary.request.rawNeedle == [0, 255, 0] && model.witness == nil)
        precondition(retained.originalHex == "00ff00" && retained.context?.containsWitness("00ff00", at: target.hit.range) == true)
        model.queryText = "old"; model.mode = .text
        precondition(!model.reportAuthorized && !model.canReadCurrentContext)
        model.search()
        try await wait("raw to text replacement") { !model.busy && model.report?.summary.request.mode == .text }
        precondition(model.report?.summary.request.rawNeedle == nil)
        model.queryText = "00ff"; model.mode = .hexBytes
        let gate = ObservedReaderGate(); probe.blockSearch(gate)
        model.search(); try await wait("raw replacement entered") { gate.entered }
        model.cancel(); gate.release()
        try await wait("raw canceled drain") { probe.activeCount == 0 }
        precondition(!model.reportAuthorized && model.witness == nil && !model.canReadCurrentContext)
        model.search(); try await wait("raw retry") { !model.busy && model.report?.summary.request.mode == .hexBytes }
        model.close(); precondition(model.closed)
    }

    private static func rejects(_ label: String, _ work: () throws -> Void) {
        do { try work(); preconditionFailure("Accepted invalid " + label) } catch { }
    }
    @MainActor private static func wait(_ label: String, _ predicate: () -> Bool) async throws {
        for _ in 0..<1000 {
            if predicate() { return }
            try await Task.sleep(for: .milliseconds(5))
        }
        preconditionFailure("Timed out: " + label)
    }

    private static func pausedCatalogWireTests() throws {
        let request = try AtlasWorkspaceStreamRequest(needle: "old")
        let catalog = try AtlasWorkspaceStreamCatalog.ready(owner: 901, root: StreamFixture.root)
        let value = CatalogStreamFixture.report(901, 1, request, revision: 2,
            discovered: 20_002, pending: 1, terminal: false)
        let page = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(CatalogStreamFixture.page(value)),
            catalog: catalog, root: catalog.root, request: request, allowPaused: true)
        precondition(!page.summary.terminal && !page.summary.complete && page.next == 32)
        rejects("paused page used as terminal") {
            _ = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(CatalogStreamFixture.page(value)),
                catalog: catalog, root: catalog.root, request: request, requireTerminal: true)
        }
        for defect in ["missing-capability", "false-capability", "false-terminal", "false-complete"] {
            var bad = value
            switch defect {
            case "missing-capability": bad.removeValue(forKey: "retained_selection_available")
            case "false-capability": bad["retained_selection_available"] = false
            case "false-terminal": bad["terminal"] = true; bad["selection_available"] = true
            default: bad["search_complete"] = true
            }
            rejects(defect) {
                _ = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(CatalogStreamFixture.page(bad)),
                    catalog: catalog, root: catalog.root, request: request, allowPaused: true)
            }
        }
        let later = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(CatalogStreamFixture.page(value, offset: 32)),
            catalog: catalog, root: catalog.root, request: request, previous: page.summary, offset: 32, allowPaused: true)
        let report = try AtlasWorkspaceStreamReport(summary: page.summary, hits: page.hits + later.hits)
        let target = report.target(for: report.hits[39])
        _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(StreamFixture.witness(value, index: 39)),
            report: report, root: catalog.root, target: target)
        var stale = StreamFixture.witness(value, index: 39); stale["revision"] = "3"
        rejects("paused hit from another revision") {
            _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(stale), report: report,
                root: catalog.root, target: target)
        }
        // Incremental previews must enforce cross-row evidence invariants before
        // exposing even their first page, not only when retained paging finishes.
        for defect in ["duplicate-occurrence", "changed-file-provenance"] {
            var bad = value, rows = value["hits"] as! [[String: Any]]
            if defect == "duplicate-occurrence" { rows[1]["occurrence_id"] = "1" }
            else { rows[1]["source_revision"] = "2" }
            bad["hits"] = rows
            rejects(defect) {
                _ = try AtlasWorkspaceStreamPage.decodeCatalogStep(
                    StreamFixture.json(CatalogStreamFixture.progress(bad)), command: "advance",
                    catalog: catalog, request: request)
            }
        }
    }

    @MainActor private static func pausedCatalogModelTests() async throws {
        for mode in AtlasWorkspaceStreamMode.allCases {
            let probe = StreamIncrementalProbe(), gate = ObservedReaderGate()
            probe.blockNextAdvance(gate)
            let model = AtlasWorkspaceStreamModel(transport: probe.transport,
                query: mode == .expression ? "old required -excluded" : mode == .hexBytes ? "00 ff 00" : mode == .regex ? "olds?" : "old", mode: mode)
            model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 70, access: nil))
            model.search()
            try await wait("entered bounded batch") { probe.advanceCount == 1 }
            precondition(model.canPause && model.busy)
            model.pause(); gate.release()
            try await wait("paused retained page") { !model.busy && model.canContinue }
            let paused = model.report!
            precondition(paused.hits.count == 40 && paused.summary.revision == 2 && !paused.summary.terminal
                && !paused.summary.complete && probe.advanceCount == 1 && probe.stopCount == 0 && probe.cancelCount == 0)
            // Rows beyond the preview's first 32 are actionable without ending
            // the query; both selection and receiver work use its same revision.
            let target = paused.target(for: paused.hits[39])
            model.select(target)
            try await wait("paused retained witness") { !model.busy && model.witnessForRetention?.target == target }
            let handle = try await model.withRetainedWitness(target: target, revision: 2) { $0 }
            precondition(handle == paused.summary.identity.owner && probe.advanceCount == 1
                && probe.hitCount == 1 && probe.openCount == 1 && probe.cancelCount == 0)
            model.resume()
            try await wait("resumed query finished") { !model.busy && model.report?.summary.terminal == true }
            precondition(model.report?.summary.identity == paused.summary.identity
                && model.report?.summary.revision == 3 && model.report?.hits == paused.hits
                && model.report?.summary.complete == true && !model.canContinue
                && probe.openCount == 1 && probe.advanceCount == 2 && probe.stopCount == 0 && probe.cancelCount == 0)
            model.close()
        }

        // Pausing before the first batch keeps the empty open revision resumable
        // instead of declaring completion or constructing a replacement query.
        do {
            let probe = StreamIncrementalProbe()
            let model = AtlasWorkspaceStreamModel(transport: probe.transport, query: "old")
            model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 73, access: nil))
            model.search(); model.pause()
            try await wait("paused before first batch") { !model.busy && model.canContinue }
            let paused = model.report!
            precondition(paused.hits.isEmpty && paused.summary.revision == 1
                && !paused.summary.terminal && !paused.summary.complete
                && probe.openCount == 1 && probe.advanceCount == 0 && probe.stopCount == 0)
            model.resume()
            try await wait("empty pause resumed") { !model.busy && model.report?.summary.terminal == true }
            precondition(model.report?.summary.identity == paused.summary.identity
                && model.report?.summary.complete == true && model.report?.hits.count == 40
                && probe.openCount == 1 && probe.advanceCount == 2 && probe.cancelCount == 0)
            model.close()
        }

        // Stop requested during pagination wins over the earlier pause. The
        // engine stays at one revision until that explicit terminal mutation.
        do {
            let probe = StreamIncrementalProbe(), batch = ObservedReaderGate(), page = ObservedReaderGate()
            probe.blockNextAdvance(batch); probe.blockNextPage(page)
            let model = AtlasWorkspaceStreamModel(transport: probe.transport, query: "old")
            model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 72, access: nil)); model.search()
            try await wait("batch before pagination stop") { probe.advanceCount == 1 }
            model.pause(); batch.release()
            try await wait("paused preview before last page") { model.progress?.summary.revision == 2 }
            precondition(model.busy && model.canStopAndKeep)
            model.stopAndKeep(); page.release()
            try await wait("stop overtakes paused pagination") { !model.busy }
            precondition(model.report?.summary.terminal == true && model.report?.summary.stop == "user-stopped"
                && !model.canContinue && probe.stopCount == 1 && probe.advanceCount == 1 && probe.cancelCount == 0)
            model.close()
        }

        // A resumed producer may not relabel a previously displayed source.
        for action in ["poison", "poison-late-row", "cancel", "stop", "edit", "close"] {
            let probe = StreamIncrementalProbe(), gate = ObservedReaderGate()
            probe.blockNextAdvance(gate)
            let model = AtlasWorkspaceStreamModel(transport: probe.transport, query: "old")
            model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 71, access: nil)); model.search()
            try await wait("pending pause") { probe.advanceCount == 1 }
            model.pause(); gate.release()
            try await wait("idle paused query") { model.canContinue }
            let original = model.report!
            switch action {
            case "poison", "poison-late-row":
                probe.poisonNextAdvance(at: action == "poison" ? 0 : 39); model.resume()
                try await wait("invalid resumed receipt rejected") { !model.busy }
                precondition(!model.reportAuthorized && model.report?.summary == original.summary
                    && model.report?.hits == original.hits && !model.canContinue)
            case "cancel":
                let late = ObservedReaderGate(); probe.blockNextAdvance(late); model.resume()
                try await wait("entered resumed batch") { probe.advanceCount == 2 }
                model.cancel(); late.release()
                try await Task.sleep(for: .milliseconds(20))
                precondition(!model.reportAuthorized && model.report?.summary == original.summary
                    && !model.canContinue && probe.cancelCount == 1)
            case "stop":
                model.stopAndKeep()
                try await wait("paused query stopped") { !model.busy }
                precondition(model.reportAuthorized && model.report?.summary.terminal == true
                    && model.report?.summary.stop == "user-stopped" && model.report?.summary.complete == false
                    && probe.openCount == 1 && probe.advanceCount == 1 && probe.stopCount == 1)
            case "edit":
                model.queryText = "new"
                precondition(!model.canContinue && !model.reportAuthorized && model.report == nil)
            default:
                model.close()
                precondition(model.closed && !model.canContinue && model.report == nil)
            }
            model.close()
        }
    }


    private static func scopedReceipt(_ value: [String: Any], scope: AtlasSearchCatalogScope,
        policy: AtlasDiscoveryPolicy, fingerprint: String = "a") -> [String: Any] {
        var result = value
        result["discovery_scope"] = scope.kind.rawValue
        result["discovery_directory"] = scope.kind == .directory ? StreamFixture.path(scope.rawPath) as Any : NSNull()
        result["discovery_file"] = scope.kind == .file ? StreamFixture.path(scope.rawPath) as Any : NSNull()
        result["path_basis"] = "project-root"
        result["discovery_policy"] = policy.includesExcluded ? policy.wireName
            : policy.wireName + ":" + String(repeating: fingerprint, count: 64)
        for key in ["discovery_excluded_entries", "discovery_unavailable_entries",
            "discovery_symlinks_not_followed", "discovery_special_objects"] { result[key] = "0" }
        result["excluded_entries"] = "0"
        result["rule_files_enabled"] = !policy.includesExcluded
        if policy.includesExcluded { result["rule_policy"] = NSNull() }
        return result
    }

    private static func retainedCatalogScopeWireTests() throws {
        let owner: UInt64 = 0xfedcba9876543210
        let raw = Array("src/late.txt".utf8), scope = try AtlasSearchCatalogScope(file: raw)
        let policy = AtlasDiscoveryPolicy.includeExcluded
        let membership: AtlasSearchPathScope
#if canImport(CryptoKit)
        membership = try AtlasSearchPathScope(visiblePaths: [raw])
#else
        membership = try AtlasSearchPathScope(kind: .file, path: "src/late.txt")
#endif
        let request = try AtlasWorkspaceStreamRequest(needle: "old", pathScope: membership,
            discoveryPolicy: policy, catalogScope: scope)
        let opened = scopedReceipt(StreamFixture.catalog(owner), scope: scope, policy: policy)
        let catalog = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(opened), owner: owner,
            catalogScope: scope, discoveryPolicy: policy)
        precondition(catalog.discoveryReceipt?.scope == scope && catalog.requestedDiscoveryPolicy == policy)
        precondition(catalog.discoveryPolicy == policy.wireName)
        let fields = ["discovery_scope", "discovery_directory", "discovery_file", "path_basis",
            "discovery_excluded_entries", "discovery_unavailable_entries", "discovery_symlinks_not_followed",
            "discovery_special_objects", "discovery_policy", "rule_files_enabled", "rule_policy"]
        for field in fields {
            var missing = opened; missing.removeValue(forKey: field)
            rejects("missing exact-file catalog field \(field)") {
                _ = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(missing), owner: owner,
                    catalogScope: scope, discoveryPolicy: policy)
            }
        }
        for substitute in [try AtlasSearchCatalogScope(file: Array("src/other.txt".utf8)),
            try AtlasSearchCatalogScope(directory: Array("src".utf8)), .workspace] {
            rejects("substituted exact-file discovery target") {
                _ = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(
                    scopedReceipt(StreamFixture.catalog(owner), scope: substitute, policy: policy)),
                    owner: owner, catalogScope: scope, discoveryPolicy: policy)
            }
        }
        var tooMany = opened; tooMany["catalogued_files"] = "2"; tooMany["workspace_files"] = "2"
        rejects("single-file scope with sibling rows") {
            _ = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(tooMany), owner: owner,
                catalogScope: scope, discoveryPolicy: policy)
        }
        var value = scopedReceipt(StreamFixture.report(owner, 7, request, count: 1), scope: scope, policy: policy)
        var rows = value["hits"] as! [[String: Any]]; rows[0]["path"] = StreamFixture.path(raw); value["hits"] = rows
        let page = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(value)),
            catalog: catalog, root: catalog.root, request: request)
        let report = try AtlasWorkspaceStreamReport(summary: page.summary, hits: page.hits)
        let target = report.target(for: report.hits[0])
        let witness = StreamFixture.witness(value, index: 0)
        _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(witness), report: report, root: catalog.root, target: target)
        func progress(_ value: [String: Any]) -> [String: Any] {
            var result = StreamFixture.page(value)
            result["command"] = "progress"; result["progress_sequence"] = "1"
            result["terminal"] = false; result["selection_available"] = false; result["search_complete"] = false
            return result
        }
        _ = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(progress(value)), catalog: catalog, request: request)
        for fault in ["sibling", "parent", "omission", "policy", "raw-root"] {
            var changed = value, changedWitness = witness
            let key: String, replacement: Any
            switch fault {
            case "sibling": key = "discovery_file"; replacement = StreamFixture.path(Array("src/other.txt".utf8))
            case "parent": key = "discovery_scope"; replacement = "directory"
            case "omission": key = "discovery_unavailable_entries"; replacement = "1"
            case "policy": key = "discovery_policy"; replacement = AtlasDiscoveryPolicy.repositoryRules.wireName
            default: key = "root_path"; replacement = StreamFixture.path(Array("/other-project".utf8))
            }
            changed[key] = replacement; changedWitness[key] = replacement
            rejects("changed scope/policy on retained result page: \(fault)") {
                _ = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(changed)),
                    catalog: catalog, root: catalog.root, request: request)
            }
            rejects("changed scope/policy on retained progress: \(fault)") {
                _ = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(progress(changed)),
                    catalog: catalog, request: request)
            }
            rejects("changed scope/policy on retained witness: \(fault)") {
                _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(changedWitness),
                    report: report, root: catalog.root, target: target)
            }
        }
        let rules = AtlasDiscoveryPolicy.repositoryRules
        let rulesRequest = try AtlasWorkspaceStreamRequest(needle: "old", pathScope: membership,
            discoveryPolicy: rules, catalogScope: scope)
        let rulesCatalog = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(
            scopedReceipt(StreamFixture.catalog(owner), scope: scope, policy: rules)), owner: owner,
            catalogScope: scope, discoveryPolicy: rules)
        let changedRules = scopedReceipt(value, scope: scope, policy: rules, fingerprint: "b")
        rejects("rule observation changed after catalog acceptance") {
            _ = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(changedRules)),
                catalog: rulesCatalog, root: rulesCatalog.root, request: rulesRequest)
        }
        // Raw names and project-level filenames remain discovery identities,
        // including names that the ordinary UTF-8 filename box cannot express.
        for raw in [Array("late.txt".utf8), [122, 255, 92, 47, 254, 46, 116, 120, 116]] {
            let rawScope = try AtlasSearchCatalogScope(file: raw)
            let exact = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(
                scopedReceipt(StreamFixture.catalog(owner), scope: rawScope, policy: rules)),
                owner: owner, catalogScope: rawScope, discoveryPolicy: rules)
            precondition(exact.discoveryReceipt?.scope.rawPath == raw)
        }
#if canImport(CryptoKit)
        let empty = try AtlasSearchPathScope(visiblePaths: [])
        let emptyRequest = try AtlasWorkspaceStreamRequest(needle: "old", pathScope: empty,
            discoveryPolicy: policy, catalogScope: scope)
        precondition(emptyRequest.pathScope.visibleCount == 0 && emptyRequest.catalogScope == scope)
        var emptyValue = scopedReceipt(StreamFixture.report(owner, 8, emptyRequest, count: 0),
            scope: scope, policy: policy)
        emptyValue.merge(StreamFixture.scope(emptyRequest, eligible: 0), uniquingKeysWith: { _, next in next })
        for key in ["files_examined", "payload_bytes_read", "scanned_input_bytes", "read_calls", "peak_input_buffer_bytes"] {
            emptyValue[key] = "0"
        }
        let emptyPage = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(emptyValue)),
            catalog: catalog, root: catalog.root, request: emptyRequest)
        precondition(emptyPage.hits.isEmpty && emptyPage.summary.complete && emptyPage.summary.payloadBytes == 0)
        precondition(emptyPage.summary.catalogReceipt?.scope == scope && emptyPage.summary.eligibleFiles == 0)
        rejects("visible sibling outside retained file scope") {
            _ = try AtlasWorkspaceStreamRequest(needle: "old",
                pathScope: AtlasSearchPathScope(visiblePaths: [Array("src/other.txt".utf8)]),
                discoveryPolicy: policy, catalogScope: scope)
        }
#endif
    }

    @MainActor private static func retainedCatalogScopeModelTests() async throws {
        let probe = StreamProbe(), base = probe.transport
        let scope = try AtlasSearchCatalogScope(file: Array("src/late.txt".utf8))
        let policy = AtlasDiscoveryPolicy.includeExcluded
        let transport = AtlasWorkspaceStreamTransport(create: base.create,
            open: { owner, root, flag in
                guard let json = try base.open(owner, root, flag),
                      let value = try JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any] else {
                    throw AtlasWorkspaceStreamError.invalidResponse
                }
                return try StreamFixture.json(scopedReceipt(value, scope: scope, policy: policy))
            }, search: base.search, page: base.page, hit: base.hit, clear: base.clear,
            cancel: base.cancel, close: base.close, retirementFailed: base.retirementFailed,
            retainedCatalogScope: scope, retainedDiscoveryPolicy: policy)
        let membership = try AtlasSearchPathScope(kind: .file, path: "src/late.txt")
        let model = AtlasWorkspaceStreamModel(transport: transport, query: "old")
        model.open(.init(root: "/selected-alias/", project: UUID(), browserOwner: 1, access: nil, pathScope: membership))
        try await wait("exact-file catalog ready") { !model.busy && model.catalog != nil }
        precondition(model.catalog?.root == StreamFixture.root)
        precondition(model.catalog?.discoveryReceipt?.scope == scope && model.discoveryPolicy == policy)
        precondition(!model.supportsDiscoveryPolicy && model.canSearch)
        model.discoveryPolicy = .repositoryRules
        precondition(!model.canSearch && probe.searchCount == 0)
        model.discoveryPolicy = policy
        precondition(model.canSearch)
        let original = model.catalog
        probe.failOpen(); model.refreshCatalog()
        try await wait("failed exact-file refresh preserved catalog") { !model.busy }
        precondition(model.catalog == original && model.catalog?.discoveryReceipt?.scope == scope)
        model.close(); try await wait("scoped catalog retirement") { probe.closedCount == probe.createCount }
        let created = probe.createCount
        let invalid = AtlasWorkspaceStreamModel(transport: transport, query: "old")
        invalid.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 1, access: nil))
        precondition(!invalid.canSearch && probe.createCount == created)
        invalid.close()
    }

    private static func streamExcerptWireTests() throws {
        let owner: UInt64 = 700, request = try AtlasWorkspaceStreamRequest(needle: "é😀")
        let catalog = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(StreamFixture.catalog(owner)), owner: owner)
        func witness(_ value: [String: Any]) throws -> AtlasWorkspaceStreamWitness {
            let page = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(value)),
                catalog: catalog, root: catalog.root, request: request)
            let report = try AtlasWorkspaceStreamReport(summary: page.summary, hits: page.hits)
            return try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(StreamFixture.witness(value, index: 0)),
                report: report, root: catalog.root, target: report.target(for: report.hits[0]))
        }
        for encoding in [AtlasObservedReaderEncoding.utf8, .utf16le, .utf16be] {
            let value = StreamFixture.withContext(StreamFixture.report(owner, 1, request, count: 1, encoding: encoding),
                digest: String(repeating: "a", count: 64))
            let accepted = try witness(value), context = accepted.context!
            let kept = AtlasDeskStreamImport(witness: accepted, revision: nil)!
            precondition(kept.family == 0 && kept.revision == 0
                && kept.observation.pathHex == "7372632fff2e747874"
                && kept.observation.selection.start == context.originalRange.start + 4
                && kept.observation.selection.end == context.originalRange.end - 4
                && kept.observation.capturedRange.count == context.originalRange.count,
                "Displayed label or decoded offsets replaced exact escaped-path/original-byte provenance")
            precondition(AtlasDeskStreamImport(witness: accepted, revision: 1) == nil)
            // A lossless projection can start inside the nominal four-byte
            // guard after the shared decoder floors a scalar boundary.
            let unit = encoding == .utf8 ? 1 : 2
            let before = encoding == .utf8 ? String(repeating: "a😀", count: 32)
                : String(repeating: "a😀", count: 26) + "aa"
            let after = String(repeating: "s", count: 160 / unit)
            let prefix = String(before.dropFirst())
            var floored = value, flooredRows = floored["hits"] as! [[String: Any]]
            var flooredContext = flooredRows[0]["context"] as! [String: Any]
            flooredContext["original_hex"] = ObservedReaderFixture.hex(
                AtlasObservedReaderSearchRequest.originalBytes(before + request.needle + after, encoding: encoding))
            flooredContext["text"] = prefix + request.needle + String(after.dropLast(4 / unit))
            flooredContext["text_original_range"] = ObservedReaderFixture.range(
                context.originalRange.start + UInt64(unit), context.originalRange.end - 4)
            flooredContext["match_decoded_range"] = ObservedReaderFixture.range(UInt64(prefix.utf8.count),
                UInt64(prefix.utf8.count + request.needle.utf8.count))
            flooredRows[0]["context"] = flooredContext; floored["hits"] = flooredRows
            let insufficientPrefix = try witness(floored)
            precondition(insufficientPrefix.context!.displayText != nil
                && AtlasDeskStreamImport(witness: insufficientPrefix, revision: nil) == nil,
                "A scalar-aligned excerpt bypassed the recorded extent's prefix guard")
            var changed = value, rows = changed["hits"] as! [[String: Any]]
            var wire = rows[0]["context"] as! [String: Any]
            wire.removeValue(forKey: "extent_sha256"); rows[0]["context"] = wire; changed["hits"] = rows
            let legacyWitness = try witness(changed)
            precondition(AtlasDeskStreamImport(witness: legacyWitness, revision: nil) == nil,
                "Legacy excerpt without a digest acquired retention authority")
            wire["extent_sha256"] = String(repeating: "z", count: 64); rows[0]["context"] = wire; changed["hits"] = rows
            rejects("malformed retained excerpt digest") { _ = try witness(changed) }
            wire["extent_sha256"] = String(repeating: "a", count: 64)
            wire["text_original_range"] = NSNull(); rows[0]["context"] = wire; changed["hits"] = rows
            rejects("missing original text mapping") { _ = try witness(changed) }
            let partial = StreamFixture.withContext(StreamFixture.report(owner, 1, request, count: 1, encoding: encoding),
                followingBytes: 10, digest: String(repeating: "a", count: 64))
            let partialWitness = try witness(partial)
            precondition(AtlasDeskStreamImport(witness: partialWitness, revision: nil) == nil,
                "Incomplete context was relabeled as an unchanged complete observation")

            var eof = StreamFixture.report(owner, 1, request, count: 1, encoding: encoding)
            var eofRows = eof["hits"] as! [[String: Any]]
            let eofRange = eofRows[0]["original_range"] as! [String: String]
            let length = UInt64(eofRange["end"]!)!
            eofRows[0]["observed_length"] = String(length)
            eofRows[0]["final_observed_length"] = String(length)
            eof["hits"] = eofRows
            let knownEOF = try witness(StreamFixture.withContext(eof, digest: String(repeating: "a", count: 64)))
            precondition(knownEOF.context!.textRange!.end == knownEOF.context!.originalRange.end
                && AtlasDeskStreamImport(witness: knownEOF, revision: nil) != nil,
                "A verified unchanged EOF unnecessarily required unknown following bytes")
            for consistency in ["changed-during-read", "metadata-unavailable"] {
                var unknown = eof, unknownRows = eofRows
                unknownRows[0]["consistency"] = consistency; unknownRows[0]["file_complete"] = false
                unknownRows[0]["final_observed_length"] = consistency == "changed-during-read" ? String(length + 1) as Any : NSNull()
                unknown["hits"] = unknownRows; unknown["incomplete_files"] = "1"; unknown["search_complete"] = false
                let unproven = try witness(StreamFixture.withContext(unknown, digest: String(repeating: "a", count: 64)))
                precondition(unproven.context!.displayText != nil
                    && AtlasDeskStreamImport(witness: unproven, revision: nil) == nil,
                    "Unknown EOF bypassed the recorded extent's four-byte suffix guard")
            }
        }
    }

    @MainActor private static func streamExcerptDeskTests() async throws {
        for progressive in [false, true] {
            let probe = StreamProbe(), fixture = StreamDeskFixture()
            probe.enableRetainedContext()
            var transport = progressive ? probe.catalogTransport : probe.transport
            transport.domain = fixture.domain
            let model = AtlasWorkspaceStreamModel(transport: transport, query: "old")
            model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 1, access: nil))
            try await wait("excerpt catalog") { !model.busy && model.catalog != nil }
            model.search(); try await wait("excerpt search") { !model.busy && model.reportAuthorized }
            let report = model.report!
            model.select(report.target(for: report.hits[0]))
            try await wait("retained excerpt witness") { !model.busy && model.witness != nil }
            let witness = model.witness!, target = AtlasDeskStreamImport(witness: witness, revision: report.summary.revision)!
            fixture.configure(target, context: witness.context!)
            let desk = AtlasReadingDeskModel(transport: fixture.transport)
            let foreign = AtlasReadingDeskModel(transport: StreamDeskFixture().transport)
            precondition(!foreign.canKeepStreamExcerpt(reader: model), "Equal handles crossed an unrelated registry")
            foreign.close()
            let searches = probe.searchCount, hits = probe.hitCount
            fixture.loseReply()
            precondition(desk.keepStreamExcerpt(reader: model) != nil)
            try await wait("lost excerpt import reconciled") { !desk.busy && desk.state?.observedPassages.count == 1 }
            precondition(fixture.mutationCount == 1 && fixture.reconciliationCount == 1
                && probe.searchCount == searches && probe.hitCount == hits
                && desk.state?.panes.isEmpty == true && desk.hasUnsavedContents && desk.canSaveCheckpoint)
            let saved = desk.keptStreamExcerpt(target, excluding: [])!
            precondition(saved.passage.selection.start == witness.context!.textRange!.start
                && saved.passage.selection.end == witness.context!.textRange!.end)
            // A refused second import must not make the direct reader button
            // open the passage left in lastKeptObservedPassage by the first.
            let prior = Set(desk.state!.observedPassages.map(\.id))
            fixture.refuseNext()
            precondition(desk.keepStreamExcerpt(reader: model) != nil)
            try await wait("refused excerpt import") { !desk.busy }
            precondition(desk.keptStreamExcerpt(target, excluding: prior) == nil && fixture.mutationCount == 1)
            model.close()
            try await wait("excerpt source retired") { probe.closedCount == probe.createCount }
            let page = try await desk.readObservedPassage(saved)
            precondition(page.text == witness.context!.displayText && page.text.contains("old")
                && page.withLocationText.contains("\"whole_file_immutable\":false")
                && probe.searchCount == searches && probe.hitCount == hits,
                "Saved source required reopening or lost its exact retained spelling after source close")
            precondition(!desk.canKeepStreamExcerpt(reader: model))
            desk.close()
        }

        for replace in [false, true] {
            let probe = StreamProbe(), fixture = StreamDeskFixture()
            probe.enableRetainedContext()
            var transport = probe.transport; transport.domain = fixture.domain
            let model = AtlasWorkspaceStreamModel(transport: transport, query: "old")
            model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 1, access: nil))
            try await wait("race catalog") { !model.busy && model.catalog != nil }
            model.search(); try await wait("race search") { !model.busy && model.reportAuthorized }
            let report = model.report!
            model.select(report.target(for: report.hits[0]))
            try await wait("race retained witness") { !model.busy && model.witness != nil }
            let witness = model.witness!, target = AtlasDeskStreamImport(witness: witness, revision: nil)!
            fixture.configure(target, context: witness.context!)
            let desk = AtlasReadingDeskModel(transport: fixture.transport)
            let gate = ObservedReaderGate(); fixture.blockNextKeep(gate)
            precondition(desk.keepStreamExcerpt(reader: model) != nil)
            try await wait("entered excerpt import") { gate.entered }
            if replace { model.queryText = "new"; model.search() } else { model.close() }
            precondition(!desk.canKeepStreamExcerpt(reader: model))
            gate.release()
            try await wait("revoked import reconciled") { !desk.busy && desk.state?.observedPassages.count == 1 }
            precondition(fixture.mutationCount == 1 && fixture.reconciliationCount == 1)
            if replace { try await wait("replacement query") { !model.busy && model.reportAuthorized } }
            let saved = desk.keptStreamExcerpt(target, excluding: [])!
            let page = try await desk.readObservedPassage(saved)
            precondition(page.text.contains("old") && page.text == witness.context!.displayText,
                "A newer query or source close retargeted an already accepted excerpt")
            model.close(); desk.close()
            try await wait("race source retirement") { probe.closedCount == probe.createCount }
        }
    }

    @MainActor private static func streamByteExcerptDeskTests() async throws {
        for progressive in [false, true] {
            for closeDuringImport in [false, true] {
                let probe = StreamProbe(), fixture = StreamDeskFixture()
                probe.enableRetainedContext()
                var transport = progressive ? probe.catalogTransport : probe.transport
                transport.domain = fixture.domain
                let model = AtlasWorkspaceStreamModel(transport: transport, query: "00ff80", mode: .hexBytes)
                model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 1, access: nil))
                try await wait("raw excerpt catalog") { !model.busy && model.catalog != nil }
                model.search(); try await wait("raw excerpt search") { !model.busy && model.reportAuthorized }
                let report = model.report!
                model.select(report.target(for: report.hits[0]))
                try await wait("raw excerpt witness") { !model.busy && model.witness != nil }
                let witness = model.witness!, context = witness.context!
                let target = AtlasDeskStreamImport(witness: witness, revision: report.summary.revision, kind: .bytes)!
                precondition(target.observation.encoding == "unselected")
                fixture.configure(target, context: context)
                let desk = AtlasReadingDeskModel(transport: fixture.transport)
                let old = fixture.transport
                let legacy = AtlasReadingDeskModel(transport: .init(create: old.create, run: old.run, cancel: old.cancel,
                    close: old.close, retirementFailed: old.retirementFailed, observed: old.observed,
                    stream: .init(domain: fixture.domain, keep: old.stream!.keep)))
                precondition(!legacy.canKeepStreamExcerpt(reader: model, kind: .bytes)
                    && legacy.keepStreamExcerpt(reader: model, kind: .bytes) == nil,
                    "A legacy stream connection must not reinterpret bytes through its text capability")
                legacy.close()
                precondition(!desk.canKeepStreamExcerpt(reader: model)
                    && desk.canKeepStreamExcerpt(reader: model, kind: .bytes))
                let searches = probe.searchCount, hits = probe.hitCount
                let gate = ObservedReaderGate()
                if closeDuringImport { fixture.blockNextKeep(gate) } else { fixture.loseReply() }
                precondition(desk.keepStreamExcerpt(reader: model, kind: .bytes) != nil)
                if closeDuringImport {
                    try await wait("raw import entered") { gate.entered }
                    model.close()
                    precondition(!desk.canKeepStreamExcerpt(reader: model, kind: .bytes))
                    gate.release()
                }
                try await wait("raw import reconciled") { !desk.busy && desk.state?.observedPassages.count == 1 }
                precondition(fixture.mutationCount == 1 && fixture.reconciliationCount == 1
                    && probe.searchCount == searches && probe.hitCount == hits)
                let saved = desk.keptStreamExcerpt(target, excluding: [])!
                precondition(saved.passage.kind == .bytes && saved.observation.encoding == "unselected"
                    && saved.passage.selection.start == context.originalRange.start
                    && saved.passage.selection.end == context.originalRange.end)
                model.close()
                try await wait("raw source retired") { probe.closedCount == probe.createCount }
                let page = try await desk.readObservedPassage(saved)
                precondition(page.isOriginalBytes && page.text == nil && page.containsReplacements == nil
                    && page.originalHex == context.originalHex && page.byteWindow != nil
                    && page.withLocationText.contains("\"encoding\":\"unselected\""))
                var bad = try JSONSerialization.jsonObject(with: Data(fixture.snapshot().utf8)) as! [String: Any]
                var passages = bad["observed_passages"] as! [[String: Any]]
                passages[0]["passage_kind"] = "decoded-text"; bad["observed_passages"] = passages
                rejects("unselected decoder used by a text passage") {
                    _ = try AtlasDeskState.decode(StreamFixture.json(bad), handle: fixture.owner)
                }
                desk.close()
            }
        }
    }

    private static func retainedContextWireTests() throws {
        let owner: UInt64 = 700
        let catalog = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(StreamFixture.catalog(owner)),
            owner: owner)
        func decode(_ value: [String: Any], _ request: AtlasWorkspaceStreamRequest) throws -> AtlasWorkspaceStreamReport {
            let page = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(value)),
                catalog: catalog, root: catalog.root, request: request)
            return try .init(summary: page.summary, hits: page.hits)
        }
        let cases: [(AtlasObservedReaderEncoding, String, String, Bool)] = [
            (.utf8, "old", "old", true), (.utf8, "é😀\r\n", "é😀\r\n", true),
            (.utf16le, "é😀\r\n", "é😀\r\n", true), (.utf16be, "é😀\r\n", "é😀\r\n", true),
            (.utf8, "σ", "Σ", false), (.utf16le, "σ", "Σ", false)]
        for (encoding, needle, spelling, sensitive) in cases {
            let request = try AtlasWorkspaceStreamRequest(needle: needle, caseSensitive: sensitive)
            let value = StreamFixture.withContext(StreamFixture.report(owner, 1, request, count: 1,
                encoding: encoding, spellings: [spelling]))
            let report = try decode(value, request), hit = report.hits[0]
            let context = hit.context!
            precondition(report.summary.identity.capturesContext && context.complete)
            precondition(context.originalRange.start == hit.range.start - 160
                && context.originalRange.end == hit.range.end + 160)
            precondition(context.parts!.match.utf8.elementsEqual(spelling.utf8))
            precondition(report.summary.contextBytes == context.originalRange.count)
            let witness = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(StreamFixture.witness(value, index: 0)),
                report: report, root: catalog.root, target: report.target(for: hit))
            precondition(witness.context == context && context.containsWitness(witness.originalHex, at: hit.range))
            let preview = AtlasWorkspaceStreamWitness.fromExcerpt(report.target(for: hit), summary: report.summary)
            precondition(preview?.text.utf8.elementsEqual(spelling.utf8) == true
                && preview?.originalHex == witness.originalHex)
        }

        let request = try AtlasWorkspaceStreamRequest(needle: "old")
        let good = StreamFixture.withContext(StreamFixture.report(owner, 2, request, count: 1))
        let accepted = try decode(good, request)
        func altered(_ change: (inout [String: Any]) -> Void) -> [String: Any] {
            var value = good, rows = good["hits"] as! [[String: Any]]
            var context = rows[0]["context"] as! [String: Any]
            change(&context); rows[0]["context"] = context; value["hits"] = rows
            return value
        }
        let corruptions: [(String, Any)] = [
            ("state", "missing" as Any), ("complete", false), ("original_hex", "00"),
            ("text", "unobserved source"), ("text_has_replacements", NSNull()),
            ("text_unavailable_reason", "encoding-unavailable"),
            ("match_decoded_range", ObservedReaderFixture.range(0, 3)),
            ("match_range", ObservedReaderFixture.range(StreamFixture.start + 1, StreamFixture.start + 4)),
            ("requested_range", ObservedReaderFixture.range(StreamFixture.start - 159, StreamFixture.start + 163)),
            ("original_range", ObservedReaderFixture.range(StreamFixture.start - 159, StreamFixture.start + 163)),
            ("text_original_range", ObservedReaderFixture.range(StreamFixture.start - 155, StreamFixture.start + 159))
        ]
        for (key, replacement) in corruptions {
            rejects("retained context " + key) { _ = try decode(altered { $0[key] = replacement }, request) }
        }
        for key in ["retained_context_bytes", "capture_kind", "limits"] {
            var bad = good; bad.removeValue(forKey: key)
            rejects("missing context authority " + key) { _ = try decode(bad, request) }
        }
        var missing = good, missingRows = good["hits"] as! [[String: Any]]
        missingRows[0].removeValue(forKey: "context"); missing["hits"] = missingRows
        rejects("new capture kind without excerpt") { _ = try decode(missing, request) }
        var wrongAccounting = good; wrongAccounting["retained_context_bytes"] = "324"
        rejects("incorrect context byte total") { _ = try decode(wrongAccounting, request) }
        var unread = good
        unread["payload_bytes_read"] = String(StreamFixture.start + 4)
        unread["scanned_input_bytes"] = String(StreamFixture.start + 4)
        rejects("context beyond observed input") { _ = try decode(unread, request) }
        var downgrade = good; downgrade["capture_kind"] = "literal-witnesses-only"
        rejects("unannounced retained context") { _ = try decode(downgrade, request) }
        var changedWitness = StreamFixture.witness(good, index: 0)
        var changedRow = changedWitness["hit"] as! [String: Any]
        var changedContext = changedRow["context"] as! [String: Any]
        changedContext["text"] = "changed after publication"
        changedRow["context"] = changedContext; changedWitness["hit"] = changedRow
        rejects("different excerpt on hit selection") {
            _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(changedWitness), report: accepted,
                root: catalog.root, target: accepted.target(for: accepted.hits[0]))
        }

        // A stopped scan can still preserve the literal while lacking enough
        // trailing scalar context to decode a surrounding excerpt.
        let partialRequest = try AtlasWorkspaceStreamRequest(needle: "old", maximumScanBytes: StreamFixture.start + 3)
        var stopped = StreamFixture.report(owner, 3, partialRequest, count: 1)
        stopped["search_complete"] = false; stopped["incomplete_files"] = "1"; stopped["stop_reason"] = "byte-limit"
        stopped["payload_bytes_read"] = String(partialRequest.maximumScanBytes)
        stopped["scanned_input_bytes"] = String(partialRequest.maximumScanBytes); stopped["read_calls"] = "129"
        var stoppedRows = stopped["hits"] as! [[String: Any]]
        stoppedRows[0]["file_complete"] = false; stoppedRows[0]["file_state"] = "byte-limit"
        stopped["hits"] = stoppedRows
        let partialValue = StreamFixture.withContext(stopped, followingBytes: 0)
        let partial = try decode(partialValue, partialRequest), partialContext = partial.hits[0].context!
        precondition(!partial.summary.complete && !partialContext.complete
            && partialContext.originalRange.end == partial.hits[0].range.end)
        precondition(partialContext.displayText == nil && partialContext.unavailableReason == "insufficient-scalar-context")
        _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(StreamFixture.witness(partialValue, index: 0)),
            report: partial, root: catalog.root, target: partial.target(for: partial.hits[0]))
        var mismatchedRaw = partialValue, rawRows = partialValue["hits"] as! [[String: Any]]
        var rawContext = rawRows[0]["context"] as! [String: Any]
        rawContext["original_hex"] = String((rawContext["original_hex"] as! String).dropLast(6)) + "6e6577"
        rawRows[0]["context"] = rawContext; mismatchedRaw["hits"] = rawRows
        let rawReport = try decode(mismatchedRaw, partialRequest)
        rejects("raw-only excerpt with different literal bytes") {
            _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(StreamFixture.witness(mismatchedRaw, index: 0)),
                report: rawReport, root: catalog.root, target: rawReport.target(for: rawReport.hits[0]))
        }

        // The same capability survives progressive discovery and its revision
        // receipt, without depending on an atlas node or live pathname.
        let progressiveCatalog = try AtlasWorkspaceStreamCatalog.ready(owner: owner, root: StreamFixture.root)
        let progressive = StreamFixture.withContext(CatalogStreamFixture.report(owner, 4, request, count: 1))
        let page = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(CatalogStreamFixture.page(progressive)),
            catalog: progressiveCatalog, root: catalog.root, request: request, requireTerminal: true)
        let report = try AtlasWorkspaceStreamReport(summary: page.summary, hits: page.hits)
        precondition(report.summary.identity.progressive && report.hits[0].context?.complete == true)
        _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(StreamFixture.witness(progressive, index: 0)),
            report: report, root: catalog.root, target: report.target(for: report.hits[0]))

        let empty = try decode(StreamFixture.withContext(StreamFixture.report(owner, 5, request, count: 0)), request)
        precondition(empty.summary.contextBytes == 0 && empty.hits.isEmpty)
        let legacy = try decode(StreamFixture.report(owner, 6, request, count: 1), request)
        precondition(!legacy.summary.identity.capturesContext && legacy.hits[0].context == nil)
    }
    private static func encodingWireTests() throws {
        let owner: UInt64 = 0xfedcba9876543210
        let catalog = try AtlasWorkspaceStreamCatalog.ready(owner: owner, root: StreamFixture.root)
        let automatic = try AtlasWorkspaceStreamRequest(needle: "old")
        precondition(automatic.encoding == .automatic && automatic.encoding.abi == 0)
        for encoding in AtlasWorkspaceStreamEncoding.allCases {
            for mode in [AtlasWorkspaceStreamMode.text, .occurrences, .expression] {
                let request = try AtlasWorkspaceStreamRequest(needle: mode == .expression ? "old required" : "old",
                    mode: mode, encoding: encoding)
                let value = StreamFixture.withContext(CatalogStreamFixture.report(owner, 7, request))
                let page = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(CatalogStreamFixture.page(value)),
                    catalog: catalog, root: catalog.root, request: request, requireTerminal: true)
                let later = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(CatalogStreamFixture.page(value, offset: 32)),
                    catalog: catalog, root: catalog.root, request: request, previous: page.summary, offset: 32)
                let report = try AtlasWorkspaceStreamReport(summary: page.summary, hits: page.hits + later.hits)
                let target = report.target(for: report.hits[39])
                let witnessValue = StreamFixture.witness(value, index: 39)
                let witness = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(witnessValue),
                    report: report, root: catalog.root, target: target)
                let actual = encoding.observed ?? .utf8
                precondition(report.summary.request.encoding == encoding && report.hits.allSatisfy { $0.encoding == actual })
                precondition(witness.originalHex == ObservedReaderFixture.hex(
                    AtlasObservedReaderSearchRequest.originalBytes("old", encoding: actual)))
                let imported = AtlasDeskStreamImport(witness: witness, revision: report.summary.revision)!
                precondition(imported.observation.encoding == actual.rawValue)
                // Every retained page and hit, including later pages, must
                // echo the exact decoder used to create this observation.
                let replacements: [Any] = [NSNull(), "invalid", 2,
                    encoding == .utf16le ? "utf16be" : "utf16le"]
                for replacement in replacements {
                    var changed = CatalogStreamFixture.page(value, offset: 32)
                    changed["requested_encoding"] = replacement
                    rejects("later page changed decoder") {
                        _ = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(changed), catalog: catalog,
                            root: catalog.root, request: request, previous: page.summary, offset: 32)
                    }
                    var wrongWitness = witnessValue; wrongWitness["requested_encoding"] = replacement
                    rejects("retained witness changed decoder") {
                        _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(wrongWitness),
                            report: report, root: catalog.root, target: target)
                    }
                }
                var missing = CatalogStreamFixture.page(value); missing.removeValue(forKey: "requested_encoding")
                rejects("missing progressive decoder") {
                    _ = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(missing), catalog: catalog,
                        root: catalog.root, request: request, requireTerminal: true)
                }
                if encoding != .automatic {
                    let defaultRequest = try AtlasWorkspaceStreamRequest(needle: request.needle, mode: mode)
                    precondition(request != defaultRequest)
                    var wrong = value, rows = value["hits"] as! [[String: Any]]
                    // LE and BE have equal witness widths. Admission must
                    // reject relabeling even when byte-range lengths agree.
                    rows[0]["encoding"] = actual == .utf16le ? "utf16be" : "utf16le"
                    wrong["hits"] = rows
                    rejects("hit decoder differs from explicit query") {
                        _ = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(CatalogStreamFixture.page(wrong)),
                            catalog: catalog, root: catalog.root, request: request, requireTerminal: true)
                    }
                }
            }
        }
        // Open, advance and stop all retain the same requested decoder.
        let explicit = try AtlasWorkspaceStreamRequest(needle: "old", encoding: .utf16le)
        for command in ["info", "advance", "stop"] {
            let terminal = command == "stop"
            var value = CatalogStreamFixture.progress(CatalogStreamFixture.report(owner, 8, explicit,
                revision: 2, pending: 1, terminal: terminal, stopped: terminal))
            value["command"] = command
            let step = try AtlasWorkspaceStreamPage.decodeCatalogStep(StreamFixture.json(value), command: command,
                catalog: catalog, request: explicit)
            precondition(step.summary.request.encoding == .utf16le)
            value["requested_encoding"] = "auto"
            rejects("incremental decoder changed") {
                _ = try AtlasWorkspaceStreamPage.decodeCatalogStep(StreamFixture.json(value), command: command,
                    catalog: catalog, request: explicit)
            }
        }
        // Auto accepts per-file UTF-16 evidence; it is not an alias for UTF-8.
        var detected = CatalogStreamFixture.report(owner, 9, automatic, count: 1)
        let utf16 = StreamFixture.report(owner, 9, automatic, count: 1, encoding: .utf16be)
        var rows = utf16["hits"] as! [[String: Any]]
        rows[0].removeValue(forKey: "node_ordinal"); rows[0]["file_id"] = "20001"
        detected["hits"] = rows; detected["retained_witness_bytes"] = utf16["retained_witness_bytes"]
        let autoPage = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(CatalogStreamFixture.page(detected)),
            catalog: catalog, root: catalog.root, request: automatic, requireTerminal: true)
        precondition(autoPage.hits.first?.encoding == .utf16be)
        let legacy = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(StreamFixture.catalog(owner)), owner: owner)
        rejects("explicit decoder silently ignored by legacy atlas") {
            _ = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(
                StreamFixture.report(owner, 10, explicit))), catalog: legacy, root: legacy.root, request: explicit)
        }
        rejects("raw query selected a text decoder") {
            _ = try AtlasWorkspaceStreamRequest(needle: "ff00", mode: .hexBytes, encoding: .utf16le)
        }
        let raw = try AtlasWorkspaceStreamRequest(needle: "ff00", mode: .hexBytes)
        var rawValue = CatalogStreamFixture.page(CatalogStreamFixture.report(owner, 11, raw))
        rawValue["requested_encoding"] = "auto"
        rejects("raw receipt invented decoder policy") {
            _ = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(rawValue), catalog: catalog,
                root: catalog.root, request: raw, requireTerminal: true)
        }
    }

    @MainActor private static func encodingModelTests() async throws {
        for encoding in [AtlasWorkspaceStreamEncoding.utf8, .utf16le, .utf16be] {
            let probe = StreamIncrementalProbe(), gate = ObservedReaderGate()
            probe.blockNextAdvance(gate)
            let model = AtlasWorkspaceStreamModel(transport: probe.transport, query: "old")
            precondition(model.supportsExplicitEncoding)
            model.encoding = encoding
            model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 91, access: nil))
            model.search(); try await wait("explicit decoder batch entered") { probe.advanceCount == 1 }
            model.pause(); gate.release()
            try await wait("explicit decoder paused") { !model.busy && model.canContinue }
            let paused = model.report!, target = paused.target(for: paused.hits[39])
            precondition(paused.summary.request.encoding == encoding && target.hit.encoding == encoding.observed)
            model.select(target)
            try await wait("explicit decoder retained witness") { !model.busy && model.witnessForRetention?.target == target }
            let kept = AtlasDeskStreamImport(witness: model.witnessForRetention!, revision: paused.summary.revision)!
            precondition(kept.observation.encoding == encoding.rawValue)
            let retainedOwner = try await model.withRetainedWitness(target: target, revision: paused.summary.revision) { $0 }
            precondition(retainedOwner == paused.summary.identity.owner && probe.openCount == 1)
            model.readCurrentContext(transport: StreamContextProbe().transport)
            let context = model.currentContext!
            precondition(context.source.currentMatch?.encoding == encoding.observed
                && context.source.currentMatch?.originalHex == model.witnessForRetention?.originalHex)
            model.resume()
            try await wait("explicit decoder continued") { !model.busy && model.report?.summary.terminal == true }
            let finished = model.report!
            precondition(finished.summary.request.encoding == encoding && finished.summary.identity == paused.summary.identity
                && finished.hits == paused.hits && probe.openCount == 1 && probe.advanceCount == 2)
            model.select(finished.target(for: finished.hits[0]))
            try await wait("explicit decoder completed witness") { !model.busy && model.witnessForRetention != nil }
            model.readCurrentContext(transport: StreamContextProbe().transport)
            let oldContext = model.currentContext!
            model.encoding = encoding == .utf16le ? .utf16be : .utf16le
            precondition(!model.reportAuthorized && model.report?.summary == finished.summary && !model.canSelect
                && !model.canContinue && model.witnessForRetention == nil && model.currentContext == nil && oldContext.model.closed)
            model.search()
            try await wait("replacement decoder observation") { !model.busy && model.reportAuthorized }
            precondition(model.report?.summary.request.encoding == model.encoding
                && model.report?.summary.identity != finished.summary.identity && probe.openCount == 2)
            model.close()
        }
        // Ordinal windows are new observations of current files, but keep the
        // explicit decoder while revoking the previous window's targets.
        do {
            let probe = StreamProbe(), model = AtlasWorkspaceStreamModel(transport: probe.catalogTransport, query: "old")
            probe.enableMatchWindows(); probe.enableRetainedContext()
            model.encoding = .utf16be; model.countAllMatches = true
            model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 93, access: nil)); model.search()
            try await wait("explicit decoder first ordinal window") { !model.busy && model.reportAuthorized }
            let first = model.report!
            precondition(first.summary.request.encoding == .utf16be && first.summary.request.pageStartAfter == 0
                && first.hits.count == 256 && model.canScanLater)
            model.scanLater()
            try await wait("explicit decoder later ordinal window") { !model.busy && model.reportAuthorized }
            let later = model.report!
            precondition(later.summary.request.encoding == .utf16be && later.summary.request.pageStartAfter == 256
                && later.summary.identity != first.summary.identity && later.hits.allSatisfy { $0.encoding == .utf16be }
                && model.canScanEarlier && !later.admits(first.target(for: first.hits[0])))
            model.scanEarlier()
            try await wait("explicit decoder earlier ordinal window") { !model.busy && model.reportAuthorized }
            precondition(model.report?.summary.request.encoding == .utf16be
                && model.report?.summary.request.pageStartAfter == 0 && probe.searchCount == 3)
            model.close()
        }
        // A decoder edit revokes an already entered batch before that old
        // reply can become an actionable result in the new query.
        do {
            let probe = StreamIncrementalProbe(), gate = ObservedReaderGate()
            probe.blockNextAdvance(gate)
            let model = AtlasWorkspaceStreamModel(transport: probe.transport, query: "old")
            model.encoding = .utf16le
            model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 94, access: nil)); model.search()
            try await wait("decoder edit during entered batch") { probe.advanceCount == 1 }
            model.encoding = .utf16be; gate.release()
            precondition(!model.reportAuthorized && model.witnessForRetention == nil)
            model.search()
            try await wait("new decoder after stale batch") { !model.busy && model.reportAuthorized }
            precondition(model.report?.summary.request.encoding == .utf16be
                && model.report?.hits.allSatisfy { $0.encoding == .utf16be } == true && probe.openCount == 2)
            model.close()
        }
        // Unsupported legacy transports reject explicit requests before any
        // scan; raw bytes do not inherit a previously selected text decoder.
        let legacyProbe = StreamProbe(), legacy = AtlasWorkspaceStreamModel(transport: legacyProbe.transport, query: "old")
        legacy.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 92, access: nil))
        try await wait("legacy decoder capability") { !legacy.busy && legacy.catalog != nil }
        legacy.encoding = .utf16le
        precondition(!legacy.supportsExplicitEncoding && !legacy.canSearch)
        legacy.search(); precondition(legacyProbe.searchCount == 0)
        legacy.mode = .hexBytes; legacy.queryText = "ff00"
        precondition(legacy.canSearch)
        legacy.search(); try await wait("raw query remains decoder independent") { !legacy.busy && legacy.reportAuthorized }
        precondition(legacy.report?.summary.request.encoding == .automatic && legacy.report?.hits.first?.encoding == nil)
        legacy.close()
    }

    private static func catalogWireTests() throws {
        let owner: UInt64 = 0xfedcba9876543210
        let catalog = try AtlasWorkspaceStreamCatalog.ready(owner: owner, root: StreamFixture.root)
        let request = try AtlasWorkspaceStreamRequest(needle: "old")
        func decode(_ value: [String: Any]) throws -> AtlasWorkspaceStreamPage {
            try .decode(StreamFixture.json(CatalogStreamFixture.page(value)), catalog: catalog,
                root: catalog.root, request: request, requireTerminal: true)
        }
        var value = CatalogStreamFixture.report(owner, 7, request, count: 2)
        var rows = value["hits"] as! [[String: Any]]
        rows[1]["file_id"] = "25001"; rows[1]["occurrence_id"] = "1"
        rows[1]["path"] = StreamFixture.path(Array("a.txt".utf8))
        value["hits"] = rows; value["matching_files"] = "2"; value["retained_matching_files"] = "2"
        value["retained_witness_bytes"] = "6"
        let page = try decode(value), report = try AtlasWorkspaceStreamReport(summary: page.summary, hits: page.hits)
        precondition(report.summary.cataloguedFiles == 25_001 && report.summary.complete)
        precondition(report.summary.identity.manifest == nil && report.summary.identity.layout == nil
            && report.hits.allSatisfy { $0.node == nil })
        precondition(report.hits[1].path.lexicographicallyPrecedes(report.hits[0].path),
            "Discovery order must not be confused with a lexical atlas manifest")
        let target = report.target(for: report.hits[1])
        let witnessWire = StreamFixture.witness(value, index: 1)
        _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(witnessWire), report: report,
            root: catalog.root, target: target)
        for (key, replacement) in [("revision", "2"), ("query_generation", "8")] {
            var stale = witnessWire; stale[key] = replacement
            rejects("catalog witness " + key) {
                _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(stale), report: report,
                    root: catalog.root, target: target)
            }
        }
        var fakeNode = value
        var fakeRows = rows; fakeRows[0]["node_ordinal"] = "0"; fakeNode["hits"] = fakeRows
        rejects("invented atlas membership") { _ = try decode(fakeNode) }
        for (key, replacement) in [("source_manifest", "1"), ("pending_catalogued_files", "25002"),
            ("catalogued_files", String(UInt64.max)), ("eligible_files", "25002")] {
            var invalid = value; invalid[key] = replacement
            rejects("progressive " + key) { _ = try decode(invalid) }
        }
        var falseComplete = value; falseComplete["discovery_more"] = true
        rejects("complete while discovery remains open") { _ = try decode(falseComplete) }
        var wrongOrder = value
        var inverted = rows; inverted[1]["file_id"] = "1"; wrongOrder["hits"] = inverted
        rejects("nonmonotonic discovery identities") {
            let page = try decode(wrongOrder)
            _ = try AtlasWorkspaceStreamReport(summary: page.summary, hits: page.hits)
        }
        let firstValue = CatalogStreamFixture.report(owner, 8, request,
            revision: 1, discovered: 20_001, pending: 1, terminal: false)
        let nextValue = CatalogStreamFixture.report(owner, 8, request,
            revision: 2, discovered: 25_001, pending: 1, terminal: false)
        let first = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(CatalogStreamFixture.progress(firstValue)),
            catalog: catalog, request: request)
        let next = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(CatalogStreamFixture.progress(nextValue)),
            catalog: catalog, request: request, previous: first)
        precondition(next.summary.discoveryMore && next.summary.pendingCataloguedFiles == 1)
        try next.validateTerminal(decode(CatalogStreamFixture.report(owner, 8, request)))
        rejects("discovery count regressed") {
            var regressed = firstValue; regressed["revision"] = "3"; regressed["progress_sequence"] = "3"
            _ = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(CatalogStreamFixture.progress(regressed)),
                catalog: catalog, request: request, previous: next)
        }
        let frozen = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(StreamFixture.catalog(owner)), owner: owner)
        rejects("progressive receipt admitted as a frozen manifest") {
            _ = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(CatalogStreamFixture.page(value)),
                catalog: frozen, root: frozen.root, request: request)
        }
        let expression = try AtlasWorkspaceStreamRequest(needle: "old path:src", mode: .expression)
        let expressionFirst = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(CatalogStreamFixture.progress(
            CatalogStreamFixture.report(owner, 9, expression, revision: 1, discovered: 20_001, pending: 1, terminal: false))),
            catalog: catalog, request: expression)
        let expressionNext = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(CatalogStreamFixture.progress(
            CatalogStreamFixture.report(owner, 9, expression, revision: 2, pending: 1, terminal: false))),
            catalog: catalog, request: expression, previous: expressionFirst)
        precondition(expressionNext.summary.expression?.scopeFiles == 25_000)

        // Empty discovery batches do not imply EOF or a complete zero-hit
        // result. Explicit empty type predicates still finish traversal.
        func withoutReads(_ value: [String: Any]) -> [String: Any] {
            var result = value
            for key in ["payload_bytes_read", "scanned_input_bytes", "read_calls", "peak_input_buffer_bytes"] {
                result[key] = "0"
            }
            return result
        }
        var emptyBatch = withoutReads(CatalogStreamFixture.progress(CatalogStreamFixture.report(owner, 10, request,
            revision: 1, discovered: 0, terminal: false, count: 0)))
        emptyBatch["command"] = "info"
        let emptyProgress = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(emptyBatch), catalog: catalog, request: request)
        precondition(emptyProgress.summary.discoveryMore && !emptyProgress.summary.complete && emptyProgress.page.hits.isEmpty)
        let emptyTerminal = try decode(withoutReads(CatalogStreamFixture.report(owner, 10, request,
            revision: 2, discovered: 0, count: 0)))
        try emptyProgress.validateTerminal(emptyTerminal)
        precondition(emptyTerminal.summary.complete && emptyTerminal.summary.cataloguedFiles == 0)
        let noTypes = try AtlasWorkspaceStreamRequest(needle: "old", fileScope: .init(extensions: []))
        var excluded = withoutReads(CatalogStreamFixture.report(owner, 11, noTypes, count: 0))
        excluded["eligible_files"] = "0"; excluded["excluded_files"] = "25001"; excluded["files_examined"] = "0"
        let noFiles = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(CatalogStreamFixture.page(excluded)),
            catalog: catalog, root: catalog.root, request: noTypes, requireTerminal: true)
        precondition(noFiles.summary.complete && noFiles.summary.searchedFiles == 0 && noFiles.summary.excludedFiles == 25_001)
        var switchedRoot = nextValue; switchedRoot["root_path"] = StreamFixture.path(Array("/different-project".utf8))
        switchedRoot["revision"] = "3"; switchedRoot["progress_sequence"] = "3"
        rejects("canonical root changed during discovery") {
            _ = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(CatalogStreamFixture.progress(switchedRoot)),
                catalog: catalog, request: request, previous: next)
        }
    }
    @MainActor private static func catalogModelTests() async throws {
        let probe = StreamProbe(), model = AtlasWorkspaceStreamModel(transport: probe.catalogTransport, query: "old")
        probe.enableRetainedContext()
        model.open(.init(root: "/selected-alias/", project: UUID(), browserOwner: 1, access: nil))
        precondition(model.canSearch && !model.busy && model.catalog?.progressive == true && probe.searchCount == 0)
        let gate = ObservedReaderGate(); probe.blockProgress(gate); model.search()
        try await wait("discovery beyond atlas prefix") { gate.entered && model.progress?.summary.cataloguedFiles == 25_001 }
        precondition(model.canStopAndKeep && !model.canSelect && model.progress?.page.hits.first?.node == nil)
        let progress = model.progress!, preview = AtlasWorkspaceStreamTarget(identity: progress.summary.identity,
            hit: progress.page.hits[0])
        model.select(.init(identity: progress.summary.identity, hit: progress.page.hits[1]))
        model.select(preview)
        precondition(model.searching && !model.stopping && probe.hitCount == 0 && probe.stopCount == 0
            && model.displayedWitness?.target == preview && model.displayedWitness?.text == "old"
            && model.witnessForRetention == nil && model.canReadCurrentContext)
        let contextProbe = StreamContextProbe()
        model.readCurrentContext(transport: contextProbe.transport)
        let context = model.currentContext!; context.start()
        try await wait("open a finalized result during discovery") { context.model.page != nil && !context.model.busy }
        precondition(model.searching && context.source.input.root == StreamFixture.root
            && context.model.searchSelection == NSRange(location: 1024, length: 3))
        model.stopAndKeep(); gate.release()
        try await wait("progressive stop retains pages") { !model.busy && model.reportAuthorized }
        let stopped = model.report!, target = stopped.target(for: stopped.hits[0])
        precondition(stopped.hits.count == 40 && stopped.summary.stop == "user-stopped"
            && stopped.summary.pendingCataloguedFiles == 1 && !stopped.summary.complete
            && model.catalog?.root == StreamFixture.root)
        precondition(target == preview && probe.hitCount == 1 && model.witnessForRetention?.target == target
            && model.currentContext === context && context.source.input.relativePath == target.hit.path)
        let cancellations = probe.cancelCount
        model.select(stopped.target(for: stopped.hits[1]))
        try await wait("another retained hit") { !model.busy && model.witness?.target.hit.index == 1 }
        precondition(probe.cancelCount == cancellations && model.currentContext == nil)
        model.select(target); try await wait("first retained hit") { !model.busy && model.witness?.target == target }
        model.readCurrentContext(transport: contextProbe.transport)
        let reopened = model.currentContext!; reopened.start()
        try await wait("read the accepted hit") { reopened.model.page != nil && !reopened.model.busy }
        contextProbe.change(); reopened.model.reopenCurrentFile()
        try await wait("changed progressive hit context") { !reopened.model.busy }
        precondition(reopened.model.externalContext == .changed && reopened.model.searchSelection == nil)

        model.search(); try await wait("fresh progressive query owner") { !model.busy && model.reportAuthorized }
        let replacement = model.report!
        precondition(replacement.summary.identity.owner != stopped.summary.identity.owner
            && replacement.summary.identity.generation > stopped.summary.identity.generation
            && replacement.summary.complete && !replacement.admits(target))
        let hits = probe.hitCount; model.select(target); precondition(probe.hitCount == hits)
        let obsolete = ObservedReaderGate(); probe.blockProgress(obsolete); model.search()
        try await wait("cancel progressive search") { obsolete.entered && model.progress != nil }
        model.select(target)
        precondition(model.previewTarget == nil && !model.canReadCurrentContext)
        let current = model.progress!
        model.select(.init(identity: current.summary.identity, hit: current.page.hits[0]))
        precondition(model.previewTarget != nil && model.canReadCurrentContext)
        model.cancel(); obsolete.release()
        precondition(model.previewTarget == nil && !model.canReadCurrentContext)
        try await wait("canceled progressive worker drains") { probe.activeCount == 0 }
        precondition(!model.canSelect && !model.reportAuthorized && model.progress == nil)
        probe.poisonProgress(); model.search()
        try await wait("invalid progressive scope refused") { !model.busy }
        precondition(!model.reportAuthorized && model.notice.contains("could not be verified"))
        model.clear(); precondition(model.report == nil && model.witness == nil && model.canSearch)
        model.close(); try await wait("progressive query owners retired") { probe.closedCount == probe.createCount }
    }
    private static func discoveryPolicyWireTests() throws {
        let owner: UInt64 = 0xfedcba9876543210
        let catalog = try AtlasWorkspaceStreamCatalog.ready(owner: owner, root: StreamFixture.root)
        let ordinary = try AtlasWorkspaceStreamRequest(needle: "old")
        let included = try AtlasWorkspaceStreamRequest(needle: "old", discoveryPolicy: .includeExcluded)
        precondition(ordinary != included)
        #if canImport(CryptoKit)
        let visible = try AtlasSearchPathScope(visiblePaths: [Array("src/main.rs".utf8)])
        rejects("broadened frozen visible membership") {
            _ = try AtlasWorkspaceStreamRequest(needle: "old", pathScope: visible, discoveryPolicy: .includeExcluded)
        }
        #endif
        let value = CatalogStreamFixture.report(owner, 7, included, count: 2)
        let page = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(CatalogStreamFixture.page(value)),
            catalog: catalog, root: catalog.root, request: included, requireTerminal: true)
        let report = try AtlasWorkspaceStreamReport(summary: page.summary, hits: page.hits)
        let target = report.target(for: report.hits[0])
        let witness = StreamFixture.witness(value, index: 0)
        _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(witness), report: report,
            root: catalog.root, target: target)
        for fault in ["narrower-policy", "legacy-policy", "unknown-policy", "missing-disabled", "enabled", "rule-evidence"] {
            var bad = value, badWitness = witness
            switch fault {
            case "narrower-policy":
                bad["discovery_policy"] = ordinary.discoveryPolicy.wireName
                badWitness["discovery_policy"] = ordinary.discoveryPolicy.wireName
            case "legacy-policy":
                bad["discovery_policy"] = "product-defaults/no-rule-files-v1"
                badWitness["discovery_policy"] = "product-defaults/no-rule-files-v1"
            case "unknown-policy":
                bad["discovery_policy"] = "future-policy"; badWitness["discovery_policy"] = "future-policy"
            case "missing-disabled":
                bad.removeValue(forKey: "rule_files_enabled"); badWitness.removeValue(forKey: "rule_files_enabled")
            case "enabled":
                bad["rule_files_enabled"] = true; badWitness["rule_files_enabled"] = true
            default:
                bad["rule_policy"] = [:] as [String: Any]; badWitness["rule_policy"] = [:] as [String: Any]
            }
            rejects("included search receipt " + fault) {
                _ = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(CatalogStreamFixture.page(bad)),
                    catalog: catalog, root: catalog.root, request: included, requireTerminal: true)
            }
            rejects("included retained witness " + fault) {
                _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(badWitness), report: report,
                    root: catalog.root, target: target)
            }
        }
        rejects("unrequested broad search receipt") {
            _ = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(CatalogStreamFixture.page(value)),
                catalog: catalog, root: catalog.root, request: ordinary, requireTerminal: true)
        }
        var pending = CatalogStreamFixture.report(owner, 7, included, revision: 1,
            discovered: 20_001, pending: 1, terminal: false)
        pending["discovery_policy"] = ordinary.discoveryPolicy.wireName
        rejects("narrower progressive search receipt") {
            _ = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(CatalogStreamFixture.progress(pending)),
                catalog: catalog, request: included)
        }
    }
    @MainActor private static func discoveryPolicyModelTests() async throws {
        let probe = StreamProbe(), model = AtlasWorkspaceStreamModel(transport: probe.catalogTransport, query: "old")
        model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 1, access: nil))
        precondition(model.supportsDiscoveryPolicy && model.discoveryPolicy == .repositoryRules)
        model.search()
        try await wait("default-policy search") { !model.busy && model.reportAuthorized }
        let previous = model.report!, target = previous.target(for: previous.hits[0])
        model.select(target)
        try await wait("default-policy retained witness") { !model.busy && model.witness != nil }
        let originalHex = model.witness!.originalHex
        model.discoveryPolicy = .includeExcluded
        precondition(model.report?.summary.identity == previous.summary.identity
            && model.witness?.originalHex == originalHex && !model.reportAuthorized
            && !model.canSelect && !model.canReadCurrentContext && model.canSearch)
        let hits = probe.hitCount
        model.select(target); precondition(probe.hitCount == hits)
        model.search()
        try await wait("included-policy search") { !model.busy && model.reportAuthorized }
        precondition(model.report?.summary.request.discoveryPolicy == .includeExcluded
            && model.report?.summary.identity.owner != previous.summary.identity.owner)
        model.refreshCatalog()
        precondition(model.discoveryPolicy == .includeExcluded && model.canSearch && model.report == nil)
        model.search()
        try await wait("included policy survives reset") { !model.busy && model.reportAuthorized }
        precondition(model.report?.summary.request.discoveryPolicy == .includeExcluded)
        model.close()
        try await wait("policy query owners retired") { probe.closedCount == probe.createCount }

        let legacyProbe = StreamProbe()
        let legacy = AtlasWorkspaceStreamModel(transport: legacyProbe.transport, query: "old")
        legacy.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 1, access: nil))
        try await wait("legacy catalog ready") { !legacy.busy }
        legacy.discoveryPolicy = .includeExcluded
        precondition(!legacy.supportsDiscoveryPolicy && !legacy.canSearch && legacyProbe.searchCount == 0)
        legacy.close()
    }
    private static func matchWindowWireTests() throws {
        let owner: UInt64 = 0xfedcba9876543210
        let catalog = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(StreamFixture.catalog(owner)), owner: owner)
        let request = try AtlasWorkspaceStreamRequest(needle: "old", maximumMatches: 2, pageStartAfter: 3)
        func decode(_ value: [String: Any], selected: AtlasWorkspaceStreamRequest? = nil) throws -> AtlasWorkspaceStreamPage {
            try .decode(StreamFixture.json(StreamFixture.page(value)), catalog: catalog, root: catalog.root,
                request: selected ?? request, requireTerminal: true)
        }
        let finalWire = StreamFixture.matchWindow(owner, 9, request, total: 5)
        let final = try decode(finalWire)
        precondition(final.summary.complete && final.summary.truncated && !final.summary.pageHasMoreMatches)
        precondition(final.summary.skippedMatches == 3 && final.summary.nextStartAfter == nil)
        precondition(final.hits.map(\.occurrence) == [4, 5])
        let report = try AtlasWorkspaceStreamReport(summary: final.summary, hits: final.hits)
        let target = report.target(for: final.hits[0])
        _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(StreamFixture.witness(finalWire, index: 0)),
            report: report, root: catalog.root, target: target)
        var wrongWitness = StreamFixture.witness(finalWire, index: 0)
        wrongWitness["page_start_after"] = "0"
        rejects("witness from another match window") {
            _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(wrongWitness),
                report: report, root: catalog.root, target: target)
        }
        let more = try decode(StreamFixture.matchWindow(owner, 10, request, total: 6))
        precondition(!more.summary.complete && more.summary.pageHasMoreMatches && more.summary.nextStartAfter == 5)
        let counted = try AtlasWorkspaceStreamRequest(needle: "old", maximumMatches: 2,
            countAllMatches: true, pageStartAfter: 3)
        let countedPage = try decode(StreamFixture.matchWindow(owner, 11, counted, total: 99), selected: counted)
        precondition(countedPage.summary.complete && countedPage.summary.matchCountComplete
            && countedPage.summary.pageHasMoreMatches && countedPage.summary.matchesSeen == 99)
        let beyond = try AtlasWorkspaceStreamRequest(needle: "old", maximumMatches: 2,
            pageStartAfter: 9_007_199_254_740_993)
        let empty = try decode(StreamFixture.matchWindow(owner, 12, beyond, total: 5), selected: beyond)
        precondition(empty.hits.isEmpty && empty.summary.complete && empty.summary.skippedMatches == 5
            && !empty.summary.pageHasMoreMatches)
        rejects("overflowing match window") {
            _ = try AtlasWorkspaceStreamRequest(needle: "old", pageStartAfter: UInt64.max)
        }
        for (key, replacement) in [("page_start_after", "03" as Any), ("page_start_after", "2" as Any),
            ("skipped_matches", "2" as Any), ("page_has_more_matches", true as Any)] {
            var invalid = finalWire; invalid[key] = replacement
            rejects("changed match window " + key) { _ = try decode(invalid) }
        }
        for key in ["page_start_after", "skipped_matches", "page_has_more_matches"] {
            var invalid = finalWire; invalid.removeValue(forKey: key)
            rejects("incomplete match-window metadata") { _ = try decode(invalid) }
        }
        var legacy = finalWire
        for key in ["page_start_after", "skipped_matches", "page_has_more_matches"] { legacy.removeValue(forKey: key) }
        rejects("legacy reply cannot authorize a later scan") { _ = try decode(legacy) }

        // A budget stop before the skip is exhausted is partial, never an
        // exhaustive empty result. Earlier matches still contribute to counts.
        let pending = try AtlasWorkspaceStreamRequest(needle: "old",
            maximumScanBytes: StreamFixture.length, maximumMatches: 2, pageStartAfter: 8)
        var limited = StreamFixture.matchWindow(owner, 13, pending, total: 3)
        limited["search_complete"] = false; limited["match_count_complete"] = false
        limited["incomplete_files"] = "1"; limited["stop_reason"] = "byte-limit"
        let partial = try decode(limited, selected: pending)
        precondition(partial.hits.isEmpty && !partial.summary.complete && partial.summary.skippedMatches == 3)
        precondition(!partial.summary.pageHasMoreMatches && partial.summary.nextStartAfter == nil)

        // The lookahead can occur in another file with no retained rows.
        let first = try AtlasWorkspaceStreamRequest(needle: "old", maximumMatches: 2)
        var crossFile = StreamFixture.matchWindow(owner, 14, first, total: 3)
        var twoFiles = StreamFixture.catalog(owner)
        twoFiles["catalogued_files"] = "2"; twoFiles["workspace_files"] = "2"
        let catalog2 = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(twoFiles), owner: owner)
        crossFile["catalogued_files"] = "2"; crossFile["files_examined"] = "2"
        crossFile["matching_files"] = "2"; crossFile["retained_matching_files"] = "1"
        let crossPage = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(crossFile)),
            catalog: catalog2, root: catalog2.root, request: first, requireTerminal: true)
        precondition(crossPage.summary.matchingFiles == 2 && crossPage.summary.retainedMatchingFiles == 1
            && crossPage.summary.pageHasMoreMatches)
    }
    private static func wireTests() throws {
        let owner: UInt64 = 0xfedcba9876543210
        let request = try AtlasWorkspaceStreamRequest(needle: "old")
        let catalog = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(StreamFixture.catalog(owner)), owner: owner)
        let base = StreamFixture.report(owner, 1, request)
        func page(_ value: [String: Any], previous: AtlasWorkspaceStreamSummary? = nil, offset: UInt64 = 0) throws -> AtlasWorkspaceStreamPage {
            try .decode(StreamFixture.json(value), catalog: catalog, root: catalog.root, request: request,
                previous: previous, offset: offset)
        }
        let first = try page(StreamFixture.page(base)), tail = try page(StreamFixture.page(base, offset: 32), previous: first.summary, offset: 32)
        let report = try AtlasWorkspaceStreamReport(summary: first.summary, hits: first.hits + tail.hits)
        precondition(report.hits.count == 40 && first.next == 32 && tail.next == nil)
        precondition(report.hits[0].path.contains(255) && report.hits[0].range.start > 1024 * 1024)
        precondition(report.summary.complete && report.summary.excludedEntries == 2)
        let target = report.target(for: report.hits[0])
        let witnessJSON = StreamFixture.witness(base, index: 0)
        let witness = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(witnessJSON), report: report,
            root: catalog.root, target: target)
        precondition(witness.text == "old" && witness.originalHex == "6f6c64")
        var explicitAll = base
        explicitAll.merge(StreamFixture.scope(request), uniquingKeysWith: { _, next in next })
        let explicitPage = try page(StreamFixture.page(explicitAll))
        precondition(explicitPage.summary == first.summary && explicitPage.hits == first.hits,
            "The new all-files scope echo preserves legacy result semantics")
        _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(StreamFixture.witness(explicitAll, index: 0)),
            report: report, root: catalog.root, target: target)

        for (key, value) in [("owner", "1" as Any), ("source_manifest", "2" as Any), ("layout_revision", "2" as Any),
            ("scope", "visible" as Any), ("needle", "new" as Any), ("retained_hits", "040" as Any),
            ("files_examined", 1 as Any), ("unavailable_files", "1" as Any), ("search_complete", false as Any),
            ("truncated", true as Any), ("matches_seen", "41" as Any), ("retained_witness_bytes", "120" as Any),
            ("capture_sha256", String(repeating: "a", count: 64) as Any)] {
            var bad = StreamFixture.page(base); bad[key] = value
            rejects("report " + key) { _ = try page(bad) }
        }
        var wrongRoot = StreamFixture.page(base); wrongRoot["root_path"] = StreamFixture.path(Array("/other".utf8))
        rejects("root binding") { _ = try page(wrongRoot) }
        var stale = StreamFixture.page(base, offset: 32); stale["query_generation"] = "2"; stale["last_attempt"] = "2"
        rejects("mixed page generations") { _ = try page(stale, previous: first.summary, offset: 32) }
        var missingNull = StreamFixture.page(base); missingNull.removeValue(forKey: "stop_reason")
        rejects("missing nullable stop") { _ = try page(missingNull) }
        var short = StreamFixture.page(base); short["hits"] = Array(first.hits.dropLast().map { _ in [String: Any]() })
        rejects("short page") { _ = try page(short) }
        for badPath in [[UInt8]([46, 46, 47, 120]), [47, 120], [120, 0], [120, 47, 47, 121]] {
            var bad = StreamFixture.page(base), rows = bad["hits"] as! [[String: Any]]
            rows[0]["path"] = StreamFixture.path(badPath); bad["hits"] = rows
            rejects("unsafe raw relative path") { _ = try page(bad) }
        }
        for (key, value) in [("text", "new" as Any), ("original_hex", "6e6577" as Any),
            ("witness_sha256", String(repeating: "c", count: 64) as Any), ("source_revision", "2" as Any)] {
            var bad = witnessJSON, row = bad["hit"] as! [String: Any]; row[key] = value; bad["hit"] = row
            rejects("witness " + key) { _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(bad),
                report: report, root: catalog.root, target: target) }
        }
        var readingWitness = witnessJSON; readingWitness["additional_source_bytes_read"] = "1"
        rejects("witness reread") { _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(readingWitness),
            report: report, root: catalog.root, target: target) }
        for query in ["", "a\0b", String(repeating: "x", count: 1025)] {
            rejects("invalid needle") { _ = try AtlasWorkspaceStreamRequest(needle: query) }
        }
        let composed = try AtlasWorkspaceStreamRequest(needle: "é"), decomposed = try AtlasWorkspaceStreamRequest(needle: "e\u{301}")
        precondition(composed != decomposed)

        for encoding in AtlasObservedReaderEncoding.allCases {
            let unicode = try AtlasWorkspaceStreamRequest(needle: "é😀\u{feff}")
            let wire = StreamFixture.report(owner, 7, unicode, count: 1, encoding: encoding)
            let decoded = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(wire)),
                catalog: catalog, root: catalog.root, request: unicode)
            let unicodeReport = try AtlasWorkspaceStreamReport(summary: decoded.summary, hits: decoded.hits)
            let hit = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(StreamFixture.witness(wire, index: 0)),
                report: unicodeReport, root: catalog.root, target: unicodeReport.target(for: decoded.hits[0]))
            precondition(hit.text.utf8.elementsEqual(unicode.needle.utf8))
            let input = try AtlasObservedReaderInput(root: catalog.root, relativePath: [120])
            let bytes = AtlasObservedReaderSearchRequest.originalBytes(unicode.needle, encoding: encoding)
            let match = try AtlasObservedReaderExternalMatch(input: input, range: .init(start: 0, end: UInt64(bytes.count)),
                encoding: encoding, text: unicode.needle, originalHex: ObservedReaderFixture.hex(bytes))
            let contextRequest = try match.request()
            let rawPage = ObservedReaderFixture.page(44, input, 1, contextRequest, length: UInt64(bytes.count),
                text: unicode.needle, originalHex: ObservedReaderFixture.hex(bytes))
            let context = try AtlasObservedReaderPage.decode(StreamFixture.json(rawPage), handle: 44, input: input, request: contextRequest)
            precondition(match.verify(context: context) == .verified(selection: NSRange(location: 0, length: unicode.needle.utf16.count)))
            let otherInput = try AtlasObservedReaderInput(root: catalog.root, relativePath: [121])
            let otherMatch = try AtlasObservedReaderExternalMatch(input: otherInput, range: match.range,
                encoding: encoding, text: unicode.needle, originalHex: match.originalHex)
            precondition(otherMatch.verify(context: context) == .unavailable)
        }
        for stop in ["match-limit", "byte-limit", "read-call-limit"] {
            let limits = try AtlasWorkspaceStreamRequest(needle: "old",
                maximumScanBytes: StreamFixture.length + (stop == "read-call-limit" ? 1024 : 0),
                maximumMatches: 2, maximumReadCalls: 256)
            var limited = StreamFixture.report(owner, 11, limits, count: 2), rows = limited["hits"] as! [[String: Any]]
            for index in rows.indices {
                rows[index]["file_state"] = stop; rows[index]["file_complete"] = false
                if stop != "match-limit" {
                    rows[index]["observed_length"] = String(StreamFixture.length + 1024)
                    rows[index]["final_observed_length"] = String(StreamFixture.length + 1024)
                }
            }
            limited["hits"] = rows; limited["stop_reason"] = stop; limited["search_complete"] = false
            limited["incomplete_files"] = "1"; limited["truncated"] = stop == "match-limit"
            limited["matches_seen"] = stop == "match-limit" ? "3" : "2"
            let decoded = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(limited)),
                catalog: catalog, root: catalog.root, request: limits)
            precondition(!decoded.summary.complete && decoded.summary.truncated == (stop == "match-limit"))
        }
        var incomplete = StreamFixture.report(owner, 8, request, count: 0)
        incomplete["incomplete_files"] = "1"; incomplete["unsupported_files"] = "1"; incomplete["search_complete"] = false
        let incompletePage = try page(StreamFixture.page(incomplete))
        precondition(!incompletePage.summary.complete && incompletePage.summary.unsupportedFiles == 1 && incompletePage.hits.isEmpty)
        let empty = try page(StreamFixture.page(StreamFixture.report(owner, 9, request, count: 0)))
        precondition(empty.summary.complete && empty.hits.isEmpty)
        for consistency in ["changed-during-read", "metadata-unavailable"] {
            var changed = StreamFixture.report(owner, 10, request, count: 1), rows = changed["hits"] as! [[String: Any]]
            rows[0]["consistency"] = consistency; rows[0]["file_complete"] = false
            rows[0]["final_observed_length"] = "1" // Retained original range can exceed final live length.
            changed["hits"] = rows; changed["incomplete_files"] = "1"; changed["search_complete"] = false
            let accepted = try page(StreamFixture.page(changed))
            precondition(accepted.hits[0].finalLength == 1 && !accepted.hits[0].complete)
        }
    }

    private static func scopeWireTests() throws {
        let owner: UInt64 = 0xfedcba9876543210
        let types = try AtlasSearchFileScope(extensions: ["TXT"])
        let folder = try AtlasSearchPathScope(kind: .directory, path: "src")
        let request = try AtlasWorkspaceStreamRequest(needle: "old", fileScope: types, pathScope: folder)
        var catalogWire = StreamFixture.catalog(owner)
        catalogWire["catalogued_files"] = "3"; catalogWire["workspace_files"] = "3"
        let catalog = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(catalogWire), owner: owner)
        var base = StreamFixture.report(owner, 1, request, count: 1)
        base["catalogued_files"] = "3"
        base.merge(StreamFixture.scope(request, catalogued: 3, eligible: 1), uniquingKeysWith: { _, next in next })
        func page(_ value: [String: Any], request selected: AtlasWorkspaceStreamRequest? = nil) throws -> AtlasWorkspaceStreamPage {
            try .decode(StreamFixture.json(StreamFixture.page(value)), catalog: catalog, root: catalog.root, request: selected ?? request)
        }
        let accepted = try page(base)
        precondition(accepted.summary.complete && accepted.summary.eligibleFiles == 1 && accepted.summary.excludedFiles == 2)
        precondition(accepted.summary.examinedFiles == 1 && accepted.summary.unexaminedFiles == 0
            && accepted.hits[0].path.contains(255), "Scoped admission preserves native filename bytes")
        let report = try AtlasWorkspaceStreamReport(summary: accepted.summary, hits: accepted.hits)
        let target = report.target(for: report.hits[0]), witness = StreamFixture.witness(base, index: 0)
        _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(witness), report: report, root: catalog.root, target: target)
        for (key, value) in [("scope_path", "src-old" as Any), ("scope_path_hex", "7372632d6f6c64" as Any),
            ("scope_path_kind", "workspace" as Any), ("search_scope", "all" as Any),
            ("scope_extensions", "rs" as Any), ("scope_filenames", "cargo.toml" as Any),
            ("case_sensitive", false as Any), ("eligible_files", "01" as Any),
            ("eligible_files", "2" as Any), ("excluded_files", "1" as Any)] {
            var bad = base; bad[key] = value
            rejects("scope receipt " + key) { _ = try page(bad) }
            var badWitness = witness; badWitness[key] = value
            rejects("scope witness " + key) {
                _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(badWitness), report: report,
                    root: catalog.root, target: target)
            }
        }
        for key in ["scope_path", "search_scope", "eligible_files", "case_sensitive"] {
            var bad = base; bad.removeValue(forKey: key)
            rejects("missing scope field") { _ = try page(bad) }
        }
        var legacy = base
        for key in StreamFixture.scope(request).keys { legacy.removeValue(forKey: key) }
        rejects("legacy envelope cannot widen a selected scope") { _ = try page(legacy) }
        for raw in [Array("src-old/file.txt".utf8), Array("src/file.rs".utf8), Array("other/file.txt".utf8)] {
            var bad = base, rows = base["hits"] as! [[String: Any]]
            rows[0]["path"] = StreamFixture.path(raw); bad["hits"] = rows
            rejects("returned row outside selected scope") { _ = try page(bad) }
        }
        let exact = try AtlasWorkspaceStreamRequest(needle: "old", fileScope: types,
            pathScope: .init(kind: .file, path: "src/file.txt"))
        var exactWire = base, exactRows = base["hits"] as! [[String: Any]]
        exactRows[0]["path"] = StreamFixture.path(Array("src/file.txt".utf8)); exactWire["hits"] = exactRows
        exactWire.merge(StreamFixture.scope(exact, catalogued: 3, eligible: 1), uniquingKeysWith: { _, next in next })
        let exactPage = try page(exactWire, request: exact)
        precondition(exactPage.summary.complete)
        exactRows[0]["path"] = StreamFixture.path(Array("src/file.txt/child.txt".utf8)); exactWire["hits"] = exactRows
        rejects("exact file is not directory prefix") { _ = try page(exactWire, request: exact) }
        let composed = try AtlasWorkspaceStreamRequest(needle: "old", pathScope: .init(kind: .file, path: "é.txt"))
        let decomposed = try AtlasWorkspaceStreamRequest(needle: "old", pathScope: .init(kind: .file, path: "e\u{301}.txt"))
        precondition(composed != decomposed, "Scope equality must preserve Unix spelling")

        let noTypes = try AtlasWorkspaceStreamRequest(needle: "old", fileScope: .init(extensions: []), pathScope: folder)
        var empty = StreamFixture.report(owner, 2, noTypes, count: 0)
        empty["catalogued_files"] = "3"; empty["files_examined"] = "0"
        for key in ["payload_bytes_read", "scanned_input_bytes", "read_calls", "peak_input_buffer_bytes"] { empty[key] = "0" }
        empty.merge(StreamFixture.scope(noTypes, catalogued: 3, eligible: 0), uniquingKeysWith: { _, next in next })
        let zero = try page(empty, request: noTypes)
        precondition(zero.summary.complete && zero.summary.eligibleFiles == 0 && zero.summary.excludedFiles == 3
            && zero.summary.readCalls == 0 && zero.hits.isEmpty, "An empty custom scope does no reads")

        let progressiveCatalog = try AtlasWorkspaceStreamCatalog.decode(
            StreamFixture.json(StreamProgressFixture.catalog(owner)), owner: owner)
        let progressWire = StreamProgressFixture.progress(owner, 3, request, sequence: 1)
        let progress = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(progressWire),
            catalog: progressiveCatalog, request: request)
        let terminalWire = StreamProgressFixture.report(owner, 3, request, stopped: true)
        let terminal = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(terminalWire)),
            catalog: progressiveCatalog, root: progressiveCatalog.root, request: request, requireTerminal: true)
        try progress.validateTerminal(terminal)
        precondition(terminal.summary.eligibleFiles == 2 && terminal.summary.unexaminedFiles == 1
            && terminal.summary.stop == "user-stopped", "Stop keeps scoped finalized-file evidence")
        var widened = progressWire; widened["scope_path_kind"] = "workspace"
        rejects("scope change during progressive delivery") {
            _ = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(widened),
                catalog: progressiveCatalog, request: request)
        }

        #if canImport(CryptoKit)
        let raw = accepted.hits[0].path
        let visible = try AtlasWorkspaceStreamRequest(needle: "old", fileScope: types,
            pathScope: .init(visiblePaths: [raw, Array("absent.txt".utf8)]))
        var visibleWire = base
        visibleWire["search_complete"] = false
        visibleWire.merge(StreamFixture.scope(visible, catalogued: 3, eligible: 1, missing: 1),
            uniquingKeysWith: { _, next in next })
        let incomplete = try page(visibleWire, request: visible)
        precondition(!incomplete.summary.complete && incomplete.summary.missingVisibleFiles == 1)
        visibleWire["search_complete"] = true
        rejects("missing visible member cannot be complete") { _ = try page(visibleWire, request: visible) }
        visibleWire["search_complete"] = false; visibleWire["scope_region_sha256"] = String(repeating: "0", count: 64)
        rejects("changed visible membership") { _ = try page(visibleWire, request: visible) }
        #endif
    }

    private static func countedWireTests() throws {
        let owner: UInt64 = 0xfedcba9876543210
        let request = try AtlasWorkspaceStreamRequest(needle: "old", maximumMatches: 2, countAllMatches: true)
        let bounded = try AtlasWorkspaceStreamRequest(needle: "old", maximumMatches: 2)
        precondition(!bounded.countAllMatches && request != bounded,
            "Full counting is an explicit immutable request option")
        let catalog = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(StreamProgressFixture.catalog(owner)), owner: owner)
        let base = StreamFixture.counted(StreamProgressFixture.report(owner, 7, request,
            stopped: false, count: 2), matches: 2_000, matchingFiles: 2)
        func page(_ value: [String: Any], selected: AtlasWorkspaceStreamRequest? = nil) throws -> AtlasWorkspaceStreamPage {
            try .decode(StreamFixture.json(StreamFixture.page(value)), catalog: catalog, root: catalog.root,
                request: selected ?? request, requireTerminal: true)
        }
        func report(_ value: [String: Any]) throws -> AtlasWorkspaceStreamReport {
            let decoded = try page(value)
            return try .init(summary: decoded.summary, hits: decoded.hits)
        }
        let accepted = try report(base)
        precondition(accepted.summary.complete && accepted.summary.matchCountComplete && accepted.summary.truncated)
        precondition(accepted.summary.matchesSeen == 2_000 && accepted.summary.matchingFiles == 2
            && accepted.summary.retainedMatchingFiles == 1 && accepted.hits.count == 2,
            "Later files count even when the retained result inventory is already full")
        precondition(accepted.summary.countLabel == "2000 matches in 2 observed files; first 2 retained")
        precondition(accepted.summary.coverage.contains("counts include omitted matches"))
        let target = accepted.target(for: accepted.hits[0]), witness = StreamFixture.witness(base, index: 0)
        _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(witness), report: accepted,
            root: catalog.root, target: target)
        rejects("Counted reply cannot change a bounded request") { _ = try page(base, selected: bounded) }
        for (key, value) in [("count_all_matches", false as Any), ("count_all_matches", "true" as Any),
            ("match_count_complete", false as Any), ("match_count_complete", NSNull() as Any),
            ("retained_matching_files", "0" as Any), ("retained_matching_files", "2" as Any),
            ("retained_matching_files", "01" as Any), ("matching_files", "3" as Any),
            ("matches_seen", "1" as Any), ("matches_seen", String(UInt64.max) as Any),
            ("truncated", false as Any), ("stop_reason", "match-limit" as Any)] {
            var bad = base; bad[key] = value
            rejects("Counted report \(key)") { _ = try report(bad) }
        }
        let extensionFields = ["count_all_matches", "match_count_complete", "retained_matching_files"]
        for key in extensionFields {
            var bad = base; bad.removeValue(forKey: key)
            rejects("Incomplete count extension \(key)") { _ = try report(bad) }
            var badHit = witness; badHit.removeValue(forKey: key)
            rejects("Counted witness omitted \(key)") {
                _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(badHit), report: accepted,
                    root: catalog.root, target: target)
            }
            badHit = witness; badHit[key] = key == "retained_matching_files" ? "2" as Any : false as Any
            rejects("Counted witness changed \(key)") {
                _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(badHit), report: accepted,
                    root: catalog.root, target: target)
            }
        }

        // Older bounded-mode receipts remain valid, but an absent or partial
        // extension cannot silently turn a requested full count into that mode.
        let legacy = StreamProgressFixture.report(owner, 8, bounded, stopped: false, count: 2)
        let legacyPage = try page(legacy, selected: bounded)
        precondition(legacyPage.summary.matchCountComplete && legacyPage.summary.retainedMatchingFiles == 1)
        rejects("Counted request accepted a legacy receipt") { _ = try page(legacy) }
        var explicitBounded = legacy
        explicitBounded["count_all_matches"] = false; explicitBounded["match_count_complete"] = true
        explicitBounded["retained_matching_files"] = "1"
        let explicitPage = try page(explicitBounded, selected: bounded)
        precondition(explicitPage.summary == legacyPage.summary)
        for key in extensionFields {
            var partial = explicitBounded; partial.removeValue(forKey: key)
            rejects("Partial bounded count extension") { _ = try page(partial, selected: bounded) }
        }
        var widened = explicitBounded
        widened["matches_seen"] = "2000"; widened["truncated"] = true
        rejects("Legacy mode cannot silently count beyond its result limit") { _ = try page(widened, selected: bounded) }

        let progressWire = StreamFixture.counted(StreamProgressFixture.progress(owner, 7, request,
            sequence: 1, count: 2), matches: 1_000, matchingFiles: 1)
        let progress = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(progressWire), catalog: catalog, request: request)
        precondition(progress.summary.truncated && !progress.summary.complete && !progress.summary.matchCountComplete)
        precondition(progress.countLabel.contains("1000 matches so far") && progress.page.hits.count == 2)
        try progress.validateTerminal(page(base))
        var falseComplete = progressWire; falseComplete["match_count_complete"] = true
        rejects("Provisional full count cannot claim completion") {
            _ = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(falseComplete), catalog: catalog, request: request)
        }
        var regressed = base; regressed["matches_seen"] = "999"
        rejects("Terminal count regressed below finalized progress") { try progress.validateTerminal(page(regressed)) }

        let stoppedWire = StreamFixture.counted(StreamProgressFixture.report(owner, 7, request,
            stopped: true, count: 2), matches: 1_000, matchingFiles: 1)
        let stopped = try report(stoppedWire)
        try progress.validateTerminal(page(stoppedWire))
        precondition(stopped.summary.truncated && !stopped.summary.matchCountComplete
            && stopped.summary.countLabel.hasPrefix("At least 1000 matches")
            && stopped.summary.stop == "user-stopped")
        var budget = stoppedWire
        budget["stop_reason"] = "byte-limit"
        budget["payload_bytes_read"] = String(request.maximumScanBytes)
        budget["scanned_input_bytes"] = String(request.maximumScanBytes)
        budget["read_calls"] = String(request.maximumScanBytes / 16_384)
        let limited = try report(budget)
        precondition(!limited.summary.matchCountComplete && limited.summary.countLabel.hasPrefix("At least"))
        budget["match_count_complete"] = true
        rejects("Byte-limited count cannot claim exact totals") { _ = try report(budget) }
    }

    @MainActor private static func countedModelTests() async throws {
        let probe = StreamProbe(), model = AtlasWorkspaceStreamModel(transport: probe.progressiveTransport, query: "old")
        precondition(!model.countAllMatches)
        model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 1, access: nil))
        try await wait("counted catalog") { !model.busy && model.catalog != nil }
        model.countAllMatches = true
        let gate = ObservedReaderGate(); probe.blockProgress(gate); model.search()
        try await wait("counting beyond retained rows") { gate.entered && model.progress?.summary.matchesSeen == 1_000 }
        precondition(model.progress?.summary.request.countAllMatches == true
            && model.progress?.summary.retainedHits == 256 && !model.canSelect)
        gate.release()
        try await wait("complete counted inventory") { !model.busy && model.reportAuthorized }
        let accepted = model.report!
        precondition(accepted.summary.matchCountComplete && accepted.summary.matchesSeen == 2_000
            && accepted.summary.matchingFiles == 2 && accepted.summary.retainedMatchingFiles == 1
            && accepted.hits.count == 256 && probe.pageCount == 7)
        model.select(accepted.target(for: accepted.hits[0]))
        try await wait("counted retained literal") { !model.busy && model.witness != nil }
        model.countAllMatches = false
        precondition(model.report == nil && model.witness == nil && !model.canSelect,
            "Changing the counting policy revokes prior evidence and selection authority")

        model.countAllMatches = true
        let obsolete = ObservedReaderGate(); probe.blockProgress(obsolete); model.search()
        try await wait("obsolete counted progress") { obsolete.entered && model.progress != nil }
        model.countAllMatches = false
        precondition(!model.busy && model.progress == nil && model.report == nil)
        obsolete.release(); try await wait("counted worker drain") { probe.activeCount == 0 }
        await Task.yield(); precondition(model.report == nil && model.progress == nil)
        model.search(); try await wait("bounded search after policy change") { !model.busy && model.reportAuthorized }
        precondition(model.report?.summary.request.countAllMatches == false && model.report?.hits.count == 40)
        model.close(); try await wait("counted owners retired") { probe.closedCount == probe.createCount }
    }

    private static func progressWireTests() throws {
        let owner: UInt64 = 0xfedcba9876543210
        let request = try AtlasWorkspaceStreamRequest(needle: "old")
        let catalog = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(StreamProgressFixture.catalog(owner)), owner: owner)
        func progress(_ object: [String: Any], previous: AtlasWorkspaceStreamProgress? = nil) throws -> AtlasWorkspaceStreamProgress {
            try .decode(StreamFixture.json(object), catalog: catalog, request: request, previous: previous)
        }
        func terminal(_ object: [String: Any], required: Bool = true) throws -> AtlasWorkspaceStreamPage {
            try .decode(StreamFixture.json(StreamFixture.page(object)), catalog: catalog, root: catalog.root,
                request: request, requireTerminal: required)
        }
        let initialWire = StreamProgressFixture.progress(owner, 7, request,
            sequence: 1, count: 0, examined: 0, payload: 16_384)
        let initial = try progress(initialWire)
        precondition(initial.page.hits.isEmpty && initial.summary.examinedFiles == 0 && initial.summary.payloadBytes == 16_384)
        precondition(!initial.summary.complete && initial.summary.unexaminedFiles == 2)
        let middleWire = StreamProgressFixture.progress(owner, 7, request, sequence: 2)
        let middle = try progress(middleWire, previous: initial)
        precondition(middle.page.hits.count == 32 && middle.summary.retainedHits == 40 && middle.page.next == 32)
        precondition(middle.summary.examinedFiles == 1 && middle.summary.unexaminedFiles == 1)
        precondition(middle.countLabel.contains("so far") && middle.coverage.contains("unfinished file"))
        rejects("Provisional first page treated as a complete retained report") {
            _ = try AtlasWorkspaceStreamReport(summary: middle.summary, hits: middle.page.hits)
        }
        rejects("Provisional callback crossed the terminal decoder") {
            _ = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(middleWire),
                catalog: catalog, root: catalog.root, request: request, requireTerminal: true)
        }
        let activeWire = StreamProgressFixture.progress(owner, 7, request,
            sequence: 3, payload: StreamFixture.length + 32_768)
        let active = try progress(activeWire, previous: middle)
        precondition(active.summary.retainedHits == middle.summary.retainedHits
            && active.summary.payloadBytes > middle.summary.payloadBytes,
            "Active-file I/O must advance without inventing finalized matches")
        let stoppedWire = StreamProgressFixture.report(owner, 7, request, stopped: true,
            payload: StreamFixture.length + 32_768)
        let stopped = try terminal(stoppedWire)
        try active.validateTerminal(stopped)
        precondition(stopped.summary.stop == "user-stopped" && !stopped.summary.complete && !stopped.summary.truncated)
        let tail = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(stoppedWire, offset: 32)),
            catalog: catalog, root: catalog.root, request: request, previous: stopped.summary, offset: 32, requireTerminal: true)
        let stoppedReport = try AtlasWorkspaceStreamReport(summary: stopped.summary, hits: stopped.hits + tail.hits)
        precondition(stoppedReport.hits.count == 40 && stoppedReport.summary.coverage.contains("at your request"))
        let complete = try terminal(StreamProgressFixture.report(owner, 7, request, stopped: false))
        try active.validateTerminal(complete)
        precondition(complete.summary.complete, "A stop racing completed work may receive its complete terminal result")

        for (key, value) in [("terminal", true as Any), ("selection_available", true as Any),
            ("progress_sequence", "0" as Any), ("progress_sequence", "01" as Any),
            ("command", "search" as Any), ("search_complete", true as Any), ("stop_reason", "user-stopped" as Any),
            ("truncated", true as Any), ("scope", "visible" as Any), ("needle", "new" as Any)] {
            var bad = middleWire; bad[key] = value
            rejects("Invalid provisional authority \(key)") { _ = try progress(bad) }
        }
        for field in ["terminal", "selection_available", "progress_sequence"] {
            var bad = middleWire; bad.removeValue(forKey: field)
            rejects("Missing provisional field \(field)") { _ = try progress(bad) }
        }
        rejects("Duplicate progress sequence") { _ = try progress(middleWire, previous: middle) }
        rejects("Reordered progress sequence") { _ = try progress(initialWire, previous: middle) }
        var changedGeneration = activeWire
        changedGeneration["query_generation"] = "8"; changedGeneration["last_attempt"] = "8"
        rejects("Progress borrowed another attempted generation") { _ = try progress(changedGeneration, previous: middle) }
        var regressedBytes = middleWire; regressedBytes["progress_sequence"] = "4"
        rejects("Cumulative active-file I/O regressed") { _ = try progress(regressedBytes, previous: active) }
        var regressedRows = initialWire; regressedRows["progress_sequence"] = "4"
        rejects("Finalized-file matches disappeared") { _ = try progress(regressedRows, previous: middle) }
        for (key, value) in [("witness_sha256", String(repeating: "c", count: 64)), ("source_revision", "9"),
                            ("path", "")] {
            var bad = activeWire, rows = bad["hits"] as! [[String: Any]]
            if key == "path" { rows[0]["path"] = StreamFixture.path(Array("different.txt".utf8)) }
            else { rows[0][key] = value }
            bad["hits"] = rows
            rejects("A published finalized prefix changed \(key)") { _ = try progress(bad, previous: middle) }
        }
        var changedPolicy = activeWire; changedPolicy["excluded_entries"] = "3"
        rejects("Discovery coverage changed within one scan") { _ = try progress(changedPolicy, previous: middle) }
        var missingPrefix = middleWire
        missingPrefix["hits"] = Array((middleWire["hits"] as! [[String: Any]]).dropLast())
        missingPrefix["page_count"] = "31"
        rejects("Progress page silently shortened the required first32") { _ = try progress(missingPrefix) }
        var terminalGeneration = stoppedWire
        terminalGeneration["query_generation"] = "8"; terminalGeneration["last_attempt"] = "8"
        let wrongTerminal = try terminal(terminalGeneration)
        rejects("Final response replaced the progress generation") { try active.validateTerminal(wrongTerminal) }
        let lessRead = try terminal(StreamProgressFixture.report(owner, 7, request, stopped: true))
        rejects("Final response lost active-file I/O") { try active.validateTerminal(lessRead) }
        var absentFlags = stoppedWire
        absentFlags.removeValue(forKey: "terminal"); absentFlags.removeValue(forKey: "selection_available")
        rejects("Progressive terminal omitted its authority boundary") { _ = try terminal(absentFlags) }
        _ = try terminal(absentFlags, required: false) // Explicit legacy fallback only.
        var oneFlag = absentFlags; oneFlag["terminal"] = true
        rejects("Partial terminal metadata was treated as legacy") { _ = try terminal(oneFlag, required: false) }
        var falseTerminal = stoppedWire; falseTerminal["terminal"] = false
        rejects("Provisional state disguised as final command") { _ = try terminal(falseTerminal) }
        let emptyStopped = try terminal(StreamProgressFixture.report(owner, 7, request,
            stopped: true, count: 0, examined: 0, payload: 16_384))
        precondition(emptyStopped.hits.isEmpty && !emptyStopped.summary.complete
            && emptyStopped.summary.unexaminedFiles == 2,
            "An early stop must not turn absence of finalized matches into a complete no-match result")
    }

    @MainActor private static func progressModelTests() async throws {
        let probe = StreamProbe(), model = AtlasWorkspaceStreamModel(transport: probe.progressiveTransport, query: "old")
        precondition(probe.transport.progressiveSearch == nil, "Legacy injected transports retain their optional boundary")
        model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 1, access: nil))
        try await wait("progress catalog") { !model.busy && model.catalog?.files == 2 }
        let scan = ObservedReaderGate(), paging = ObservedReaderGate()
        probe.blockProgress(scan); probe.blockPage(paging); model.search()
        try await wait("typed progress before scan completes") { scan.entered && model.progress?.sequence == 2 }
        precondition(model.progress?.summary.retainedHits == 40 && model.progress?.page.hits.count == 32)
        precondition(model.report == nil && !model.canSelect && !model.canReadCurrentContext && model.canStopAndKeep)
        let legacy = model.progress!
        let queuedTarget = AtlasWorkspaceStreamTarget(identity: legacy.summary.identity, hit: legacy.page.hits[0])
        model.select(queuedTarget)
        precondition(model.previewTarget == queuedTarget && model.displayedWitness == nil && probe.hitCount == 0)
        let cancelCalls = probe.cancelCount
        model.stopAndKeep()
        precondition(model.busy && model.stopping && !model.canStopAndKeep && probe.cancelCount == cancelCalls,
            "Stop must retain the task, operation ticket, cancellation flag and atlas owner")
        scan.release()
        try await wait("stopped terminal still paging retained rows") { paging.entered }
        precondition(model.busy && !model.canSelect && !model.reportAuthorized,
            "Stopping does not authorize a first-page-only inventory")
        paging.release()
        try await wait("stopped inventory accepted") { !model.busy && model.reportAuthorized }
        precondition(model.report?.hits.count == 40 && model.report?.summary.stop == "user-stopped")
        precondition(model.report?.summary.unexaminedFiles == 1 && model.progress == nil && !model.stopping)
        precondition(probe.stopCount == 1 && !probe.stopCanceledWork && model.canSelect)
        let stopped = model.report!, target = stopped.target(for: stopped.hits[0])
        precondition(queuedTarget == target && probe.hitCount == 1)
        precondition(model.witness?.target == target && model.witness?.text == "old")

        // The C scan has already returned a complete result, but metadata paging
        // is still in flight. A late Stop request does not downgrade that result.
        let completePaging = ObservedReaderGate(); probe.blockPage(completePaging); model.search()
        try await wait("complete result metadata paging") { completePaging.entered }
        model.stopAndKeep(); completePaging.release()
        try await wait("stop raced complete scan") { !model.busy && model.reportAuthorized }
        precondition(model.report?.summary.complete == true && model.report?.summary.stop == nil)

        let obsolete = ObservedReaderGate(); probe.blockProgress(obsolete); model.search()
        try await wait("obsolete progress accepted for display") { obsolete.entered && model.progress != nil }
        model.queryText = "edited"
        precondition(!model.busy && model.progress == nil && model.report == nil && model.witness == nil)
        obsolete.release(); try await wait("edited progress scan drained") { probe.activeCount == 0 }
        await Task.yield(); precondition(model.progress == nil && model.report == nil)

        let queued = ObservedReaderGate(); probe.blockProgress(queued); model.search()
        try await wait("bounded progressive worker") { queued.entered && model.progress != nil }
        let before = probe.searchCount
        model.search(); await Task.yield(); model.search(); await Task.yield()
        queued.release()
        try await wait("latest progressive replacement") { !model.busy && model.reportAuthorized }
        precondition(probe.searchCount == before + 1 && probe.maximumActive == 1)
        precondition(model.report?.summary.request.needle == "edited" && model.progress == nil)

        let accepted = model.report!.summary.identity
        probe.poisonProgress(); model.search()
        try await wait("malformed progress aborts attempt") { !model.busy }
        precondition(model.notice == AtlasWorkspaceStreamError.invalidResponse.message)
        precondition(model.report?.summary.identity == accepted && !model.reportAuthorized && model.progress == nil)
        probe.repeatGeneration(); model.search()
        try await wait("terminal progress identity mismatch") { !model.busy }
        precondition(model.report?.summary.identity == accepted && !model.canSelect)

        let burst = ObservedReaderGate(); probe.burstNextProgress(); probe.blockProgress(burst); model.search()
        try await wait("latest coalesced progress snapshot") { burst.entered && model.progress?.sequence == 128 }
        precondition(model.progress?.page.hits.count == 32 && !model.canSelect)
        burst.release(); try await wait("burst terminal publication") { !model.busy && model.reportAuthorized }
        for _ in 0..<3 { await Task.yield() }
        precondition(model.progress == nil && model.report?.summary.complete == true,
            "Queued progress must never overwrite a terminal result")

        let canceled = ObservedReaderGate(); probe.blockProgress(canceled); model.search()
        try await wait("cancelable progressive scan") { canceled.entered && model.progress != nil }
        let previousIdentity = model.report!.summary.identity
        model.cancel(); precondition(!model.busy && model.progress == nil && !model.canSelect)
        canceled.release(); try await wait("discarded progressive scan drains") { probe.activeCount == 0 }
        await Task.yield()
        precondition(model.report?.summary.identity == previousIdentity && !model.reportAuthorized)

        model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 2,
            access: StreamGrant(probe, "progress-drain")))
        try await wait("new progressive grant catalog") { !model.busy && model.catalog != nil }
        let draining = ObservedReaderGate(); probe.blockProgress(draining); model.search()
        try await wait("progress owner holds grant") { draining.entered && model.progress != nil }
        model.close()
        precondition(model.closed && model.progress == nil && !probe.hasReleased("progress-drain"))
        draining.release()
        try await wait("progress owner retirement after callback drain") {
            probe.hasReleased("progress-drain") && probe.closedCount == probe.createCount
        }
        precondition(model.report == nil && model.progress == nil)
    }

    @MainActor private static func matchWindowModelTests() async throws {
        let probe = StreamProbe(), model = AtlasWorkspaceStreamModel(transport: probe.transport, query: "old")
        probe.enableMatchWindows()
        model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 1, access: nil))
        try await wait("match-window catalog") { !model.busy && model.catalog != nil }
        model.search(); try await wait("initial match window") { !model.busy && model.reportAuthorized }
        let first = model.report!, oldTarget = first.target(for: first.hits[0])
        precondition(first.hits.count == 256 && model.canScanLater && !model.canScanEarlier)
        precondition(first.summary.matchesSeen == 257 && first.summary.request.pageStartAfter == 0)
        model.scanLater()
        precondition(!model.canSelect && !model.canScanLater && model.report?.summary.identity == first.summary.identity)
        try await wait("second match window") { !model.busy && model.reportAuthorized }
        let second = model.report!
        precondition(second.hits.count == 256 && second.summary.request.pageStartAfter == 256)
        precondition(second.hits.first?.occurrence == 257 && second.hits.last?.occurrence == 512)
        precondition(second.summary.identity.generation > first.summary.identity.generation
            && second.hits[0].revision > first.hits[0].revision && !second.admits(oldTarget))
        let priorHits = probe.hitCount
        model.select(oldTarget); precondition(probe.hitCount == priorHits && !model.busy)
        model.select(second.target(for: second.hits[0]))
        try await wait("later retained witness") { !model.busy && model.witness != nil }
        precondition(model.witness?.target.hit.occurrence == 257)
        model.scanLater(); try await wait("final match window") { !model.busy && model.reportAuthorized }
        let last = model.report!
        precondition(last.hits.count == 88 && last.summary.request.pageStartAfter == 512
            && last.summary.complete && last.summary.truncated)
        precondition(last.hits.first?.occurrence == 513 && last.hits.last?.occurrence == 600)
        precondition(!model.canScanLater && model.canScanEarlier, "An omitted prefix is not a later match")
        model.scanEarlier(); try await wait("earlier fresh scan") { !model.busy && model.reportAuthorized }
        precondition(model.report?.summary.request.pageStartAfter == 256 && model.report?.hits.count == 256)
        precondition(model.report!.summary.identity.generation > last.summary.identity.generation)

        // Cancellation revokes the pending new observation, including its
        // eventual late receipt, while preserving the previous bytes read-only.
        let accepted = model.report!, gate = ObservedReaderGate()
        probe.blockSearch(gate); model.scanLater()
        try await wait("later scan entered") { gate.entered }
        model.cancel(); gate.release()
        try await wait("later scan drained") { probe.activeCount == 0 }
        await Task.yield()
        precondition(model.report?.summary.identity == accepted.summary.identity
            && !model.reportAuthorized && !model.canScanLater && !model.canScanEarlier)
        model.search(); try await wait("restart from beginning") { !model.busy && model.reportAuthorized }
        precondition(model.report?.summary.request.pageStartAfter == 0 && model.report?.hits.first?.occurrence == 1)

        let beforeFailure = model.report!
        probe.failSearch(); model.scanLater(); try await wait("rejected later response") { !model.busy }
        precondition(model.report?.summary.identity == beforeFailure.summary.identity && !model.canSelect)
        model.queryText = "different"
        precondition(model.report == nil && model.witness == nil && !model.canScanLater)
        model.close(); try await wait("match-window owner retired") { probe.closedCount == probe.createCount }
    }
    @MainActor private static func modelTests() async throws {
        let probe = StreamProbe(), model = AtlasWorkspaceStreamModel(transport: probe.transport, query: "old")
        model.open(.init(root: "/selected-alias/", project: UUID(), browserOwner: 99, access: nil))
        try await wait("canonical catalog") { model.catalog != nil && !model.busy }
        precondition(model.catalog?.root == StreamFixture.root && probe.searchCount == 0)
        model.search(); try await wait("all pages") { model.report != nil && !model.busy }
        precondition(model.report!.hits.count == 40 && probe.pageCount == 1)
        let first = model.report!, target = first.target(for: first.hits[0])
        model.select(target); try await wait("retained match") { model.witness != nil && !model.busy }
        precondition(model.witness?.text == "old")
        probe.failSearch(); model.search(); try await wait("uncertain replacement") { !model.busy }
        precondition(model.report?.summary.identity == first.summary.identity && model.witness?.target == target)
        precondition(!model.canSelect && !model.canReadCurrentContext && model.coverage?.contains("read-only") == true)
        let hitCalls = probe.hitCount; model.select(target); precondition(probe.hitCount == hitCalls)
        probe.failPage(); model.search(); try await wait("late page rejection") { !model.busy }
        precondition(model.report?.summary.identity == first.summary.identity && !model.reportAuthorized)
        model.search(); try await wait("replacement accepted") { model.reportAuthorized && !model.busy }
        let current = model.report!, currentTarget = current.target(for: current.hits[0])
        model.select(currentTarget); try await wait("selected replacement") { model.witness != nil && !model.busy }

        let contextProbe = StreamContextProbe()
        model.readCurrentContext(transport: contextProbe.transport)
        let context = model.currentContext!; context.start()
        try await wait("new context observation") { context.model.page != nil && !context.model.busy }
        precondition(context.source.input.root == StreamFixture.root && context.model.info!.identity.owner != current.summary.identity.owner)
        precondition(contextProbe.requestedOffsets == [StreamFixture.start - 1024])
        precondition(context.model.searchSelection == NSRange(location: 1024, length: 3))
        contextProbe.change(); context.model.reopenCurrentFile()
        try await wait("changed current context") { !context.model.busy }
        precondition(context.model.externalContext == .changed && context.model.searchSelection == nil)
        model.queryText = "different"
        precondition(context.model.closed && model.currentContext == nil && model.report == nil && model.witness == nil)

        let lateSearch = ObservedReaderGate(); probe.blockSearch(lateSearch); model.search()
        try await wait("obsolete search entry") { lateSearch.entered }
        model.queryText = "old"; lateSearch.release()
        try await wait("obsolete search drain") { probe.activeCount == 0 }
        await Task.yield(); precondition(model.report == nil)
        model.search(); try await wait("new search") { model.report != nil && !model.busy }
        let latest = model.report!, hitGate = ObservedReaderGate(); probe.blockHit(hitGate)
        model.select(latest.target(for: latest.hits[0])); try await wait("obsolete hit entry") { hitGate.entered }
        model.scanBytes = 1 << 30; hitGate.release()
        try await wait("obsolete hit drain") { probe.activeCount == 0 }
        await Task.yield(); precondition(model.witness == nil && model.report == nil)

        let queueGate = ObservedReaderGate(); probe.blockSearch(queueGate); model.search()
        try await wait("bounded scan") { queueGate.entered }
        let before = probe.searchCount
        model.search(); await Task.yield(); model.search(); await Task.yield(); queueGate.release()
        try await wait("latest waiting scan") { !model.busy && model.reportAuthorized }
        precondition(probe.searchCount == before + 1 && probe.maximumActive == 1)
        let generation = model.report!.summary.identity.generation
        probe.repeatGeneration(); model.search(); try await wait("duplicate generation") { !model.busy }
        precondition(model.report?.summary.identity.generation == generation && !model.reportAuthorized)

        let oldOwner = model.catalog!.owner
        probe.failOpen(); model.refreshCatalog(); try await wait("failed refresh") { !model.busy }
        precondition(model.catalog?.owner == oldOwner && model.report == nil)
        model.refreshCatalog(); try await wait("fresh catalog") { !model.busy && model.catalog?.owner != oldOwner }
        model.search(); try await wait("fresh root search") { model.report != nil && !model.busy }
        model.clear(); precondition(model.report == nil && model.witness == nil)
        try await wait("clear receipt") { !model.busy }
        precondition(model.canSearch)
        model.close(); try await wait("model owner retirement") { probe.closedCount == probe.createCount }
    }

    @MainActor private static func scopedModelTests() async throws {
        let probe = StreamProbe(), model = AtlasWorkspaceStreamModel(transport: probe.transport, query: "old")
        let project = UUID(), types = try AtlasSearchFileScope(extensions: ["txt"])
        var selectedLocation = try AtlasSearchPathScope(kind: .directory, path: "src")
        let source = AtlasWorkspaceStreamSource(root: StreamFixture.root, project: project, browserOwner: 4,
            access: nil, fileScope: types, pathScope: selectedLocation)
        model.open(source)
        // Subsequent sidebar edits cannot mutate the scope of this sheet.
        selectedLocation = .workspace
        precondition(source.pathScope != selectedLocation && source.scopeDescription.contains("Folder:")
            && source.scopeDescription.contains(".txt"))
        try await wait("scoped catalog") { model.catalog != nil && !model.busy }
        model.search(); try await wait("scoped all pages") { model.report != nil && !model.busy }
        let first = model.report!
        precondition(first.summary.request.fileScope == types && first.summary.request.pathScope == source.pathScope
            && first.hits.allSatisfy { source.pathScope.admitsRawPath($0.path) && types.admitsRawPath($0.path) })
        model.select(first.target(for: first.hits[0]))
        try await wait("scoped witness") { model.witness != nil && !model.busy }
        model.queryText = "new"
        precondition(model.report == nil && model.witness == nil)
        model.search(); try await wait("same scope new literal") { model.report != nil && !model.busy }
        precondition(model.report?.summary.request.pathScope == source.pathScope)
        let owner = model.catalog!.owner
        model.refreshCatalog()
        try await wait("scope retained after catalog refresh") { model.catalog?.owner != owner && !model.busy }
        model.search(); try await wait("refreshed scoped results") { model.report != nil && !model.busy }
        precondition(model.report?.summary.request.fileScope == types && model.report?.summary.request.pathScope == source.pathScope)

        let gate = ObservedReaderGate(); probe.blockSearch(gate); model.search()
        try await wait("old scope work") { gate.entered }
        model.open(.init(root: StreamFixture.root, project: project, browserOwner: 4, access: nil))
        gate.release()
        try await wait("replacement scope catalog") { model.catalog != nil && !model.busy }
        precondition(model.report == nil && model.progress == nil, "Old scope work cannot publish after replacement")
        model.search(); try await wait("replacement workspace results") { model.report != nil && !model.busy }
        precondition(model.report!.summary.request.fileScope.isAll && model.report!.summary.request.pathScope.isWorkspace)
        model.close(); try await wait("scoped owners retired") { probe.closedCount == probe.createCount }
    }

    @MainActor private static func lifetimeTests() async throws {
        let probe = StreamProbe(), model = AtlasWorkspaceStreamModel(transport: probe.transport, query: "old")
        model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 1, access: StreamGrant(probe, "drain")))
        try await wait("grant catalog") { !model.busy && model.catalog != nil }
        let gate = ObservedReaderGate(); probe.blockPage(gate); model.search()
        try await wait("entered page continuation") { gate.entered }
        model.cancel(); model.close()
        precondition(!probe.hasReleased("drain") && probe.closedCount == 0)
        gate.release(); try await wait("grant survives drain") { probe.hasReleased("drain") && probe.closedCount == 1 }
        precondition(model.closed && model.report == nil)

        probe.allowClose(false)
        model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 2, access: StreamGrant(probe, "quarantine")))
        try await wait("quarantine catalog") { !model.busy && model.catalog != nil }
        model.close(); try await wait("failed retirement") { probe.failureCount > 0 }
        precondition(!probe.hasReleased("quarantine"))
        probe.allowClose(true); AtlasWorkspaceStreamModel.retryRetirements()
        try await wait("explicit bounded retirement retry") { probe.hasReleased("quarantine") && probe.closedCount == probe.createCount }
    }
}


private extension AtlasWorkspaceStreamTests {
    static func lowercaseWireTests() throws {
        let owner: UInt64 = 0xfedcba9876543210
        let catalog = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(StreamFixture.catalog(owner)), owner: owner)
        for mode in [AtlasWorkspaceStreamMode.text, .occurrences] {
            let request = try AtlasWorkspaceStreamRequest(needle: "k", caseSensitive: false, mode: mode)
            let exact = try AtlasWorkspaceStreamRequest(needle: "k", mode: mode)
            precondition(request != exact && !request.caseSensitive)
            for encoding in AtlasObservedReaderEncoding.allCases {
                let wire = StreamFixture.report(owner, 1, request, count: 3, encoding: encoding, spellings: ["k", "K", "K"])
                func decode(_ value: [String: Any], selected: AtlasWorkspaceStreamRequest? = nil) throws -> AtlasWorkspaceStreamReport {
                    let page = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(value)),
                        catalog: catalog, root: catalog.root, request: selected ?? request)
                    return try .init(summary: page.summary, hits: page.hits)
                }
                let report = try decode(wire)
                let bytes = ["k", "K", "K"].reduce(0) {
                    $0 + AtlasObservedReaderSearchRequest.originalBytes($1, encoding: encoding).count
                }
                precondition(report.summary.witnessBytes == UInt64(bytes) && report.hits.count == 3)
                for (index, spelling) in ["k", "K", "K"].enumerated() {
                    let hit = report.hits[index], target = report.target(for: hit)
                    let witness = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(StreamFixture.witness(wire, index: index)),
                        report: report, root: catalog.root, target: target)
                    precondition(witness.text.utf8.elementsEqual(spelling.utf8))
                    precondition(witness.originalHex == ObservedReaderFixture.hex(
                        AtlasObservedReaderSearchRequest.originalBytes(spelling, encoding: encoding)))
                    precondition(hit.range.count == UInt64(witness.originalHex.utf8.count / 2))
                }
                var invalid = wire; invalid["retained_witness_bytes"] = String(bytes + 1)
                rejects("lowercase per-occurrence witness accounting") { _ = try decode(invalid) }
                invalid = wire; invalid["case_sensitive"] = true
                rejects("wrong matching policy") { _ = try decode(invalid) }
                invalid = wire; invalid.removeValue(forKey: "case_sensitive")
                rejects("missing lowercase scope policy") { _ = try decode(invalid) }
                rejects("lowercase receipt admitted as legacy exact") { _ = try decode(wire, selected: exact) }
                var badWitness = StreamFixture.witness(wire, index: 0)
                var row = badWitness["hit"] as! [String: Any]; row["witness_sha256"] = String(repeating: "c", count: 64)
                badWitness["hit"] = row
                rejects("witness from another occurrence") {
                    _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(badWitness), report: report,
                        root: catalog.root, target: report.target(for: report.hits[0]))
                }
                if encoding != .utf8 {
                    invalid = wire; var hits = invalid["hits"] as! [[String: Any]]
                    hits[0]["original_range"] = ObservedReaderFixture.range(StreamFixture.start + 1, StreamFixture.start + 3)
                    invalid["hits"] = hits
                    rejects("misaligned UTF16 lowercase witness") { _ = try decode(invalid) }
                }
            }
        }

        // Expansion evidence retains the entire contributing source scalar.
        // Distinct engine occurrence IDs must survive even when raw ranges
        // coincide; raw byte ranges are not an occurrence identity.
        let expanded = try AtlasWorkspaceStreamRequest(needle: "\u{307}", caseSensitive: false)
        var repeated = StreamFixture.report(owner, 2, expanded, count: 2, spellings: ["İ", "İ"])
        var rows = repeated["hits"] as! [[String: Any]]
        rows[1]["original_range"] = rows[0]["original_range"]
        rows[1]["witness_sha256"] = rows[0]["witness_sha256"]; repeated["hits"] = rows
        let page = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(repeated)),
            catalog: catalog, root: catalog.root, request: expanded)
        let report = try AtlasWorkspaceStreamReport(summary: page.summary, hits: page.hits)
        precondition(report.hits.count == 2 && report.hits[0].range == report.hits[1].range
            && report.hits[0].occurrence != report.hits[1].occurrence && report.summary.witnessBytes == 4)
        let original = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(StreamFixture.witness(repeated, index: 1)),
            report: report, root: catalog.root, target: report.target(for: report.hits[1]))
        precondition(original.text == "İ" && original.originalHex == "c4b0")

        let counted = try AtlasWorkspaceStreamRequest(needle: "k", maximumMatches: 3, countAllMatches: true, caseSensitive: false)
        let full = StreamFixture.counted(StreamFixture.report(owner, 3, counted, count: 3, spellings: ["K", "k", "K"]),
            matches: 99, matchingFiles: 1)
        let countedPage = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(full)),
            catalog: catalog, root: catalog.root, request: counted)
        let countedReport = try AtlasWorkspaceStreamReport(summary: countedPage.summary, hits: countedPage.hits)
        precondition(countedReport.summary.matchCountComplete && countedReport.summary.truncated
            && countedReport.summary.matchesSeen == 99 && countedReport.summary.witnessBytes == 5)
    }

    @MainActor static func lowercaseModelTests() async throws {
        let probe = StreamProbe(), model = AtlasWorkspaceStreamModel(transport: probe.progressiveTransport, query: "old")
        precondition(model.caseSensitive)
        model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 1, access: nil))
        try await wait("lowercase catalog") { !model.busy && model.catalog != nil }
        model.caseSensitive = false; model.search()
        try await wait("lowercase report") { !model.busy && model.reportAuthorized }
        let report = model.report!, target = report.target(for: report.hits[0])
        precondition(!report.summary.request.caseSensitive && report.summary.witnessBytes == 120)
        model.select(target); try await wait("lowercase retained spelling") { !model.busy && model.witness != nil }
        let contextProbe = StreamContextProbe(); model.readCurrentContext(transport: contextProbe.transport)
        let context = model.currentContext!; context.start()
        try await wait("lowercase current context") { context.model.page != nil && !context.model.busy }
        model.caseSensitive = true
        precondition(model.report == nil && model.witness == nil && !model.canSelect
            && model.currentContext == nil && context.model.closed)
        let calls = probe.hitCount; model.select(target); precondition(probe.hitCount == calls)

        model.caseSensitive = false
        let late = ObservedReaderGate(); probe.blockProgress(late); model.search()
        try await wait("lowercase progressive work") { late.entered && model.progress != nil }
        model.caseSensitive = true
        precondition(!model.busy && model.progress == nil && model.report == nil)
        late.release(); try await wait("lowercase progressive drain") { probe.activeCount == 0 }
        await Task.yield(); precondition(model.report == nil && model.progress == nil)
        for policy in [true, false] {
            model.caseSensitive = policy; model.search()
            try await wait("policy-specific report before clear") { !model.busy && model.reportAuthorized }
            precondition(model.report?.summary.request.caseSensitive == policy)
            model.clear(); try await wait("clear has no query matching policy") { !model.busy }
            precondition(model.report == nil && model.witness == nil && model.canSearch
                && model.notice.contains("Retained search literals cleared"))
        }
        model.caseSensitive = false; model.countAllMatches = true; model.search()
        try await wait("counted lowercase inventory") { !model.busy && model.reportAuthorized }
        precondition(model.report?.summary.request.countAllMatches == true
            && model.report?.summary.request.caseSensitive == false
            && model.report?.summary.matchCountComplete == true && model.report?.summary.matchesSeen == 2_000
            && model.report?.summary.witnessBytes == 256 * 3)
        model.close(); try await wait("lowercase owner retirement") { probe.closedCount == probe.createCount }
    }
}


private extension AtlasWorkspaceStreamTests {
    static func occurrenceWireTests() throws {
        let owner: UInt64 = 0xfedcba9876543210
        let catalog = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(StreamFixture.catalog(owner)), owner: owner)
        let request = try AtlasWorkspaceStreamRequest(needle: "old", mode: .occurrences)
        let literalRequest = try AtlasWorkspaceStreamRequest(needle: "old")
        precondition(request != literalRequest)
        let lowercase = try AtlasWorkspaceStreamRequest(needle: "old", caseSensitive: false, mode: .occurrences)
        precondition(!lowercase.caseSensitive && lowercase != request)
        for encoding in AtlasObservedReaderEncoding.allCases {
            let wire = StreamFixture.report(owner, 1, request, count: 3, encoding: encoding)
            func decode(_ value: [String: Any], selected: AtlasWorkspaceStreamRequest? = nil) throws -> AtlasWorkspaceStreamReport {
                let page = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(value)),
                    catalog: catalog, root: catalog.root, request: selected ?? request)
                return try .init(summary: page.summary, hits: page.hits)
            }
            let report = try decode(wire)
            precondition(report.summary.request.mode == .occurrences && report.summary.matchCountComplete
                && report.summary.witnessBytes == UInt64(AtlasObservedReaderSearchRequest.originalBytes("old", encoding: encoding).count))
            for index in report.hits.indices {
                let witness = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(StreamFixture.witness(wire, index: index)),
                    report: report, root: catalog.root, target: report.target(for: report.hits[index]))
                precondition(witness.text == "old" && witness.originalHex == ObservedReaderFixture.hex(
                    AtlasObservedReaderSearchRequest.originalBytes("old", encoding: encoding)))
            }
            for (key, value) in [("mode", "exact-decoded-literal" as Any),
                ("evidence_level", "compiler-reference" as Any), ("includes_comments_and_literals", false as Any),
                ("compiler_resolved", true as Any), ("semantic_complete", true as Any), ("case_sensitive", false as Any)] {
                var bad = wire; bad[key] = value
                rejects("identifier report policy \(key)") { _ = try decode(bad) }
                var badWitness = StreamFixture.witness(wire, index: 0); badWitness[key] = value
                rejects("identifier witness policy \(key)") {
                    _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(badWitness), report: report,
                        root: catalog.root, target: report.target(for: report.hits[0]))
                }
            }
            for key in ["evidence_level", "includes_comments_and_literals", "compiler_resolved",
                "semantic_complete", "count_all_matches", "match_count_complete", "retained_matching_files",
                "search_scope", "case_sensitive", "terminal"] {
                var bad = wire; bad.removeValue(forKey: key)
                rejects("missing identifier contract \(key)") { _ = try decode(bad) }
            }
            rejects("identifier receipt admitted for a literal request") {
                _ = try decode(wire, selected: .init(needle: "old"))
            }
            let legacy = StreamFixture.report(owner, 1, try .init(needle: "old"), count: 3, encoding: encoding)
            rejects("legacy literal receipt admitted as identifiers") { _ = try decode(legacy) }
        }
        let counted = try AtlasWorkspaceStreamRequest(needle: "old", maximumMatches: 3, countAllMatches: true, mode: .occurrences)
        let full = StreamFixture.counted(StreamFixture.report(owner, 2, counted, count: 3), matches: 99, matchingFiles: 1)
        let page = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(full)),
            catalog: catalog, root: catalog.root, request: counted)
        let report = try AtlasWorkspaceStreamReport(summary: page.summary, hits: page.hits)
        precondition(report.summary.matchesSeen == 99 && report.summary.truncated
            && report.summary.matchCountComplete && report.summary.witnessBytes == 3)

        let progressiveCatalog = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(StreamProgressFixture.catalog(owner)), owner: owner)
        let middle = StreamProgressFixture.progress(owner, 3, request, sequence: 2)
        let progress = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(middle),
            catalog: progressiveCatalog, request: request)
        precondition(!progress.summary.matchCountComplete && progress.summary.request.mode == .occurrences)
        var wrongMode = middle; wrongMode["mode"] = "exact-decoded-literal"
        rejects("literal callback in an identifier search") {
            _ = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(wrongMode),
                catalog: progressiveCatalog, request: request)
        }
        let stopped = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(
            StreamProgressFixture.report(owner, 3, request, stopped: true))), catalog: progressiveCatalog,
            root: progressiveCatalog.root, request: request, requireTerminal: true)
        try progress.validateTerminal(stopped)
        precondition(stopped.summary.stop == "user-stopped" && !stopped.summary.matchCountComplete)
    }

    @MainActor static func occurrenceModelTests() async throws {
        let probe = StreamProbe(), model = AtlasWorkspaceStreamModel(transport: probe.progressiveTransport,
            query: "old", caseSensitive: false)
        model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 1, access: nil))
        try await wait("identifier catalog") { !model.busy && model.catalog != nil }
        model.search(); try await wait("initial lowercase text") { !model.busy && model.reportAuthorized }
        let literal = model.report!, oldTarget = literal.target(for: literal.hits[0])
        model.select(oldTarget); try await wait("old literal witness") { !model.busy && model.witness != nil }
        let contextProbe = StreamContextProbe(); model.readCurrentContext(transport: contextProbe.transport)
        let context = model.currentContext!; context.start()
        try await wait("old literal context") { context.model.page != nil && !context.model.busy }
        model.mode = .occurrences
        precondition(!model.caseSensitive && model.report == nil && model.witness == nil && !model.canSelect
            && model.currentContext == nil && context.model.closed)
        let calls = probe.hitCount; model.select(oldTarget); precondition(probe.hitCount == calls)
        model.search(); try await wait("whole identifier inventory") { !model.busy && model.reportAuthorized }
        let report = model.report!
        precondition(report.summary.request.mode == .occurrences && !report.summary.request.caseSensitive
            && report.summary.witnessBytes == 120
            && report.summary.coverage.contains("no canonical normalization, full case folding or compiler resolution"))
        model.select(report.target(for: report.hits[0]))
        try await wait("whole identifier witness") { !model.busy && model.witness != nil }
        precondition(model.witness?.text == "old")
        let late = ObservedReaderGate(); probe.blockProgress(late); model.search()
        try await wait("pending identifier progress") { late.entered && model.progress != nil }
        model.mode = .text
        precondition(!model.busy && model.progress == nil && model.report == nil && model.witness == nil)
        late.release(); try await wait("identifier mode change drains") { probe.activeCount == 0 }
        await Task.yield(); precondition(model.report == nil && model.progress == nil)
        model.search(); try await wait("restored text policy") { !model.busy && model.reportAuthorized }
        precondition(model.report?.summary.request.mode == .text && model.report?.summary.request.caseSensitive == false)
        model.mode = .occurrences; model.countAllMatches = true; model.search()
        try await wait("counted whole identifiers") { !model.busy && model.reportAuthorized }
        precondition(model.report?.summary.matchesSeen == 2_000 && model.report?.summary.matchCountComplete == true
            && model.report?.summary.retainedHits == 256 && model.report?.summary.witnessBytes == 256 * 3)
        model.clear(); try await wait("identifier clear") { !model.busy }
        precondition(model.canSearch && model.report == nil && model.witness == nil
            && model.notice.contains("Retained search literals cleared"))
        model.close(); try await wait("identifier owner retirement") { probe.closedCount == probe.createCount }
    }
}

private extension AtlasWorkspaceStreamTests {
    static let expressionQuery = "\"old\" required -forbidden path:src/"

    static func expressionWireTests() throws {
        let owner: UInt64 = 0xfedcba9876543210
        let catalog = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(StreamFixture.catalog(owner)), owner: owner)
        let request = try AtlasWorkspaceStreamRequest(needle: expressionQuery, maximumMatches: 3, mode: .expression)
        precondition(request.countAllMatches && request.mode.wireMode(caseSensitive: false) == "decoded-text-expression")
        let explicitlyCounted = try AtlasWorkspaceStreamRequest(needle: expressionQuery, maximumMatches: 3,
            countAllMatches: true, mode: .expression)
        precondition(request == explicitlyCounted, "Expression predicates always require observation to the end")
        let metadata = ["expression", "primary_needle", "query_syntax", "predicate_scope",
            "path_filter_domain", "expression_scope_files", "expression_excluded_files"]

        for encoding in AtlasObservedReaderEncoding.allCases {
            let wire = StreamFixture.report(owner, 1, request, count: 3, encoding: encoding, primaryNeedle: "old")
            func decode(_ value: [String: Any]) throws -> AtlasWorkspaceStreamReport {
                let page = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(value)),
                    catalog: catalog, root: catalog.root, request: request)
                return try .init(summary: page.summary, hits: page.hits)
            }
            let report = try decode(wire)
            let target = report.target(for: report.hits[0])
            precondition(report.summary.primaryNeedle == "old" && report.summary.expression?.query == expressionQuery
                && report.summary.expression?.scopeFiles == 1 && report.summary.expression?.excludedFiles == 0)
            precondition(report.summary.matchCountComplete && report.summary.request.needle == expressionQuery)
            let witness = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(StreamFixture.witness(wire, index: 0)),
                report: report, root: catalog.root, target: target)
            precondition(witness.text == "old" && witness.originalHex == ObservedReaderFixture.hex(
                AtlasObservedReaderSearchRequest.originalBytes("old", encoding: encoding)))
            precondition(target.hit.range.count == UInt64(witness.originalHex.utf8.count / 2),
                "Ranges and selected evidence describe the primary literal, never the raw query")

            for key in metadata + ["count_all_matches", "match_count_complete", "retained_matching_files",
                "search_scope", "case_sensitive", "terminal", "selection_available"] {
                var bad = wire; bad.removeValue(forKey: key)
                rejects("missing expression contract \(key)") { _ = try decode(bad) }
            }
            let changed: [(String, Any)] = [
                ("expression", expressionQuery + " "), ("primary_needle", "new"),
                ("query_syntax", "fcb-bounded-expression/2"), ("predicate_scope", "same-path-multiple-reads"),
                ("path_filter_domain", "display-path"), ("expression_scope_files", "0"),
                ("expression_excluded_files", "1"), ("needle", expressionQuery),
                ("count_all_matches", false), ("mode", "exact-decoded-literal")]
            for (key, value) in changed {
                var bad = wire; bad[key] = value
                rejects("changed expression report \(key)") { _ = try decode(bad) }
                var selected = StreamFixture.witness(wire, index: 0); selected[key] = value
                rejects("changed expression witness \(key)") {
                    _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(selected), report: report,
                        root: catalog.root, target: target)
                }
            }
            for key in metadata {
                var selected = StreamFixture.witness(wire, index: 0); selected.removeValue(forKey: key)
                rejects("missing selected expression evidence \(key)") {
                    _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(selected), report: report,
                        root: catalog.root, target: target)
                }
            }
            var wrongRange = wire, wrongRows = wire["hits"] as! [[String: Any]]
            let rawBytes = AtlasObservedReaderSearchRequest.originalBytes(expressionQuery, encoding: encoding)
            wrongRows[0]["original_range"] = ObservedReaderFixture.range(StreamFixture.start,
                StreamFixture.start + UInt64(rawBytes.count)); wrongRange["hits"] = wrongRows
            rejects("expression-length witness range") { _ = try decode(wrongRange) }

            // A file stopped before its observed end cannot establish required
            // or absent terms, even if its primary literal has already matched.
            for state in ["match-limit", "byte-limit", "read-call-limit", "short-read", "failed"] {
                var unfinished = wire, rows = wire["hits"] as! [[String: Any]]
                unfinished["search_complete"] = false; unfinished["match_count_complete"] = false
                unfinished["incomplete_files"] = "1"
                for index in rows.indices { rows[index]["file_state"] = state; rows[index]["file_complete"] = false }
                unfinished["hits"] = rows
                rejects("expression matches from unfinished \(state) input") { _ = try decode(unfinished) }
            }
            // Reaching the observed end qualifies predicates over that stream.
            // Changed/unavailable metadata still keeps overall coverage partial.
            for consistency in ["changed-during-read", "metadata-unavailable"] {
                var changedSource = wire, rows = wire["hits"] as! [[String: Any]]
                changedSource["search_complete"] = false; changedSource["match_count_complete"] = false
                changedSource["incomplete_files"] = "1"
                for index in rows.indices {
                    rows[index]["consistency"] = consistency; rows[index]["file_complete"] = false
                    rows[index]["final_observed_length"] = consistency == "metadata-unavailable"
                        ? NSNull() : String(StreamFixture.length + 2) as Any
                }
                changedSource["hits"] = rows
                let observed = try decode(changedSource)
                precondition(!observed.summary.complete && !observed.hits[0].complete
                    && observed.hits[0].state == "complete-observed-input")
            }
            let full = StreamFixture.counted(wire, matches: 2_000, matchingFiles: 1)
            let counted = try decode(full)
            precondition(counted.summary.matchCountComplete && counted.summary.truncated
                && counted.hits.count == 3 && counted.summary.matchesSeen == 2_000)
        }

        // Literal and identifier receipts cannot be decorated with expression
        // evidence, including a null field that would otherwise look absent.
        for mode in [AtlasWorkspaceStreamMode.text, .occurrences] {
            let literalRequest = try AtlasWorkspaceStreamRequest(needle: "old", mode: mode)
            let literal = StreamFixture.report(owner, 1, literalRequest, count: 1)
            let first = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(literal)),
                catalog: catalog, root: catalog.root, request: literalRequest)
            let report = try AtlasWorkspaceStreamReport(summary: first.summary, hits: first.hits)
            for key in metadata {
                var mixed = literal; mixed[key] = NSNull()
                rejects("mixed \(mode.rawValue) expression field \(key)") {
                    _ = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(mixed)),
                        catalog: catalog, root: catalog.root, request: literalRequest)
                }
                var selected = StreamFixture.witness(literal, index: 0); selected[key] = NSNull()
                rejects("mixed selected literal expression field \(key)") {
                    _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(selected), report: report,
                        root: catalog.root, target: report.target(for: report.hits[0]))
                }
            }
        }

        let lower = try AtlasWorkspaceStreamRequest(needle: "\"k\" required -forbidden", maximumMatches: 3,
            caseSensitive: false, mode: .expression)
        for encoding in AtlasObservedReaderEncoding.allCases {
            let wire = StreamFixture.report(owner, 2, lower, count: 3, encoding: encoding,
                spellings: ["k", "K", "K"], primaryNeedle: "k")
            let page = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(wire)),
                catalog: catalog, root: catalog.root, request: lower)
            let report = try AtlasWorkspaceStreamReport(summary: page.summary, hits: page.hits)
            for index in report.hits.indices {
                let selected = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(StreamFixture.witness(wire, index: index)),
                    report: report, root: catalog.root, target: report.target(for: report.hits[index]))
                precondition(selected.text.utf8.elementsEqual(["k", "K", "K"][index].utf8))
            }
        }
        try expressionCoverageAndProgress(owner: owner, request: request)

        for code in ["QUERY_EMPTY", "QUERY_SYNTAX_ERROR", "QUERY_REGEX_UNQUALIFIED", "QUERY_LIMIT_EXCEEDED"] {
            let refused: [String: Any] = ["schema": "fcb.atlas-stream-search/1", "status": "error",
                "owner": String(owner), "error": ["code": code]]
            do {
                _ = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(refused), catalog: catalog,
                    root: catalog.root, request: request)
                preconditionFailure("Expression refusal became an empty result")
            } catch AtlasWorkspaceStreamError.engine(let received) { precondition(received == code) }
            precondition(AtlasWorkspaceStreamError.engine(code).message == AtlasSearchError.query(code).message)
        }
    }

    static func expressionCoverageAndProgress(owner: UInt64, request: AtlasWorkspaceStreamRequest) throws {
        var catalogWire = StreamFixture.catalog(owner)
        catalogWire["catalogued_files"] = "4"; catalogWire["workspace_files"] = "4"
        let catalog = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(catalogWire), owner: owner)
        let scoped = try AtlasWorkspaceStreamRequest(needle: expressionQuery, maximumMatches: 3,
            fileScope: .init(extensions: ["txt"]), mode: .expression)
        var wire = StreamFixture.report(owner, 3, scoped, count: 3, primaryNeedle: "old")
        wire["catalogued_files"] = "4"
        wire.merge(StreamFixture.scope(scoped, catalogued: 4, eligible: 3), uniquingKeysWith: { _, next in next })
        wire["expression_excluded_files"] = "2"
        func scopedPage(_ value: [String: Any]) throws -> AtlasWorkspaceStreamPage {
            try .decode(StreamFixture.json(StreamFixture.page(value)), catalog: catalog, root: catalog.root, request: scoped)
        }
        let filtered = try scopedPage(wire)
        precondition(filtered.summary.complete && filtered.summary.eligibleFiles == 3
            && filtered.summary.excludedFiles == 1 && filtered.summary.searchedFiles == 1
            && filtered.summary.expression?.excludedFiles == 2 && filtered.summary.examinedFiles == 1)
        var wrong = wire; wrong["files_examined"] = "3"
        rejects("expression filters charged as examined files") { _ = try scopedPage(wrong) }
        wrong = wire; wrong["files_unexamined"] = "2"
        rejects("expression-excluded files charged as unexamined") { _ = try scopedPage(wrong) }
        wrong = wire; wrong["expression_excluded_files"] = "4"
        rejects("expression exclusions exceed native scope") { _ = try scopedPage(wrong) }

        var empty = StreamFixture.report(owner, 4, scoped, count: 0, primaryNeedle: "old")
        empty["catalogued_files"] = "4"
        empty.merge(StreamFixture.scope(scoped, catalogued: 4, eligible: 3), uniquingKeysWith: { _, next in next })
        empty["expression_scope_files"] = "0"; empty["expression_excluded_files"] = "3"
        for key in ["files_examined", "payload_bytes_read", "scanned_input_bytes", "read_calls", "peak_input_buffer_bytes"] {
            empty[key] = "0"
        }
        let emptyPage = try scopedPage(empty)
        precondition(emptyPage.summary.complete && emptyPage.summary.matchCountComplete
            && emptyPage.summary.searchedFiles == 0 && emptyPage.summary.payloadBytes == 0)

        let progressiveCatalog = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(StreamProgressFixture.catalog(owner)), owner: owner)
        let beginning = StreamProgressFixture.progress(owner, 5, request, sequence: 1, count: 0,
            examined: 0, payload: 16_384, primaryNeedle: "old")
        let first = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(beginning), catalog: progressiveCatalog, request: request)
        var replacement = beginning; replacement["progress_sequence"] = "2"
        replacement["needle"] = "new"; replacement["primary_needle"] = "new"
        rejects("parsed primary changes before any rows exist") {
            _ = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(replacement),
                catalog: progressiveCatalog, request: request, previous: first)
        }
        replacement = beginning; replacement["progress_sequence"] = "2"
        replacement["expression_scope_files"] = "1"; replacement["expression_excluded_files"] = "1"
        replacement["files_unexamined"] = "1"
        rejects("expression path-filter universe changes during progress") {
            _ = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(replacement),
                catalog: progressiveCatalog, request: request, previous: first)
        }
        let middle = StreamProgressFixture.progress(owner, 5, request, sequence: 2, count: 3, primaryNeedle: "old")
        let progress = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(middle),
            catalog: progressiveCatalog, request: request, previous: first)
        let stoppedWire = StreamProgressFixture.report(owner, 5, request, stopped: true, count: 3, primaryNeedle: "old")
        let stopped = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(stoppedWire)),
            catalog: progressiveCatalog, root: progressiveCatalog.root, request: request, requireTerminal: true)
        try progress.validateTerminal(stopped)
        precondition(stopped.summary.stop == "user-stopped" && !stopped.summary.matchCountComplete
            && stopped.summary.examinedFiles == 1 && stopped.summary.unexaminedFiles == 1)

        let paged = try AtlasWorkspaceStreamRequest(needle: expressionQuery, mode: .expression)
        let pages = StreamProgressFixture.report(owner, 6, paged, stopped: false, primaryNeedle: "old")
        let initial = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(pages)),
            catalog: progressiveCatalog, root: progressiveCatalog.root, request: paged)
        var last = StreamFixture.page(pages, offset: 32)
        last["needle"] = "new"; last["primary_needle"] = "new"
        rejects("parsed primary changes between terminal pages") {
            _ = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(last), catalog: progressiveCatalog,
                root: progressiveCatalog.root, request: paged, previous: initial.summary, offset: 32)
        }
    }

    @MainActor static func expressionModelTests() async throws {
        let probe = StreamProbe(expressionPrimary: "old")
        let model = AtlasWorkspaceStreamModel(transport: probe.progressiveTransport,
            query: expressionQuery, caseSensitive: false, mode: .expression)
        precondition(!model.countAllMatches && model.effectiveCountAllMatches)
        model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 1, access: nil))
        try await wait("expression catalog") { !model.busy && model.catalog != nil }
        let gate = ObservedReaderGate(); probe.blockProgress(gate); model.search()
        try await wait("expression primary progress") { gate.entered && model.progress?.summary.retainedHits == 256 }
        precondition(model.progress?.summary.primaryNeedle == "old"
            && model.progress?.summary.request.needle == expressionQuery
            && model.progress?.summary.request.countAllMatches == true && !model.canSelect)
        model.stopAndKeep(); gate.release()
        try await wait("stopped expression pages") { !model.busy && model.reportAuthorized }
        let report = model.report!, target = report.target(for: report.hits[0])
        precondition(report.hits.count == 256 && report.summary.matchesSeen == 1_000
            && report.summary.stop == "user-stopped" && !report.summary.matchCountComplete
            && probe.stopCount == 1 && !probe.stopCanceledWork)
        model.select(target); try await wait("expression primary witness") { !model.busy && model.witness != nil }
        precondition(model.witness?.text == "old")
        let contextProbe = StreamContextProbe(); model.readCurrentContext(transport: contextProbe.transport)
        let context = model.currentContext!; context.start()
        try await wait("expression current literal context") { context.model.page != nil && !context.model.busy }
        precondition(context.model.searchSelection == NSRange(location: 1024, length: 3))
        model.queryText = expressionQuery + " additional"
        precondition(context.model.closed && model.currentContext == nil && model.report == nil && model.witness == nil)
        let hitCalls = probe.hitCount; model.select(target); precondition(probe.hitCount == hitCalls)

        let late = ObservedReaderGate(); probe.blockProgress(late); model.search()
        try await wait("expression work before mode change") { late.entered && model.progress != nil }
        model.mode = .text
        precondition(!model.effectiveCountAllMatches && !model.countAllMatches && !model.busy
            && model.progress == nil && model.report == nil)
        late.release(); try await wait("expression revoked worker drains") { probe.activeCount == 0 }
        await Task.yield(); precondition(model.report == nil && model.progress == nil)

        model.queryText = "old"; model.search()
        try await wait("restored literal counting preference") { !model.busy && model.reportAuthorized }
        precondition(model.report?.summary.request.mode == .text && model.report?.summary.request.countAllMatches == false)
        model.mode = .expression; model.queryText = expressionQuery; model.search()
        try await wait("complete counted expression") { !model.busy && model.reportAuthorized }
        precondition(model.report?.summary.matchesSeen == 2_000 && model.report?.summary.matchCountComplete == true
            && model.report?.summary.retainedHits == 256 && model.report?.summary.expression != nil)
        precondition(model.canScanLater && !model.canScanEarlier)
        model.clear(); try await wait("clear expression evidence") { !model.busy }
        precondition(model.canSearch && model.report == nil && model.witness == nil)
        model.close(); try await wait("expression owner retirement") { probe.closedCount == probe.createCount }
    }

    static func expressionWindowWireTests() throws {
        let owner: UInt64 = 0xfedcba9876543210
        let catalog = try AtlasWorkspaceStreamCatalog.decode(StreamFixture.json(StreamFixture.catalog(owner)), owner: owner)
        let request = try AtlasWorkspaceStreamRequest(needle: expressionQuery, maximumMatches: 2,
            mode: .expression, pageStartAfter: 3)
        precondition(request.countAllMatches && request.pageStartAfter == 3)
        let wire = StreamFixture.matchWindow(owner, 1, request, total: 6, primaryNeedle: "old")
        let page = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(wire)),
            catalog: catalog, root: catalog.root, request: request)
        let report = try AtlasWorkspaceStreamReport(summary: page.summary, hits: page.hits)
        precondition(report.summary.complete && report.summary.matchCountComplete && report.summary.matchesSeen == 6
            && report.summary.skippedMatches == 3 && report.summary.nextStartAfter == 5
            && report.hits.map(\.occurrence) == [4, 5] && report.summary.primaryNeedle == "old")
        let target = report.target(for: report.hits[0])
        let selected = StreamFixture.witness(wire, index: 0)
        let witness = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(selected), report: report,
            root: catalog.root, target: target)
        precondition(witness.text == "old" && witness.originalHex == "6f6c64")
        var wrong = selected; wrong["page_start_after"] = "0"
        rejects("expression witness from the initial window") {
            _ = try AtlasWorkspaceStreamWitness.decode(StreamFixture.json(wrong), report: report,
                root: catalog.root, target: target)
        }

        var progressWire = StreamFixture.page(wire)
        progressWire["command"] = "progress"; progressWire["terminal"] = false
        progressWire["selection_available"] = false; progressWire["progress_sequence"] = "1"
        progressWire["search_complete"] = false; progressWire["match_count_complete"] = false
        let progress = try AtlasWorkspaceStreamProgress.decode(StreamFixture.json(progressWire), catalog: catalog, request: request)
        try progress.validateTerminal(page)
        precondition(progress.summary.skippedMatches == 3 && progress.page.hits.map(\.occurrence) == [4, 5])

        let finalRequest = try AtlasWorkspaceStreamRequest(needle: expressionQuery, maximumMatches: 2,
            mode: .expression, pageStartAfter: 5)
        let finalWire = StreamFixture.matchWindow(owner, 2, finalRequest, total: 6, primaryNeedle: "old")
        let finalPage = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(finalWire)),
            catalog: catalog, root: catalog.root, request: finalRequest)
        let final = try AtlasWorkspaceStreamReport(summary: finalPage.summary, hits: finalPage.hits)
        precondition(final.summary.complete && final.summary.truncated && final.summary.nextStartAfter == nil
            && final.hits.map(\.occurrence) == [6] && !final.admits(target))

        let beyond = try AtlasWorkspaceStreamRequest(needle: expressionQuery, maximumMatches: 2,
            caseSensitive: false, mode: .expression, pageStartAfter: 9_007_199_254_740_993)
        let emptyWire = StreamFixture.matchWindow(owner, 3, beyond, total: 6, primaryNeedle: "old")
        let empty = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(emptyWire)),
            catalog: catalog, root: catalog.root, request: beyond)
        precondition(empty.summary.request.pageStartAfter == 9_007_199_254_740_993 && empty.hits.isEmpty
            && empty.summary.complete && empty.summary.matchesSeen == 6 && empty.summary.skippedMatches == 6)
        var rounded = emptyWire; rounded["page_start_after"] = "9007199254740992"
        rejects("rounded expression-window ordinal") {
            _ = try AtlasWorkspaceStreamPage.decode(StreamFixture.json(StreamFixture.page(rounded)),
                catalog: catalog, root: catalog.root, request: beyond)
        }
    }

    @MainActor static func expressionWindowModelTests() async throws {
        let probe = StreamProbe(expressionPrimary: "old")
        let model = AtlasWorkspaceStreamModel(transport: probe.transport, query: expressionQuery,
            caseSensitive: false, mode: .expression)
        probe.enableMatchWindows()
        model.open(.init(root: StreamFixture.root, project: UUID(), browserOwner: 1, access: nil))
        try await wait("expression window catalog") { !model.busy && model.catalog != nil }
        model.search(); try await wait("first expression window") { !model.busy && model.reportAuthorized }
        let first = model.report!, oldTarget = first.target(for: first.hits[0])
        precondition(first.hits.count == 256 && first.summary.matchesSeen == 600
            && first.summary.matchCountComplete && model.canScanLater && !model.canScanEarlier)
        model.scanLater(); try await wait("second expression window") { !model.busy && model.reportAuthorized }
        let second = model.report!
        precondition(second.summary.request.mode == .expression && second.summary.request.needle == expressionQuery
            && second.summary.request.countAllMatches && !second.summary.request.caseSensitive
            && second.summary.request.pageStartAfter == 256 && second.summary.primaryNeedle == "old"
            && second.summary.matchesSeen == 600 && second.hits.first?.occurrence == 257
            && second.hits.last?.occurrence == 512 && !second.admits(oldTarget))
        let calls = probe.hitCount; model.select(oldTarget); precondition(probe.hitCount == calls)
        model.select(second.target(for: second.hits[0]))
        try await wait("later expression primary witness") { !model.busy && model.witness != nil }
        precondition(model.witness?.text == "old")
        let contextProbe = StreamContextProbe(); model.readCurrentContext(transport: contextProbe.transport)
        let context = model.currentContext!; context.start()
        try await wait("later expression primary context") { !context.model.busy && context.model.page != nil }
        precondition(context.model.searchSelection == NSRange(location: 1024, length: 3))
        model.scanLater(); precondition(context.model.closed && model.currentContext == nil)
        try await wait("last expression window") { !model.busy && model.reportAuthorized }
        precondition(model.report?.summary.request.pageStartAfter == 512 && model.report?.hits.count == 88
            && model.report?.summary.matchesSeen == 600 && !model.canScanLater && model.canScanEarlier)
        model.scanEarlier(); try await wait("earlier expression observation") { !model.busy && model.reportAuthorized }
        let earlier = model.report!
        precondition(earlier.summary.request.pageStartAfter == 256 && earlier.summary.identity.generation > second.summary.identity.generation)
        let gate = ObservedReaderGate(); probe.blockSearch(gate); model.scanLater()
        try await wait("cancelable later expression scan") { gate.entered }
        model.cancel(); gate.release(); try await wait("expression window drains") { probe.activeCount == 0 }
        await Task.yield()
        precondition(model.report?.summary.identity == earlier.summary.identity
            && !model.reportAuthorized && !model.canScanLater && !model.canScanEarlier)
        model.search(); try await wait("expression restart at first window") { !model.busy && model.reportAuthorized }
        precondition(model.report?.summary.request.pageStartAfter == 0 && model.report?.hits.first?.occurrence == 1)
        model.close(); try await wait("expression window owner retirement") { probe.closedCount == probe.createCount }
    }
}
