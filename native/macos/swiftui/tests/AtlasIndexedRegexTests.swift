// Production captured-index worker, wire decoder and source capability tests.
// Scripted engine envelopes do not qualify the Rust matcher or physical Macs.
import Foundation

@main private enum AtlasIndexedRegexTests {
    @MainActor private static var checks = 0
    @MainActor private static func check(_ value: @autoclosure () -> Bool, _ message: String) {
        precondition(value(), message); checks += 1
    }
    private static func input(_ request: AtlasSearchResultWindowRequest) throws -> AtlasSearchInput {
        let source = request.source
        return try AtlasSearchInput(root: source.root, query: source.query, fileScope: source.fileScope,
            pathScope: source.pathScope, mode: source.mode, nameMode: source.nameMode,
            caseSensitive: source.caseSensitive, countAllMatches: source.countAllMatches,
            discoveryPolicy: source.discoveryPolicy, catalogScope: source.catalogScope, resultWindow: request)
    }
    private static func run(_ worker: AtlasIndexedSearch, query: String = "x+|[0-9]+",
                            request: AtlasSearchResultWindowRequest? = nil,
                            scope: AtlasSearchFileScope = .all, path: AtlasSearchPathScope = .workspace,
                            flag: AtlasSearchCancellation = AtlasSearchCancellation(),
                            access: AnyObject? = nil,
                            progress: @Sendable (AtlasSearchReport) -> Void = { _ in }) throws -> AtlasSearchReport {
        let searchInput = try request.map(input) ?? AtlasSearchInput(root: "/repo", query: query,
            fileScope: scope, pathScope: path, mode: .regex, caseSensitive: false, countAllMatches: false)
        return try worker.runScoped(input: searchInput, cancellation: flag, access: AtlasSearchAccessLease(access), progress: progress)
    }
    @MainActor private static func reject(_ change: @escaping @Sendable (String, [String: Any]) -> [String: Any]) throws {
        let fixture = IndexedFixture()
        fixture.patch(change)
        do {
            _ = try run(AtlasIndexedSearch(transport: fixture.regexTransport))
            preconditionFailure("Malformed captured Regex receipt was accepted")
        } catch AtlasSearchError.invalidResponse { checks += 1 }
    }

    private static func sourceLimitedReceipt(_ original: [String: Any]) -> [String: Any] {
        guard original["search_strategy"] as? String == "retained-capture-regex" else { return original }
        var value = original
        let examined = Int(original["examined_files"] as! String)!
        value["source_limited_files"] = String(examined)
        value["scanned_files"] = "0"; value["verified_files"] = "0"; value["fallback_files"] = "0"
        value["unavailable_files"] = String(examined)
        value["scanned_input_bytes"] = "0"; value["verification_source_bytes"] = "0"
        value["transitions"] = "0"
        value["search_complete"] = false; value["match_count_complete"] = false
        return value
    }
    @MainActor private static func sourceLimitedCapture() throws {
        for corruption in [Optional<String>.none, "0", "2", "01", "-1", "4097", "missing"] {
            let fixture = IndexedFixture()
            fixture.configure { $0.files = 1; $0.hitCount = 0; $0.captureBytes = 2 * 1024 * 1024; $0.fallback = true }
            fixture.patch { _, original in
                var value = sourceLimitedReceipt(original)
                if let corruption, original["search_strategy"] as? String == "retained-capture-regex",
                   original["examined_files"] as? String == "1" {
                    if corruption == "missing" { value.removeValue(forKey: "source_limited_files") }
                    else { value["source_limited_files"] = corruption }
                }
                return value
            }
            do {
                let report = try run(AtlasIndexedSearch(transport: fixture.regexTransport), query: "needle[0-9]+")
                check(corruption == nil && !report.complete && report.hits.isEmpty
                    && report.regex?.sourceLimitedFiles == 1 && report.regex?.scannedInputBytes == 0,
                    "An oversized unbounded Regex member remains explicit unavailable coverage without a scan")
            } catch AtlasSearchError.invalidResponse {
                check(corruption != nil, "A valid unscanned Regex size exclusion was rejected")
            }
        }
    }

    @MainActor static func main() throws {
        try sourceLimitedCapture()
        do {
            let fixture = IndexedFixture()
            fixture.configure {
                $0.files = 1; $0.hitCount = 1; $0.captureBytes = 2 * 1024 * 1024
                $0.regexText = "needle12"; $0.regexOriginalHex = "6e6565646c653132"
                $0.regexBaseOffset = 2 * 1024 * 1024 - 8
            }
            fixture.patch { _, original in
                var value = original
                if original["search_strategy"] as? String == "retained-capture-regex" {
                    value["matcher_strategy"] = "streamed-complete-capture"
                    value["max_match_scalars"] = "8"
                    value["max_regex_source_bytes"] = "33554432"
                    value["max_verification_step_bytes"] = "33554432"
                }
                return value
            }
            let report = try run(AtlasIndexedSearch(transport: fixture.regexTransport), query: "needle[0-9]{2}")
            check(report.complete && report.regex?.admittedSourceBytes == 32 * 1024 * 1024
                && report.regex?.maxMatchScalars == 8 && report.hits[0].start == 2 * 1024 * 1024 - 8,
                "Finite Regex accepts exact matches beyond the old complete-scanner limit")
            let target = report.capture!.target(report.hits[0])!
            check(target.capturedBytes == 2 * 1024 * 1024 && target.regex?.originalHex == "6e6565646c653132",
                "Large finite Regex retains its independent exact source capability")
            _ = try target.openReader(100)
            check(fixture.count("source:") == 1, "Opening a large match imports its retained capture")
        }
        for (key, value) in [("matcher_strategy", "unknown"), ("max_match_scalars", "0"),
            ("max_match_scalars", "256"), ("max_regex_source_bytes", "1048576"),
            ("max_verification_step_bytes", "1048576")] {
            try reject { _, original in
                var changed = original
                if original["search_strategy"] as? String == "retained-capture-regex" {
                    changed["matcher_strategy"] = "streamed-complete-capture"
                    changed["max_match_scalars"] = "8"
                    changed["max_regex_source_bytes"] = "33554432"
                    changed["max_verification_step_bytes"] = "33554432"
                    changed[key] = value
                }
                return changed
            }
        }
        do {
            let fixture = IndexedFixture()
            fixture.configure { $0.regexText = "needle"; $0.regexOriginalHex = "6e6565646c65"; $0.hitCount = 1 }
            fixture.patch { phase, original in
                var value = original
                if original["search_strategy"] as? String == "retained-capture-regex" {
                    value["regex_literal_probes"] = "1"
                    value["fallback_files"] = "0"
                    if original["examined_files"] as? String == "2" {
                        value["skipped_by_index"] = "1"
                        value["verified_files"] = "1"; value["scanned_files"] = "1"
                        value["transitions"] = "20"
                        value["scanned_input_bytes"] = "4096"; value["verification_source_bytes"] = "4096"
                    }
                }
                return value
            }
            let report = try run(AtlasIndexedSearch(transport: fixture.regexTransport), query: "needle.*")
            check(report.complete && report.matchesSeen == 1 && report.indexStatus?.skippedFiles == 1
                && report.indexStatus?.verifiedFiles == 1 && report.regex?.transitions == 20,
                "A negative segment consumes no verification budget and preserves previous exact hits")
        }
        try reject { phase, original in
            var value = original
            if phase == "query-step" { value["regex_literal_probes"] = "1" }
            return value
        }
        do {
            let fixture = IndexedFixture()
            for transport in [fixture.transport, fixture.windowTransport] {
                do {
                    _ = try run(AtlasIndexedSearch(transport: transport))
                    preconditionFailure("Legacy index transport reinterpreted Regex as literal text")
                } catch AtlasSearchError.unsupportedRegexRoute { checks += 1 }
            }
            check(fixture.count("create:") == 0, "Missing Regex capability fails before discovery or capture")
        }
        do {
            let fixture = IndexedFixture()
            fixture.configure { value in
                value.hitCount = 70; value.encoding = "utf16le"
                value.regexText = "😀"; value.regexOriginalHex = "3dd800de"; value.regexBaseOffset = 2
            }
            let worker = AtlasIndexedSearch(transport: fixture.regexTransport)
            let first = try run(worker, query: "[0-9]+|😀")
            check(first.complete && first.matchCountComplete && first.countAllMatches && first.caseSensitive,
                "Regex freezes its exact-case, counted policy even when other preferences were false")
            check(first.hits.count == 64 && first.matchesSeen == 70 && first.truncated
                && first.resultWindow?.next?.offset == 64 && first.resultWindow?.previous == nil,
                "Complete totals stay separate from the bounded 64-row Regex window")
            check(first.regex?.query == "[0-9]+|😀" && first.regex?.transitions == 40
                && first.indexStatus?.skippedFiles == 0 && first.indexStatus?.verifiedFiles == 2,
                "Retained Regex admits the shared work receipt and checks every eligible capture")
            let target = first.capture!.target(first.hits[0])!
            check(target.needle == "😀" && target.regexQuery == "[0-9]+|😀"
                && target.regex?.originalHex == "3dd800de" && target.start == 2 && target.end == 6,
                "Activation keeps the submitted pattern separate from the UTF-16 original witness")
            var forged = first.hits[0]
            forged.regex = AtlasSearchRegexMatch(sourceOccurrence: 1, originalHex: "3dd801de")
            check(first.capture!.target(forged) == nil, "Another byte witness cannot borrow the accepted row's source authority")
            forged = first.hits[0]
            forged.regex = AtlasSearchRegexMatch(sourceOccurrence: 2, originalHex: "3dd800de")
            check(first.capture!.target(forged) == nil, "The source occurrence remains part of the activation identity")

            fixture.configure { $0.digest = String(repeating: "b", count: 64); $0.hitCount = 1 }
            let editedQuery = try run(worker, query: "😀+")
            let last = try run(worker, request: first.resultWindow!.next!)
            check(editedQuery.indexStatus?.reused == true && editedQuery.hits[0].captureSHA256 == first.hits[0].captureSHA256,
                "Editing the query uses the same retained source bytes despite current-source changes")
            check(last.hits.count == 6 && last.hits[0].start == 258 && last.hits[0].regex?.sourceOccurrence == 65
                && last.resultWindow?.next == nil && last.matchesSeen == 70,
                "Later windows retain exact original offsets and per-source occurrence IDs")
            check(first.capture!.target(last.hits[0]) == nil, "Window-local row zero cannot activate an older witness")
            let previous = try run(worker, request: last.resultWindow!.previous!)
            check(previous.resultWindow?.offset == 63 && previous.hits.first?.regex?.sourceOccurrence == 64,
                "Previous Regex navigation replays the requested ordinal over the retained index")
            let imported = try target.openReader(100)
            check(imported.contains("utf16le") && fixture.count("create:") == 1
                && fixture.count("build-step:") == 2 && fixture.count("source:") == 1,
                "Query changes and later windows leave an older exact reader target importable without recapture")

            let fresh = AtlasIndexedSearch(transport: fixture.regexTransport)
            let calls = fixture.count("create:")
            do {
                _ = try run(fresh, request: first.resultWindow!.next!)
                preconditionFailure("A result window created a replacement capture")
            } catch AtlasSearchError.unavailable { checks += 1 }
            check(fixture.count("create:") == calls, "A foreign window fails before creating another index")
        }
        do {
            let fixture = IndexedFixture()
            fixture.configure {
                $0.files = 1; $0.hitCount = 1; $0.captureBytes = 32 * 1024
                $0.regexText = String(repeating: "x", count: 8192)
                $0.regexOriginalHex = String(repeating: "78", count: 8192)
            }
            let report = try run(AtlasIndexedSearch(transport: fixture.regexTransport))
            check(report.hits[0].actualText?.utf8.count == 8192
                && report.capture!.target(report.hits[0])?.needle.utf8.count == 8192,
                "Variable Regex witnesses use the 16 KiB allowance instead of the literal needle limit")
        }
        do {
            let fixture = IndexedFixture()
            fixture.configure {
                $0.pathHex = "7372632f612e7273"; $0.scopedEligible = 1; $0.scopedCaptured = 1; $0.scopedUnavailable = 0
            }
            let scope = try AtlasSearchFileScope(extensions: ["rs"])
            let path = try AtlasSearchPathScope(kind: .directory, path: "src")
            let report = try run(AtlasIndexedSearch(transport: fixture.regexTransport), scope: scope, path: path)
            check(report.complete && report.fileScope == scope && report.pathScope == path
                && report.hits.allSatisfy { $0.pathBytes == Array("src/a.rs".utf8) }
                && report.indexStatus?.captureFileScope == scope && report.indexStatus?.capturePathScope == path,
                "Regex keeps capture admission and query file/location scope separate and explicit")
        }
        do {
            let fixture = IndexedFixture()
            fixture.configure { $0.unavailable = 1 }
            let report = try run(AtlasIndexedSearch(transport: fixture.regexTransport))
            check(!report.complete && !report.matchCountComplete && report.unavailableFiles == 1
                && report.hits.count == 2 && report.matchesSeen == 2,
                "Missing captures keep the count partial while qualified source matches remain usable")
        }
        do {
            let fixture = IndexedFixture()
            fixture.configure { $0.hitCount = 0 }
            let report = try run(AtlasIndexedSearch(transport: fixture.regexTransport))
            check(report.complete && report.matchCountComplete && report.matchesSeen == 0
                && report.hits.isEmpty && report.capture == nil && report.resultWindow?.next == nil,
                "A fully verified zero-match scope remains distinct from unavailable captures")
        }
        do {
            final class Grant {}
            let fixture = IndexedFixture()
            var grant: Grant? = Grant()
            weak var retainedGrant = grant
            var worker: AtlasIndexedSearch? = AtlasIndexedSearch(transport: fixture.regexTransport)
            var report: AtlasSearchReport? = try run(worker!, access: grant)
            let target = report!.capture!.target(report!.hits[0])!
            grant = nil; report = nil; worker = nil
            check(retainedGrant != nil, "An accepted Regex reader target retains its root access after search dismissal")
            _ = try target.openReader(100)
            check(fixture.count("source:") == 1 && fixture.count("close:") == 0,
                "The captured Regex owner stays alive through the independent reader handoff")
        }
        do {
            let fixture = IndexedFixture()
            fixture.patch { phase, original in
                var value = original
                if phase == "query-step" {
                    value["search_in_progress"] = false; value["search_complete"] = false
                    value["match_count_complete"] = false; value["stop_reason"] = "verification-work-limit"
                    value["work_limited"] = true; value["transitions"] = String(AtlasSearchRegex.transitionLimit)
                }
                return value
            }
            let report = try run(AtlasIndexedSearch(transport: fixture.regexTransport))
            check(!report.complete && report.regex?.workLimited == true && report.progress?.examinedFiles == 1,
                "An aggregate work cutoff reports incomplete coverage rather than a false complete result")
        }
        do {
            let fixture = IndexedFixture(), worker = AtlasIndexedSearch(transport: fixture.regexTransport)
            let accepted = try run(worker)
            let old = accepted.capture!.target(accepted.hits[0])!
            let flag = AtlasSearchCancellation()
            do {
                _ = try run(worker, query: "[a-z]+", flag: flag) { report in
                    if !report.hits.isEmpty { flag.cancel() }
                }
                preconditionFailure("Canceled Regex replacement was delivered")
            } catch AtlasSearchError.canceled { checks += 1 }
            _ = try old.openReader(100)
            let retry = try run(worker, query: "[a-z]+")
            check(retry.complete && fixture.count("create:") == 1 && fixture.count("build-begin:") == 1,
                "Cancellation preserves an older source target and retries over the same retained index")
        }
        do {
            let fixture = IndexedFixture()
            let service = AtlasWorkspaceSearch(scopedLive: { _, _, _, _ in
                preconditionFailure("Captured Regex silently entered the live source route")
            }, makeIndex: { AtlasIndexedSearch(transport: fixture.regexTransport) })
            let choice = service.selection(indexed: true)
            let report = try choice.scopedWork(AtlasSearchInput(root: "/repo", query: "x+", mode: .regex),
                AtlasSearchCancellation(), AtlasSearchAccessLease(nil), { _ in })
            let old = report.capture!.target(report.hits[0])!
            service.refresh()
            check(!service.accepts(choice), "Refresh revokes late delivery from the old Regex search choice")
            _ = try old.openReader(100)
            check(fixture.count("source:") == 1, "Refresh preserves the accepted source capability")
        }

        for (key, value) in [("search_strategy", "retained-ephemeral-index"), ("match_policy", "overlapping"),
            ("requested_mode", "text"), ("query_syntax", "another-regex/1"), ("transition_limit", "1073741825"),
            ("max_regex_source_bytes", "1048577"), ("max_match_witness_bytes", "16385"),
            ("max_member_transitions", "67108865"), ("worker_step_policy", "unbounded"),
            ("source_bytes_read", "1"), ("read_calls", "1"), ("skipped_by_index", "1")] {
            try reject { phase, original in
                var valueObject = original
                if phase == "query-begin" { valueObject[key] = value }
                return valueObject
            }
        }
        for field in ["source_occurrence_id", "original_hex", "matched_text"] {
            try reject { phase, original in
                var value = original
                if phase == "query-step", var rows = value["hits"] as? [[String: Any]], !rows.isEmpty {
                    rows[0].removeValue(forKey: field); value["hits"] = rows
                }
                return value
            }
        }
        try reject { phase, original in
            var value = original
            if phase == "query-step", value["step_count"] as? String == "2" { value["transitions"] = "1" }
            return value
        }
        try reject { phase, original in
            var value = original
            if phase == "query-step", var rows = value["hits"] as? [[String: Any]], rows.count > 1 {
                rows[1]["source_occurrence_id"] = "1"; value["hits"] = rows
            }
            return value
        }
        do {
            let fixture = IndexedFixture()
            fixture.patch { phase, original in
                phase == "query-begin" ? ["schema": "fcb.atlas-search/1", "status": "error",
                    "error": ["code": "REGEX_UNSUPPORTED_SYNTAX"]] : original
            }
            do {
                _ = try run(AtlasIndexedSearch(transport: fixture.regexTransport))
                preconditionFailure("Specific Regex syntax refusal was accepted")
            } catch AtlasSearchError.query(let code) {
                check(code == "REGEX_UNSUPPORTED_SYNTAX", "The engine's recognized Regex refusal reaches the UI")
            }
        }
        print("AtlasIndexedRegexTests: \(checks) checks passed")
    }
}
