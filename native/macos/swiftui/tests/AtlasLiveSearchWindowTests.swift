// Production native worker and decoder against fixed C responses. These tests
// qualify capability routing and receipt validation, not Rust or macOS I/O.
import Foundation

@_silgen_name("fixture_reset") private func resetFixture()
@_silgen_name("fixture_set") private func setFixture(_ kind: UInt32, _ index: UInt32, _ text: UnsafePointer<CChar>)
@_silgen_name("fixture_count") private func fixtureCount(_ key: UInt32) -> UInt32
@_silgen_name("fixture_cancel_step") private func cancelStep()
@_silgen_name("fixture_resume_step") private func resumeStep()
@_silgen_name("fixture_expect_live_window")
private func expectWindow(_ generation: UInt64, _ source: UInt64, _ accepted: UInt64, _ offset: UInt64)
@_silgen_name("fixture_expect_import")
private func expectImport(_ generation: UInt64, _ hit: UInt64)
@_cdecl("fixture_mark_canceled")
public func markLiveWindowCanceled(_ context: UnsafeMutableRawPointer?) {
    guard let context else { preconditionFailure("Missing cancellation context") }
    Unmanaged<AtlasSearchCancellation>.fromOpaque(context).takeUnretainedValue().cancel()
}

private final class WindowGrant {}
private final class WeakWindowGrant {
    weak var value: WindowGrant?
    init(_ value: WindowGrant) { self.value = value }
}

@main private enum AtlasLiveSearchWindowTests {
    private typealias Object = [String: Any]
    private static let total = 1200
    private static let captureBytes = 2402 // UTF-16 BOM followed by 1,200 x scalars.
    private static let pathHex = "7372632fff2e7273"
    private static let rawPath: [UInt8] = [0x73, 0x72, 0x63, 0x2f, 0xff, 0x2e, 0x72, 0x73]

    private static func check(_ value: @autoclosure () -> Bool, _ label: String) {
        precondition(value(), label)
    }
    private static func install(_ kind: UInt32, _ object: Object, index: Int = 0) throws {
        let data = try JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
        String(decoding: data, as: UTF8.self).withCString { setFixture(kind, UInt32(index), $0) }
    }
    private static func hit(_ id: Int, offset: Int) -> Object {
        ["hit_id": String(id), "file_id": "1", "source_revision": "1",
         "capture_sha256": String(repeating: "a", count: 64), "capture_byte_length": String(captureBytes),
         "original_range": ["start": String(2 + 2 * (offset + id - 1)), "end": String(4 + 2 * (offset + id - 1))],
         "path": ["encoding": "unix-bytes", "hex": pathHex, "display": "src/\\xff.rs"],
         "matched_text": "x"]
    }
    private static func page(_ command: String, generation: Int = 1, offset: Int = 0,
                             step: Int, running: Bool, start: Int = 0) -> Object {
        let replay = generation > 1
        let observed = replay || step > 0 ? total : 0
        let retained = running ? 0 : min(1000, max(0, observed - offset))
        let end = min(retained, start + (command == "page" ? 128 : 64))
        let rows = start < end ? ((start + 1)...end).map { hit($0, offset: offset) } : []
        let more = offset + retained < observed
        return [
            "schema": "fcb.atlas-search/1", "status": "ok", "command": command,
            "owner": "11", "source_manifest": "1", "layout_revision": "1", "query_generation": String(generation),
            "needle": "x", "mode": "exact-decoded-literal", "case_sensitive": true,
            "search_strategy": replay ? "retained-live-result-window" : "live-capture-scan",
            "discovery_policy": "repository-rules-v1",
            "discovery_complete": true, "search_in_progress": running, "search_complete": !running,
            "count_all_matches": true, "match_count_complete": !running,
            "truncated": observed > retained, "stop_reason": running ? NSNull() : "all-files-examined",
            "catalogued_files": "1", "examined_files": replay || step > 0 ? "1" : "0",
            "scanned_files": replay || step > 0 ? "1" : "0", "unavailable_files": "0",
            "pending_files": replay || step > 0 ? "0" : "1",
            "matches_seen": String(observed), "retained_hits": String(retained),
            "displayed_hits": String(retained), "step_count": String(step),
            "hits": rows, "next_offset": end < retained ? String(end) : NSNull(),
            "source_bytes_read": replay || step == 0 ? "0" : String(captureBytes),
            "read_calls": replay || step == 0 ? "0" : "1",
            "result_source_generation": "1", "result_capture_policy": "all-counted-matching-captures",
            "result_captured_matches": String(observed),
            "result_capture_bytes": observed == 0 ? "0" : String(captureBytes),
            "result_offset": String(offset), "skipped_matches": String(min(offset, observed)),
            "has_more_matches": more, "next_match_offset": more && retained > 0 ? String(offset + retained) : NSNull(),
            "window_verification_bytes": replay && step > 0 ? String(captureBytes) : "0"
        ]
    }
    private static func installPages(generation: Int, offset: Int, firstIndex: Int) throws {
        let retained = min(1000, total - offset)
        for (index, start) in stride(from: 64, to: retained, by: 128).enumerated() {
            try install(3, page("page", generation: generation, offset: offset,
                step: 1, running: false, start: start), index: firstIndex + index)
        }
    }
    private static func setup() throws {
        resetFixture()
        try install(0, ["schema": "fcb.atlas-session/1", "status": "ok", "command": "info",
                        "owner": "11", "discovery_policy": "repository-rules-v1"])
        try install(1, page("begin", step: 0, running: true))
        try install(2, page("step", step: 1, running: false))
        try installPages(generation: 1, offset: 0, firstIndex: 0)
    }
    private static func installWindow(generation: Int, offset: Int, slot: Int,
                                      firstPage: Int?) throws {
        try install(1, page("begin-live-window", generation: generation, offset: offset,
            step: 0, running: true), index: slot)
        try install(2, page("step", generation: generation, offset: offset,
            step: 1, running: false), index: slot)
        if let firstPage { try installPages(generation: generation, offset: offset, firstIndex: firstPage) }
    }
    private static func installReader(generation: Int, offset: Int, index: Int = 0) throws {
        var receipt = hit(1, offset: offset)
        receipt.merge([
            "schema": "fcb.atlas-search/1", "status": "ok", "command": "open-reader",
            "owner": "11", "source_manifest": "1", "layout_revision": "1", "query_generation": String(generation),
            "reader_owner": "100", "source_reopened": false, "source_observation": "retained-search-capture",
            "reader": ["schema": "fcb.reader-session/1", "status": "ok", "command": "info",
                "owner": "100", "file_id": "1", "source_revision": "1", "captured_bytes": String(captureBytes),
                "path": ["encoding": "unix-bytes", "hex": pathHex, "display": "src/\\xff.rs"],
                "capture_origin": "host-supplied", "initial_source_bytes_read": "0", "initial_read_calls": "0",
                "additional_source_bytes_read": "0", "native_presented": false, "encoding": "utf16le"]
        ], uniquingKeysWith: { _, replacement in replacement })
        try install(4, receipt, index: index)
    }
    private static func input(_ request: AtlasSearchResultWindowRequest) throws -> AtlasSearchInput {
        let source = request.source
        return try AtlasSearchInput(root: source.root, query: source.query, fileScope: source.fileScope,
            pathScope: source.pathScope, mode: source.mode, nameMode: source.nameMode,
            caseSensitive: source.caseSensitive, countAllMatches: source.countAllMatches,
            discoveryPolicy: source.discoveryPolicy, catalogScope: source.catalogScope, resultWindow: request)
    }
    private static func run(_ input: AtlasSearchInput, grant: AnyObject? = nil,
                            flag: AtlasSearchCancellation = AtlasSearchCancellation()) throws -> AtlasSearchReport {
        try AtlasNativeSearch.runScoped(input: input, cancellation: flag,
            access: AtlasSearchAccessLease(grant), progress: { _ in })
    }
    private static func initial(grant: AnyObject? = nil) throws -> AtlasSearchReport {
        try run(AtlasSearchInput(root: "/project", query: "x", countAllMatches: true), grant: grant)
    }
    private static func checkReader(_ target: AtlasSearchCapturedHit) throws {
        let info = try target.openReader(100)
        let decoded = try JSONSerialization.jsonObject(with: Data(info.utf8)) as! Object
        check(decoded["encoding"] as? String == "utf16le"
            && decoded["captured_bytes"] as? String == String(captureBytes)
            && decoded["initial_source_bytes_read"] as? String == "0"
            && decoded["additional_source_bytes_read"] as? String == "0",
            "Native handoff keeps UTF-16 capture identity and performs no path read")
        let path = decoded["path"] as! Object
        check(path["hex"] as? String == pathHex, "Reader handoff preserves the raw Unix path")
    }
    private static func retired() {
        let deadline = Date().addingTimeInterval(5)
        while fixtureCount(5) == 0 && Date() < deadline { Thread.sleep(forTimeInterval: 0.001) }
        check(fixtureCount(5) == 1, "Every retained source owner retires exactly once")
        check(fixtureCount(6) == fixtureCount(7), "Every returned C string is released")
    }

    private static func paginationAndLifetime() throws -> WeakWindowGrant {
        try setup()
        try installWindow(generation: 2, offset: 1000, slot: 1, firstPage: 8)
        try installWindow(generation: 3, offset: 0, slot: 2, firstPage: 10)
        try installReader(generation: 2, offset: 1000)
        var grant: WindowGrant? = WindowGrant()
        let weakGrant = WeakWindowGrant(grant!)
        var first: AtlasSearchReport? = try initial(grant: grant)
        let sourceID = first!.resultWindow!.source.index
        check(first!.complete && first!.matchCountComplete && first!.matchesSeen == UInt64(total)
            && first!.hits.count == 1000 && first!.resultWindow!.source.isLive,
            "Counted live search exposes its complete total and first bounded window")
        check(first!.resultWindow!.previous == nil && first!.resultWindow!.next?.offset == 1000
            && first!.resultWindow!.next?.acceptedGeneration == 1,
            "Only a proved later ordinal enables next-window navigation")
        let next = first!.resultWindow!.next!
        expectWindow(2, 1, 1, 1000)
        var second: AtlasSearchReport? = try run(input(next), grant: grant)
        check(second!.complete && second!.hits.count == 200 && second!.matchesSeen == UInt64(total)
            && second!.resultWindow!.next == nil && second!.resultWindow!.previous?.offset == 0
            && second!.resultWindow!.previous?.acceptedGeneration == 2,
            "The last live result window preserves full count and bounded predecessor")
        check(second!.resultWindow!.source.index == sourceID && second!.streamID != first!.streamID,
            "Replay retains source identity and gives reused hit ordinals a new presentation identity")
        check(first!.capture!.target(second!.hits[0]) == nil && second!.capture!.target(first!.hits[0]) == nil,
            "A reused row ordinal cannot borrow another window's exact range")
        check(second!.hits[0].start == 2002 && second!.hits[0].end == 2004
            && second!.hits[0].sourcePath == nil && second!.hits[0].pathBytes == rawPath,
            "Later rows retain original UTF-16 coordinates and non-UTF-8 source paths")
        var target: AtlasSearchCapturedHit? = second!.capture!.target(second!.hits[0])
        expectImport(2, 1)
        try checkReader(target!)
        expectWindow(3, 1, 2, 0)
        let previous = try run(input(second!.resultWindow!.previous!), grant: grant)
        check(previous.hits.count == 1000 && previous.hits[0].start == 2
            && previous.resultWindow!.source.index == sourceID,
            "Previous results replay the same captured source")
        check(fixtureCount(0) == 1 && fixtureCount(1) == 1 && fixtureCount(19) == 2,
            "Window navigation creates no replacement atlas or discovery pass")
        first = nil; second = nil; target = nil; grant = nil
        check(weakGrant.value != nil && fixtureCount(5) == 0,
            "A surviving window capability retains the original root grant and source owner")
        withExtendedLifetime((next, previous)) {}
        return weakGrant
    }

    private static func rejectedInputs() throws {
        try setup()
        let grant = WindowGrant()
        let accepted = try initial(grant: grant)
        let request = accepted.resultWindow!.next!
        let variants: [() throws -> AtlasSearchInput] = [
            { try AtlasSearchInput(root: "/other", query: "x", countAllMatches: true, resultWindow: request) },
            { try AtlasSearchInput(root: "/project", query: "X", countAllMatches: true, resultWindow: request) },
            { try AtlasSearchInput(root: "/project", query: "x", fileScope: AtlasSearchFileScope(extensions: ["rs"]),
                countAllMatches: true, resultWindow: request) },
            { try AtlasSearchInput(root: "/project", query: "x", caseSensitive: false,
                countAllMatches: true, resultWindow: request) },
            { try AtlasSearchInput(root: "/project", query: "x", countAllMatches: false, resultWindow: request) },
            { try AtlasSearchInput(root: "/project", query: "x", countAllMatches: true,
                discoveryPolicy: .includeExcluded, resultWindow: request) }
        ]
        for variant in variants {
            do { _ = try variant(); preconditionFailure("A changed query policy borrowed a live window") }
            catch AtlasSearchError.invalidRequest {}
        }
        do { _ = try run(input(request), grant: WindowGrant()); preconditionFailure("A replacement root grant borrowed retained source") }
        catch AtlasSearchError.invalidRequest {}
        for generation in [Optional<UInt64>.none, Optional<UInt64>.some(999)] {
            let unproved = AtlasSearchResultWindowRequest(source: request.source,
                offset: request.offset, acceptedGeneration: generation)
            do {
                _ = try run(input(unproved), grant: grant)
                preconditionFailure("A window without an accepted displayed generation reached replay")
            } catch AtlasSearchError.invalidRequest {}
        }
        check(fixtureCount(19) == 0 && fixtureCount(0) == 1 && fixtureCount(1) == 1,
            "Changed input or root authority is refused before foreign replay")
        try installReader(generation: 1, offset: 0)
        expectImport(1, 1)
        try checkReader(accepted.capture!.target(accepted.hits[0])!)
    }

    private static func malformedInitial(_ defect: String) throws {
        try setup()
        var bad = page("step", step: 1, running: false)
        switch defect {
        case "generation": bad["result_source_generation"] = "2"
        case "count": bad["result_captured_matches"] = "1199"
        case "capacity": bad["result_capture_bytes"] = "33554433"
        case "missing": bad.removeValue(forKey: "result_capture_policy")
        case "offset": bad["result_offset"] = "1"
        case "more": bad["has_more_matches"] = false
        default: bad["next_match_offset"] = "999"
        }
        try install(2, bad)
        do { _ = try initial(); preconditionFailure("Accepted malformed initial window receipt: " + defect) }
        catch AtlasSearchError.invalidResponse {}
    }

    private static func malformedReplay(_ defect: String) throws {
        try setup()
        let accepted = try initial()
        var bad = page("begin-live-window", generation: 2, offset: 1000, step: 0, running: true)
        switch defect {
        case "source": bad["result_source_generation"] = "2"
        case "bytes": bad["result_capture_bytes"] = "2403"
        case "read": bad["source_bytes_read"] = "1"
        case "calls": bad["read_calls"] = "1"
        default:
            bad["matches_seen"] = "1201"; bad["result_captured_matches"] = "1201"
        }
        try install(1, bad, index: 1)
        expectWindow(2, 1, 1, 1000)
        do {
            _ = try run(input(accepted.resultWindow!.next!))
            preconditionFailure("Accepted changed frozen source receipt: " + defect)
        } catch AtlasSearchError.invalidResponse {}
        check(accepted.hits.count == 1000 && accepted.hits[0].start == 2,
            "Rejected replay cannot replace the previously accepted result rows")
        try installReader(generation: 1, offset: 0)
        expectImport(1, 1)
        try checkReader(accepted.capture!.target(accepted.hits[0])!)
    }

    private static func repeatedTerminalCancellationPreservesDisplayedWindow() throws {
        try setup()
        try installWindow(generation: 2, offset: 1000, slot: 1, firstPage: 8)
        try installWindow(generation: 3, offset: 0, slot: 2, firstPage: nil)
        try installWindow(generation: 4, offset: 0, slot: 3, firstPage: nil)
        try installWindow(generation: 5, offset: 0, slot: 4, firstPage: 10)
        let first = try initial()
        expectWindow(2, 1, 1, 1000)
        let accepted = try run(input(first.resultWindow!.next!))
        let request = accepted.resultWindow!.previous!
        let target = accepted.capture!.target(accepted.hits[0])!
        for generation in 3...4 {
            expectWindow(UInt64(generation), 1, 2, 0)
            cancelStep()
            let flag = AtlasSearchCancellation()
            do {
                _ = try run(input(request), flag: flag)
                preconditionFailure("A canceled terminal replay became the accepted native window")
            } catch AtlasSearchError.canceled {}
            resumeStep()
            check(flag.isCanceled && accepted.hits.count == 200 && accepted.hits[0].start == 2002,
                "Terminal cancellation keeps the exact displayed later-window rows")
            try installReader(generation: 2, offset: 1000, index: generation - 3)
            expectImport(2, 1)
            try checkReader(target)
        }
        expectWindow(5, 1, 2, 0)
        let retried = try run(input(request))
        check(retried.complete && retried.hits.count == 1000 && retried.hits[0].start == 2
            && retried.resultWindow!.source.index == accepted.resultWindow!.source.index,
            "Retry from the unchanged displayed generation remains actionable after two suppressed terminal replies")
        check(fixtureCount(0) == 1 && fixtureCount(1) == 1 && fixtureCount(19) == 4,
            "Canceled retries reuse the retained owner without discovery or source recapture")
    }

    static func main() throws {
        let grant = try paginationAndLifetime()
        retired()
        check(grant.value == nil, "Retired live-window capabilities release their original root grant")
        try rejectedInputs(); retired()
        for defect in ["generation", "count", "capacity", "missing", "offset", "more", "next"] {
            try malformedInitial(defect); retired()
        }
        for defect in ["source", "bytes", "read", "calls", "count"] {
            try malformedReplay(defect); retired()
        }
        try repeatedTerminalCancellationPreservesDisplayedWindow(); retired()
        print("Live result-window native capability, receipt, lifetime and cancellation checks passed")
    }
}
