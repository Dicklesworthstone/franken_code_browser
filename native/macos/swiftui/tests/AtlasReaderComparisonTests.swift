// Production retained-pair coordinator/model tests. Only the C transport is
// injected. These metadata fixtures exercise identity, bounded decoding,
// cancellation, navigation and lifetime; the Rust suites own the diff algorithm
// and real capture hashes, and the Mac bridge fixture owns C marshaling.
import Foundation
import Dispatch

private func hex(_ bytes: some Sequence<UInt8>) -> String {
    bytes.map { String(format: "%02x", $0) }.joined()
}
private func json(_ value: [String: Any]) -> String {
    String(data: try! JSONSerialization.data(withJSONObject: value), encoding: .utf8)!
}
private struct WindowFixture: Sendable {
    let start: UInt64
    let end: UInt64
    let text: String
}
private struct Capture: Sendable {
    let path: String
    let bytes: [UInt8]
    let digest: String
    var origin = "regular-file-observation-not-atomic"
    var encoding = "utf8"
    var windows: [UInt64: WindowFixture] = [:]
    func header(_ owner: UInt64, _ command: String) -> [String: Any] {
        ["schema": "fcb.reader-session/1", "status": "ok", "command": command,
         "owner": String(owner), "file_id": "1", "source_revision": "1",
         "path": ["encoding": "unix-bytes", "hex": hex(path.utf8), "display": path],
         "captured_bytes": String(bytes.count), "encoding": encoding,
         "capture_origin": origin, "capture_sha256": digest,
         "additional_source_bytes_read": "0", "native_presented": false]
    }
    func window(_ owner: UInt64, offset: UInt64, limit: UInt64) -> [String: Any] {
        let requestedEnd = min(UInt64(bytes.count), offset + limit)
        let fixture = windows[offset]
        let start = fixture?.start ?? offset, end = fixture?.end ?? requestedEnd
        let raw = bytes[Int(start)..<Int(end)]
        var out = header(owner, "window")
        out["text_kind"] = "logical-captured-text-not-shaped"
        out["requested_original_range"] = ["start": String(offset), "end": String(requestedEnd)]
        out["visible_range"] = ["start": String(start), "end": String(end)]
        out["range_limited"] = false
        out["boundaries_adjusted"] = start != offset || end != requestedEnd
        out["has_replacements"] = false
        out["text"] = fixture?.text ?? String(decoding: raw, as: UTF8.self); out["original_hex"] = hex(raw)
        out["first_physical_line"] = NSNull(); out["selection"] = NSNull()
        out["next_offset"] = end < UInt64(bytes.count) ? String(end) as Any : NSNull()
        return out
    }
}

private final class Lease {}
private final class Driver: @unchecked Sendable {
    private let lock = NSLock()
    private var next: UInt64 = 1
    private var captures: [UInt64: Capture] = [:]
    private var calls: [String] = []
    private var blocked = false
    private var limited = false
    private var keepOuterBytes = false
    private var corruption: String?
    private var blockedWindow: UInt64?
    private var blockedWindowOffset: UInt64?
    private var failedWindow: UInt64?
    private var liveBytes: [UInt8]?
    private var liveEncoding = "utf8"
    private var liveWindows: [UInt64: WindowFixture] = [:]
    private var blockedOpen = false
    private var blockedFork = false
    private var failedOpen = false
    private var forgedOpenLength: UInt64?
    private let sourceBytes: [UInt8]?
    let domain = UUID()
    let entered = DispatchSemaphore(value: 0)
    let gate = DispatchSemaphore(value: 0)

    init(bytes: [UInt8]? = nil) { sourceBytes = bytes }
    var log: [String] { lock.lock(); defer { lock.unlock() }; return calls }
    func blockCompare() { lock.lock(); blocked = true; lock.unlock() }
    func limitCompare(keepingOuterBytes: Bool = false) {
        lock.lock(); limited = true; keepOuterBytes = keepingOuterBytes; lock.unlock()
    }
    func corrupt(_ kind: String) { lock.lock(); corruption = kind; lock.unlock() }
    func blockWindow(_ owner: UInt64, offset: UInt64? = nil) {
        lock.lock(); blockedWindow = owner; blockedWindowOffset = offset; lock.unlock()
    }
    func failWindow(_ owner: UInt64) { lock.lock(); failedWindow = owner; lock.unlock() }
    func setLive(_ bytes: [UInt8], encoding: String = "utf8", windows: [UInt64: WindowFixture] = [:]) {
        lock.lock(); liveBytes = bytes; liveEncoding = encoding; liveWindows = windows; lock.unlock()
    }
    func blockOpen() { lock.lock(); blockedOpen = true; lock.unlock() }
    func blockFork() { lock.lock(); blockedFork = true; lock.unlock() }
    func failOpen() { lock.lock(); failedOpen = true; lock.unlock() }
    func forgeOpenLength(_ length: UInt64) { lock.lock(); forgedOpenLength = length; lock.unlock() }

    private func create() -> UInt64 {
        lock.lock(); defer { lock.unlock() }
        let id = next; next += 1; calls.append("create:\(id)"); return id
    }
    private func open(_ owner: UInt64, path: String, limit: UInt64) -> String? {
        precondition(!Thread.isMainThread)
        lock.lock()
        let bytes = liveBytes ?? sourceBytes ?? Array((path.hasSuffix("/after") ? "new after" : "old before").utf8)
        let encoding = liveEncoding, windows = liveWindows
        let pause = blockedOpen, fail = failedOpen, forgedLength = forgedOpenLength
        blockedOpen = false; failedOpen = false; forgedOpenLength = nil
        calls.append("open:\(owner):\(path)"); calls.append("capture-limit:\(owner):\(limit)")
        lock.unlock()
        if pause {
            entered.signal()
            precondition(gate.wait(timeout: .now() + .seconds(5)) == .success)
        }
        guard !fail, UInt64(bytes.count) <= limit else { return nil }
        let capture = Capture(path: path, bytes: bytes,
            digest: String(repeating: bytes == Array("new after".utf8) ? "b" : "a", count: 64),
            encoding: encoding, windows: windows)
        lock.lock(); captures[owner] = capture; lock.unlock()
        var info = capture.header(owner, "info")
        if let forgedLength { info["captured_bytes"] = String(forgedLength) }
        return json(info)
    }
    private func fork(_ source: UInt64, _ destination: UInt64) -> String? {
        precondition(!Thread.isMainThread)
        lock.lock()
        let capture = captures[source]
        let pause = blockedFork; blockedFork = false
        calls.append("fork:\(source):\(destination)")
        lock.unlock()
        if pause {
            entered.signal()
            precondition(gate.wait(timeout: .now() + .seconds(5)) == .success)
        }
        guard var retained = capture else { return nil }
        retained.origin = "host-supplied"
        lock.lock(); captures[destination] = retained; lock.unlock()
        return json(retained.header(destination, "info"))
    }
    private func window(_ owner: UInt64, offset: UInt64, bytes: UInt64) -> String? {
        precondition(!Thread.isMainThread)
        lock.lock()
        let capture = captures[owner], fail = failedWindow == owner
        let pause = blockedWindow == owner && (blockedWindowOffset == nil || blockedWindowOffset == offset)
        if pause { blockedWindow = nil; blockedWindowOffset = nil }
        if fail { failedWindow = nil }
        calls.append("window:\(owner):\(offset)")
        lock.unlock()
        if pause {
            entered.signal()
            precondition(gate.wait(timeout: .now() + .seconds(5)) == .success)
        }
        guard !fail, let capture, offset <= UInt64(capture.bytes.count) else { return nil }
        return json(capture.window(owner, offset: offset, limit: bytes))
    }
    private func cancel(_ owner: UInt64) -> Bool {
        lock.lock(); calls.append("cancel:\(owner)"); lock.unlock(); return true
    }
    private func close(_ owner: UInt64) -> Bool {
        precondition(!Thread.isMainThread)
        lock.lock(); calls.append("close:\(owner)"); captures[owner] = nil; lock.unlock(); return true
    }
    private func compare(_ before: UInt64, _ after: UInt64, _ generation: UInt64,
                         _ edits: UInt64, _ work: UInt64,
                         ranges: AtlasReaderComparisonRanges? = nil) -> String? {
        precondition(!Thread.isMainThread)
        lock.lock()
        let old = captures[before], new = captures[after]
        let pause = blocked, partial = limited, corrupt = corruption
        let keepEdges = keepOuterBytes
        blocked = false; limited = false; keepOuterBytes = false; corruption = nil
        calls.append("compare:\(before):\(after):\(generation)")
        if let ranges {
            calls.append("ranges:\(before):\(after):\(generation):\(ranges.before.start)-\(ranges.before.end):\(ranges.after.start)-\(ranges.after.end)")
        }
        lock.unlock()
        if pause {
            entered.signal()
            precondition(gate.wait(timeout: .now() + .seconds(5)) == .success)
        }
        guard let old, let new else { return nil }
        var incomplete = partial || work == 0 || edits < 13
        func span(_ id: Int, _ kind: String, _ a: Int, _ b: Int, _ c: Int, _ d: Int) -> [String: Any] {
            ["span": String(id), "kind": kind,
             "before_range": ["start": String(a), "end": String(b)],
             "after_range": ["start": String(c), "end": String(d)]]
        }
        var identical = !incomplete && old.bytes == new.bytes
        var spans = incomplete
            ? [span(0, "unresolved", 0, old.bytes.count, 0, new.bytes.count)]
            : identical ? [span(0, "equal", 0, old.bytes.count, 0, new.bytes.count)]
            : [span(0, "changed", 0, 3, 0, 3), span(1, "equal", 3, 4, 3, 4),
               span(2, "changed", 4, 6, 4, 5), span(3, "equal", 6, 7, 5, 6),
               span(4, "changed", 7, 8, 6, 8), span(5, "equal", 8, 9, 8, 9),
               span(6, "changed", 9, 10, 9, 9)]
        if keepEdges {
            precondition(incomplete && ranges == nil && min(old.bytes.count, new.bytes.count) >= 3
                && old.bytes.first == new.bytes.first && old.bytes.last == new.bytes.last)
            spans = [span(0, "equal", 0, 1, 0, 1),
                span(1, "unresolved", 1, old.bytes.count - 1, 1, new.bytes.count - 1),
                span(2, "equal", old.bytes.count - 1, old.bytes.count, new.bytes.count - 1, new.bytes.count)]
        }
        var distance = identical ? 0 : 13
        if let ranges {
            let a = Int(ranges.before.start), b = Int(ranges.before.end)
            let c = Int(ranges.after.start), d = Int(ranges.after.end)
            var prefix = 0, suffix = 0
            while prefix < min(b - a, d - c), old.bytes[a + prefix] == new.bytes[c + prefix] { prefix += 1 }
            while suffix < min(b - a, d - c) - prefix,
                  old.bytes[b - suffix - 1] == new.bytes[d - suffix - 1] { suffix += 1 }
            let oldMiddle = b - a - prefix - suffix, newMiddle = d - c - prefix - suffix
            distance = oldMiddle + newMiddle
            // This fixture emits a valid bounded partition, not an alternate
            // production diff. Rust tests verify shortest edit distance.
            incomplete = b > a && d > c && (partial || work == 0
                || (oldMiddle > 0 && newMiddle > 0 && UInt64(distance) > edits))
            identical = !incomplete && distance == 0
            spans = []
            func append(_ kind: String, _ first: Int, _ last: Int, _ next: Int, _ end: Int) {
                if first != last || next != end { spans.append(span(spans.count, kind, first, last, next, end)) }
            }
            if incomplete { append("unresolved", a, b, c, d) }
            else {
                append("equal", a, a + prefix, c, c + prefix)
                append("changed", a + prefix, b - suffix, c + prefix, d - suffix)
                append("equal", b - suffix, b, d - suffix, d)
            }
        }
        var out = old.header(before, ranges == nil ? "compare" : "compare-ranges")
        if let ranges {
            out["comparison_scope"] = "explicit-original-ranges"
            out["before_input_range"] = ["start": String(ranges.before.start), "end": String(ranges.before.end)]
            out["after_input_range"] = ["start": String(ranges.after.start), "end": String(ranges.after.end)]
        }
        out["comparison_owner"] = "1000"; out["comparison_generation"] = String(generation)
        out["comparison_quality"] = incomplete ? (edits < 13 && work != 0 ? "edit-limit" : "work-limit") : "exact"
        out["comparison_complete"] = !incomplete
        out["relation"] = incomplete ? "undetermined" : identical ? "identical" : "different"
        out["source_reopened"] = false
        out["coordinate_domain"] = "original-bytes-may-split-text"
        out["alignment_semantics"] = "deterministic-not-identity-proof"
        out["max_source_bytes"] = String(ranges == nil ? AtlasReaderLimits.comparisonBytes : AtlasReaderComparisonRanges.maximumBytes)
        out["max_edit_distance"] = String(edits); out["max_work"] = String(work)
        out["work_units"] = String(incomplete ? work : min(32, work))
        out["edit_distance"] = incomplete ? NSNull() as Any : String(distance)
        out["before_source"] = old.header(before, "info")
        out["after_source"] = new.header(after, "info")
        switch corrupt {
        case "owner": out["owner"] = "999"
        case "generation": out["comparison_generation"] = String(generation + 1)
        case "analysisdomain": out["comparison_owner"] = String(before)
        case "swap":
            out["before_source"] = new.header(after, "info")
            out["after_source"] = old.header(before, "info")
        case "digest":
            var source = new.header(after, "info"); source["capture_sha256"] = String(repeating: "c", count: 64)
            out["after_source"] = source
        case "path":
            var source = new.header(after, "info")
            source["path"] = ["encoding": "unix-bytes", "hex": hex("/elsewhere".utf8), "display": new.path]
            out["after_source"] = source
        case "hole": spans[0]["before_range"] = ["start": "1", "end": "3"]
        case "overflow": spans[spans.count - 1]["before_range"] = ["start": "9", "end": String(UInt64.max)]
        case "equal": spans[spans.count - 1]["kind"] = "equal"
        case "unresolved": spans[0]["kind"] = "unresolved"
        case "work": out["work_units"] = String(work + 1)
        case "limits": out["max_edit_distance"] = String(edits + 1)
        case "reopened": out["source_reopened"] = true
        case "range-command": out["command"] = "compare"
        case "range-scope": out["comparison_scope"] = "whole-captures"
        case "range-missing": out.removeValue(forKey: "before_input_range")
        case "range-start": out["before_input_range"] = ["start": "0", "end": String(ranges!.before.end)]
        case "range-end": out["after_input_range"] = ["start": String(ranges!.after.start), "end": String(UInt64.max)]
        case "range-swap":
            let first = out["before_input_range"]; out["before_input_range"] = out["after_input_range"]
            out["after_input_range"] = first
        case "range-relative":
            spans[0]["before_range"] = ["start": "0", "end": String(ranges!.before.length)]
        case "range-outside":
            spans[spans.count - 1]["after_range"] = ["start": String(ranges!.after.start),
                "end": String(ranges!.after.end + 1)]
        case "range-source":
            var source = new.header(after, "info"); source["captured_bytes"] = String(ranges!.after.length)
            out["after_source"] = source
        case "whole-injected-range":
            out["comparison_scope"] = "explicit-original-ranges"
            out["before_input_range"] = ["start": "0", "end": String(old.bytes.count)]
            out["after_input_range"] = ["start": "0", "end": String(new.bytes.count)]
        default: break
        }
        out["total_spans"] = String(spans.count + (corrupt == "count" ? 1 : 0))
        out["spans"] = spans
        return json(out)
    }
    func transport(comparisonDomain: UUID? = nil, supportsComparison: Bool = true,
                   supportsFork: Bool = true, supportsRangeComparison: Bool = true,
                   textSelection: AtlasReaderTextSelectionTransport? = nil) -> AtlasReaderTransport {
        let comparison: AtlasReaderComparisonTransport?
        if supportsComparison {
            let selected: AtlasReaderComparisonTransport.CompareRanges?
            if supportsRangeComparison {
                selected = { [self] before, after, generation, ranges, edits, work in
                    compare(before, after, generation, edits, work, ranges: ranges)
                }
            } else { selected = nil }
            comparison = AtlasReaderComparisonTransport(domain: comparisonDomain ?? domain,
                compare: { [self] in compare($0, $1, $2, $3, $4) }, compareRanges: selected)
        } else { comparison = nil }
        let copy: (@Sendable (UInt64, UInt64) -> String?)?
        if supportsFork { copy = { [self] in fork($0, $1) } }
        else { copy = nil }
        return AtlasReaderTransport(create: { [self] in create() },
            open: { [self] owner, path, limit in
                precondition(limit == AtlasReaderLimits.captureBytes || limit == AtlasReaderLimits.comparisonBytes)
                return open(owner, path: path, limit: limit)
            }, window: { [self] in window($0, offset: $1, bytes: $2) },
            lines: { _, _, _, _ in nil }, cancel: { [self] in cancel($0) },
            close: { [self] in close($0) }, retirementFailed: { fatalError("failed retirement") },
            fork: copy, comparison: comparison, textSelection: textSelection)
    }
}

@main @MainActor private enum AtlasReaderComparisonTests {
    private static var checks = 0
    private static func check(_ value: @autoclosure () -> Bool, _ message: String) {
        precondition(value(), message); checks += 1
    }
    private static func wait(_ message: String, _ ready: () -> Bool) {
        let deadline = Date().addingTimeInterval(5)
        var done = ready()
        while !done, Date() < deadline {
            _ = RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.005))
            done = ready()
        }
        check(done, message)
    }
    private static func opened(_ driver: Driver, path: String, lease: AnyObject? = nil,
                               domain: UUID? = nil, supported: Bool = true,
                               rangesSupported: Bool = true) -> AtlasPagedReaderModel {
        let model = AtlasPagedReaderModel(transport: driver.transport(
            comparisonDomain: domain, supportsComparison: supported, supportsRangeComparison: rangesSupported))
        model.open(root: "/project", path: path, accessLease: lease)
        wait("reader opening did not finish") { !model.busy }
        check(model.page != nil, "reader opening failed")
        return model
    }
    private static func compared(_ before: AtlasPagedReaderModel, _ after: AtlasPagedReaderModel,
                                 limits: AtlasReaderComparisonLimits = .init(),
                                 ranges: AtlasReaderComparisonRanges? = nil) -> AtlasReaderComparisonReport {
        var report: AtlasReaderComparisonReport?
        Task {
            do { report = try await before.compare(with: after, limits: limits, ranges: ranges) }
            catch { fatalError("comparison failed: \(error)") }
        }
        wait("comparison did not finish") { report != nil }
        return report!
    }
    private static func refused(_ before: AtlasPagedReaderModel, _ after: AtlasPagedReaderModel,
                                limits: AtlasReaderComparisonLimits = .init(),
                                ranges: AtlasReaderComparisonRanges? = nil) {
        var failed = false
        Task {
            do { _ = try await before.compare(with: after, limits: limits, ranges: ranges); fatalError("invalid comparison published") }
            catch { failed = true }
        }
        wait("comparison did not refuse") { failed }
    }

    static func main() {
        for count in [AtlasReaderLimits.comparisonBytes, AtlasReaderLimits.comparisonBytes + 1] {
            let driver = Driver(bytes: Array(repeating: 120, count: Int(count)))
            let before = opened(driver, path: "before"), after = opened(driver, path: "after")
            check(before.canCompareCurrentFile == (count <= AtlasReaderLimits.comparisonBytes),
                  "current-file comparison admitted an oversized retained source")
            check(before.canCompare == (count <= AtlasReaderLimits.comparisonBytes),
                  "comparison eligibility followed the larger live capture limit")
            if count > AtlasReaderLimits.comparisonBytes {
                let calls = driver.log
                refused(before, after)
                check(driver.log == calls, "oversized comparison reached the foreign operation")
                check(before.page?.identity.capturedBytes == count && after.page?.identity.capturedBytes == count,
                      "comparison refusal discarded a readable source")
            }
            before.close(); after.close()
        }
        do {
            let driver = Driver()
            let inert = AtlasPagedReaderModel(transport: driver.transport())
            check(!inert.canCompare && driver.log.isEmpty, "capability discovery opened a source")
            let before = opened(driver, path: "before")
            let after = opened(driver, path: "after")
            let beforePage = before.page!, afterPage = after.page!
            let beforeNavigation = before.navigation, afterNavigation = after.navigation
            let opens = driver.log.filter { $0.hasPrefix("open:") }.count
            let report = compared(before, after)
            check(report.quality == "exact" && report.changes.count == 4, "exact correspondence was lost")
            check(report.matches(before: beforePage.identity, after: afterPage.identity), "report borrowed source identity")
            check(report.beforeSHA256 == String(repeating: "a", count: 64)
                && report.afterSHA256 == String(repeating: "b", count: 64), "report lost capture witnesses")
            check(before.navigation == beforeNavigation && after.navigation == afterNavigation,
                  "comparison changed reader navigation")
            check(before.page?.originalHex == beforePage.originalHex && after.page?.originalHex == afterPage.originalHex,
                  "comparison changed retained bytes")
            check(driver.log.filter { $0.hasPrefix("open:") }.count == opens, "comparison reopened source paths")
            check(before.goToComparedRange(report.spans[2].before, identity: report.before),
                  "accepted before anchor was refused")
            wait("comparison anchor did not navigate") { !before.busy }
            check(before.currentComparisonSelection?.range == report.spans[2].before
                && before.nativeSelectionRange == NSRange(location: 4, length: 2),
                  "comparison navigation lost the range end or exact native selection")
            let selected = before.currentComparisonSelection!
            check(before.comparisonCopy(.shownHex, selectionID: selected.id) == hex("be".utf8)
                && before.comparisonCopy(.shownText, selectionID: selected.id) == "be",
                  "compared copy included page context or lost captured bytes")
            check(after.navigation == afterNavigation, "before anchor navigated after reader")
            let unchanged = before.navigation
            check(!before.goToComparedRange(report.spans[2].after, identity: report.after),
                  "foreign reader identity authorized navigation")
            check(before.navigation == unchanged, "foreign anchor changed navigation")
            driver.limitCompare()
            let limited = compared(before, after)
            check(limited.quality == "work-limit" && limited.changes.first?.kind == .unresolved,
                  "bounded comparison promoted unresolved bytes")
            check(limited.generation > report.generation && limited.summary.contains("unresolved"),
                  "limited correspondence lost generation or coverage")
            let refined = compared(before, after, limits: .init(editDistance: 512, work: 64 * 1024 * 1024))
            check(refined.quality == "exact" && refined.generation > limited.generation,
                  "refinement recycled a request or lost exact coverage")
            before.close(); after.close()
        }

        do {
            let driver = Driver()
            let before = opened(driver, path: "before"), after = opened(driver, path: "after")
            let beforeIdentity = before.page!.identity, afterIdentity = after.page!.identity
            let beforeNavigation = before.navigation, afterNavigation = after.navigation
            for kind in ["owner", "generation", "analysisdomain", "swap", "digest", "path", "hole",
                         "overflow", "equal", "unresolved", "work", "limits", "reopened", "count"] {
                driver.corrupt(kind); refused(before, after)
                check(before.page?.identity.matches(beforeIdentity) == true
                    && after.page?.identity.matches(afterIdentity) == true,
                    "malformed \(kind) replaced a source")
                check(before.navigation == beforeNavigation && after.navigation == afterNavigation,
                      "malformed \(kind) changed navigation")
            }
            let calls = driver.log
            refused(before, after, limits: .init(editDistance: 513, work: 1))
            refused(before, after, limits: .init(editDistance: 1, work: 64 * 1024 * 1024 + 1))
            refused(before, before)
            check(driver.log == calls, "invalid pair or budget reached the native boundary")
            before.close(); after.close()
        }

        do {
            let driver = Driver()
            let before = opened(driver, path: "before")
            let foreign = opened(driver, path: "after", domain: UUID())
            let legacy = opened(driver, path: "after", supported: false)
            check(!legacy.canCompare, "legacy transport acquired comparison authority")
            let calls = driver.log
            refused(before, foreign); refused(before, legacy)
            check(driver.log == calls, "foreign registry or missing capability crossed native boundary")
            before.close(); foreign.close(); legacy.close()
        }

        // Rejection must wait for the blocking foreign call to drain while BOTH
        // original grants remain retained. Neither source may be revived later.
        for action in ["cancel", "close-before", "close-after", "replace-after"] {
            let driver = Driver()
            var oldLease: Lease? = Lease()
            var newLease: Lease? = Lease()
            weak var weakOldLease = oldLease
            weak var weakNewLease = newLease
            let before = opened(driver, path: "before", lease: oldLease)
            let after = opened(driver, path: "after", lease: newLease)
            let originalAfter = after.page!.identity
            oldLease = nil; newLease = nil
            driver.blockCompare()
            var failed = false
            let task = Task {
                do { _ = try await before.compare(with: after); fatalError("obsolete \(action) comparison published") }
                catch { failed = true }
            }
            wait("comparison did not enter the worker") { driver.entered.wait(timeout: .now()) == .success }
            switch action {
            case "cancel": task.cancel()
            case "close-before": before.close()
            case "close-after": after.close()
            default: after.open(root: "/project", path: "after", accessLease: nil)
            }
            if action == "replace-after" {
                wait("after replacement did not finish") { !after.busy }
                check(after.page?.identity.matches(originalAfter) == false, "replacement reused original identity")
            }
            check(weakOldLease != nil && weakNewLease != nil, "source grant released during comparison drain")
            check(!failed, "comparison abandoned native work before drain")
            driver.gate.signal()
            wait("obsolete comparison did not terminate") { failed }
            if action == "cancel" {
                check(before.page != nil && after.page != nil, "caller cancellation closed retained sources")
                check(driver.log.contains("cancel:1") && driver.log.contains("cancel:2"),
                      "caller cancellation did not signal both native sources")
            }
            if action == "close-before" { check(before.page == nil, "comparison revived closed before reader") }
            if action == "close-after" { check(after.page == nil, "comparison revived closed after reader") }
            if action == "replace-after" {
                check(after.page?.identity.matches(originalAfter) == false, "comparison undid source replacement")
            }
            before.close(); after.close()
            wait("comparison leaked an original grant") { weakOldLease == nil && weakNewLease == nil }
        }

        do {
            let driver = Driver()
            let before = opened(driver, path: "before"), after = opened(driver, path: "after")
            let model = AtlasReaderComparisonModel()
            model.compare(before: before, after: after)
            wait("comparison presentation did not finish") { !model.busy }
            check(model.report != nil, "comparison model dropped accepted report")
            after.close()
            model.validate(before: before.page?.identity, after: after.page?.identity)
            check(model.report == nil && !model.busy && model.notice.contains("changed or closed"),
                  "comparison model kept a closed-source report")
            model.close(); before.close()
        }
        testCompareSelections()
        testCompareEncodedSelections()
        testSelectedPassages()
        testInspectUnresolvedSpan()
        testSelectedPassageAdmission()
        testSelectedPassageLifetime()
        testPairedNavigation()
        testLargeRange()
        testAtomicNavigation()
        testRangePresentation()
        testCurrentFileComparison()
        testCurrentFileRefusals()
        testCurrentFileCancellation()
        testCurrentPageComparison()
        testCurrentPageBounds()
        testCurrentPageFailureAndCancellation()
        print("AtlasReaderComparisonTests: \(checks) assertions passed")
    }

    private static func testCompareSelections() {
        let size = Int(AtlasReaderComparisonRanges.maximumBytes) + 32
        let bytes = Array(repeating: UInt8(120), count: size)
        let driver = Driver(bytes: bytes)
        let before = opened(driver, path: "before"), after = opened(driver, path: "after")
        let model = AtlasReaderComparisonModel()
        defer { model.close(); before.close(); after.close() }

        // Both pages display the same prefix, while the selected inputs are
        // elsewhere in the retained captures. A missing side is never a page.
        let start = UInt64(size - 24)
        check(before.page!.end < start && after.page!.end < start, "expected off-page selections")
        check(before.selectOriginalBytes(start: start, end: start + 8), "before selection failed")
        check(AtlasReaderComparisonInput(selectionsIn: before, and: after) == nil,
              "a missing selection became the other reader's page")
        check(after.selectOriginalBytes(start: start + 12, end: start + 12), "point selection failed")
        guard let input = AtlasReaderComparisonInput(selectionsIn: before, and: after) else {
            fatalError("two retained selections could not be compared")
        }
        check(input.ranges.before == .init(start: start, end: start + 8)
            && input.ranges.after == .init(start: start + 12, end: start + 12),
              "selection comparison clipped an off-page range or moved a point")
        check(AtlasReaderComparisonInput(selectionsIn: before, and: before) == nil,
              "one reader supplied both comparison roles")

        check(before.selectAllOriginalBytes(), "select all failed")
        check(AtlasReaderComparisonInput(selectionsIn: before, and: after) == nil,
              "a selection exceeding 1 MiB was silently clipped")
        after.updateTextSelection(source: after.source!, navigation: after.navigation,
            range: NSRange(location: 0, length: 2))
        check(before.selectOriginalBytes(start: 0, end: 2), "before replacement selection failed")
        check(after.hasTextSelectionIntent && after.textSelection == nil
            && AtlasReaderComparisonInput(selectionsIn: before, and: after) == nil,
              "an unverified native text selection became source evidence")

        model.comparePassages(input, before: before, after: after)
        wait("frozen selected passages did not finish") { !model.busy }
        guard let report = model.report, let deletion = report.changes.first else {
            fatalError("selected-range comparison missing: " + model.notice)
        }
        check(report.ranges == input.ranges && deletion.before == input.ranges.before
            && deletion.after == input.ranges.after,
              "comparison used later selections or moved the absolute deletion anchor")
        model.open(spanID: deletion.id, before: before, after: after)
        wait("selected change did not navigate") { !model.busy }
        check(before.currentComparisonSelection?.range == input.ranges.before
            && after.currentComparisonSelection?.range == input.ranges.after,
              "the selected change could not reopen both original intervals")
    }

    private static func testCompareEncodedSelections() {
        for littleEndian in [true, false] {
            let text = "ab😀c"
            let encoding = littleEndian ? "utf16le" : "utf16be"
            let bytes = Array(text.data(using: littleEndian ? .utf16LittleEndian : .utf16BigEndian)!)
            let length = UInt64(bytes.count)
            let capture = Capture(path: "/project/before", bytes: bytes,
                digest: String(repeating: "a", count: 64), encoding: encoding)
            let resolver = AtlasReaderTextSelectionTransport(resolve: { owner, start, end, first, last in
                guard start == 0, end == length, first == 2, last == 6 else { return nil }
                var wire = capture.header(owner, "resolve-selection")
                wire["selection_namespace"] = "native-text"
                wire["window_original_range"] = ["start": "0", "end": String(length)]
                wire["window_utf8_range"] = ["start": "2", "end": "6"]
                wire["original_range"] = ["start": "4", "end": "8"]
                wire["text"] = "😀"; wire["original_hex"] = hex(bytes[4..<8])
                wire["contains_replacements"] = false
                return json(wire)
            })
            let driver = Driver()
            driver.setLive(bytes, encoding: encoding, windows: [0: .init(start: 0, end: length, text: text)])
            let before = AtlasPagedReaderModel(transport: driver.transport(textSelection: resolver))
            before.open(root: "/project", path: "before", accessLease: nil)
            wait("UTF-16 before did not open") { !before.busy }
            driver.setLive(Array(text.utf8))
            let after = opened(driver, path: "after")
            before.updateTextSelection(source: before.source!, navigation: before.navigation,
                range: NSRange(location: 2, length: 2))
            wait("UTF-16 native selection did not resolve") { !before.resolvingTextSelection }
            check(after.selectOriginalBytes(start: 3, end: 5), "split UTF-8 selection failed")
            guard let input = AtlasReaderComparisonInput(selectionsIn: before, and: after) else {
                fatalError("resolved native selection and original-byte selection could not be compared")
            }
            check(input.ranges.before == .init(start: 4, end: 8) && input.ranges.after == .init(start: 3, end: 5),
                  "selection comparison rebased UTF-16 or rounded a partial UTF-8 scalar")
            var pinned: AtlasPagedReaderModel?
            Task {
                do { pinned = try await before.fork() }
                catch { fatalError("native selection pin failed: " + String(describing: error)) }
            }
            wait("UTF-16 selection did not reach a pin") { pinned != nil }
            guard let pinned, let transferred = AtlasReaderComparisonInput(selectionsIn: pinned, and: after) else {
                fatalError("the pinned native selection was unavailable for comparison")
            }
            check(pinned.textSelection == nil && transferred.ranges == input.ranges
                && transferred.before.owner != input.before.owner,
                  "pin reused a native receipt or changed the selected UTF-16 byte interval")
            before.close()
            let report = compared(pinned, after, ranges: transferred.ranges)
            check(report.ranges == input.ranges && report.relation == "different",
                  "comparison lost the encoded source intervals after the original reader closed")
            pinned.close(); after.close()
        }
    }

    private static func testSelectedPassages() {
        let count = Int(AtlasReaderLimits.comparisonBytes + 3 * AtlasReaderLimits.pageBytes + 1024)
        let oldStart = AtlasReaderLimits.comparisonBytes + 90, newStart = AtlasReaderLimits.comparisonBytes + 170
        let oldBytes = Array(repeating: UInt8(120), count: count)
        var newBytes = oldBytes; newBytes[Int(newStart) + 5] = 121
        let driver = Driver(bytes: oldBytes), before = opened(driver, path: "before")
        driver.setLive(newBytes)
        let after = opened(driver, path: "after")
        check(!before.canCompare && !after.canCompare && before.canCompareRanges && after.canCompareRanges,
              "large retained readers lost passage comparison or gained whole-file comparison")
        before.offsetInput = String(oldStart); before.goToByte()
        after.offsetInput = String(newStart); after.goToByte()
        wait("far retained pages did not open") { !before.busy && !after.busy }
        let input = AtlasReaderComparisonInput(before: before.page!, after: after.page!)
        let opens = driver.log.filter { $0.hasPrefix("open:") }.count
        let model = AtlasReaderComparisonModel()
        driver.limitCompare()
        model.compareVisiblePages(before: before, after: after)
        wait("far page comparison did not finish") { !model.busy }
        guard let first = model.report else { fatalError("far page report missing: " + model.notice) }
        check(first.ranges == input.ranges && first.quality == "work-limit",
              "passage comparison lost explicit scope or unresolved coverage")
        check(first.before.capturedBytes == UInt64(count) && first.after.capturedBytes == UInt64(count)
            && first.beforeSHA256 == String(repeating: "a", count: 64)
            && first.afterSHA256 == String(repeating: "a", count: 64),
              "range response substituted partial-source identity or digest")
        check(first.ranges?.label.contains("Other source bytes were not compared") == true,
              "selected coverage was presented as full-source coverage")

        // Navigation changes displayed pages; Refine must keep the accepted
        // far input ranges and both full capture identities.
        before.offsetInput = "100"; before.goToByte()
        after.offsetInput = "200"; after.goToByte()
        wait("navigation before refinement did not finish") { !before.busy && !after.busy }
        check(model.canRefine(before: before, after: after), "large-range refinement inherited the whole-file cap")
        model.compare(before: before, after: after, refine: true)
        wait("frozen passage refinement did not finish") { !model.busy }
        guard let refined = model.report, let change = refined.changes.first else {
            fatalError("refined far change missing: " + model.notice)
        }
        check(refined.ranges == input.ranges && refined.quality == "exact"
            && refined.generation > first.generation && refined.changes.count == 1,
              "refinement retargeted the currently displayed pages")
        check(change.before == .init(start: oldStart + 5, end: oldStart + 6)
            && change.after == .init(start: newStart + 5, end: newStart + 6),
              "far correspondence used slice-relative offsets")
        check(refined.summary.contains("selected passages"), "exact range comparison claimed complete captures")
        check(driver.log.last(where: { $0.hasPrefix("ranges:") })?.hasSuffix(
            ":\(input.ranges.before.start)-\(input.ranges.before.end):\(input.ranges.after.start)-\(input.ranges.after.end)") == true,
              "refinement crossed native transport with changed ranges")

        // Failure of the second staged page must not install the first one.
        let oldPage = before.page!, newPage = after.page!
        let oldNavigation = before.navigation, newNavigation = after.navigation
        driver.failWindow(after.page!.identity.owner)
        model.open(spanID: change.id, before: before, after: after)
        wait("failed range pair did not finish") { !model.busy }
        check(before.navigation == oldNavigation && after.navigation == newNavigation
            && before.page?.start == oldPage.start && after.page?.start == newPage.start
            && model.selectedSpanID == nil,
              "failed passage navigation published half a pair")
        model.open(spanID: change.id, before: before, after: after)
        wait("far range pair did not open") { !model.busy }
        check(before.currentComparisonSelection?.range == change.before
            && after.currentComparisonSelection?.range == change.after,
              "pair navigation lost absolute changed-range ends")
        if let old = before.currentComparisonSelection, let new = after.currentComparisonSelection {
            check(before.comparisonCopy(.shownText, selectionID: old.id) == "x"
                && after.comparisonCopy(.shownText, selectionID: new.id) == "y",
                  "far range copy included context or swapped sources")
        } else { fatalError("far pair exact selections missing") }
        check(driver.log.filter { $0.hasPrefix("open:") }.count == opens,
              "passage comparison or navigation reopened a retained source")

        // A sheet delayed until after source replacement must reject its
        // previously frozen source identities before starting foreign work.
        let frozen = AtlasReaderComparisonInput(before: before.page!, after: after.page!)
        after.open(root: "/project", path: "after", accessLease: nil)
        wait("replacement source did not finish") { !after.busy }
        let comparisons = driver.log.filter { $0.hasPrefix("compare:") || $0.hasPrefix("ranges:") }
        model.comparePassages(frozen, before: before, after: after)
        check(!model.busy && model.notice.contains("no longer match")
            && driver.log.filter { $0.hasPrefix("compare:") || $0.hasPrefix("ranges:") } == comparisons,
              "frozen passage input silently retargeted a replacement source")
        model.close(); before.close(); after.close()
    }

    private static func testInspectUnresolvedSpan() {
        let driver = Driver(bytes: Array("^old!".utf8)), before = opened(driver, path: "before")
        driver.setLive(Array("^newer!".utf8))
        let after = opened(driver, path: "after")
        driver.limitCompare(keepingOuterBytes: true)
        let model = readyComparison(before, after), parent = model.report!
        model.showsEqual = true
        check(parent.changes.count == 1 && parent.changes[0].id == 1, "missing unresolved middle")
        check(!model.canInspect(0, generation: parent.generation, portion: .entire, before: before, after: after)
            && !model.canInspect(1, generation: parent.generation + 1, portion: .entire, before: before, after: after),
            "equal span or stale generation accepted")
        model.open(spanID: 1, before: before, after: after)
        wait("unresolved pair did not open") { !model.busy }
        let oldNavigation = before.navigation, newNavigation = after.navigation
        driver.corrupt("range-start")
        model.inspect(1, generation: parent.generation, portion: .entire, before: before, after: after)
        wait("malformed detail did not finish") { !model.busy }
        check(model.report?.generation == parent.generation && !model.canReturnToComparison && model.selectedSpanID == 1,
              "malformed detail replaced its parent")
        model.inspect(1, generation: parent.generation, portion: .entire, before: before, after: after)
        wait("range detail did not finish") { !model.busy }
        let detail = model.report!
        check(detail.ranges == .init(before: .init(start: 1, end: 4), after: .init(start: 1, end: 6))
            && detail.quality == "exact" && detail.limits.editDistance == 512 && model.canReturnToComparison,
            "detail widened the unresolved span or lost its allowance")
        check(before.navigation == oldNavigation && after.navigation == newNavigation, "refinement moved a reader")
        model.showsEqual = false
        let beforeReturn = driver.log
        model.returnToComparison(before: before, after: after)
        check(model.report?.generation == parent.generation && model.selectedSpanID == 1 && model.showsEqual
            && !model.canReturnToComparison && driver.log == beforeReturn, "return reissued comparison or lost position")

        driver.blockCompare()
        model.inspect(1, generation: parent.generation, portion: .entire, before: before, after: after)
        wait("pending detail never entered") { driver.entered.wait(timeout: .now()) == .success }
        model.cancel(); driver.gate.signal()
        check(model.report?.generation == parent.generation && !model.canReturnToComparison, "canceled detail changed history")
        model.close(); before.close(); after.close()

        let limit = AtlasReaderComparisonRanges.maximumBytes, total = limit + 99
        let big = Driver(bytes: Array(repeating: 120, count: Int(total)))
        let left = opened(big, path: "before"), right = opened(big, path: "after")
        big.limitCompare()
        let ranges = readyComparison(left, right), generation = ranges.report!.generation
        check(!ranges.canInspect(0, generation: generation, portion: .entire, before: left, after: right),
              "oversized span admitted as a complete passage")
        ranges.inspect(0, generation: generation, portion: .trailing, before: left, after: right)
        wait("trailing detail did not finish") { !ranges.busy }
        check(ranges.report?.ranges == .init(before: .init(start: 99, end: total), after: .init(start: 99, end: total))
            && ranges.canReturnToComparison, "trailing span lost its absolute scope")
        right.close()
        ranges.validate(before: left.page?.identity, after: right.page?.identity)
        check(ranges.report == nil && !ranges.canReturnToComparison, "closed pair retained an actionable parent report")
        ranges.close(); left.close()
    }

    private static func testSelectedPassageAdmission() {
        let driver = Driver(), before = opened(driver, path: "before"), after = opened(driver, path: "after")
        let intervals: [AtlasReaderComparisonRanges] = [
            .init(before: .init(start: 10, end: 10), after: .init(start: 9, end: 9)),
            .init(before: .init(start: 4, end: 4), after: .init(start: 1, end: 6)),
            .init(before: .init(start: 1, end: 8), after: .init(start: 3, end: 3)),
        ]
        for ranges in intervals {
            let report = compared(before, after, limits: .init(editDistance: 0, work: 0), ranges: ranges)
            check(report.ranges == ranges && report.quality == "exact",
                  "empty side incorrectly required refinement work or lost its point")
            if ranges.before.length == 0 && ranges.after.length == 0 {
                check(report.spans.isEmpty && report.relation == "identical"
                    && report.summary.contains("selected passages"), "empty ranges claimed whole-source equality")
            } else {
                guard let span = report.changes.first else { fatalError("one-sided change disappeared") }
                check(span.before == ranges.before && span.after == ranges.after,
                      "insertion/deletion anchors shifted to source zero")
                let model = AtlasReaderComparisonModel()
                model.comparePassages(.init(before: before.page!.identity, after: after.page!.identity, ranges: ranges),
                    before: before, after: after)
                wait("point passage model did not finish") { !model.busy }
                guard let accepted = model.report?.changes.first else { fatalError("point change model missing") }
                model.open(spanID: accepted.id, before: before, after: after)
                wait("point pair did not navigate") { !model.busy }
                check(before.currentComparisonSelection?.range == ranges.before
                    && after.currentComparisonSelection?.range == ranges.after,
                      "pair navigation lost insertion/deletion point semantics")
                model.close()
            }
        }
        let ranges = AtlasReaderComparisonRanges(
            before: .init(start: 1, end: 7), after: .init(start: 2, end: 8))
        let beforeNavigation = before.navigation, afterNavigation = after.navigation
        for kind in ["range-command", "range-scope", "range-missing", "range-start", "range-end",
                     "range-swap", "range-relative", "range-outside", "range-source",
                     "owner", "generation", "analysisdomain", "swap", "digest", "path",
                     "work", "limits", "reopened", "count"] {
            driver.corrupt(kind); refused(before, after, ranges: ranges)
            check(before.navigation == beforeNavigation && after.navigation == afterNavigation,
                  "malformed \(kind) changed an accepted reader")
        }
        driver.corrupt("whole-injected-range"); refused(before, after)
        let calls = driver.log
        for invalid in [
            AtlasReaderComparisonRanges(before: .init(start: 3, end: 2), after: ranges.after),
            .init(before: .init(start: UInt64.max, end: UInt64.max), after: ranges.after),
            .init(before: ranges.before, after: .init(start: 0, end: AtlasReaderComparisonRanges.maximumBytes + 1)),
        ] { refused(before, after, ranges: invalid) }
        check(driver.log == calls, "invalid input bounds reached foreign comparison")
        let legacy = opened(driver, path: "after", rangesSupported: false)
        check(legacy.canCompare && !legacy.canCompareRanges, "legacy whole-file transport acquired range authority")
        let foreign = opened(driver, path: "after", domain: UUID())
        let supportedCalls = driver.log
        refused(before, legacy, ranges: ranges); refused(before, foreign, ranges: ranges)
        check(driver.log == supportedCalls, "missing range capability or foreign domain reached comparison")
        before.close(); after.close(); legacy.close(); foreign.close()
    }

    private static func testSelectedPassageLifetime() {
        for action in ["cancel", "replace-after", "close-before"] {
            let driver = Driver()
            var oldLease: Lease? = Lease(), newLease: Lease? = Lease()
            weak var weakOld = oldLease
            weak var weakNew = newLease
            let before = opened(driver, path: "before", lease: oldLease)
            let after = opened(driver, path: "after", lease: newLease)
            oldLease = nil; newLease = nil
            let ranges = AtlasReaderComparisonRanges(
                before: .init(start: 1, end: 7), after: .init(start: 2, end: 8))
            let originalAfter = after.page!.identity
            driver.blockCompare()
            var failed = false
            let task = Task {
                do { _ = try await before.compare(with: after, ranges: ranges); fatalError("obsolete range result published") }
                catch { failed = true }
            }
            wait("range comparison did not enter worker") { driver.entered.wait(timeout: .now()) == .success }
            if action == "cancel" { task.cancel() }
            else if action == "close-before" { before.close() }
            else {
                after.open(root: "/project", path: "after", accessLease: nil)
                wait("range source replacement did not finish") { !after.busy }
                check(after.page?.identity.matches(originalAfter) == false, "replacement reused range source identity")
            }
            check(weakOld != nil && weakNew != nil && !failed, "range call released source lifetime before drain")
            driver.gate.signal()
            wait("revoked range comparison did not drain") { failed }
            if action == "cancel" {
                check(before.page != nil && after.page != nil
                    && driver.log.contains("cancel:1") && driver.log.contains("cancel:2"),
                      "range cancellation did not keep captures and cancel both handles")
            } else if action == "close-before" { check(before.page == nil, "range response revived closed source") }
            else { check(after.page?.identity.matches(originalAfter) == false, "range response replaced the new source") }
            before.close(); after.close()
            wait("range comparison retained a drained source grant") { weakOld == nil && weakNew == nil }
        }
    }

    private static func readyComparison(_ before: AtlasPagedReaderModel,
                                        _ after: AtlasPagedReaderModel) -> AtlasReaderComparisonModel {
        let model = AtlasReaderComparisonModel()
        model.compare(before: before, after: after)
        wait("comparison presentation did not finish") { !model.busy }
        check(model.report != nil, "comparison presentation lost its report")
        return model
    }

    private static func currentPrepared(_ source: AtlasPagedReaderModel,
                                        scope: AtlasReaderCurrentComparisonScope = .wholeFile) -> AtlasReaderCurrentComparisonModel {
        let model = AtlasReaderCurrentComparisonModel()
        model.prepare(from: source, scope: scope)
        wait("current-file comparison did not finish") { !model.busy }
        check(model.pair != nil, "current-file comparison lost its retained pair: " + model.notice)
        return model
    }

    private static func retired(_ driver: Driver) {
        wait("current-file comparison leaked a reader handle") {
            driver.log.filter { $0.hasPrefix("create:") }.count == driver.log.filter { $0.hasPrefix("close:") }.count
        }
    }

    private static func testCurrentPageComparison() {
        let offset = AtlasReaderLimits.comparisonBytes + 64
        var bytes = Array(repeating: UInt8(120), count: Int(offset + 2 * AtlasReaderLimits.pageBytes))
        let driver = Driver(bytes: bytes), source = opened(driver, path: "before")
        check(!source.canCompareCurrentFile && source.canCompareCurrentPage,
              "large source has no bounded current-page action")
        source.offsetInput = String(offset); source.goToByte()
        wait("large original page did not open") { !source.busy }
        source.offsetInput = String(offset + 100); source.goToByte()
        wait("large original next location did not open") { !source.busy }
        source.back(); wait("large original Back did not finish") { !source.busy }
        source.fileQuery = "retained query"
        check(source.selectOriginalBytes(start: offset + 4, end: offset + 12), "original byte selection failed")
        let original = source.page!, navigation = source.navigation, selection = source.currentByteSelection
        let nativeSelection = source.nativeSelectionRange, notice = source.notice
        check(source.canGoBack && source.canGoForward, "current-page fixture lost history directions")
        bytes[Int(offset + 8)] = 121
        driver.setLive(bytes)
        let preparation = currentPrepared(source, scope: .currentPage), pair = preparation.pair!, input = pair.input!
        check(preparation.scope == .currentPage && input.before.matches(pair.before.page!.identity)
            && input.after.matches(pair.after.page!.identity)
            && input.before.owner != original.identity.owner && input.before.owner != input.after.owner,
              "page comparison did not freeze independently owned capture identities")
        check(input.ranges.before == .init(start: original.start, end: original.end)
            && input.ranges.after == input.ranges.before && pair.after.page!.start == offset,
              "current passage silently substituted a first page or expanded the old interval")
        check(!pair.before.canCompare && !pair.after.canCompare
            && !pair.before.canRefresh && !pair.after.canRefresh
            && !pair.before.canCompareCurrentPage && !pair.after.canCompareCurrentPage,
              "bounded comparison claimed whole-source coverage or retained live authority")
        check(driver.log.contains("capture-limit:\(input.after.owner):\(AtlasReaderLimits.captureBytes)"),
              "large current page reused the whole-file 4 MiB capture limit")
        let comparison = AtlasReaderComparisonModel()
        driver.limitCompare()
        comparison.comparePassages(input, before: pair.before, after: pair.after)
        wait("current-page bounded comparison did not finish") { !comparison.busy }
        check(comparison.report?.quality == "work-limit" && comparison.report?.ranges == input.ranges,
              "current-page comparison lost explicit bounds or incomplete coverage")
        pair.before.offsetInput = "0"; pair.before.goToByte()
        pair.after.offsetInput = "0"; pair.after.goToByte()
        wait("comparison readers did not navigate independently") { !pair.before.busy && !pair.after.busy }
        comparison.compare(before: pair.before, after: pair.after, refine: true)
        wait("current-page refinement did not finish") { !comparison.busy }
        check(comparison.report?.quality == "exact" && comparison.report?.relation == "different"
            && comparison.report?.ranges == input.ranges,
              "refinement replaced frozen passages with newly visible pages")
        check(source.page!.identity.matches(original.identity) && source.page!.originalHex == original.originalHex
            && source.navigation == navigation && source.currentByteSelection?.id == selection?.id
            && source.nativeSelectionRange == nativeSelection && source.fileQuery == "retained query"
            && source.notice == notice && source.canGoBack && source.canGoForward,
              "current-page comparison altered the original source, selection, Find or history")
        check(driver.log.filter { $0.hasPrefix("open:") }.count == 2,
              "current-page comparison or refinement reread a captured path")
        comparison.close(); preparation.close(); source.close(); retired(driver)
    }

    private static func testCurrentPageBounds() {
        for count in [0, 2, 12] {
            let driver = Driver(bytes: Array("0123456789abcdef".utf8)), source = opened(driver, path: "before")
            source.offsetInput = "10"; source.goToByte()
            wait("truncation source page did not open") { !source.busy }
            driver.setLive(Array(repeating: 121, count: count))
            let preparation = currentPrepared(source, scope: .currentPage), pair = preparation.pair!, input = pair.input!
            check(input.ranges.before == .init(start: 10, end: 16)
                && input.ranges.after == .init(start: UInt64(min(10, count)), end: UInt64(count)),
                  "shorter current file did not clip to its admitted end")
            if count <= 10 {
                check(pair.after.page!.text.isEmpty && pair.after.notice.contains("passage is empty"),
                      "truncation substituted unrelated beginning text for an empty passage")
            }
            let report = compared(pair.before, pair.after, ranges: input.ranges)
            check(report.ranges == input.ranges && report.relation == "different",
                  "truncated or empty current passage did not produce a bounded difference")
            preparation.close(); source.close(); retired(driver)
        }
        do {
            let driver = Driver(bytes: []), source = opened(driver, path: "before")
            driver.setLive(Array("newly written".utf8))
            let preparation = currentPrepared(source, scope: .currentPage), pair = preparation.pair!, input = pair.input!
            check(input.ranges.before == .init(start: 0, end: 0)
                && input.ranges.after == .init(start: 0, end: 13),
                  "empty old capture did not compare a bounded newly written page")
            check(compared(pair.before, pair.after, ranges: input.ranges).relation == "different",
                  "empty-before passage lost its inserted bytes")
            preparation.close(); source.close(); retired(driver)
        }
        for encoding in ["utf8", "utf16le", "utf16be"] {
            let driver = Driver(bytes: Array("0123456789".utf8)), source = opened(driver, path: "before")
            let offset: UInt64 = encoding == "utf8" ? 2 : 3
            source.offsetInput = String(offset); source.goToByte()
            wait("encoding-boundary original page did not open") { !source.busy }
            let expectedStart: UInt64
            if encoding == "utf8" {
                expectedStart = 1
                driver.setLive(Array("aé😀z\r\n".utf8), windows: [
                    2: .init(start: 1, end: 10, text: "é😀z\r\n")])
            } else {
                expectedStart = 2
                let little = encoding == "utf16le"
                let bom: [UInt8] = little ? [255, 254] : [254, 255]
                let raw = bom + Array("a😀b\r\n".data(using: little ? .utf16LittleEndian : .utf16BigEndian)!)
                driver.setLive(raw, encoding: encoding, windows: [
                    0: .init(start: 0, end: 14, text: "a😀b\r\n"),
                    3: .init(start: 2, end: 10, text: "a😀b")])
            }
            let preparation = currentPrepared(source, scope: .currentPage), pair = preparation.pair!, input = pair.input!
            check(input.ranges.before == .init(start: offset, end: 10)
                && input.ranges.after == .init(start: expectedStart, end: 10)
                && input.after.encoding == encoding && pair.after.page!.boundariesAdjusted,
                  "current-page comparison invented UTF-8 or UTF-16 byte boundaries")
            check(compared(pair.before, pair.after, ranges: input.ranges).ranges == input.ranges,
                  "decoded current passage lost its original byte coordinates")
            preparation.close(); source.close(); retired(driver)
        }
    }

    private static func testCurrentPageFailureAndCancellation() {
        for fault in ["capture-limit", "page", "cancel", "navigate"] {
            let driver = Driver(), source = opened(driver, path: "before")
            source.offsetInput = "2"; source.goToByte()
            wait("current-page failure source did not navigate") { !source.busy }
            source.fileQuery = "preserved query"
            check(source.selectOriginalBytes(start: 3, end: 5), "failure fixture selection failed")
            let original = source.page!, navigation = source.navigation, selected = source.currentByteSelection
            let preparation = AtlasReaderCurrentComparisonModel()
            if fault == "capture-limit" { driver.forgeOpenLength(AtlasReaderLimits.captureBytes + 1) }
            else if fault == "page" { driver.failWindow(3) }
            else { driver.blockWindow(3, offset: 2) }
            preparation.prepare(from: source, scope: .currentPage)
            if fault == "cancel" || fault == "navigate" {
                wait("current passage read did not enter") { driver.entered.wait(timeout: .now()) == .success }
                if fault == "cancel" {
                    preparation.cancel(); preparation.close()
                    let creates = driver.log.filter { $0.hasPrefix("create:") }.count
                    preparation.prepare(from: source, scope: .wholeFile)
                    check(preparation.busy && preparation.canceling && preparation.scope == .currentPage
                        && driver.log.filter { $0.hasPrefix("create:") }.count == creates,
                          "canceled page request released its slot or changed scope before native drain")
                } else {
                    source.offsetInput = "4"; source.goToByte()
                    wait("original reader could not navigate during current capture") { !source.busy }
                }
                driver.gate.signal()
            }
            wait("failed or canceled current-page preparation did not drain") { !preparation.busy }
            check(preparation.pair == nil && source.page!.identity.matches(original.identity)
                && source.fileQuery == "preserved query" && source.canCompareCurrentPage,
                  "failed current passage published a pair or discarded its original source")
            if fault != "navigate" {
                check(source.page!.originalHex == original.originalHex && source.navigation == navigation
                    && source.currentByteSelection?.id == selected?.id,
                      "failed current passage changed original selection or history")
            } else { check(source.page!.start == 4, "late current passage replaced newer navigation") }
            preparation.prepare(from: source, scope: .currentPage)
            wait("current-page retry did not finish") { !preparation.busy }
            check(preparation.pair?.input != nil, "current-page failure poisoned a later explicit retry")
            preparation.close(); source.close(); retired(driver)
        }
        let driver = Driver(), source = opened(driver, path: "before", rangesSupported: false)
        check(source.canCompareCurrentFile && !source.canCompareCurrentPage,
              "missing range transport admitted current-page comparison")
        let calls = driver.log, preparation = AtlasReaderCurrentComparisonModel()
        preparation.prepare(from: source, scope: .currentPage)
        check(!preparation.busy && preparation.pair == nil && driver.log == calls,
              "unsupported current-page action opened another capture")
        source.close(); retired(driver)
    }

    private static func testCurrentFileComparison() {
        for changed in [false, true] {
            let driver = Driver()
            var lease: Lease? = Lease()
            weak var retainedLease = lease
            let source = opened(driver, path: "before", lease: lease)
            lease = nil
            source.fileQuery = "retained query"
            source.offsetInput = "2"; source.goToByte()
            wait("original reader did not navigate") { !source.busy }
            source.offsetInput = "4"; source.goToByte()
            wait("original reader second location did not open") { !source.busy }
            source.back()
            wait("original reader Back did not finish") { !source.busy }
            check(source.canGoBack && source.canGoForward, "test did not retain both history directions")
            if changed {
                check(source.goToComparedRange(.init(start: 1, end: 3), identity: source.page!.identity),
                      "original source selection was refused")
                wait("original source selection did not finish") { !source.busy }
            }
            let original = source.page!, navigation = source.navigation, selected = source.currentComparisonSelection?.id
            let nativeSelection = source.nativeSelectionRange, query = source.fileQuery, notice = source.notice
            let back = source.canGoBack, forward = source.canGoForward
            if changed { driver.setLive(Array("new after".utf8)) }
            let preparation = currentPrepared(source), pair = preparation.pair!
            check(pair.before.page!.identity.owner != original.identity.owner
                && pair.after.page!.identity.owner != original.identity.owner
                && pair.before.page!.identity.owner != pair.after.page!.identity.owner,
                  "comparison reused the original reader or one side's ownership")
            check(pair.before.page!.originalHex == original.originalHex && pair.before.page!.start == original.start
                && pair.after.page!.text == (changed ? "new after" : "old before"),
                  "current observation overwrote retained bytes or failed to read the authorized file")
            check(driver.log.filter { $0.hasPrefix("open:") }.count == 2
                && driver.log.contains("open:\(pair.after.page!.identity.owner):/project/before")
                && driver.log.contains("capture-limit:\(pair.after.page!.identity.owner):\(AtlasReaderLimits.comparisonBytes)"),
                  "comparison reopened the old capture, invented a path, or exceeded its capture budget")
            check(!pair.before.canRefresh && !pair.after.canRefresh
                && !pair.before.canCompareCurrentFile && !pair.after.canCompareCurrentFile,
                  "retained comparison sides acquired another live-file action")
            let comparison = readyComparison(pair.before, pair.after)
            check(comparison.report?.relation == (changed ? "different" : "identical"),
                  "unchanged and changed current files were not distinguished")
            if changed {
                comparison.moveChange(backwards: false, before: pair.before, after: pair.after)
                wait("current comparison's first change did not open") { !comparison.busy }
                check(pair.before.currentComparisonSelection != nil && pair.after.currentComparisonSelection != nil,
                      "current comparison did not reuse paired exact-range navigation")
            }
            check(source.page!.identity.matches(original.identity) && source.page!.originalHex == original.originalHex
                && source.navigation == navigation && source.currentComparisonSelection?.id == selected
                && source.nativeSelectionRange == nativeSelection && source.fileQuery == query && source.notice == notice
                && source.canGoBack == back && source.canGoForward == forward,
                  "comparison changed the original capture, selection, query, notice or reader history")
            let opens = driver.log.filter { $0.hasPrefix("open:") }.count
            source.close()
            check(retainedLease != nil, "closing the original source withdrew the comparison's grant lifetime")
            driver.setLive(Array("later disk edit".utf8))
            pair.before.offsetInput = "0"; pair.before.goToByte()
            pair.after.offsetInput = "0"; pair.after.goToByte()
            wait("independent comparison readers stopped after original close") { !pair.before.busy && !pair.after.busy }
            check(pair.before.page?.text == "old before" && pair.after.page?.text == (changed ? "new after" : "old before")
                && driver.log.filter { $0.hasPrefix("open:") }.count == opens,
                  "comparison sides reread disk or lost their capture when the parent closed")
            comparison.close(); preparation.close()
            retired(driver)
            wait("comparison retained the closed native grant") { retainedLease == nil }
        }
    }

    private static func testCurrentFileRefusals() {
        for fault in ["open", "page", "limit", "forged-limit"] {
            let driver = Driver(), source = opened(driver, path: "before")
            let original = source.page!, navigation = source.navigation
            switch fault {
            case "open": driver.failOpen()
            case "page": driver.failWindow(3)
            case "limit": driver.setLive(Array(repeating: 120, count: Int(AtlasReaderLimits.comparisonBytes + 1)))
            default: driver.forgeOpenLength(AtlasReaderLimits.comparisonBytes + 1)
            }
            let model = AtlasReaderCurrentComparisonModel()
            model.prepare(from: source)
            wait("failed current-file capture did not drain") { !model.busy }
            check(model.pair == nil && model.notice.contains("original reader is unchanged")
                && source.page!.identity.matches(original.identity) && source.page!.originalHex == original.originalHex
                && source.navigation == navigation && source.canCompareCurrentFile,
                  "failed current-file capture replaced or disabled the original source")
            check(!driver.log.contains("cancel:1") && !driver.log.contains("close:1"),
                  "current-file failure canceled the original native owner")
            if fault == "limit" || fault == "forged-limit" {
                check(!driver.log.contains(where: { $0.hasPrefix("window:3:") }),
                      "over-limit current capture reached page presentation")
            }
            driver.setLive(Array("new after".utf8))
            model.prepare(from: source)
            wait("explicit retry did not finish") { !model.busy }
            check(model.pair?.after.page?.text == "new after", "failed preparation poisoned a later permitted retry")
            model.close(); source.close(); retired(driver)
        }
        do {
            let driver = Driver()
            let source = AtlasPagedReaderModel(transport: driver.transport(supportsFork: false))
            source.open(root: "/project", path: "before", accessLease: nil)
            wait("legacy current source did not open") { !source.busy }
            check(source.canCompare && !source.canCompareCurrentFile, "missing fork authority admitted current comparison")
            let calls = driver.log, model = AtlasReaderCurrentComparisonModel()
            model.prepare(from: source)
            check(!model.busy && model.pair == nil && driver.log == calls, "refused current comparison allocated a child")
            source.close(); retired(driver)
        }
        do {
            let driver = Driver(), source = opened(driver, path: "before")
            let retained = AtlasPagedReaderModel(transport: driver.transport())
            let transport = driver.transport(), owner = source.page!.identity.owner, path = source.page!.identity.pathBytes
            var ready = false
            Task {
                do {
                    try await retained.openRetained(offset: 0, registryDomain: driver.domain) { destination in
                        try AtlasReaderInfo.decode(transport.fork!(owner, destination), handle: destination, pathBytes: path)
                    }
                    ready = true
                } catch { fatalError("retained-only test capture failed: \(error)") }
            }
            wait("retained-only reader did not open") { ready }
            check(retained.canCompare && !retained.canCompareCurrentFile, "retained path label became a live grant")
            let calls = driver.log, model = AtlasReaderCurrentComparisonModel()
            model.prepare(from: retained)
            check(!model.busy && model.pair == nil && driver.log == calls, "retained-only current comparison reopened a path")
            retained.close(); source.close(); retired(driver)
        }
    }

    private static func testCurrentFileCancellation() {
        for stage in ["fork", "open"] {
            let driver = Driver(), source = opened(driver, path: "before")
            let original = source.page!, navigation = source.navigation
            if stage == "fork" { driver.blockFork() } else { driver.blockOpen() }
            let model = AtlasReaderCurrentComparisonModel()
            model.prepare(from: source)
            wait("current comparison did not enter \(stage)") { driver.entered.wait(timeout: .now()) == .success }
            model.cancel(); model.close()
            let creates = driver.log.filter { $0.hasPrefix("create:") }.count
            for _ in 0..<8 { model.prepare(from: source); model.cancel() }
            check(model.busy && model.canceling && model.pair == nil
                && driver.log.filter { $0.hasPrefix("create:") }.count == creates,
                  "cancel/retry released an occupied preparation slot before native drain")
            check(source.page!.identity.matches(original.identity) && source.navigation == navigation,
                  "canceling current comparison altered the source while its worker drained")
            driver.gate.signal()
            wait("canceled current comparison did not drain") { !model.busy }
            check(model.pair == nil && !model.canceling && source.page!.originalHex == original.originalHex
                && source.navigation == navigation && source.canCompareCurrentFile,
                  "late canceled preparation published a pair or lost source authority")
            if stage == "fork" {
                check(driver.log.filter { $0.hasPrefix("open:") }.count == 1,
                      "canceled fork proceeded to current-file I/O")
            }
            source.close(); retired(driver)
        }
        for action in ["close", "replace-root"] {
            let driver = Driver()
            var lease: Lease? = Lease()
            weak var originalLease = lease
            let source = opened(driver, path: "before", lease: lease)
            lease = nil
            let model = AtlasReaderCurrentComparisonModel()
            driver.blockOpen(); model.prepare(from: source)
            wait("current-file read did not enter before root change") { driver.entered.wait(timeout: .now()) == .success }
            if action == "close" { source.close() }
            else {
                source.open(root: "/replacement", path: "other", accessLease: nil)
                wait("replacement root source did not open") { !source.busy }
            }
            check(originalLease != nil, "root change released a grant during current-file read")
            let replacement = source.page?.identity
            driver.gate.signal()
            wait("obsolete current-file capture did not drain") { !model.busy }
            check(model.pair == nil && source.page?.identity.owner == replacement?.owner,
                  "old root's current-file operation published into a replacement reader")
            if action == "close" { check(source.page == nil, "obsolete comparison revived a closed reader") }
            else { check(source.page?.identity.pathBytes == Array("/replacement/other".utf8), "comparison changed the new root") }
            model.close(); source.close(); retired(driver)
            wait("obsolete current comparison leaked the prior root grant") { originalLease == nil }
        }
        do {
            let driver = Driver(), source = opened(driver, path: "before")
            driver.setLive(Array("new after".utf8))
            let preparation = currentPrepared(source), pair = preparation.pair!
            let original = source.page!, navigation = source.navigation
            let comparison = AtlasReaderComparisonModel()
            driver.blockCompare()
            comparison.compare(before: pair.before, after: pair.after)
            wait("current pair comparison did not enter") { driver.entered.wait(timeout: .now()) == .success }
            comparison.cancel(); preparation.close()
            driver.gate.signal()
            wait("canceled current pair comparison did not drain") {
                driver.log.filter { $0.hasPrefix("close:") }.count == 2
            }
            check(comparison.report == nil && source.page!.identity.matches(original.identity)
                && source.navigation == navigation && source.page!.originalHex == original.originalHex,
                  "canceled comparison replaced the original reader or published a late report")
            source.close(); retired(driver)
        }
    }

    private static func testPairedNavigation() {
        let driver = Driver()
        let before = opened(driver, path: "before"), after = opened(driver, path: "after")
        let model = readyComparison(before, after)
        let opens = driver.log.filter { $0.hasPrefix("open:") }.count
        model.moveChange(backwards: false, before: before, after: after)
        wait("first paired change did not open") { !model.busy }
        check(model.selectedSpanID == 0 && model.changePosition == "Change 1 of 4",
              "first change lost its accepted ordinal")
        check(before.nativeSelectionRange == NSRange(location: 0, length: 3)
            && after.nativeSelectionRange == NSRange(location: 0, length: 3),
              "paired change did not select both exact ranges")
        check(!model.canMoveChange(backwards: true) && model.canMoveChange(backwards: false),
              "changed-range navigation wrapped or skipped its first boundary")
        let oldSelection = before.currentComparisonSelection!.id
        model.moveChange(backwards: false, before: before, after: after)
        wait("next paired change did not open") { !model.busy }
        check(model.selectedSpanID == 2 && before.nativeSelectionRange == NSRange(location: 4, length: 2)
            && after.nativeSelectionRange == NSRange(location: 4, length: 1),
              "Next did not skip equal bytes or preserve different range lengths")
        check(before.comparisonCopy(.shownHex, selectionID: oldSelection) == nil,
              "an old compared-range copy action remained authorized")
        model.open(spanID: 3, before: before, after: after)
        wait("equal range did not open") { !model.busy }
        check(model.changePosition == "Equal range selected", "equal range claimed a change ordinal")
        model.moveChange(backwards: true, before: before, after: after)
        wait("previous change from equal range did not open") { !model.busy }
        check(model.selectedSpanID == 2, "Previous from an equal range chose the wrong change")
        model.open(spanID: 6, before: before, after: after)
        wait("deletion point did not open") { !model.busy }
        check(before.currentComparisonSelection?.range == .init(start: 9, end: 10)
            && after.currentComparisonSelection?.range == .init(start: 9, end: 9)
            && after.nativeSelectionRange == NSRange(location: 9, length: 0),
              "deletion point was widened into nonexistent after bytes")
        check(after.currentComparisonSelection?.shownHex == ""
            && !model.canMoveChange(backwards: false) && model.changePosition == "Change 4 of 4",
              "point copy or last change boundary was misrepresented")
        check(driver.log.filter { $0.hasPrefix("open:") }.count == opens,
              "changed-range navigation reopened a live source")
        let navigation = before.navigation
        check(!before.goToComparedRange(.init(start: 8, end: 7), identity: before.page!.identity)
            && !before.goToComparedRange(.init(start: 0, end: 11), identity: before.page!.identity)
            && before.navigation == navigation, "invalid compared bounds changed the reader")
        let previous = before.currentComparisonSelection!.id
        before.updateTextSelection(source: before.source!, navigation: before.navigation, range: nil)
        check(before.currentComparisonSelection == nil
            && before.comparisonCopy(.location, selectionID: previous) == nil,
              "a changed native selection kept an older compared-range action")
        model.close(); before.close(); after.close()
    }

    private static func testLargeRange() {
        let count = Int(AtlasReaderLimits.pageBytes * 3 + 37)
        let driver = Driver(bytes: Array(repeating: 120, count: count))
        let before = opened(driver, path: "before"), after = opened(driver, path: "after")
        driver.limitCompare()
        let model = readyComparison(before, after)
        model.moveChange(backwards: false, before: before, after: after)
        wait("large unresolved range did not open") { !model.busy }
        let selected = before.currentComparisonSelection!
        check(selected.range == .init(start: 0, end: UInt64(count)) && !selected.showsWholeRange,
              "large comparison collapsed its full target to the viewport")
        check(selected.shownRange == .init(start: 0, end: AtlasReaderLimits.pageBytes)
            && selected.shownHex?.utf8.count == Int(AtlasReaderLimits.pageBytes * 2)
            && selected.summary.contains("only"),
              "clipped comparison copied context or claimed complete coverage")
        check(before.nativeSelectionRange == NSRange(location: 0, length: Int(AtlasReaderLimits.pageBytes)),
              "large comparison did not select its bounded visible intersection")
        check(before.comparisonCopy(.location, selectionID: selected.id)?.contains("0..<\(count)") == true,
              "copied location lost the complete compared range")
        check(before.goToComparedRange(selected.range, identity: selected.identity, atEnd: true),
              "large range end was unavailable")
        wait("large range end did not open") { !before.busy }
        check(before.currentComparisonSelection?.range == selected.range
            && before.currentComparisonSelection?.shownRange?.end == UInt64(count)
            && before.page!.start > 0 && before.canGoBack,
              "range end navigation truncated its target or lost source history")
        before.back()
        wait("Back after range end did not finish") { !before.busy }
        check(before.page?.start == 0 && before.currentComparisonSelection == nil,
              "plain source history resurrected a comparison selection")
        model.close(); before.close(); after.close()
    }

    private static func testAtomicNavigation() {
        for action in ["fail-after", "cancel", "navigate-before", "replace-after"] {
            let driver = Driver()
            let before = opened(driver, path: "before"), after = opened(driver, path: "after")
            let model = readyComparison(before, after)
            model.open(spanID: 0, before: before, after: after)
            wait("initial paired selection did not open") { !model.busy }
            let oldBefore = before.navigation, oldAfter = after.navigation
            let oldSelection = before.currentComparisonSelection!.id
            if action == "fail-after" { driver.failWindow(after.page!.identity.owner) }
            else { driver.blockWindow(after.page!.identity.owner) }
            model.open(spanID: 6, before: before, after: after)
            if action == "fail-after" {
                wait("failed paired navigation did not finish") { !model.busy }
                check(before.navigation == oldBefore && after.navigation == oldAfter
                    && before.currentComparisonSelection?.id == oldSelection && model.selectedSpanID == 0,
                      "second-side failure published a partial pair or changed its ordinal")
            } else {
                wait("paired navigation did not block on its second side") { driver.entered.wait(timeout: .now()) == .success }
                check(before.navigation == oldBefore && after.navigation == oldAfter,
                      "first side published before the second side was ready")
                switch action {
                case "cancel":
                    model.cancel()
                    check(!before.busy && !after.busy && before.navigation == oldBefore
                        && after.navigation == oldAfter && model.selectedSpanID == 0,
                          "canceled pair changed accepted source state")
                    // A new request queues behind the draining old window.
                    // Its completion also proves late cancellation cannot
                    // revoke a newer pair's reservations.
                    model.moveChange(backwards: false, before: before, after: after)
                    driver.gate.signal()
                    wait("pair did not recover after cancellation") { !model.busy }
                    check(model.selectedSpanID == 2
                        && before.currentComparisonSelection?.range == .init(start: 4, end: 6),
                          "late canceled navigation displaced the new change")
                case "navigate-before":
                    before.offsetInput = "2"; before.goToByte()
                    wait("independent navigation did not finish") { !before.busy }
                    let independent = before.navigation
                    driver.gate.signal()
                    wait("obsolete paired navigation did not finish") { !model.busy }
                    check(before.navigation == independent && before.page?.start == 2
                        && after.navigation == oldAfter && model.selectedSpanID == 0,
                          "obsolete pair replaced independent navigation or published its other side")
                default:
                    after.open(root: "/project", path: "after", accessLease: nil)
                    model.validate(before: before.page?.identity, after: after.page?.identity)
                    driver.gate.signal()
                    wait("replacement source did not finish") { !after.busy }
                    check(model.report == nil && before.navigation == oldBefore
                        && after.currentComparisonSelection == nil,
                          "old comparison revived a selection after source replacement")
                }
            }
            model.close(); before.close(); after.close()
        }
    }

    private static func testRangePresentation() {
        func selection(_ text: String, bytes: [UInt8], encoding: String = "utf8", start: UInt64 = 0,
                       target: AtlasReaderComparisonReport.Range, replacements: Bool = false) -> AtlasReaderComparisonSelection {
            let identity = AtlasReaderIdentity(owner: 1, file: 1, revision: 1,
                capturedBytes: start + UInt64(bytes.count), pathBytes: Array("/source".utf8),
                encoding: encoding, displayPath: "/source")
            let page = AtlasReaderPage(identity: identity, start: start, end: identity.capturedBytes,
                text: text, originalHex: hex(bytes), firstPhysicalLine: nil, rangeLimited: false,
                boundariesAdjusted: false, hasReplacements: replacements, highlight: nil,
                selection: nil, symbolSelection: nil)
            return try! AtlasReaderComparisonSelection.make(range: target, identity: identity, page: page)
        }
        let text = "a😀e\u{301}\r\nz"
        let bytes = Array(text.utf8)
        let emoji = selection(text, bytes: bytes, target: .init(start: 1, end: 5))
        check(emoji.nativeRange == NSRange(location: 1, length: 2)
            && emoji.shownText == "😀" && emoji.shownHex == hex("😀".utf8),
              "exact multibyte comparison lost native or original-byte selection")
        for range in [AtlasReaderComparisonReport.Range(start: 2, end: 4),
                      .init(start: 5, end: 6), .init(start: 8, end: 9)] {
            let split = selection(text, bytes: bytes, target: range)
            check(split.nativeRange == nil && split.shownText == nil
                && split.shownHex == hex(bytes[Int(range.start)..<Int(range.end)]),
                  "scalar, composed character or CRLF split rounded a comparison target")
        }
        for encoding in ["utf16le", "utf16be"] {
            let raw = Array(text.data(using: encoding == "utf16le" ? .utf16LittleEndian : .utf16BigEndian)!)
            let exact = selection(text, bytes: raw, encoding: encoding, target: .init(start: 2, end: 6))
            check(exact.nativeRange == NSRange(location: 1, length: 2) && exact.shownText == "😀",
                  "UTF-16 comparison offsets were treated as decoded UTF-8")
            for range in [AtlasReaderComparisonReport.Range(start: 3, end: 6), .init(start: 2, end: 4)] {
                let split = selection(text, bytes: raw, encoding: encoding, target: range)
                check(split.nativeRange == nil && split.shownHex == hex(raw[Int(range.start)..<Int(range.end)]),
                      "odd UTF-16 byte offset or split surrogate was rounded or lost its original bytes")
            }
        }
        let malformed = selection("a�b", bytes: [97, 255, 98], target: .init(start: 1, end: 2), replacements: true)
        check(malformed.nativeRange == nil && malformed.shownHex == "ff",
              "replacement display acquired an unproved exact comparison highlight")
        let bom = selection("abc", bytes: Array("abc".utf8), start: 3, target: .init(start: 0, end: 3))
        check(bom.shownRange == nil && bom.shownHex == nil && !bom.showsWholeRange,
              "undisplayed BOM bytes were substituted with neighboring text")
        let partialBOM = selection("abc", bytes: Array("abc".utf8), start: 3, target: .init(start: 0, end: 5))
        check(partialBOM.shownRange == .init(start: 3, end: 5) && partialBOM.shownText == "ab"
            && partialBOM.shownHex == "6162" && !partialBOM.showsWholeRange,
              "a partially displayed range concealed its omitted BOM bytes")
        let mismatched = selection("xxx", bytes: Array("abc".utf8), target: .init(start: 0, end: 2))
        check(mismatched.nativeRange == nil && mismatched.shownHex == "6162",
              "unverified decoded text acquired exact original-byte selection authority")
        let insertion = selection("abc", bytes: Array("abc".utf8), target: .init(start: 0, end: 0))
        let eof = selection("abc", bytes: Array("abc".utf8), target: .init(start: 3, end: 3))
        check(insertion.nativeRange == NSRange(location: 0, length: 0)
            && eof.nativeRange == NSRange(location: 3, length: 0)
            && insertion.shownHex == "" && eof.showsWholeRange,
              "insertion/deletion point anchors became nonempty text selections")
    }
}
