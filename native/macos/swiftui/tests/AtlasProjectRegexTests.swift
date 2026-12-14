// Production project Regex routing, receipt admission and captured activation
// authority against fixed C responses. This is not a native/Rust integration run.
import Foundation

@_silgen_name("fixture_reset") private func resetFixture()
@_silgen_name("fixture_set") private func setFixture(_ kind: UInt32, _ index: UInt32, _ text: UnsafePointer<CChar>)
@_silgen_name("fixture_count") private func fixtureCount(_ key: UInt32) -> UInt32
@_silgen_name("fixture_expect_regex") private func expectRegex(_ pattern: UnsafePointer<CChar>)
@_silgen_name("fixture_expect_live_window")
private func expectWindow(_ generation: UInt64, _ source: UInt64, _ accepted: UInt64, _ offset: UInt64)
@_silgen_name("fixture_expect_import") private func expectImport(_ generation: UInt64, _ hit: UInt64)
@_silgen_name("fixture_expect_scope") private func expectScope(_ extensions: UnsafePointer<CChar>?, _ filenames: UnsafePointer<CChar>?)
@_silgen_name("fixture_expect_path") private func expectPath(_ kind: UInt64, _ path: UnsafePointer<CChar>)
@_silgen_name("fixture_cancel_step") private func cancelStep()
@_cdecl("fixture_mark_canceled")
public func markProjectRegexCanceled(_ context: UnsafeMutableRawPointer?) {
    guard let context else { preconditionFailure("Missing cancellation lifetime") }
    Unmanaged<AtlasSearchCancellation>.fromOpaque(context).takeUnretainedValue().cancel()
}

@main private enum AtlasProjectRegexTests {
    private typealias Object = [String: Any]
    private static let pattern = "[a-z][0-9]+|\\0"
    private static let pathHex = "7372632f612e7273"
    // UTF-16LE with BOM: "😀 a1 b22 \0". Fixture witnesses are supplied by
    // the engine boundary; native production code never decodes source bytes.
    private static let texts = ["a1", "b22", "\0"]
    private static let starts = [8, 14, 22], ends = [12, 20, 24]
    private static let hexes = ["61003100", "620032003200", "0000"]

    private static func check(_ condition: @autoclosure () -> Bool, _ message: String) {
        precondition(condition(), message)
    }
    private static func install(_ kind: UInt32, _ object: Object, index: UInt32 = 0) throws {
        let bytes = try JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
        String(decoding: bytes, as: UTF8.self).withCString { setFixture(kind, index, $0) }
    }
    private static func hit(_ index: Int, offset: Int = 0) -> Object {
        let source = offset + index
        return ["hit_id": String(index + 1), "file_id": "1", "source_revision": "1",
            "capture_sha256": String(repeating: "a", count: 64), "capture_byte_length": "24",
            "original_range": ["start": String(starts[source]), "end": String(ends[source])],
            "path": ["encoding": "unix-bytes", "hex": pathHex, "display": "src/a.rs"],
            "matched_text": texts[source], "original_hex": hexes[source],
            "source_occurrence_id": String(source + 1)]
    }
    private static func page(_ command: String, generation: Int = 1, offset: Int = 0,
                             step: Int, running: Bool, start: Int = 0,
                             scope: AtlasSearchFileScope = .all,
                             pathScope: AtlasSearchPathScope = .workspace) -> Object {
        let replay = generation > 1
        let observed = replay || step > 0 ? 3 : 0
        let retained = running ? 0 : max(0, observed - offset)
        // Intentionally vary metadata page length below both requested 64 and
        // 128 rows. Each response returns one exact prefix and cursor.
        let end = min(start + 1, retained)
        let rows = start < end ? [hit(start, offset: offset)] : []
        let more = offset + retained < observed
        var value: Object = [
            "schema": "fcb.atlas-search/1", "status": "ok", "command": command,
            "owner": "11", "source_manifest": "1", "layout_revision": "1", "query_generation": String(generation),
            "needle": pattern, "mode": "decoded-text-regex", "case_sensitive": true,
            "requested_mode": "regex", "realized_mode": "decoded-text-regex",
            "query_syntax": "fcb-bounded-regex/1", "match_policy": "leftmost-longest-nonoverlapping",
            "transition_limit": "1073741824", "max_member_transitions": "67108864",
            "transitions": step == 0 ? "0" : (replay ? "60" : "80"),
            "scanned_input_bytes": step == 0 ? "0" : "24", "work_limited": false,
            "max_regex_source_bytes": "1048576", "max_match_witness_bytes": "16384",
            "worker_step_policy": "one-complete-capture", "max_verification_step_bytes": "1048576",
            "search_strategy": replay ? "retained-live-result-window" : "live-capture-scan",
            "discovery_policy": "repository-rules-v1", "discovery_complete": true,
            "search_in_progress": running, "search_complete": !running,
            "count_all_matches": true, "match_count_complete": !running,
            "truncated": observed > retained, "stop_reason": running ? NSNull() : "all-files-examined",
            "catalogued_files": "1", "examined_files": observed == 0 ? "0" : "1",
            "scanned_files": observed == 0 ? "0" : "1", "unavailable_files": "0",
            "pending_files": observed == 0 ? "1" : "0", "matches_seen": String(observed),
            "retained_hits": String(retained), "displayed_hits": String(retained), "step_count": String(step),
            "hits": rows, "next_offset": end < retained ? String(end) : NSNull(),
            "source_bytes_read": replay || step == 0 ? "0" : "24", "read_calls": replay || step == 0 ? "0" : "1",
            "result_source_generation": "1", "result_capture_policy": "all-counted-matching-captures",
            "result_captured_matches": String(observed), "result_capture_bytes": observed == 0 ? "0" : "24",
            "result_offset": String(offset), "skipped_matches": String(min(offset, observed)),
            "has_more_matches": more, "next_match_offset": more && retained > 0 ? String(offset + retained) : NSNull(),
            "window_verification_bytes": replay && step > 0 ? "24" : "0"
        ]
        if !scope.isAll || !pathScope.isWorkspace {
            value["search_scope"] = scope.wireKind; value["scope_extensions"] = scope.extensions ?? ""
            value["scope_filenames"] = scope.filenames ?? ""
            value["eligible_files"] = "1"; value["excluded_files"] = "0"
        }
        if !pathScope.isWorkspace {
            value["scope_path_kind"] = pathScope.kind.rawValue
            value["scope_path"] = pathScope.path; value["scope_path_hex"] = pathScope.pathHex
        }
        return value
    }
    private static func setup(scope: AtlasSearchFileScope = .all,
                              pathScope: AtlasSearchPathScope = .workspace) throws {
        resetFixture()
        pattern.withCString { expectRegex($0) }
        scope.withCStrings { expectScope($0, $1) }
        if !pathScope.isWorkspace { pathScope.withCString { expectPath($0, $1!) } }
        try install(0, ["schema": "fcb.atlas-session/1", "status": "ok", "command": "info",
            "owner": "11", "discovery_policy": "repository-rules-v1"])
        try install(1, page("begin-regex", step: 0, running: true, scope: scope, pathScope: pathScope))
        try install(2, page("step", step: 1, running: false, scope: scope, pathScope: pathScope))
        for start in 1...2 {
            try install(3, page("page", step: 1, running: false, start: start,
                scope: scope, pathScope: pathScope), index: UInt32(start - 1))
        }
    }
    private static func input(_ request: AtlasSearchResultWindowRequest? = nil,
                              scope: AtlasSearchFileScope = .all,
                              pathScope: AtlasSearchPathScope = .workspace) throws -> AtlasSearchInput {
        try AtlasSearchInput(root: "/project", query: pattern, fileScope: scope, pathScope: pathScope,
            mode: .regex, caseSensitive: false, countAllMatches: false, resultWindow: request)
    }
    private static func run(_ input: AtlasSearchInput) throws -> AtlasSearchReport {
        try AtlasNativeSearch.runScoped(input: input, cancellation: AtlasSearchCancellation(),
            access: AtlasSearchAccessLease(nil), progress: { _ in })
    }
    private static func imported(_ index: Int, generation: Int = 1, offset: Int = 0) -> Object {
        var result = hit(index, offset: offset)
        result.merge([
            "schema": "fcb.atlas-search/1", "status": "ok", "command": "open-reader",
            "owner": "11", "source_manifest": "1", "layout_revision": "1", "query_generation": String(generation),
            "reader_owner": "100", "source_reopened": false, "source_observation": "retained-search-capture",
            "reader": ["schema": "fcb.reader-session/1", "status": "ok", "command": "info",
                "owner": "100", "file_id": "1", "source_revision": "1", "captured_bytes": "24",
                "path": ["encoding": "unix-bytes", "hex": pathHex, "display": "src/a.rs"],
                "capture_origin": "host-supplied", "initial_source_bytes_read": "0", "initial_read_calls": "0",
                "additional_source_bytes_read": "0", "native_presented": false, "encoding": "utf16le"]
        ], uniquingKeysWith: { _, new in new })
        return result
    }
    private static func retired() {
        let deadline = Date().addingTimeInterval(5)
        while fixtureCount(5) == 0 && Date() < deadline { Thread.sleep(forTimeInterval: 0.001) }
        check(fixtureCount(5) == 1, "Captured owner retires exactly once")
        check(fixtureCount(6) == fixtureCount(7), "Every C response allocation is released")
    }
    private static func validFlow() throws {
        try setup()
        let requested = try input()
        check(requested.caseSensitive && requested.countsLiveMatches, "Regex freezes case-sensitive all-count semantics")
        let first = try run(requested)
        check(first.mode == .regex && first.complete && first.matchCountComplete && first.matchesSeen == 3,
            "Project Regex admits complete all-count receipt")
        check(first.hits.map(\.actualText) == texts.map(Optional.some), "Actual source spellings differ from the pattern and allow NUL")
        check(first.hits.map { $0.regex?.sourceOccurrence } == [1, 2, 3], "Per-file ordinals remain independent of row IDs")
        check(fixtureCount(20) == 1 && fixtureCount(14) == 0 && fixtureCount(13) == 0,
            "Regex uses its own ABI, never the literal or expression path")
        check(fixtureCount(4) == 2, "Short metadata pages continue at their actual emitted cursor")
        guard let window = first.resultWindow, let capture = first.capture,
              let selected = capture.target(first.hits[2]) else { preconditionFailure("Missing exact capture authority") }
        check(selected.needle == "\0" && selected.regexQuery == pattern && selected.regex?.originalHex == "0000",
            "Opening keeps original pattern separate from the selected NUL source witness")
        var changed = first.hits[2]
        changed.regex = .init(sourceOccurrence: 2, originalHex: "0000")
        check(capture.target(changed) == nil, "Changing a source ordinal revokes capture activation")
        changed = first.hits[2]; changed.actualText = "x"
        check(capture.target(changed) == nil, "Changing actual text revokes capture activation")
        try install(4, imported(2)); expectImport(1, 3)
        _ = try selected.openReader(100)
        check(fixtureCount(1) == 1 && fixtureCount(8) == 1, "Exact Reader transfer never reopens the source path")

        let request = AtlasSearchResultWindowRequest(source: window.source, offset: 2, acceptedGeneration: 1)
        expectWindow(2, 1, 1, 2)
        try install(1, page("begin-live-window", generation: 2, offset: 2, step: 0, running: true), index: 1)
        try install(2, page("step", generation: 2, offset: 2, step: 1, running: false), index: 1)
        let later = try run(input(request))
        check(later.hits.count == 1 && later.hits[0].id == 0 && later.hits[0].regex?.sourceOccurrence == 3,
            "Later window restarts local row IDs and preserves source occurrence")
        check(later.regex?.transitions == 60 && later.matchesSeen == 3 && later.complete,
            "Replay work can restart while original complete counts stay frozen")
        check(later.resultWindow?.previous?.offset == 1, "Previous Regex requests the exact predecessor, not a presumed page width")
        check(fixtureCount(1) == 1 && fixtureCount(20) == 1 && fixtureCount(19) == 1,
            "Later Regex windows use only the retained search owner")
        guard let laterTarget = later.capture?.target(later.hits[0]) else { preconditionFailure("Missing later capture") }
        try install(4, imported(0, generation: 2, offset: 2), index: 1); expectImport(2, 1)
        _ = try laterTarget.openReader(100)
    }
    private static func largeFiniteFlow() throws {
        try setup()
        let query = "[a-z][0-9]{1,2}|\\0"
        query.withCString { expectRegex($0) }
        let prefix = 2 * 1024 * 1024
        let bytes = prefix + 24
        func largePage(_ command: String, step: Int, running: Bool, start: Int = 0) -> Object {
            var value = page(command, step: step, running: running, start: start)
            value["needle"] = query
            value["matcher_strategy"] = "streamed-complete-capture"
            value["max_match_scalars"] = "3"
            value["max_regex_source_bytes"] = "33554432"
            value["max_verification_step_bytes"] = "33554432"
            if step > 0 {
                value["scanned_input_bytes"] = String(bytes)
                value["source_bytes_read"] = String(bytes)
                value["result_capture_bytes"] = String(bytes)
            }
            value["hits"] = (value["hits"] as! [Object]).map { original in
                var row = original
                row["capture_byte_length"] = String(bytes)
                let range = original["original_range"] as! [String: String]
                row["original_range"] = [
                    "start": String(prefix + Int(range["start"]!)!),
                    "end": String(prefix + Int(range["end"]!)!)]
                return row
            }
            return value
        }
        try install(1, largePage("begin-regex", step: 0, running: true))
        try install(2, largePage("step", step: 1, running: false))
        for start in 1...2 {
            try install(3, largePage("page", step: 1, running: false, start: start), index: UInt32(start - 1))
        }
        let report = try run(AtlasSearchInput(root: "/project", query: query, mode: .regex))
        check(report.complete && report.regex?.maxMatchScalars == 3
            && report.hits[2].start == UInt64(prefix + 22),
            "Direct finite Regex accepts exact UTF-16 ranges beyond one MiB")
        let target = report.capture!.target(report.hits[2])!
        var transfer = imported(2)
        transfer["capture_byte_length"] = String(bytes)
        transfer["original_range"] = ["start": String(prefix + 22), "end": String(bytes)]
        var reader = transfer["reader"] as! Object
        reader["captured_bytes"] = String(bytes); transfer["reader"] = reader
        try install(4, transfer); expectImport(1, 3)
        _ = try target.openReader(100)
        check(target.capturedBytes == UInt64(bytes) && fixtureCount(8) == 1,
            "Large live results hand off retained bytes without reopening a path")
    }
    private static func sourceLimitedFlow() throws {
        try setup()
        var limited = page("step", step: 1, running: false)
        limited["source_limited_files"] = "1"
        limited["scanned_files"] = "0"; limited["unavailable_files"] = "1"
        limited["scanned_input_bytes"] = "0"; limited["transitions"] = "0"
        limited["source_bytes_read"] = "0"; limited["read_calls"] = "0"
        limited["search_complete"] = false; limited["match_count_complete"] = false
        limited["matches_seen"] = "0"; limited["retained_hits"] = "0"; limited["displayed_hits"] = "0"
        limited["result_captured_matches"] = "0"; limited["result_capture_bytes"] = "0"
        limited["hits"] = [Object](); limited["next_offset"] = NSNull()
        limited["truncated"] = false; limited["has_more_matches"] = false
        limited["next_match_offset"] = NSNull()
        try install(2, limited)
        let report = try run(input())
        check(!report.complete && report.hits.isEmpty && report.regex?.sourceLimitedFiles == 1
            && report.regex?.scannedInputBytes == 0,
            "A live source-size refusal stays explicit coverage without source reads or tentative counts")
    }
    private static func rejection(_ label: String, change: (inout Object) -> Void) throws {
        try setup()
        var value = page("step", step: 1, running: false)
        change(&value); try install(2, value)
        do { _ = try run(input()); preconditionFailure("Accepted " + label) }
        catch AtlasSearchError.invalidResponse {}
        retired()
    }
    private static func scopedFlow() throws {
        let scope = try AtlasSearchFileScope(extensions: ["rs"])
        let pathScope = try AtlasSearchPathScope(kind: .directory, path: "src")
        try setup(scope: scope, pathScope: pathScope)
        let report = try run(input(scope: scope, pathScope: pathScope))
        check(report.fileScope == scope && report.pathScope == pathScope && report.hits.count == 3,
            "Explicit Regex forwards the selected file-type and location scope")
    }
    private static func partialWorkFlow() throws {
        try setup()
        var begin = page("begin-regex", step: 0, running: true)
        begin["catalogued_files"] = "2"; begin["pending_files"] = "2"
        try install(1, begin)
        func completedFirstFile(_ command: String, start: Int = 0) -> Object {
            var value = page(command, step: 1, running: false, start: start)
            value["catalogued_files"] = "2"; value["pending_files"] = "1"
            value["search_in_progress"] = true; value["search_complete"] = false
            value["match_count_complete"] = false; value["stop_reason"] = NSNull()
            return value
        }
        try install(2, completedFirstFile("step"))
        for start in 1...2 {
            try install(3, completedFirstFile("page", start: start), index: UInt32(start - 1))
        }
        var limited = page("step", step: 2, running: false)
        limited["catalogued_files"] = "2"; limited["examined_files"] = "2"
        limited["scanned_files"] = "2"; limited["unavailable_files"] = "1"
        limited["search_complete"] = false; limited["match_count_complete"] = false
        limited["work_limited"] = true; limited["transitions"] = "67108944"
        limited["scanned_input_bytes"] = "48"
        try install(2, limited, index: 1)
        let report = try run(input())
        check(!report.complete && !report.matchCountComplete && report.unavailableFiles == 1
            && report.regex?.workLimited == true && report.matchesSeen == 3 && report.hits.count == 3,
            "A work-limited file cannot erase verified earlier matches or claim complete coverage")
        check(report.resultWindow != nil && report.capture?.target(report.hits[2]) != nil,
            "Partial Regex coverage retains exact navigation authority for completed members")
    }
    static func main() throws {
        try validFlow(); retired()
        try largeFiniteFlow(); retired()
        try sourceLimitedFlow(); retired()
        try rejection("unavailable source-size accounting") { $0["source_limited_files"] = "1" }
        try rejection("canonical source-size accounting") { $0["source_limited_files"] = "01" }
        try scopedFlow(); retired()
        try partialWorkFlow(); retired()
        for field in ["requested_mode", "realized_mode", "query_syntax", "match_policy", "transition_limit",
                      "max_member_transitions", "max_match_witness_bytes", "max_regex_source_bytes", "worker_step_policy"] {
            try rejection("missing Regex policy " + field) { $0.removeValue(forKey: field) }
        }
        try rejection("case folding") { $0["case_sensitive"] = false }
        try rejection("bounded rather than all-count") { $0["count_all_matches"] = false }
        try rejection("literal reinterpretation") { $0["mode"] = "exact-decoded-literal" }
        try rejection("changed original pattern") { $0["needle"] = "a1" }
        try rejection("expression metadata in Regex") { $0["expression"] = pattern }
        try rejection("wrong prefix cursor") { $0["next_offset"] = "2" }
        try rejection("empty page before retained end") { $0["hits"] = [] as [Object] }
        for field in ["matched_text", "original_hex", "source_occurrence_id"] {
            try rejection("missing Regex witness " + field) { value in
                var row = hit(0); row.removeValue(forKey: field); value["hits"] = [row]
            }
        }
        try rejection("zero source ordinal") { value in
            var row = hit(0); row["source_occurrence_id"] = "0"; value["hits"] = [row]
        }
        try rejection("mismatched original byte length") { value in
            var row = hit(0); row["original_hex"] = "6100"; value["hits"] = [row]
        }
        try rejection("oversized mandatory text witness") { value in
            var row = hit(0); row["matched_text"] = String(repeating: "x", count: 16_385); value["hits"] = [row]
        }
        try setup()
        try install(1, ["schema": "fcb.atlas-search/1", "status": "error", "error": ["code": "REGEX_NULLABLE_PATTERN"]])
        do { _ = try run(input()); preconditionFailure("Accepted nullable pattern refusal") }
        catch AtlasSearchError.query(let code) { check(code == "REGEX_NULLABLE_PATTERN", "Preserve typed Regex error") }
        retired()
        try setup(); cancelStep()
        do { _ = try run(input()); preconditionFailure("Published canceled Regex") }
        catch AtlasSearchError.canceled {}
        retired()
        print("Project Regex: scoped ABI, dynamic pages, exact captures, later windows, rejection and cancellation passed")
    }
}
