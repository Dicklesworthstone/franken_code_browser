import Foundation

/// Exact activation uses production Reader receipt admission and the production
/// captured-hit selector. Matching and source decoding remain engine concerns.
enum AtlasCapturedRegexTests {
    private static let pattern = "[a-z][0-9]+|\\0|😀"

    private static func selected(text: String = "b22", start: UInt64 = 14, end: UInt64 = 20,
                                 bytes: UInt64 = 24, ordinal: UInt64 = 2,
                                 hex: String = "620032003200", pattern: String = AtlasCapturedRegexTests.pattern,
                                 rawPath: [UInt8]? = nil) -> AtlasSearchCapturedHit {
        .init(root: "/repo", path: "src.rs", needle: text, start: start, end: end, capturedBytes: bytes,
            openReader: { _ in "retained capture" }, mode: .regex, caseSensitive: true, rawPath: rawPath,
            regexQuery: pattern, regex: .init(sourceOccurrence: ordinal, originalHex: hex))
    }
    private static func identity(_ selected: AtlasSearchCapturedHit, encoding: String = "utf16le") -> AtlasReaderIdentity {
        .init(owner: 100, file: 1, revision: 1, capturedBytes: selected.capturedBytes,
            pathBytes: selected.pathBytes, encoding: encoding, displayPath: selected.path)
    }
    private static func report(_ selected: AtlasSearchCapturedHit, identity: AtlasReaderIdentity,
                               total: UInt64 = 3, change: (inout [String: Any]) -> Void = { _ in }) throws -> AtlasReaderFindReport {
        let cursor = selected.regex!.sourceOccurrence - 1
        let pattern = selected.regexQuery!
        var wire: [String: Any] = [
            "schema": "fcb.reader-session/1", "status": "ok", "command": "find",
            "owner": String(identity.owner), "file_id": String(identity.file), "source_revision": String(identity.revision),
            "captured_bytes": String(identity.capturedBytes), "encoding": identity.encoding,
            "additional_source_bytes_read": "0", "native_presented": false,
            "path": ["encoding": "unix-bytes", "display": identity.displayPath,
                "hex": identity.pathBytes.map { String(format: "%02x", $0) }.joined()],
            "query_generation": "37", "needle": pattern, "mode": "decoded-text-regex",
            "requested_mode": "regex", "realized_mode": "decoded-text-regex",
            "query_syntax": "fcb-bounded-regex/1", "match_policy": "leftmost-longest-nonoverlapping",
            "state": "complete-observed-input", "search_complete": true, "match_count_complete": true,
            "case_sensitive": true, "count_all_matches": true, "scanned_bytes": String(identity.capturedBytes),
            "matches_seen": String(total), "retained_hits": "1", "retained_limit": "1",
            "rows_truncated": total > 1, "page_start_after": String(cursor), "skipped_matches": String(cursor),
            "has_more_matches": cursor + 1 < total, "literal_original_hex": NSNull(), "unsupported_at": NSNull(),
            "hits": [["hit_index": "0", "occurrence_id": String(cursor + 1),
                "original_range": ["start": String(selected.start), "end": String(selected.end)],
                "matched_text": selected.needle, "original_hex": selected.regex!.originalHex]]
        ]
        change(&wire)
        let json = String(decoding: try JSONSerialization.data(withJSONObject: wire), as: UTF8.self)
        return try AtlasReaderFindReport.decode(json,
            info: AtlasReaderInfo(identity: identity, origin: "host-supplied", captureSHA256: nil),
            generation: 37, needle: pattern, options: AtlasReaderFindOptions(mode: .regex).effective, startAfter: cursor)
    }
    @MainActor private static func refused(_ selected: AtlasSearchCapturedHit,
        identity: AtlasReaderIdentity, result: () throws -> AtlasReaderFindReport) async {
        var reads = 0
        do {
            _ = try await AtlasCapturedReader.activateRegex(selected, identity: identity,
                findPage: { _, _ in try result() }, read: { _ in reads += 1; return "wrong source" })
            preconditionFailure("A different Regex witness authorized selection")
        } catch {}
        precondition(reads == 0, "Refused Regex must not read an approximate occurrence")
    }
    @MainActor static func run() async throws {
        let largeText = String(repeating: "\0", count: 16_384)
        let cases: [(AtlasSearchCapturedHit, String, UInt64)] = [
            (selected(), "utf16le", 3),
            (selected(text: "\0", start: 22, end: 24, ordinal: 3, hex: "0000"), "utf16be", 3),
            (selected(text: "😀", start: 3, end: 7, bytes: 7, ordinal: 1, hex: "f09f9880"), "utf8", 1),
            (selected(text: "b22", start: 50_020, end: 50_026, bytes: 50_030, ordinal: 5005), "utf16le", 5005),
            (selected(text: largeText, start: 0, end: 16_384, bytes: 16_384, ordinal: 1,
                hex: String(repeating: "00", count: 16_384), pattern: "\\0+"), "utf8", 1),
            (selected(rawPath: [115, 114, 99, 47, 255, 46, 114, 115]), "utf16le", 3)
        ]
        for (selected, encoding, total) in cases {
            let source = identity(selected, encoding: encoding)
            var requested: [UInt64] = [], reads = 0
            let activated = try await AtlasCapturedReader.activateRegex(selected, identity: source,
                findPage: { pattern, cursor in
                    precondition(pattern.utf8.elementsEqual(selected.regexQuery!.utf8), "Replay the pattern, not actual matched text")
                    requested.append(cursor)
                    return try report(selected, identity: source, total: total)
                }, read: { target in reads += 1; return target })
            precondition(requested == [selected.regex!.sourceOccurrence - 1] && reads == 1,
                "One exact ordinal request activates early or late Regex occurrences")
            precondition(activated.index == 0 && activated.target.mode == .regex
                && activated.page.start == selected.start && activated.page.end == selected.end
                && activated.page.needle.utf8.elementsEqual(selected.needle.utf8)
                && activated.page.originalHex == selected.regex!.originalHex,
                "UTF-8, UTF-16, NUL and raw filenames preserve exact captured witnesses")
        }

        let target = selected(), source = identity(selected())
        await refused(target, identity: source) {
            try report(target, identity: source) { $0["needle"] = "b22" }
        }
        for field in ["matched_text", "original_hex", "occurrence_id"] {
            await refused(target, identity: source) {
                try report(target, identity: source) { wire in
                    var rows = wire["hits"] as! [[String: Any]]
                    rows[0][field] = field == "matched_text" ? "b23" : (field == "original_hex" ? "620032003300" : "1")
                    wire["hits"] = rows
                }
            }
        }
        await refused(target, identity: source) {
            try report(target, identity: source) { wire in
                var rows = wire["hits"] as! [[String: Any]]
                rows[0]["original_range"] = ["start": "16", "end": "22"]
                wire["hits"] = rows
            }
        }
        var wrongPath = selected(); wrongPath.rawPath = Array("other.rs".utf8)
        await refused(target, identity: source) { try report(wrongPath, identity: identity(wrongPath)) }

        // Canonically equivalent Strings cannot substitute captured UTF-8.
        let composed = selected(text: "é", start: 2, end: 4, bytes: 4, ordinal: 1, hex: "c3a9", pattern: "é")
        await refused(composed, identity: identity(composed, encoding: "utf8")) {
            try report(composed, identity: identity(composed, encoding: "utf8"), total: 1) { wire in
                var rows = wire["hits"] as! [[String: Any]]
                rows[0]["matched_text"] = "e\u{301}"; wire["hits"] = rows
            }
        }
        var active = true, reads = 0
        do {
            _ = try await AtlasCapturedReader.activateRegex(target, identity: source,
                findPage: { _, _ in active = false; return try report(target, identity: source) },
                read: { _ in reads += 1; return "stale page" }, isCurrent: { active })
            preconditionFailure("Superseded Regex activation published")
        } catch AtlasReaderError.canceled {}
        precondition(reads == 0, "Superseded activation stops before selecting source")

        var literalQueries = 0
        do {
            _ = try await AtlasCapturedReader.activate(target, identity: source,
                find: { _ in literalQueries += 1; return try report(target, identity: source) }, read: { $0 })
            preconditionFailure("Regex entered literal replay")
        } catch AtlasReaderError.invalidResponse {}
        precondition(literalQueries == 0, "Unsupported legacy route never reinterprets Regex as literal")
        print("Captured Regex activation: exact ordinals, UTF-16/NUL witnesses, limits and stale refusal passed")
    }
}
