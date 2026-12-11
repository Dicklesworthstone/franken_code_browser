import Foundation

@_silgen_name("catalog_stream_fixture_reset") private func reset()
@_silgen_name("catalog_stream_fixture_receipt") private func receipt(_ kind: UInt32, _ json: UnsafePointer<CChar>?)
@_silgen_name("catalog_stream_fixture_expected") private func expected(_ query: UnsafePointer<CChar>?,
    _ mode: UInt64, _ sensitive: UInt64, _ counted: UInt64, _ start: UInt64, _ scope: UInt64)
@_silgen_name("catalog_stream_fixture_raw_expected") private func rawExpected(_ query: UnsafePointer<UInt8>?,
    _ bytes: UInt64, _ counted: UInt64, _ start: UInt64, _ scope: UInt64)
@_silgen_name("catalog_stream_fixture_mode") private func mode(_ value: Int32)
@_silgen_name("catalog_stream_fixture_policy") private func expectedPolicy(_ value: UInt64)
@_silgen_name("catalog_stream_fixture_encoding") private func expectedEncoding(_ value: UInt64)
@_silgen_name("catalog_stream_fixture_regex_work") private func expectedRegexWork(_ value: UInt64)
@_silgen_name("catalog_stream_fixture_count") private func count(_ kind: UInt32) -> UInt32
@_silgen_name("catalog_stream_fixture_allocations") private func allocations() -> UInt32
@_silgen_name("catalog_stream_fixture_frees") private func frees() -> UInt32

private final class CatalogProgressCopies: @unchecked Sendable {
    private let lock = NSLock()
    private var received: [String] = []
    func append(_ value: String) { lock.lock(); received.append(value); lock.unlock() }
    var values: [String] { lock.lock(); defer { lock.unlock() }; return received }
}

@main private enum AtlasWorkspaceCatalogBridgeTests {
    static let owner: UInt64 = 0xfedcba9876543210, generation: UInt64 = 0x8000000100000007
    static let root = "/repo-é", needle = "old é😀"
    static func json(_ value: [String: Any]) throws -> String {
        String(decoding: try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]), as: UTF8.self)
    }
    static func path(_ text: String) -> [String: String] {
        ["encoding": "unix-bytes", "hex": AtlasObservedReaderWire.hex(Array(text.utf8)), "display": text]
    }
    static func fixture(_ command: String, terminal: Bool,
        encoding: AtlasWorkspaceStreamEncoding = .automatic) -> [String: Any] {
        let revision = terminal ? "2" : "1", bytes = terminal ? "64" : "0"
        let files = terminal ? "25001" : "0", matches = terminal ? "2" : "0"
        let actual = encoding.observed ?? .utf8
        let original = AtlasObservedReaderSearchRequest.originalBytes(needle, encoding: actual)
        func hit(_ index: Int) -> [String: Any] {
            let start = index * 20
            let range = ["start": String(start), "end": String(start + original.count)]
            return ["index": String(index), "occurrence_id": String(index + 1), "file_id": "25001",
                "source_revision": String(generation), "path": path("outside-atlas.txt"), "original_range": range,
                "encoding": actual.rawValue, "observed_length": "64", "final_observed_length": "64",
                "consistency": "unchanged-metadata-not-atomic", "file_state": "complete-observed-input", "file_complete": true,
                "witness_sha256": String(repeating: "b", count: 64), "text": needle,
                "original_hex": AtlasObservedReaderWire.hex(original)]
        }
        let rows = terminal ? [hit(0), hit(1)] : []
        var value: [String: Any] = ["schema": "fcb.catalog-stream/1", "status": "ok", "command": command,
            "owner": String(owner), "query_generation": String(generation), "revision": revision, "progress_sequence": revision,
            "root_path": path(root), "scope": "progressively-discovered-whole-files", "strategy": "streaming-whole-file",
            "mode": "exact-decoded-literal", "capture_kind": "literal-witnesses-only",
            "source_observation": "per-file-streams-not-atomic-workspace", "ordering": "provisional-discovery-order",
            "membership": "progressive-observation", "discovery_policy": "repository-rules-v1", "excluded_entries": "0",
            "search_scope": "all", "scope_extensions": "", "scope_filenames": "", "scope_path_kind": "workspace",
            "scope_path": "", "scope_path_hex": "", "case_sensitive": true,
            "requested_encoding": encoding.rawValue,
            "catalogued_files": files, "eligible_files": files, "excluded_files": "0", "pending_catalogued_files": "0",
            "discovery_complete": terminal, "discovery_more": !terminal,
            "more": !terminal, "terminal": terminal, "selection_available": terminal,
            "retained_selection_available": terminal,
            "needle": needle, "search_complete": terminal, "count_all_matches": false, "match_count_complete": terminal,
            "truncated": false, "stop_reason": NSNull(), "files_examined": files, "files_unexamined": "0",
            "incomplete_files": "0", "unavailable_files": "0", "unsupported_files": "0", "failed_files": "0",
            "matching_files": terminal ? "1" : "0", "retained_matching_files": terminal ? "1" : "0",
            "retained_hits": matches, "matches_seen": matches, "page_start_after": "0", "skipped_matches": "0",
            "page_has_more_matches": false, "payload_bytes_read": bytes, "scanned_input_bytes": bytes,
            "read_calls": terminal ? "1" : "0", "interrupted_read_calls": "0", "peak_input_buffer_bytes": bytes,
            "retained_witness_bytes": terminal ? String(original.count) : "0",
            "limits": ["max_matches": "256", "max_scan_bytes": "4294967296", "max_read_calls": "1048576"],
            "page_offset": "0", "page_count": matches, "next_offset": NSNull(), "hits": rows]
        if command == "hit" {
            value["hit"] = rows[1]; value.removeValue(forKey: "hits")
            value["additional_source_bytes_read"] = "0"; value["additional_read_calls"] = "0"
        }
        return value
    }
    static func configure(_ request: AtlasWorkspaceStreamRequest, scope: UInt64 = 0) {
        expectedPolicy(request.discoveryPolicy.rawValue)
        expectedEncoding(request.encoding.abi)
        expectedRegexWork(request.maximumRegexWork)
        if let bytes = request.rawNeedle {
            bytes.withUnsafeBufferPointer { rawExpected($0.baseAddress, UInt64($0.count),
                request.countAllMatches ? 1 : 0, request.pageStartAfter, scope) }
        } else {
            request.needle.withCString { expected($0, request.mode == .regex ? 3 : request.mode == .text ? 0 : request.mode == .occurrences ? 1 : 2,
                request.caseSensitive ? 1 : 0, request.countAllMatches ? 1 : 0, request.pageStartAfter, scope) }
        }
    }
    static func regexArgumentsAndLifetimes() throws {
        let transport = AtlasWorkspaceStreamTransport.catalogNative
        let search = transport.catalogSearch!, incremental = search.incremental!
        let types = try AtlasSearchFileScope(extensions: ["rs"], filenames: ["Makefile"])
        let scopes: [(UInt64, AtlasSearchFileScope, AtlasSearchPathScope)] = [
            (0, .all, .workspace), (1, try .init(extensions: []), .workspace),
            (2, types, try .init(kind: .directory, path: "src")),
            (3, types, try .init(kind: .file, path: "src/main.rs"))]
        for encoding in AtlasWorkspaceStreamEncoding.allCases {
            for policy in [AtlasDiscoveryPolicy.repositoryRules, .includeExcluded] {
                for (scope, types, location) in scopes {
                    for work in [UInt64(0), AtlasWorkspaceStreamLimits.regexWork, AtlasWorkspaceStreamLimits.maximumRegexWork] {
                        for counted in [false, true] {
                            reset()
                            let request = try AtlasWorkspaceStreamRequest(needle: "(?:é😀|ERROR[^\\n]{0,120})",
                                maximumScanBytes: 1 << 32, fileScope: types, pathScope: location,
                                countAllMatches: counted, caseSensitive: false, mode: .regex,
                                pageStartAfter: 9_007_199_254_740_993, discoveryPolicy: policy,
                                encoding: encoding, maximumRegexWork: work)
                            configure(request, scope: scope)
                            let expectedReply = try json(fixture("info", terminal: false, encoding: encoding))
                            expectedReply.withCString { receipt(0, $0) }
                            let opened = try incremental.open(owner, root, generation, request)
                            precondition(request.caseSensitive && opened == expectedReply
                                && count(7) == 1 && count(0) == 1 && allocations() == frees())
                            for malformed in [Int32(2), Int32(3)] {
                                mode(malformed)
                                do {
                                    _ = try incremental.open(owner, root, generation, request)
                                    preconditionFailure("Malformed Regex open response accepted")
                                } catch AtlasWorkspaceStreamError.invalidResponse { }
                                precondition(allocations() == frees())
                            }
                            mode(1)
                            let missing = try incremental.open(owner, root, generation, request)
                            precondition(missing == nil && allocations() == frees())
                            let canceled = AtlasSearchCancellation(); canceled.cancel()
                            let entries = count(7)
                            do {
                                _ = try search.search(owner, root, generation, request, canceled, AtlasWorkspaceStreamStop()) { _ in
                                    preconditionFailure("Canceled Regex published progress")
                                }
                                preconditionFailure("Canceled Regex entered its catalog")
                            } catch AtlasWorkspaceStreamError.canceled { }
                            precondition(count(7) == entries && allocations() == frees())
                        }
                    }
                }
            }
        }
        reset()
    }
    static func regexCompatibilityProofs() throws {
        reset()
        let transport = AtlasWorkspaceStreamTransport.catalogNative, search = transport.catalogSearch!
        let request = try AtlasWorkspaceStreamRequest(needle: "id[0-9]{1,8}",
            maximumScanBytes: 1 << 32, mode: .regex, maximumRegexWork: 0)
        configure(request)
        try json(fixture("info", terminal: false)).withCString { receipt(0, $0) }
        do {
            _ = try search.search(owner, root, generation, request,
                AtlasSearchCancellation(), AtlasWorkspaceStreamStop()) { _ in
                    preconditionFailure("Missing Regex proof published progress")
                }
            preconditionFailure("Regex compatibility worker accepted a literal receipt")
        } catch AtlasWorkspaceStreamError.invalidResponse { }
        precondition(count(7) == 1 && count(0) == 1 && count(1) == 0 && allocations() == frees())

        // Zero work may complete an empty observation. The compatibility
        // worker must return the dedicated query's typed terminal page.
        var empty = fixture("info", terminal: false)
        empty["terminal"] = true; empty["selection_available"] = true; empty["more"] = false
        empty["discovery_more"] = false; empty["discovery_complete"] = true
        empty["search_complete"] = true; empty["match_count_complete"] = true
        empty["mode"] = "decoded-text-regex"; empty["needle"] = request.needle
        empty["capture_kind"] = "match-witnesses-with-context"; empty["retained_context_bytes"] = "0"
        empty["regex_pattern"] = request.needle; empty["regex_syntax"] = "fcb-bounded-regex/1"
        empty["match_semantics"] = "leftmost-longest-nonoverlapping"; empty["anchor_scope"] = "observed-stream"
        empty["regex_transitions"] = "0"; empty["max_regex_work"] = "0"
        var limits = empty["limits"] as! [String: String]
        limits["context_before_bytes"] = "160"; limits["context_after_bytes"] = "160"; empty["limits"] = limits
        try json(empty).withCString { receipt(0, $0) }
        empty["command"] = "page"; try json(empty).withCString { receipt(2, $0) }
        let result = try search.search(owner, root, generation, request,
            AtlasSearchCancellation(), AtlasWorkspaceStreamStop()) { _ in
                preconditionFailure("Empty Regex root manufactured progress")
            }
        let catalog = try AtlasWorkspaceStreamCatalog.ready(owner: owner, root: root)
        let page = try AtlasWorkspaceStreamPage.decode(result, catalog: catalog, root: root,
            request: request, requireTerminal: true)
        precondition(page.summary.complete && page.hits.isEmpty && page.summary.regex?.transitions == 0
            && count(7) == 2 && count(0) == 2 && count(1) == 0 && allocations() == frees())
        reset()
    }
    static func main() throws {
        try regexArgumentsAndLifetimes()
        try regexCompatibilityProofs()
        reset()
        for (kind, command, terminal) in [(UInt32(0), "info", false), (1, "advance", true),
            (2, "page", true), (3, "hit", true), (4, "stop", true)] {
            try json(fixture(command, terminal: terminal)).withCString { receipt(kind, $0) }
        }
        let transport = AtlasWorkspaceStreamTransport.catalogNative, catalogSearch = transport.catalogSearch!
        let request = try AtlasWorkspaceStreamRequest(needle: needle, maximumScanBytes: 1 << 32)
        configure(request); precondition(transport.create() == owner)
        let copies = CatalogProgressCopies()
        let result = try catalogSearch.search(owner, root, generation, request,
            AtlasSearchCancellation(), AtlasWorkspaceStreamStop()) { copies.append($0) }
        let catalog = try AtlasWorkspaceStreamCatalog.ready(owner: owner, root: root)
        let progress = try AtlasWorkspaceStreamProgress.decode(copies.values.first!, catalog: catalog, request: request)
        let page = try AtlasWorkspaceStreamPage.decode(result, catalog: catalog, root: root, request: request, requireTerminal: true)
        try progress.validateTerminal(page)
        let report = try AtlasWorkspaceStreamReport(summary: page.summary, hits: page.hits)
        precondition(report.summary.cataloguedFiles == 25_001 && report.summary.complete && report.hits.count == 2)
        precondition(report.summary.witnessBytes == UInt64(needle.utf8.count) && report.hits.allSatisfy { $0.node == nil })
        let witness = try AtlasWorkspaceStreamWitness.decode(catalogSearch.hit(owner, generation, 2, 1),
            report: report, root: root, target: report.target(for: report.hits[1]))
        precondition(witness.text == needle && allocations() == frees())
        precondition(count(0) == 1 && count(1) == 1 && count(2) == 1 && count(3) == 1)

        // The discovery-policy ABI argument carries the explicit choice. Every progress,
        // terminal and retained-hit receipt must agree with the immutable input.
        let included = try AtlasWorkspaceStreamRequest(needle: needle, maximumScanBytes: 1 << 32,
            discoveryPolicy: .includeExcluded)
        configure(included)
        for (kind, command, terminal) in [(UInt32(0), "info", false), (1, "advance", true),
            (2, "page", true), (3, "hit", true), (4, "stop", true)] {
            var value = fixture(command, terminal: terminal)
            value["discovery_policy"] = included.discoveryPolicy.wireName
            value["rule_files_enabled"] = false; value["rule_policy"] = NSNull()
            try json(value).withCString { receipt(kind, $0) }
        }
        let broadCopies = CatalogProgressCopies()
        let broadResult = try catalogSearch.search(owner, root, generation, included,
            AtlasSearchCancellation(), AtlasWorkspaceStreamStop()) { broadCopies.append($0) }
        let broadProgress = try AtlasWorkspaceStreamProgress.decode(broadCopies.values.first!, catalog: catalog, request: included)
        let broadPage = try AtlasWorkspaceStreamPage.decode(broadResult, catalog: catalog, root: root,
            request: included, requireTerminal: true)
        try broadProgress.validateTerminal(broadPage)
        let broadReport = try AtlasWorkspaceStreamReport(summary: broadPage.summary, hits: broadPage.hits)
        let broadTarget = broadReport.target(for: broadReport.hits[1])
        _ = try AtlasWorkspaceStreamWitness.decode(catalogSearch.hit(owner, generation, 2, 1),
            report: broadReport, root: root, target: broadTarget)
        try json(fixture("hit", terminal: true)).withCString { receipt(3, $0) }
        do {
            _ = try AtlasWorkspaceStreamWitness.decode(catalogSearch.hit(owner, generation, 2, 1),
                report: broadReport, root: root, target: broadTarget)
            preconditionFailure("Retained hit silently changed discovery policy")
        } catch AtlasWorkspaceStreamError.invalidResponse { }
        try json(fixture("advance", terminal: true)).withCString { receipt(1, $0) }
        do {
            _ = try catalogSearch.search(owner, root, generation, included,
                AtlasSearchCancellation(), AtlasWorkspaceStreamStop()) { _ in }
            preconditionFailure("Progress silently narrowed discovery policy")
        } catch AtlasWorkspaceStreamError.invalidResponse { }
        for (kind, command, terminal) in [(UInt32(0), "info", false), (1, "advance", true),
            (2, "page", true), (3, "hit", true), (4, "stop", true)] {
            try json(fixture(command, terminal: terminal)).withCString { receipt(kind, $0) }
        }
        configure(request)
        precondition(allocations() == frees())

        // Opening an empty root can be terminal immediately. Do not advance
        // that cursor or invent progress to manufacture a later revision.
        var empty = fixture("info", terminal: false)
        empty["terminal"] = true; empty["selection_available"] = true; empty["more"] = false
        empty["discovery_more"] = false; empty["discovery_complete"] = true
        empty["search_complete"] = true; empty["match_count_complete"] = true
        try json(empty).withCString { receipt(0, $0) }
        empty["command"] = "page"; try json(empty).withCString { receipt(2, $0) }
        let beforeEmpty = count(1)
        let emptyResult = try catalogSearch.search(owner, root, generation, request,
            AtlasSearchCancellation(), AtlasWorkspaceStreamStop()) { _ in preconditionFailure("Empty terminal root published progress") }
        let emptyPage = try AtlasWorkspaceStreamPage.decode(emptyResult, catalog: catalog, root: root,
            request: request, requireTerminal: true)
        precondition(emptyPage.summary.complete && emptyPage.summary.cataloguedFiles == 0
            && emptyPage.hits.isEmpty && count(1) == beforeEmpty)
        try json(fixture("info", terminal: false)).withCString { receipt(0, $0) }
        try json(fixture("page", terminal: true)).withCString { receipt(2, $0) }

        // Exact ABI values preserve all query modes, scope predicates, empty
        // predicates and fresh ordinal windows, including wide counters.
        let types = try AtlasSearchFileScope(extensions: ["rs"], filenames: ["Makefile"])
        let scopes: [(UInt64, AtlasSearchFileScope, AtlasSearchPathScope)] = [
            (0, .all, .workspace), (1, try .init(extensions: []), .workspace),
            (2, types, try .init(kind: .directory, path: "src")),
            (3, types, try .init(kind: .file, path: "src/main.rs"))]
        for searchMode in AtlasWorkspaceStreamMode.allCases {
            for (scope, types, location) in scopes {
                let query = searchMode == .hexBytes ? "00 ff 80" : searchMode == .expression ? "old path:src" : searchMode == .occurrences ? "old_é😀" : needle
                let input = try AtlasWorkspaceStreamRequest(needle: query, maximumScanBytes: 1 << 32,
                    fileScope: types, pathScope: location, countAllMatches: true,
                    caseSensitive: searchMode == .occurrences, mode: searchMode, pageStartAfter: 257)
                configure(input, scope: scope)
                _ = try catalogSearch.incremental!.open(owner, root, generation, input)
            }
        }
        configure(request)
        // Files can finish before directory discovery. Keep a choice made from
        // the progress callback and check it against the terminal C response.
        var early = fixture("info", terminal: true)
        early["revision"] = "1"; early["progress_sequence"] = "1"
        for key in ["terminal", "selection_available", "search_complete", "match_count_complete", "discovery_complete"] {
            early[key] = false
        }
        early["discovery_more"] = true; early["more"] = true
        try json(early).withCString { receipt(0, $0) }
        let earlyCopies = CatalogProgressCopies(), hitCalls = count(3)
        let finished = try catalogSearch.search(owner, root, generation, request,
            AtlasSearchCancellation(), AtlasWorkspaceStreamStop()) { earlyCopies.append($0) }
        let inFlight = try AtlasWorkspaceStreamProgress.decode(earlyCopies.values[0], catalog: catalog, request: request)
        precondition(!inFlight.summary.complete && inFlight.page.hits.count == 2)
        let choice = AtlasWorkspaceStreamTarget(identity: inFlight.summary.identity, hit: inFlight.page.hits[1])
        let accepted = try AtlasWorkspaceStreamPage.decode(finished, catalog: catalog, root: root, request: request, requireTerminal: true)
        try inFlight.validateTerminal(accepted)
        let acceptedReport = try AtlasWorkspaceStreamReport(summary: accepted.summary, hits: accepted.hits)
        precondition(acceptedReport.admits(choice) && count(3) == hitCalls)
        let selected = try AtlasWorkspaceStreamWitness.decode(catalogSearch.hit(owner, generation, 2, choice.hit.index),
            report: acceptedReport, root: root, target: choice)
        precondition(selected.originalHex == AtlasObservedReaderWire.hex(Array(needle.utf8)) && allocations() == frees())
        try json(fixture("info", terminal: false)).withCString { receipt(0, $0) }

        // Individually scheduled native operations leave the active cursor in
        // the registry. Paused pages/hits are read at exactly revision 2;
        // continuing advances that same owner/generation without another open.
        let incremental = catalogSearch.incremental!
        let beforeOpen = count(0), beforeAdvance = count(1), beforeStop = count(4), beforeCancel = count(5)
        let openedPage = try AtlasWorkspaceStreamPage.decodeCatalogStep(
            incremental.open(owner, root, generation, request), command: "info", catalog: catalog, request: request)
        precondition(openedPage.summary.revision == 1 && openedPage.hits.isEmpty)
        var paused = early
        paused["revision"] = "2"; paused["progress_sequence"] = "2"
        paused["retained_selection_available"] = true
        paused["command"] = "advance"; try json(paused).withCString { receipt(1, $0) }
        let pausedStep = try AtlasWorkspaceStreamPage.decodeCatalogStep(
            incremental.advance(owner, generation, 1, 16), command: "advance", catalog: catalog, request: request)
        try AtlasWorkspaceStreamProgress.validateAdvance(from: openedPage, to: pausedStep)
        paused["command"] = "page"; try json(paused).withCString { receipt(2, $0) }
        let pausedPage = try AtlasWorkspaceStreamPage.decode(catalogSearch.page(owner, generation, 2, 0, 32),
            catalog: catalog, root: root, request: request, previous: pausedStep.summary, allowPaused: true)
        let pausedReport = try AtlasWorkspaceStreamReport(summary: pausedPage.summary, hits: pausedPage.hits)
        var pausedHit = fixture("hit", terminal: true)
        for (key, value) in paused where key != "command" && key != "hits" { pausedHit[key] = value }
        try json(pausedHit).withCString { receipt(3, $0) }
        let pausedTarget = pausedReport.target(for: pausedReport.hits[1])
        _ = try AtlasWorkspaceStreamWitness.decode(catalogSearch.hit(owner, generation, 2, 1),
            report: pausedReport, root: root, target: pausedTarget)
        precondition(!pausedReport.summary.terminal && !pausedReport.summary.complete
            && count(0) == beforeOpen + 1 && count(1) == beforeAdvance + 1
            && count(4) == beforeStop && count(5) == beforeCancel)
        var resumed = fixture("advance", terminal: true)
        resumed["revision"] = "3"; resumed["progress_sequence"] = "3"
        try json(resumed).withCString { receipt(1, $0) }
        let resumedPage = try AtlasWorkspaceStreamPage.decodeCatalogStep(
            incremental.advance(owner, generation, 2, 16), command: "advance", catalog: catalog, request: request)
        try AtlasWorkspaceStreamProgress.validateAdvance(from: pausedStep, to: resumedPage)
        precondition(resumedPage.summary.terminal && resumedPage.summary.complete
            && resumedPage.summary.identity == pausedPage.summary.identity && resumedPage.hits == pausedPage.hits
            && count(0) == beforeOpen + 1 && allocations() == frees())
        for (kind, command, terminal) in [(UInt32(0), "info", false), (1, "advance", true),
            (2, "page", true), (3, "hit", true), (4, "stop", true)] {
            try json(fixture(command, terminal: terminal)).withCString { receipt(kind, $0) }
        }

        let stop = AtlasWorkspaceStreamStop(), advances = count(1)
        _ = try catalogSearch.search(owner, root, generation, request, AtlasSearchCancellation(), stop) { _ in stop.requestStop() }
        precondition(count(1) == advances && count(4) == 1)
        let canceled = AtlasSearchCancellation(), opened = count(0)
        canceled.cancel()
        do {
            _ = try catalogSearch.search(owner, root, generation, request, canceled, AtlasWorkspaceStreamStop()) { _ in }
            preconditionFailure("Canceled query crossed the ABI")
        } catch AtlasWorkspaceStreamError.canceled { }
        precondition(count(0) == opened)
        let late = AtlasSearchCancellation(), cancels = count(5)
        do {
            _ = try catalogSearch.search(owner, root, generation, request, late, AtlasWorkspaceStreamStop()) { _ in late.cancel() }
            preconditionFailure("Canceled provisional receipt advanced")
        } catch AtlasWorkspaceStreamError.canceled { }
        precondition(count(1) == advances && count(5) == cancels + 1)
        for invalid in [Int32(1), 2, 3] {
            mode(invalid)
            do {
                _ = try catalogSearch.search(owner, root, generation, request,
                    AtlasSearchCancellation(), AtlasWorkspaceStreamStop()) { _ in }
                preconditionFailure("Malformed catalog receipt accepted")
            } catch AtlasWorkspaceStreamError.invalidResponse { }
            precondition(allocations() == frees())
        }
        mode(0)
        var stale = fixture("info", terminal: false); stale["revision"] = "0"
        try json(stale).withCString { receipt(0, $0) }
        do {
            _ = try catalogSearch.search(owner, root, generation, request,
                AtlasSearchCancellation(), AtlasWorkspaceStreamStop()) { _ in }
            preconditionFailure("Invalid initial revision accepted")
        } catch AtlasWorkspaceStreamError.invalidResponse { }
        precondition(transport.close(owner) && allocations() == frees())
        reset()
        try rawByteBridgeTests()
        try encodingBridgeTests()
        print("Progressive catalog native ABI fixtures passed; no physical Mac qualification claimed")
    }
    private static func encodingBridgeTests() throws {
        for encoding in AtlasWorkspaceStreamEncoding.allCases {
            reset()
            let request = try AtlasWorkspaceStreamRequest(needle: needle, maximumScanBytes: 1 << 32, encoding: encoding)
            for (kind, command, terminal) in [(UInt32(0), "info", false), (1, "advance", true),
                (2, "page", true), (3, "hit", true), (4, "stop", true)] {
                try json(fixture(command, terminal: terminal, encoding: encoding)).withCString { receipt(kind, $0) }
            }
            configure(request)
            let transport = AtlasWorkspaceStreamTransport.catalogNative, search = transport.catalogSearch!
            precondition(transport.supportsExplicitEncoding && transport.create() == owner)
            let copies = CatalogProgressCopies()
            let result = try search.search(owner, root, generation, request,
                AtlasSearchCancellation(), AtlasWorkspaceStreamStop()) { copies.append($0) }
            let catalog = try AtlasWorkspaceStreamCatalog.ready(owner: owner, root: root)
            let progress = try AtlasWorkspaceStreamProgress.decode(copies.values[0], catalog: catalog, request: request)
            let page = try AtlasWorkspaceStreamPage.decode(result, catalog: catalog, root: root,
                request: request, requireTerminal: true)
            try progress.validateTerminal(page)
            let report = try AtlasWorkspaceStreamReport(summary: page.summary, hits: page.hits)
            let target = report.target(for: report.hits[1])
            let witness = try AtlasWorkspaceStreamWitness.decode(search.hit(owner, generation, 2, 1),
                report: report, root: root, target: target)
            let actual = encoding.observed ?? .utf8
            precondition(report.summary.request.encoding == encoding && target.hit.encoding == actual
                && witness.originalHex == AtlasObservedReaderWire.hex(
                    AtlasObservedReaderSearchRequest.originalBytes(needle, encoding: actual))
                && allocations() == frees())
            // A malformed requested decoder cannot publish progress or
            // select a retained hit, even if its text and range are valid.
            var wrong = fixture("hit", terminal: true, encoding: encoding)
            wrong["requested_encoding"] = encoding == .utf16le ? "utf16be" : "utf16le"
            try json(wrong).withCString { receipt(3, $0) }
            do {
                _ = try AtlasWorkspaceStreamWitness.decode(search.hit(owner, generation, 2, 1),
                    report: report, root: root, target: target)
                preconditionFailure("Retained hit silently changed decoder")
            } catch AtlasWorkspaceStreamError.invalidResponse { }
            var absent = fixture("info", terminal: false, encoding: encoding)
            absent.removeValue(forKey: "requested_encoding")
            try json(absent).withCString { receipt(0, $0) }
            let advances = count(1)
            do {
                _ = try search.search(owner, root, generation, request,
                    AtlasSearchCancellation(), AtlasWorkspaceStreamStop()) { _ in
                        preconditionFailure("Missing decoder published provisional progress")
                    }
                preconditionFailure("Open silently dropped requested decoder")
            } catch AtlasWorkspaceStreamError.invalidResponse { }
            precondition(count(1) == advances && allocations() == frees() && transport.close(owner))
        }
        reset()
    }

    private static func rawByteBridgeTests() throws {
        reset()
        let request = try AtlasWorkspaceStreamRequest(needle: "00 FF 80", maximumScanBytes: 1 << 32, mode: .hexBytes)
        func rawFixture(_ command: String, terminal: Bool) -> [String: Any] {
            var value = fixture(command, terminal: terminal)
            value["requested_encoding"] = NSNull()
            value["mode"] = "exact-raw-bytes"; value["needle"] = NSNull()
            value["needle_hex"] = "00ff80"; value["needle_bytes"] = "3"
            value["capture_kind"] = "literal-witnesses-with-context"
            value["retained_witness_bytes"] = terminal ? "3" : "0"
            value["retained_context_bytes"] = terminal ? "128" : "0"
            var limits = value["limits"] as! [String: String]
            limits["context_before_bytes"] = "160"; limits["context_after_bytes"] = "160"; value["limits"] = limits
            var source = Array(repeating: UInt8(0), count: 64)
            source.replaceSubrange(0..<3, with: [0, 255, 128]); source.replaceSubrange(20..<23, with: [0, 255, 128])
            func rawRow(_ old: [String: Any]) -> [String: Any] {
                var row = old
                let index = UInt64(row["index"] as! String)!, start = index * 20
                let range = ["start": String(start), "end": String(start + 3)]
                row["encoding"] = "raw-bytes"; row["original_range"] = range
                row["text"] = NSNull(); row["original_hex"] = "00ff80"
                row["context"] = [
                    "state": "retained", "requested_range": ["start": "0", "end": "64"],
                    "original_range": ["start": "0", "end": "64"], "match_range": range, "complete": true,
                    "original_hex": AtlasObservedReaderWire.hex(source), "extent_sha256": String(repeating: "a", count: 64),
                    "text": NSNull(), "text_original_range": NSNull(), "match_decoded_range": NSNull(),
                    "text_has_replacements": NSNull(), "text_unavailable_reason": "encoding-unavailable"] as [String: Any]
                return row
            }
            if let rows = value["hits"] as? [[String: Any]] { value["hits"] = rows.map(rawRow) }
            if let hit = value["hit"] as? [String: Any] { value["hit"] = rawRow(hit) }
            return value
        }
        for (kind, command, terminal) in [(UInt32(0), "info", false), (1, "advance", true),
            (2, "page", true), (3, "hit", true), (4, "stop", true)] {
            try json(rawFixture(command, terminal: terminal)).withCString { receipt(kind, $0) }
        }
        configure(request)
        let transport = AtlasWorkspaceStreamTransport.catalogNative, search = transport.catalogSearch!
        precondition(transport.create() == owner)
        let copies = CatalogProgressCopies()
        let result = try search.search(owner, root, generation, request,
            AtlasSearchCancellation(), AtlasWorkspaceStreamStop()) { copies.append($0) }
        let catalog = try AtlasWorkspaceStreamCatalog.ready(owner: owner, root: root)
        let progress = try AtlasWorkspaceStreamProgress.decode(copies.values[0], catalog: catalog, request: request)
        let page = try AtlasWorkspaceStreamPage.decode(result, catalog: catalog, root: root, request: request, requireTerminal: true)
        try progress.validateTerminal(page)
        let report = try AtlasWorkspaceStreamReport(summary: page.summary, hits: page.hits)
        let target = report.target(for: report.hits[1])
        let witness = try AtlasWorkspaceStreamWitness.decode(search.hit(owner, generation, 2, 1),
            report: report, root: root, target: target)
        precondition(witness.isRaw && witness.text.isEmpty && witness.originalHex == "00ff80"
            && witness.context?.containsWitness("00ff80", at: target.hit.range) == true)
        precondition(report.summary.cataloguedFiles == 25_001 && report.summary.witnessBytes == 3 && allocations() == frees())
        // The raw entrypoint receives the admitted maximum byte count and a
        // full-width later-window ordinal without a text/C-string conversion.
        let maximum = try AtlasWorkspaceStreamRequest(needle: String(repeating: "FF ", count: 1024),
            maximumScanBytes: 1 << 32, countAllMatches: true, caseSensitive: false,
            mode: .hexBytes, pageStartAfter: 9_007_199_254_740_993, discoveryPolicy: .includeExcluded)
        configure(maximum)
        _ = try search.incremental!.open(owner, root, generation, maximum)
        for invalid in [Int32(2), 3] {
            mode(invalid)
            do {
                _ = try search.incremental!.open(owner, root, generation, maximum)
                preconditionFailure("Malformed raw open response accepted")
            } catch AtlasWorkspaceStreamError.invalidResponse { }
            precondition(allocations() == frees())
        }
        mode(1)
        let absent = try search.incremental!.open(owner, root, generation, maximum)
        precondition(absent == nil && allocations() == frees())
        mode(0)
        let canceled = AtlasSearchCancellation(); canceled.cancel()
        let opens = count(0)
        do {
            _ = try search.search(owner, root, generation, maximum, canceled, AtlasWorkspaceStreamStop()) { _ in }
            preconditionFailure("Canceled raw catalog opened")
        } catch AtlasWorkspaceStreamError.canceled { }
        precondition(count(0) == opens && transport.close(owner) && allocations() == frees())
        reset()
    }

}
