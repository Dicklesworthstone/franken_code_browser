// Production native admission and navigation tests. Explicit receipts are
// transport fixtures; the Rust engine alone parses and matches regex patterns.
import Foundation
import Dispatch

private let regexText = "😀 a1 b222 \0 c3 d4"
private let regexBytes: [UInt8] = [255, 254]
    + regexText.utf16.flatMap { [UInt8($0 & 255), UInt8($0 >> 8)] }
private let regexPattern = "[ab][0-9]+"
private let finiteRegexPattern = "[ab][0-9]{1,3}"
private let regexPagingPattern = "[a-z][0-9]+"
private let regexOptions = AtlasReaderFindOptions(mode: .regex)
private typealias RegexFixtureHit = (start: UInt64, end: UInt64, utf8Start: UInt64, utf8End: UInt64, text: String)
private func regexHits(_ pattern: String) -> [RegexFixtureHit] {
    switch pattern {
    case regexPattern, finiteRegexPattern: [(8, 12, 5, 7, "a1"), (14, 22, 8, 12, "b222")]
    case regexPagingPattern:
        [(8, 12, 5, 7, "a1"), (14, 22, 8, 12, "b222"),
         (28, 32, 15, 17, "c3"), (34, 38, 18, 20, "d4")]
    case "\\0": [(24, 26, 13, 14, "\0")]
    case "😀": [(2, 6, 0, 4, "😀")]
    default: []
    }
}
private func regexHex(_ bytes: some Sequence<UInt8>) -> String {
    bytes.map { String(format: "%02x", $0) }.joined()
}
private func regexJSON(_ value: [String: Any]) -> String {
    String(data: try! JSONSerialization.data(withJSONObject: value), encoding: .utf8)!
}
private func regexHeader(_ command: String) -> [String: Any] {
    ["schema": "fcb.reader-session/1", "status": "ok", "command": command, "owner": "7",
     "file_id": "1", "source_revision": "1", "captured_bytes": String(regexBytes.count),
     "encoding": "utf16le", "additional_source_bytes_read": "0", "native_presented": false,
     "path": ["encoding": "unix-bytes", "hex": regexHex("/project/regex".utf8), "display": "/project/regex"],
     "capture_origin": "regular-file-observation-not-atomic"]
}
private func regexPacket(generation: UInt64 = 1, pattern: String = regexPattern,
                         startAfter: UInt64 = 0, limit: UInt64 = 1) -> [String: Any] {
    let all = regexHits(pattern)
    let skipped = min(startAfter, UInt64(all.count))
    let rows = Array(all.dropFirst(Int(skipped)).prefix(Int(limit)))
    var out = regexHeader("find")
    out["query_generation"] = String(generation); out["needle"] = pattern
    out["mode"] = "decoded-text-regex"; out["requested_mode"] = "regex"
    out["realized_mode"] = "decoded-text-regex"; out["query_syntax"] = "fcb-bounded-regex/1"
    out["match_policy"] = "leftmost-longest-nonoverlapping"
    out["case_sensitive"] = true; out["count_all_matches"] = true
    out["state"] = "complete-observed-input"; out["search_complete"] = true
    out["match_count_complete"] = true; out["rows_truncated"] = all.count > rows.count
    out["scanned_bytes"] = String(regexBytes.count); out["matches_seen"] = String(all.count)
    out["retained_hits"] = String(rows.count); out["retained_limit"] = String(limit)
    out["page_start_after"] = String(startAfter); out["skipped_matches"] = String(skipped)
    out["has_more_matches"] = UInt64(all.count) - skipped > UInt64(rows.count)
    out["literal_original_hex"] = NSNull(); out["unsupported_at"] = NSNull()
    out["hits"] = rows.enumerated().map { index, hit in
        ["hit_index": String(index), "occurrence_id": String(skipped + UInt64(index) + 1),
         "original_range": ["start": String(hit.start), "end": String(hit.end)],
         "matched_text": hit.text,
         "original_hex": regexHex(regexBytes[Int(hit.start)..<Int(hit.end)])] as [String: Any]
    }
    return out
}
private func regexPage(generation: UInt64? = nil, pattern: String = regexPattern,
                       ordinal: UInt64 = 0) -> [String: Any] {
    var out = regexHeader(generation == nil ? "window" : "hit")
    out["text_kind"] = "logical-captured-text-not-shaped"
    out["requested_original_range"] = ["start": "0", "end": String(regexBytes.count)]
    out["visible_range"] = ["start": "2", "end": String(regexBytes.count)]
    out["text"] = regexText; out["original_hex"] = regexHex(regexBytes.dropFirst(2))
    out["range_limited"] = false; out["boundaries_adjusted"] = true; out["has_replacements"] = false
    out["first_physical_line"] = NSNull(); out["next_offset"] = NSNull(); out["selection"] = NSNull()
    if let generation {
        let hit = regexHits(pattern)[Int(ordinal)]
        out["selection"] = ["query_generation": String(generation),
            "original_range": ["start": String(hit.start), "end": String(hit.end)],
            "window_utf8_range": ["start": String(hit.utf8Start), "end": String(hit.utf8End)],
            "original_hex": regexHex(regexBytes[Int(hit.start)..<Int(hit.end)])]
    }
    return out
}

private final class RegexTransport: @unchecked Sendable {
    private let lock = NSLock()
    private var calls: [String] = []
    private var pattern = regexPattern
    private var pageStart: UInt64 = 0
    private var paused = false
    private var error: String?
    private let variablePages: Bool
    private let captured: Bool
    let entered = DispatchSemaphore(value: 0), gate = DispatchSemaphore(value: 0)
    init(variablePages: Bool = false, captured: Bool = false) {
        self.variablePages = variablePages; self.captured = captured
    }
    var log: [String] { lock.lock(); defer { lock.unlock() }; return calls }
    func pause() { lock.lock(); paused = true; lock.unlock() }
    func fail(_ code: String) { lock.lock(); error = code; lock.unlock() }
    private func record(_ value: String) { lock.lock(); calls.append(value); lock.unlock() }
    private func packet(_ value: [String: Any]) -> String {
        guard captured else { return regexJSON(value) }
        var value = value
        value["path"] = ["encoding": "unix-bytes", "hex": regexHex("regex".utf8), "display": "regex"]
        value["capture_origin"] = "host-supplied"
        value["initial_source_bytes_read"] = "0"; value["initial_read_calls"] = "0"
        return regexJSON(value)
    }
    func importInfo() -> String { record("import"); return packet(regexHeader("info")) }
    var source: AtlasReaderTransport {
        .init(create: { 7 }, open: { [self] _, _, _ in
            record("open"); return packet(regexHeader("info"))
        }, window: { [self] _, _, _ in packet(regexPage()) }, lines: { _, _, _, _ in nil },
        cancel: { [self] _ in record("cancel"); return true },
        close: { [self] _ in precondition(!Thread.isMainThread); record("close"); return true },
        retirementFailed: { preconditionFailure("unexpected reader retirement failure") })
    }
    func search(supportsRegex: Bool = true) -> AtlasReaderSearchTransport {
        var transport = AtlasReaderSearchTransport(find: { [self] _, _, _, _, _ in
            record("literal"); return nil
        }, hit: { [self] _, generation, index, context in
            precondition(!Thread.isMainThread && context == AtlasReaderHitTarget.contextBytes)
            lock.lock(); let value = pattern, ordinal = pageStart + index
            calls.append("hit:\(generation):\(index)"); lock.unlock()
            return packet(regexPage(generation: generation, pattern: value, ordinal: ordinal))
        })
        if supportsRegex {
            transport.findRegexPage = { [self] _, generation, query, start, count, bytes, flags in
                precondition(!Thread.isMainThread && flags == 0
                    && count == (captured ? 1 : AtlasReaderFindReport.maxHits) && bytes == UInt64(regexBytes.count))
                lock.lock(); pattern = query; pageStart = start
                let block = paused, failure = error; paused = false; error = nil
                calls.append("regex:\(generation):\(start)"); calls.append("regex-limit:\(count)"); lock.unlock()
                if block { entered.signal(); precondition(gate.wait(timeout: .now() + .seconds(5)) == .success) }
                if let failure {
                    return regexJSON(["schema": "fcb.reader-session/1", "status": "error",
                        "owner": "7", "exit_code": "2", "error": ["code": failure]])
                }
                // A host may reduce each result page to its witness budget;
                // the admitted row count need not match the preceding page.
                let limit: UInt64 = variablePages ? (start == 0 ? 2 : (start == 1 ? 3 : 1)) : 1
                return packet(regexPacket(generation: generation, pattern: query, startAfter: start, limit: limit))
            }
        }
        return transport
    }
}

@MainActor enum AtlasReaderRegexTests {
    private static var checks = 0
    private static func check(_ value: @autoclosure () -> Bool, _ message: String) {
        checks += 1; precondition(value(), message)
    }
    private static func rejects(_ message: String, _ body: () throws -> Void) {
        do { try body(); check(false, message) }
        catch let error as AtlasReaderError {
            switch error {
            case .invalidResponse, .invalidInput, .unavailable: checks += 1
            default: check(false, "unexpected refusal: \(error)")
            }
        } catch { check(false, "unexpected error: \(error)") }
    }
    private static func wait(_ message: String, _ predicate: () -> Bool) {
        let deadline = Date().addingTimeInterval(5)
        var result = predicate()
        while !result, Date() < deadline {
            _ = RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.005))
            result = predicate()
        }
        check(result, message)
    }
    static func run() throws -> Int {
        let info = try AtlasReaderInfo.decode(regexJSON(regexHeader("info")), handle: 7, path: "/project/regex")
        func decode(_ packet: [String: Any], pattern: String = regexPattern,
                    generation: UInt64 = 1, start: UInt64 = 0) throws -> AtlasReaderFindReport {
            try AtlasReaderFindReport.decode(regexJSON(packet), info: info, generation: generation,
                needle: pattern, options: regexOptions, startAfter: start)
        }
        let report = try decode(regexPacket())
        check(report.complete && report.matchesSeen == 2 && report.hits.count == 1 && report.hasMoreMatches,
            "regex count or result paging was lost")
        check(report.needle == regexPattern && report.expression == nil && report.originalHex == nil
            && report.target(at: 0)?.needle == "a1" && report.target(at: 0)?.mode == .regex,
            "pattern syntax was substituted for the variable source witness")
        check(report.summary.contains("case-sensitive regex") && report.summary.contains("Matches 1–1 of 2"),
            "regex count summary lost its comparison policy")
        let second = try decode(regexPacket(generation: 2, startAfter: 1), generation: 2, start: 1)
        let target = second.target(at: 0)!
        let page = try AtlasReaderPage.decode(regexJSON(regexPage(generation: 2, ordinal: 1)),
            info: info, request: .hit(target))
        check(target.needle == "b222" && target.start == 14 && target.end == 22
            && target.originalHex == "6200320032003200" && page.selection?.utf8Start == 8,
            "variable-length UTF-16 witness lost its absolute byte range")
        let nul = try decode(regexPacket(pattern: "\\0"), pattern: "\\0")
        let nulTarget = nul.target(at: 0)!
        let nulPage = try AtlasReaderPage.decode(regexJSON(regexPage(generation: 1, pattern: "\\0")),
            info: info, request: .hit(nulTarget))
        check(nulTarget.needle == "\0" && nulTarget.originalHex == "0000"
            && nulPage.selection?.utf8End == 14, "regex NUL witness was rejected or treated as a C string")
        rejects("literal NUL admission was accidentally broadened") {
            try AtlasReaderFindReport.validateMatchedText("\0")
        }
        for input in ["", String(repeating: "a", count: 1025), "a\0b"] {
            rejects("invalid regex input accepted") { try AtlasReaderFindReport.validateNeedle(input, mode: .regex) }
        }
        try AtlasReaderFindReport.validateNeedle(String(repeating: "a", count: 1024), mode: .regex)
        for key in ["requested_mode", "realized_mode", "query_syntax", "match_policy"] {
            var bad = regexPacket(); bad.removeValue(forKey: key)
            rejects("missing regex compatibility field \(key)") { _ = try decode(bad) }
        }
        let corruptions: [(String, Any)] = [
            ("mode", "exact-decoded-literal"), ("requested_mode", "expression"),
            ("realized_mode", "raw-bytes"), ("query_syntax", "fcb-bounded-regex/2"),
            ("match_policy", "leftmost-first"), ("case_sensitive", false),
            ("count_all_matches", false), ("needle", "[ab]+"),
            ("literal_original_hex", "61003100"), ("needle_hex", "61"),
            ("expression_qualified", NSNull()), ("expression", regexPattern),
            ("primary_needle", "a1"), ("predicate_scope", "retained-source-capture")
        ]
        for (key, value) in corruptions {
            var bad = regexPacket(); bad[key] = value
            rejects("corrupt regex receipt accepted: \(key)") { _ = try decode(bad) }
        }
        var partial = regexPacket(); partial["state"] = "byte-limit"
        partial["search_complete"] = false; partial["match_count_complete"] = false
        rejects("partial regex rows acquired navigation authority") { _ = try decode(partial) }
        var overlap = regexPacket(limit: 2)
        var overlappingRows = overlap["hits"] as! [[String: Any]]
        overlappingRows[1]["original_range"] = ["start": "10", "end": "14"]
        overlappingRows[1]["original_hex"] = "31002000"; overlappingRows[1]["matched_text"] = "1 "
        overlap["hits"] = overlappingRows
        rejects("nonoverlapping regex receipt admitted overlapping ranges") { _ = try decode(overlap) }
        for key in ["matched_text", "original_hex"] {
            var bad = regexPacket(), rows = regexPacket()["hits"] as! [[String: Any]]
            rows[0].removeValue(forKey: key); bad["hits"] = rows
            rejects("missing per-match regex witness accepted") { _ = try decode(bad) }
        }
        for text in ["", String(repeating: "a", count: 16_385)] {
            var bad = regexPacket(), rows = regexPacket()["hits"] as! [[String: Any]]
            rows[0]["matched_text"] = text; bad["hits"] = rows
            rejects("empty or oversized regex witness accepted") { _ = try decode(bad) }
        }
        var changedText = regexPage(generation: 2, ordinal: 1)
        changedText["text"] = regexText.replacingOccurrences(of: "b222", with: "b223")
        rejects("regex selection trusted changed decoded text") {
            _ = try AtlasReaderPage.decode(regexJSON(changedText), info: info, request: .hit(target))
        }
        var changedBytes = regexPage(generation: 2, ordinal: 1)
        var changedSelection = changedBytes["selection"] as! [String: Any]
        changedSelection["original_hex"] = "6200320032003300"
        changedBytes["selection"] = changedSelection
        rejects("regex selection trusted changed original bytes") {
            _ = try AtlasReaderPage.decode(regexJSON(changedBytes), info: info, request: .hit(target))
        }
        for bytes in [UInt64(1024 * 1024 + 2), AtlasReaderLimits.captureBytes] {
            var largeHeader = regexHeader("info"); largeHeader["captured_bytes"] = String(bytes)
            let largeInfo = try AtlasReaderInfo.decode(regexJSON(largeHeader), handle: 7, path: "/project/regex")
            var largePacket = regexPacket(pattern: finiteRegexPattern, limit: 2)
            largePacket["captured_bytes"] = String(bytes); largePacket["scanned_bytes"] = String(bytes)
            var rows = largePacket["hits"] as! [[String: Any]]
            rows[0]["original_range"] = ["start": String(bytes - 12), "end": String(bytes - 8)]
            rows[1]["original_range"] = ["start": String(bytes - 8), "end": String(bytes)]
            largePacket["hits"] = rows
            let large = try AtlasReaderFindReport.decode(regexJSON(largePacket), info: largeInfo,
                generation: 1, needle: finiteRegexPattern, options: regexOptions, startAfter: 0)
            check(large.complete && large.matchesSeen == 2 && large.hits.count == 2
                && large.target(at: 1)?.end == bytes && large.target(at: 1)?.originalHex == "6200320032003200",
                "complete large-source regex lost its EOF witness")
            var partialLarge = largePacket; partialLarge["scanned_bytes"] = String(bytes - 2)
            rejects("large regex accepted a prefix as complete coverage") {
                _ = try AtlasReaderFindReport.decode(regexJSON(partialLarge), info: largeInfo,
                    generation: 1, needle: finiteRegexPattern, options: regexOptions, startAfter: 0)
            }
        }
        let tooLarge = String(AtlasReaderFindReport.maximumRegexSourceBytes + 1)
        var oversizedHeader = regexHeader("info"); oversizedHeader["captured_bytes"] = tooLarge
        var oversizedPacket = regexPacket()
        oversizedPacket["captured_bytes"] = tooLarge; oversizedPacket["scanned_bytes"] = tooLarge
        rejects("regex source beyond the native profile was accepted") {
            let oversizedInfo = try AtlasReaderInfo.decode(regexJSON(oversizedHeader), handle: 7, path: "/project/regex")
            _ = try AtlasReaderFindReport.decode(regexJSON(oversizedPacket), info: oversizedInfo,
                generation: 1, needle: regexPattern, options: regexOptions, startAfter: 0)
        }
        let beyond = try decode(regexPacket(startAfter: 9), start: 9)
        check(beyond.complete && beyond.hits.isEmpty && beyond.matchesSeen == 2 && !beyond.hasMoreMatches,
            "later empty regex page lost the complete count")

        let preference = AtlasReaderFindOptions(caseSensitive: false, countAllMatches: false, mode: .regex)
        check(preference.effective.caseSensitive && preference.effective.countAllMatches
            && !preference.caseSensitive && !preference.countAllMatches,
            "regex policy changed stored literal preferences")
        let legacy = RegexTransport()
        check(!legacy.search(supportsRegex: false).supportsPages(for: .regex), "legacy host advertised regex")
        rejects("regex fell back to a legacy literal transport") {
            _ = try legacy.search(supportsRegex: false).performFind(7, 1, regexPattern, 1,
                UInt64(regexBytes.count), options: preference)
        }
        check(legacy.log.isEmpty, "unsupported regex called a literal matcher")
        navigation()
        variablePageNavigation()
        capturedActivation()
        return checks
    }

    private static func capturedActivation() {
        let driver = RegexTransport(captured: true)
        let selected = AtlasSearchCapturedHit(root: "/project", path: "regex", needle: "b222",
            start: 14, end: 22, capturedBytes: UInt64(regexBytes.count),
            openReader: { _ in driver.importInfo() }, mode: .regex,
            regexQuery: regexPattern, regex: .init(sourceOccurrence: 2, originalHex: "6200320032003200"))
        let model = AtlasPagedReaderModel(transport: driver.source, search: driver.search(), captured: selected)
        model.open(root: "/project", path: "regex", accessLease: nil)
        wait("captured project Regex activated") { !model.busy && model.page != nil }
        check(model.fileQuery == regexPattern && model.findOptions.mode == .regex
            && model.findPositionLabel == "Match 2 of 2" && model.findReport?.retainedLimit == 1
            && model.nativeSelectionRange == NSRange(location: 6, length: 4)
            && model.matchHex == "6200320032003200", "Project Regex did not select its exact captured occurrence")
        check(driver.log.contains("regex:1:1") && driver.log.contains("regex-limit:1")
            && driver.log.contains("import") && !driver.log.contains("open") && !driver.log.contains("literal"),
            "Captured activation requested unrelated witnesses or reopened the source")
        model.close()
        wait("captured Regex reader retired") { driver.log.contains("close") }
    }

    private static func variablePageNavigation() {
        let driver = RegexTransport(variablePages: true)
        let model = AtlasPagedReaderModel(transport: driver.source, search: driver.search())
        model.open(root: "/project", path: "regex", accessLease: nil)
        wait("variable regex pages opened") { !model.busy && model.page != nil }
        model.findOptions.mode = .regex; model.fileQuery = regexPagingPattern; model.find()
        wait("first variable regex page") { !model.busy && model.selectedHitIndex == 0 }
        check(model.findReport?.retainedLimit == 2 && model.findPositionLabel == "Match 1 of 4",
            "initial variable regex page lost its count")
        model.moveHit(backwards: false)
        wait("second hit on initial regex page") { !model.busy && model.selectedHitIndex == 1 }
        model.moveHit(backwards: false)
        wait("narrower later regex page") { !model.busy && model.findReport?.generation == 2 }
        check(model.findReport?.retainedLimit == 1 && model.findPositionLabel == "Match 3 of 4",
            "forward navigation skipped a narrowed result page")
        model.moveHit(backwards: true)
        wait("exact predecessor across regex pages") { !model.busy && model.findReport?.generation == 3 }
        check(model.findReport?.pageStartAfter == 1 && model.findReport?.retainedLimit == 3
            && model.findPositionLabel == "Match 2 of 4" && model.matchHex == "6200320032003200",
            "Previous used a changing page width and moved to the wrong occurrence")
        model.goToFindOccurrence("1")
        wait("return to first regex occurrence") { !model.busy && model.findReport?.generation == 4 }
        model.moveHit(backwards: true)
        wait("backward regex wrap by exact count") { !model.busy && model.findReport?.generation == 5 }
        check(model.findReport?.pageStartAfter == 3 && model.findPositionLabel == "Match 4 of 4"
            && model.matchHex == "64003400", "backward wrap used a page width instead of the final occurrence")
        model.goToFindOccurrence("1")
        wait("return before regex occurrence jump") { !model.busy && model.findReport?.generation == 6 }
        model.goToFindOccurrence("4")
        wait("direct regex occurrence jump") { !model.busy && model.findReport?.generation == 7 }
        check(model.findReport?.pageStartAfter == 3 && model.findPositionLabel == "Match 4 of 4"
            && model.nativeSelectionRange == NSRange(location: 16, length: 2),
            "Go to match inferred a page that omitted its requested occurrence")
        model.moveHit(backwards: false)
        wait("forward regex wrap after jump") { !model.busy && model.findReport?.generation == 8 }
        check(model.findPositionLabel == "Match 1 of 4", "forward wrap lost the exact regex count")
        model.close()
        wait("variable regex reader retired") { driver.log.contains("close") }
        check(driver.log.filter { $0 == "open" }.count == 1 && !driver.log.contains("literal"),
            "variable regex paging reopened source or fell back to literal matching")
    }

    private static func navigation() {
        let driver = RegexTransport()
        let model = AtlasPagedReaderModel(transport: driver.source, search: driver.search())
        model.open(root: "/project", path: "regex", accessLease: nil)
        wait("regex model open") { !model.busy && model.page != nil }
        check(model.canFindRegex, "regex transport capability hidden")
        model.findOptions = .init(caseSensitive: false, countAllMatches: false, mode: .regex)
        model.fileQuery = regexPattern; model.find()
        wait("first regex match") { !model.busy && model.selectedHitIndex == 0 }
        check(model.findReport?.complete == true && model.findReport?.matchesSeen == 2
            && model.nativeSelectionRange == NSRange(location: 3, length: 2)
            && model.matchHex == "61003100" && model.findPositionLabel == "Match 1 of 2",
            "first regex result did not select its actual source")
        model.moveHit(backwards: false)
        wait("later regex page") { !model.busy && model.findReport?.generation == 2 }
        check(model.nativeSelectionRange == NSRange(location: 6, length: 4)
            && model.matchHex == "6200320032003200" && model.findPositionLabel == "Match 2 of 2",
            "later regex page aliased its first row or reused a literal witness")
        model.moveHit(backwards: false)
        wait("regex wrap to first page") { !model.busy && model.findReport?.generation == 3 }
        check(model.findPositionLabel == "Match 1 of 2", "known exact regex count did not permit wraparound")
        let source = model.source
        driver.fail("REGEX_NULLABLE_PATTERN"); model.fileQuery = "a*"; model.find()
        wait("nullable regex refusal") { !model.busy }
        check(model.page != nil && model.source === source && model.findReport == nil
            && model.notice.contains("empty text"), "regex failure discarded source or became an empty success")
        driver.pause(); model.fileQuery = regexPattern; model.find()
        wait("regex entered worker") { driver.entered.wait(timeout: .now()) == .success }
        model.findOptions.mode = .literal
        check(!model.busy && model.findReport == nil && !model.findOptions.caseSensitive
            && !model.findOptions.countAllMatches, "mode change failed to revoke regex or restore preferences")
        driver.gate.signal()
        wait("canceled regex drained") { !model.busy }
        model.close()
        wait("regex reader retired") { driver.log.contains("close") }
        check(driver.log.filter { $0 == "open" }.count == 1 && !driver.log.contains("literal")
            && !driver.log.contains("hit:4:0") && !driver.log.contains("hit:5:0"),
            "regex reopened disk, used literal fallback, or activated failed/stale results")
    }
}
