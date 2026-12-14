// Portable production decoder/coordinator tests. Link the existing search
// models, cancellation primitive and AtlasProjectIO; no Apple UI or C bridge.
// swiftc -swift-version 6 -warnings-as-errors AtlasSearch.swift \
//   AtlasSearchCoordinator.swift AtlasProjectIO.swift AtlasReader.swift AtlasReaderSearch.swift AtlasReaderOutline.swift AtlasReaderReferences.swift \
//   AtlasReaderCoordinator.swift AtlasSource.swift AtlasPagedReaderModel.swift \
//   tests/AtlasReaderTests.swift -o /tmp/fcb-reader-tests
import Foundation
import Dispatch

private func hex(_ bytes: some Sequence<UInt8>) -> String {
    bytes.map { String(format: "%02x", $0) }.joined()
}
private func json(_ object: [String: Any]) -> String {
    String(data: try! JSONSerialization.data(withJSONObject: object, options: [.sortedKeys]), encoding: .utf8)!
}
private func header(owner: UInt64 = 2, path: String = "/project/file", length: UInt64 = 13,
                    encoding: String = "utf8", command: String = "info") -> [String: Any] {
    ["schema": "fcb.reader-session/1", "status": "ok", "command": command,
     "owner": String(owner), "file_id": "1", "source_revision": "1",
     "path": ["encoding": "unix-bytes", "hex": hex(path.utf8), "display": path],
     "captured_bytes": String(length), "additional_source_bytes_read": "0", "native_presented": false,
     "encoding": encoding, "capture_origin": "regular-file-observation-not-atomic"]
}
private func window(owner: UInt64 = 2, path: String = "/project/file", raw: [UInt8] = Array("zero\none\ntwo\n".utf8),
                    start: UInt64 = 0, end: UInt64? = nil, command: String = "window", first: UInt64? = nil,
                    encoding: String = "utf8", text: String? = nil) -> [String: Any] {
    let end = end ?? UInt64(raw.count)
    let bytes = raw[Int(start)..<Int(end)]
    var wire = header(owner: owner, path: path, length: UInt64(raw.count), encoding: encoding, command: command)
    wire["text_kind"] = "logical-captured-text-not-shaped"
    wire["requested_original_range"] = ["start": String(start), "end": String(end)]
    wire["visible_range"] = ["start": String(start), "end": String(end)]
    wire["range_limited"] = false
    wire["boundaries_adjusted"] = false
    wire["has_replacements"] = false
    wire["text"] = text ?? String(decoding: bytes, as: UTF8.self)
    wire["original_hex"] = hex(bytes)
    wire["first_physical_line"] = first.map { String($0) as Any } ?? NSNull()
    wire["next_offset"] = end < UInt64(raw.count) ? String(end) as Any : NSNull()
    wire["selection"] = NSNull()
    return wire
}
private func highlight(_ runs: [(Int, Int, String)] = [], state: String = "highlighted",
                       language: String = "rust") -> [String: Any] {
    ["state": state, "language": language, "coordinate_space": "window-utf16",
     "source_context": "complete-capture", "runs": runs.map {
         ["start": String($0.0), "length": String($0.1), "role": $0.2]
     }]
}

private final class Lease {}
private final class WeakLease {
    weak var value: Lease?
    init(_ value: Lease) { self.value = value }
}
private final class Driver: @unchecked Sendable {
    private let lock = NSLock()
    private var next: UInt64 = 2
    private var calls: [String] = []
    private var closeAttempts = 0
    private var closed = 0
    private var closeOnMain = false
    private var failedRetirements = 0
    private var blockNextWindow = false
    private var refuseNextWindow = false
    private var blockNextOpen = false
    private var blockCloseOwner: UInt64?
    private var closeFailures = 0
    let entered = DispatchSemaphore(value: 0)
    let gate = DispatchSemaphore(value: 0)

    func blockWindow() { lock.lock(); blockNextWindow = true; lock.unlock() }
    func refuseWindow() { lock.lock(); refuseNextWindow = true; lock.unlock() }
    private func takeWindowRefusal() -> Bool {
        lock.lock(); defer { lock.unlock() }
        let refused = refuseNextWindow
        refuseNextWindow = false
        return refused
    }
    func blockOpen() { lock.lock(); blockNextOpen = true; lock.unlock() }
    func blockClose(_ owner: UInt64) { lock.lock(); blockCloseOwner = owner; lock.unlock() }
    func refuseClose(_ count: Int) { lock.lock(); closeFailures = count; lock.unlock() }
    var snapshot: (calls: [String], closed: Int, attempts: Int, closeOnMain: Bool, failures: Int) {
        lock.lock(); defer { lock.unlock() }
        return (calls, closed, closeAttempts, closeOnMain, failedRetirements)
    }
    private func record(_ name: String) { lock.lock(); calls.append(name); lock.unlock() }
    private func pause(open: Bool) {
        lock.lock()
        let pause = open ? blockNextOpen : blockNextWindow
        if open { blockNextOpen = false } else { blockNextWindow = false }
        lock.unlock()
        if pause { entered.signal(); precondition(gate.wait(timeout: .now() + .seconds(5)) == .success) }
    }
    private func close(_ owner: UInt64) -> Bool {
        lock.lock()
        calls.append("close:\(owner)"); closeAttempts += 1
        closeOnMain = closeOnMain || Thread.isMainThread
        let pause = blockCloseOwner == owner
        if pause { blockCloseOwner = nil }
        let refused = closeFailures > 0
        if refused { closeFailures -= 1 }
        lock.unlock()
        if pause { entered.signal(); precondition(gate.wait(timeout: .now() + .seconds(5)) == .success) }
        if refused { return false }
        lock.lock(); closed += 1; lock.unlock()
        return true
    }
    var transport: AtlasReaderTransport {
        AtlasReaderTransport(create: { [self] in
            lock.lock(); defer { lock.unlock() }
            let value = next; next += 1; calls.append("create:\(value)"); return value
        }, open: { [self] owner, path, limit in
            precondition(!Thread.isMainThread)
            precondition(limit == AtlasReaderLimits.captureBytes)
            record("open:\(owner)"); pause(open: true)
            return json(header(owner: owner, path: path))
        }, window: { [self] owner, offset, bytes in
            precondition(!Thread.isMainThread)
            record("window:\(owner):\(offset)"); pause(open: false)
            if takeWindowRefusal() {
                return json(["schema": "fcb.reader-session/1", "owner": String(owner), "status": "error",
                             "error": ["code": "READER_SESSION_UNAVAILABLE"]])
            }
            var wire = window(owner: owner, start: offset, end: min(13, offset + bytes))
            let text = wire["text"] as! String
            wire["highlight"] = highlight(text.isEmpty ? [] : [(0, text.utf16.count, "comment")])
            return json(wire)
        }, lines: { [self] owner, first, _, _ in
            precondition(!Thread.isMainThread)
            record("lines:\(owner):\(first)")
            if first == 999 {
                return json(["schema": "fcb.reader-session/1", "owner": String(owner), "status": "error",
                             "error": ["code": "READER_SESSION_MISSING_LINE"]])
            }
            return json(window(owner: owner, start: 5, end: 9, command: "lines", first: first))
        }, cancel: { [self] owner in record("cancel:\(owner)"); return true },
        close: { [self] in close($0) },
        retirementFailed: { [self] in lock.lock(); failedRetirements += 1; lock.unlock() })
    }
}

@main struct AtlasReaderTests {
    @MainActor private static var assertions = 0
    @MainActor private static func check(_ condition: @autoclosure () -> Bool, _ message: String) {
        assertions += 1
        precondition(condition(), message)
    }
    @MainActor private static func rejects(_ message: String, _ body: () throws -> Void) {
        do { try body(); fatalError(message) } catch { assertions += 1 }
    }
    @MainActor private static func pump() {
        _ = RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.005))
    }
    @MainActor private static func wait(_ message: String, _ condition: () -> Bool) {
        let deadline = Date().addingTimeInterval(5)
        var satisfied = condition()
        while !satisfied, Date() < deadline { pump(); satisfied = condition() }
        check(satisfied, message)
    }
    @MainActor private static func sourceWheelPagingRequiresDeliberateEdges() {
        var paging = AtlasSourceWheelPaging()
        func wheel(_ dy: Double = -3, dx: Double = 0, top: Bool = false, bottom: Bool = true,
                   previous: Bool = true, next: Bool = true, began: Bool = false,
                   phased: Bool = true, inertial: Bool = false) -> AtlasSourcePageTurn? {
            paging.turn(deltaX: dx, deltaY: dy, atTop: top, atBottom: bottom,
                canPrevious: previous, canNext: next, beginsGesture: began,
                phased: phased, inertial: inertial)
        }
        check(wheel(bottom: false, began: true) == nil, "interior scroll requested another page")
        check(wheel() == .next, "outward input at the bottom did not continue")
        check(wheel(top: true) == nil, "short replacement page advanced again in the same gesture")
        check(wheel(inertial: true) == nil, "momentum advanced the capture")
        check(wheel(3, top: true, began: true) == .previous, "fresh upward edge gesture was refused")
        check(wheel(3, top: true) == nil, "one gesture crossed multiple previous pages")
        check(wheel(dx: 8, began: true) == nil, "horizontal scrolling paged the capture")
        check(wheel() == .next, "a horizontal event consumed the vertical boundary action")
        check(wheel(next: false, began: true) == nil, "EOF manufactured a page")
        check(wheel(.infinity, began: true) == nil && wheel(dx: .nan) == nil,
              "invalid wheel coordinates were accepted")
        check(wheel(phased: false) == .next && wheel(phased: false) == .next,
              "independent physical wheel notches were suppressed")
        check(wheel(phased: false, inertial: true) == nil, "unphased inertia advanced a page")
    }

    @MainActor private static func continuousSourcePagingPreservesAuthorityAndHistory() {
        let driver = Driver()
        let model = AtlasPagedReaderModel(transport: driver.transport)
        model.open(root: "/project", path: "file", accessLease: nil)
        wait("continuous reader open") { !model.busy && model.source != nil }
        check(!model.canContinuePrevious && !model.canContinueNext, "small complete source has continuation")
        model.lineInput = "2"; model.goToLine()
        wait("continuous reader line jump") { !model.busy && model.page?.start == 5 }
        guard let source = model.source else { preconditionFailure("missing accepted source") }
        let navigation = model.navigation
        check(model.selectOriginalBytes(start: 1, end: 12), "original range unavailable")
        let selection = model.currentByteSelection?.id
        check(!model.turnPage(.next, source: AtlasSource(path: source.path, text: source.text), navigation: navigation),
              "same-looking source gained continuation authority")
        check(!model.turnPage(.next, source: source, navigation: UUID()), "stale navigation paged source")
        driver.blockWindow()
        check(model.turnPage(.next, source: source, navigation: navigation), "accepted page would not continue")
        check(!model.turnPage(.previous, source: source, navigation: navigation), "edge gesture canceled active work")
        wait("continuous page entered worker") { driver.entered.wait(timeout: .now()) == .success }
        model.cancel()
        driver.gate.signal()
        check(model.source === source && model.navigation == navigation && model.pageArrival == nil
                && model.currentByteSelection?.id == selection && model.canGoBack,
              "canceled continuation changed accepted page, selection, arrival, or history")
        check(model.turnPage(.next, source: source, navigation: navigation), "canceled continuation could not retry")
        wait("continuous next page") { !model.busy && model.page?.start == 9 }
        check(model.source?.text == "two\n" && model.pageArrival == .next
                && model.currentByteSelection?.id == selection && !model.canContinueNext,
              "continuation lost exact source bytes, range, arrival, or EOF")
        check(!model.turnPage(.previous, source: source, navigation: navigation), "retired page callback remained live")
        guard let last = model.source else { preconditionFailure("missing last page") }
        check(!model.turnPage(.next, source: last, navigation: model.navigation), "EOF continuation was accepted")
        model.back()
        wait("continuous paging Back") { !model.busy && model.page?.start == 0 }
        check(model.page?.end == 13 && !model.canGoBack && model.canGoForward && model.pageArrival == nil,
              "continuous paging inserted chunks into Back history")
        model.forward()
        wait("continuous paging Forward") { !model.busy && model.page?.start == 9 }

        model.lineInput = "2"; model.goToLine()
        wait("prepare explicit page history") { !model.busy && model.page?.start == 5 }
        model.next()
        wait("explicit next retains history") { !model.busy && model.page?.start == 9 }
        model.back()
        wait("return to line page") { !model.busy && model.page?.start == 5 }
        guard let middle = model.source else { preconditionFailure("missing middle page") }
        let middleNavigation = model.navigation
        driver.refuseWindow()
        check(model.turnPage(.previous, source: middle, navigation: middleNavigation), "previous edge refused")
        wait("failed previous edge") { !model.busy }
        check(model.source === middle && model.navigation == middleNavigation && model.canGoForward
                && model.currentByteSelection?.id == selection && model.pageArrival == nil,
              "failed edge changed source, original selection, Forward, or arrival")
        check(model.turnPage(.previous, source: middle, navigation: middleNavigation), "previous edge retry refused")
        wait("continuous previous page") { !model.busy && model.page?.start == 0 }
        check(model.page?.end == 5 && model.source?.text == "zero\n" && model.pageArrival == .previous
                && model.canGoForward && !model.canContinuePrevious,
              "backward continuation skipped bytes or discarded Forward")
        model.forward()
        wait("Forward after continuous backward paging") { !model.busy && model.page?.start == 9 }
        model.back()
        wait("Back restores latest continuous position") { !model.busy && model.page?.start == 0 }
        check(model.page?.end == 5, "history restored an obsolete materialized page")
        model.close()
        check(model.pageArrival == nil && !model.turnPage(.next, source: middle, navigation: middleNavigation),
              "closed reader retained continuation authority")
        wait("continuous reader retired") { driver.snapshot.closed == 1 }
    }

    @MainActor private static func largeCaptureBoundaries() throws {
        check(AtlasReaderLimits.captureBytes == 32 * 1024 * 1024, "live capture ceiling")
        check(AtlasReaderLimits.transferBytes == 4 * 1024 * 1024
            && AtlasReaderLimits.comparisonBytes == 4 * 1024 * 1024,
              "optional whole-source operations inherited the live capture ceiling")
        check(AtlasReaderLimits.maximumPageBytes == 256 * 1024
            && AtlasReaderLimits.responseBytes == 4 * 1024 * 1024, "page/handoff limits grew with source size")
        let path = "/project/file", length = AtlasReaderLimits.captureBytes
        for count in [AtlasReaderLimits.transferBytes + 1, length] {
            let info = try AtlasReaderInfo.decode(json(header(length: count)), handle: 2, path: path)
            check(info.identity.capturedBytes == count, "admitted large source metadata was refused/truncated")
        }
        rejects("larger-than-admitted source metadata accepted") {
            _ = try AtlasReaderInfo.decode(json(header(length: length + 1)), handle: 2, path: path)
        }
        let info = try AtlasReaderInfo.decode(json(header(length: length)), handle: 2, path: path)
        let start: UInt64 = 8 * 1024 * 1024 + 3
        let text = "xxxxneedle\n"
        func pageWire(_ text: String, start: UInt64, command: String = "window", first: UInt64? = nil) -> [String: Any] {
            var wire = window(raw: Array(text.utf8), command: command, first: first)
            let end = start + UInt64(text.utf8.count)
            wire["captured_bytes"] = String(length)
            wire["requested_original_range"] = ["start": String(start), "end": String(end)]
            wire["visible_range"] = ["start": String(start), "end": String(end)]
            wire["next_offset"] = String(end)
            return wire
        }
        let page = try AtlasReaderPage.decode(json(pageWire(text, start: start)), info: info,
            request: .window(offset: start, bytes: UInt64(text.utf8.count)))
        check(page.start == start && page.nextOffset == start + UInt64(text.utf8.count)
            && page.text.utf8.elementsEqual(text.utf8), "far byte page lost original coordinates or source")
        check(page.previousWindow == .window(offset: start - AtlasReaderLimits.pageBytes,
            bytes: AtlasReaderLimits.pageBytes), "far backward page is not adjacent")
        var bom = window(raw: [0xef, 0xbb, 0xbf, 65], start: 3, end: 4)
        bom["requested_original_range"] = ["start": "0", "end": "4"]
        bom["boundaries_adjusted"] = true
        let bomInfo = try AtlasReaderInfo.decode(json(header(length: 4)), handle: 2, path: path)
        let first = try AtlasReaderPage.decode(json(bom), info: bomInfo, request: .firstPage)
        check(first.start == 3 && first.previousWindow == nil, "BOM created a phantom previous page")
        var indexed = pageWire(text, start: start)
        indexed["visible_start_line"] = "900001"
        let indexedPage = try AtlasReaderPage.decode(json(indexed), info: info,
            request: .window(offset: start, bytes: UInt64(text.utf8.count)))
        check(indexedPage.firstPhysicalLine == 900_001 && indexedPage.originalHex == page.originalHex,
              "byte page lost its capture-bound absolute gutter or changed the source")
        indexed["visible_start_line"] = String(start + 2)
        rejects("byte page supplied an impossible absolute line") {
            _ = try AtlasReaderPage.decode(json(indexed), info: info,
                request: .window(offset: start, bytes: UInt64(text.utf8.count)))
        }
        let line = try AtlasReaderPage.decode(json(pageWire(text, start: start, command: "lines", first: 900_001)),
            info: info, request: .lines(first: 900_001, count: 1, bytes: 64))
        check(line.start == start && line.firstPhysicalLine == 900_001, "far physical-line response was narrowed")
        rejects("large capture widened native page admission") {
            try AtlasReaderRequest.window(offset: start, bytes: AtlasReaderLimits.maximumPageBytes + 1)
                .validate(capturedBytes: length)
        }
        var report = header(length: length, command: "find")
        report["query_generation"] = "1"; report["mode"] = "exact-decoded-literal"
        report["needle"] = "needle"; report["state"] = "complete-observed-input"
        report["search_complete"] = true; report["scanned_bytes"] = String(length)
        report["matches_seen"] = "1"; report["retained_hits"] = "1"
        report["literal_original_hex"] = hex("needle".utf8); report["unsupported_at"] = NSNull()
        report["hits"] = [["hit_index": "0", "occurrence_id": "1",
            "original_range": ["start": String(start + 4), "end": String(start + 10)]]]
        let found = try AtlasReaderFindReport.decode(json(report), info: info, generation: 1, needle: "needle")
        guard let target = found.target(at: 0) else { fatalError("large-source result lost its exact target") }
        check(found.complete && target.start == start + 4, "full large-source find response was lost")
        let padding = AtlasReaderHitTarget.contextBytes + 4
        let context = String(repeating: "x", count: Int(padding)) + "needle\n"
            + String(repeating: "x", count: Int(padding - 1))
        var hit = pageWire(context, start: target.start - padding, command: "hit")
        hit["selection"] = ["query_generation": "1",
            "original_range": ["start": String(target.start), "end": String(target.end)],
            "window_utf8_range": ["start": String(padding), "end": String(padding + 6)],
            "original_hex": hex("needle".utf8)]
        let selected = try AtlasReaderPage.decode(json(hit), info: info, request: .hit(target))
        check(selected.selection?.target == target && selected.selection?.utf8Start == padding,
              "far original hit was confused with a page-local text offset")
    }
    @MainActor private static func boundedLineRanges() throws {
        let length: UInt64 = 8 * 1024 * 1024
        let info = try AtlasReaderInfo.decode(json(header(length: length)), handle: 2, path: "/project/file")
        let request = AtlasReaderRequest.lines(first: 1, count: 1, bytes: 64)
        var prefix = window(raw: Array(repeating: UInt8(120), count: 64), command: "lines", first: 1)
        prefix["captured_bytes"] = String(length)
        prefix["requested_original_range"] = ["start": "0", "end": "72"]
        prefix["range_limited"] = true
        prefix["requested_range_complete"] = false
        prefix["next_offset"] = "64"
        let page = try AtlasReaderPage.decode(json(prefix), info: info, request: request)
        check(!page.requestedRangeComplete && page.rangeLimited && page.nextOffset == 64,
              "unscanned giant-line suffix was disguised as a fully located range")
        check(page.firstPhysicalLine == 1 && page.originalHex == hex(Array(repeating: UInt8(120), count: 64)),
              "bounded line prefix lost exact source coordinates")
        var complete = prefix; complete["requested_range_complete"] = true
        let resolved = try AtlasReaderPage.decode(json(complete), info: info, request: request)
        check(resolved.requestedRangeComplete && resolved.rangeLimited,
              "known line end and page byte limit must remain separate")
        var legacy = prefix; legacy.removeValue(forKey: "requested_range_complete")
        let old = try AtlasReaderPage.decode(json(legacy), info: info, request: request)
        check(old.requestedRangeComplete, "legacy complete line-range response rejected")

        var falseEOF = prefix
        falseEOF["requested_original_range"] = ["start": "0", "end": String(length)]
        rejects("actual EOF was labeled as an unscanned prefix") {
            _ = try AtlasReaderPage.decode(json(falseEOF), info: info, request: request)
        }
        var trueEOF = falseEOF; trueEOF["requested_range_complete"] = true
        let eof = try AtlasReaderPage.decode(json(trueEOF), info: info, request: request)
        check(eof.requestedRangeComplete && eof.nextOffset == 64,
              "a fully resolved EOF range must preserve paging through retained bytes")
        var unlimited = prefix
        unlimited["requested_original_range"] = ["start": "0", "end": "64"]
        unlimited["range_limited"] = false
        rejects("unbounded page borrowed incomplete-line status") {
            _ = try AtlasReaderPage.decode(json(unlimited), info: info, request: request)
        }
        for value in [false, true, "false"] as [Any] {
            var other = window(raw: Array(repeating: UInt8(120), count: 64))
            other["captured_bytes"] = String(length)
            other["requested_range_complete"] = value
            rejects("byte request borrowed a line-range receipt") {
                _ = try AtlasReaderPage.decode(json(other), info: info, request: .window(offset: 0, bytes: 64))
            }
        }
        var malformed = prefix; malformed["requested_range_complete"] = "false"
        rejects("non-boolean line-range completion accepted") {
            _ = try AtlasReaderPage.decode(json(malformed), info: info, request: request)
        }
    }
    @MainActor private static func retainedHighlighting() throws {
        let chunks: [(String, String)] = [
            ("/*😀 e\u{301}\r\n*/", "comment"), (" ", "plain"), ("let", "keyword"),
            (" n", "plain"), (":", "punctuation"), (" ", "plain"), ("Foo", "type"),
            (" ", "plain"), ("=", "operator"), (" ", "plain"), ("call", "function"),
            ("(", "punctuation"), ("42", "number"), (", ", "plain"), ("\"s\"", "string"),
            (");", "punctuation"), ("\u{feff}\0", "plain")
        ]
        let text = chunks.map { $0.0 }.joined()
        var cursor = 0
        let runs = chunks.map { chunk -> (Int, Int, String) in
            defer { cursor += chunk.0.utf16.count }
            return (cursor, chunk.0.utf16.count, chunk.1)
        }
        let raw: [UInt8] = [0xef, 0xbb, 0xbf] + Array(text.utf8)
        let info = try AtlasReaderInfo.decode(json(header(length: UInt64(raw.count))), handle: 2, path: "/project/file")
        let base = window(raw: raw, text: text)
        func decode(_ metadata: [String: Any]) throws -> AtlasReaderPage {
            var wire = base; wire["highlight"] = metadata
            return try AtlasReaderPage.decode(json(wire), info: info, request: .firstPage)
        }
        let page = try decode(highlight(runs))
        check(page.highlight?.state == .highlighted && page.highlight?.language == "rust", "highlight status/language lost")
        check(page.text.utf8.elementsEqual(text.utf8) && page.originalHex == hex(raw),
              "highlighting rewrote BOM, CRLF, NUL, embedded FEFF, emoji or decomposed source")
        check(page.highlight?.runs.map(\.range) == runs.map { NSRange(location: $0.0, length: $0.1) },
              "page-local UTF-16 spans changed")
        check(Set(page.highlight!.runs.map(\.role)) == Set(AtlasReaderHighlight.Role.allCases), "shared token roles lost")
        let legacy = try AtlasReaderPage.decode(json(base), info: info, request: .firstPage)
        var nullable = base; nullable["highlight"] = NSNull()
        let nullPage = try AtlasReaderPage.decode(json(nullable), info: info, request: .firstPage)
        check(legacy.highlight == nil && nullPage.highlight == nil, "legacy plain pages rejected")
        for state in AtlasReaderHighlight.State.allCases where state != .highlighted {
            let fallback = try decode(highlight(state: state.rawValue, language: state == .plain ? "plain" : "rust"))
            check(fallback.highlight?.state == state && fallback.highlight?.runs.isEmpty == true
                && fallback.text.utf8.elementsEqual(text.utf8) && fallback.originalHex == hex(raw),
                  "fallback state lost exact readable/copyable source: \(state)")
            check(fallback.highlight?.summary.hasPrefix("Plain text;") == true, "fallback reason hidden")
            rejects("fallback smuggled token runs") { _ = try decode(highlight(runs, state: state.rawValue)) }
        }
        for (key, value) in [("state", "unknown"), ("coordinate_space", "source-utf8"),
                             ("source_context", "page-only"), ("language", "plain"),
                             ("language", ""), ("language", "rust\n"),
                             ("language", String(repeating: "a", count: 65))] {
            var bad = highlight(runs); bad[key] = value
            rejects("unverified highlight metadata accepted: \(key)") { _ = try decode(bad) }
        }
        for malformed in [[], [(1, text.utf16.count - 1, "plain")], [(0, 0, "plain")],
                          [(0, text.utf16.count + 1, "plain")], [(0, text.utf16.count - 1, "plain")],
                          [(0, text.utf16.count, "func")], [(0, 1, "plain"), (0, text.utf16.count - 1, "plain")]] {
            rejects("gapped, overlapping, truncated, empty or unknown-role highlight accepted") {
                _ = try decode(highlight(malformed))
            }
        }
        for (start, length) in [("00", "1"), ("0", "01"), ("-1", "1"),
                                ("0", "18446744073709551615")] {
            var bad = highlight(); bad["runs"] = [["start": start, "length": length, "role": "plain"]]
            rejects("noncanonical or overflowing highlight coordinate accepted") { _ = try decode(bad) }
        }
        var surrogate = highlight([(0, 3, "comment"), (3, text.utf16.count - 3, "plain")])
        rejects("surrogate-splitting highlight accepted") { _ = try decode(surrogate) }
        // Splitting a combining sequence does not change the source and is not
        // a surrogate violation; syntax roles need not be grapheme boundaries.
        let combining = (text as NSString).range(of: "e\u{301}").location + 1
        surrogate = highlight([(0, combining, "comment"), (combining, text.utf16.count - combining, "plain")])
        let composed = try decode(surrogate)
        check(composed.text.utf8.elementsEqual(text.utf8), "highlighting normalized a composed character")
        var foreign = base; foreign["highlight"] = highlight(runs); foreign["source_revision"] = "2"
        rejects("valid highlights bypassed source identity") { _ = try AtlasReaderPage.decode(json(foreign), info: info, request: .firstPage) }

        func standalone(_ source: String, raw: [UInt8]? = nil, encoding: String = "utf8",
                        replacements: Bool = false, metadata: [String: Any]) throws -> AtlasReaderPage {
            let bytes = raw ?? Array(source.utf8)
            let identity = try AtlasReaderInfo.decode(json(header(length: UInt64(bytes.count), encoding: encoding)),
                handle: 2, path: "/project/file")
            var wire = window(raw: bytes, encoding: encoding, text: source)
            wire["has_replacements"] = replacements; wire["highlight"] = metadata
            return try AtlasReaderPage.decode(json(wire), info: identity, request: .firstPage)
        }
        let empty = try standalone("", metadata: highlight())
        check(empty.highlight?.state == .highlighted && empty.highlight?.runs.isEmpty == true, "empty highlighted source fabricated tokens")
        let genuineReplacement = try standalone("�", metadata: highlight([(0, 1, "string")]))
        check(!genuineReplacement.hasReplacements && genuineReplacement.highlight?.state == .highlighted,
              "genuine U+FFFD confused with decoding replacement")
        func utf16Bytes(_ source: String, little: Bool) -> [UInt8] {
            let bom: [UInt8] = little ? [255, 254] : [254, 255]
            return bom + source.utf16.flatMap { unit -> [UInt8] in
                let low = UInt8(truncatingIfNeeded: unit), high = UInt8(unit >> 8)
                return little ? [low, high] : [high, low]
            }
        }
        for little in [true, false] {
            let encoding = little ? "utf16le" : "utf16be"
            let bytes = utf16Bytes(text, little: little)
            let colored = try standalone(text, raw: bytes, encoding: encoding, metadata: highlight(runs))
            check(colored.highlight?.state == .highlighted && colored.originalHex == hex(bytes)
                && colored.text.utf8.elementsEqual(text.utf8), "UTF-16 highlighting rewrote original source")
            check(colored.highlight?.runs == page.highlight?.runs, "source byte order changed native UTF-16 spans")
            let emptyBytes = utf16Bytes("", little: little)
            let empty = try standalone("", raw: emptyBytes, encoding: encoding, metadata: highlight())
            check(empty.highlight?.runs.isEmpty == true && empty.originalHex == hex(emptyBytes),
                  "BOM-only UTF-16 source fabricated tokens or lost original bytes")
            let replacement = try standalone("�", raw: utf16Bytes("�", little: little), encoding: encoding,
                metadata: highlight([(0, 1, "string")]))
            check(!replacement.hasReplacements && replacement.highlight?.state == .highlighted,
                  "genuine UTF-16 U+FFFD confused with decoder repair")
            rejects("UTF-16 source accepted a surrogate-splitting token") {
                _ = try standalone(text, raw: bytes, encoding: encoding,
                    metadata: highlight([(0, 3, "comment"), (3, text.utf16.count - 3, "plain")]))
            }
            let inner = "inside😀\r\n"
            let prefix = "/*🦀\n"
            let complete = utf16Bytes(prefix + inner + "*/\n", little: little)
            let start = UInt64(2 + prefix.utf16.count * 2), length = UInt64(inner.utf16.count * 2)
            let identity = try AtlasReaderInfo.decode(json(header(length: UInt64(complete.count), encoding: encoding)),
                handle: 2, path: "/project/file")
            var wire = window(raw: complete, start: start, end: start + length, encoding: encoding, text: inner)
            wire["highlight"] = highlight([(0, inner.utf16.count, "comment")])
            let selected = try AtlasReaderPage.decode(json(wire), info: identity,
                request: .window(offset: start, bytes: length))
            check(selected.start == start && selected.end == start + length
                && selected.highlight?.runs == [.init(range: NSRange(location: 0, length: inner.utf16.count), role: .comment)]
                && selected.originalHex == hex(complete[Int(start)..<Int(start + length)]),
                  "interior UTF-16 page mixed source-byte and window UTF-16 coordinates")
        }
        for (source, bytes, encoding, replacements) in [("�", [UInt8(255)], "utf8", true),
                ("�", [UInt8(255), 254, 0, 216], "utf16le", true),
                ("�", [UInt8(254), 255, 216, 0], "utf16be", true)] {
            rejects("malformed decoded source claimed exact highlighting") {
                _ = try standalone(source, raw: bytes, encoding: encoding, replacements: replacements,
                    metadata: highlight([(0, 1, "plain")]))
            }
            let fallback = try standalone(source, raw: bytes, encoding: encoding, replacements: replacements,
                metadata: highlight(state: "unsupported_encoding"))
            check(fallback.text == source && fallback.originalHex == hex(bytes), "encoding fallback changed capture")
        }
        let inner = "inside😀\r\n"
        let complete = Array(("/*xx\n" + inner + "*/\n").utf8)
        let innerInfo = try AtlasReaderInfo.decode(json(header(length: UInt64(complete.count))), handle: 2, path: "/project/file")
        var innerWire = window(raw: complete, start: 5, end: UInt64(5 + inner.utf8.count))
        innerWire["highlight"] = highlight([(0, inner.utf16.count, "comment")])
        let innerPage = try AtlasReaderPage.decode(json(innerWire), info: innerInfo,
            request: .window(offset: 5, bytes: UInt64(inner.utf8.count)))
        check(innerPage.start == 5 && innerPage.highlight?.runs.first?.range.location == 0
            && innerPage.highlight?.runs.first?.role == .comment, "page offset replaced shared lexical context")
        let maximum = AtlasReaderHighlight.maximumRuns
        let bounded = try standalone(String(repeating: "x", count: maximum),
            metadata: highlight((0..<maximum).map { ($0, 1, "plain") }))
        check(bounded.highlight?.runs.count == maximum, "maximum admitted run count refused")
        rejects("oversized highlight array admitted") {
            _ = try standalone(String(repeating: "x", count: maximum + 1),
                metadata: highlight((0...maximum).map { ($0, 1, "plain") }))
        }
    }
    @MainActor static func main() throws {
        sourceWheelPagingRequiresDeliberateEdges()
        continuousSourcePagingPreservesAuthorityAndHistory()
        try largeCaptureBoundaries()
        try boundedLineRanges()
        // Lexical admission never trims/normalizes native identities or treats
        // catalog display labels as authority for an escaping relative path.
        let input = try AtlasReaderInput(root: "/project", path: "file")
        check(input.fullPath == "/project/file", "join")
        let rootInput = try AtlasReaderInput(root: "/", path: "file")
        check(rootInput.fullPath == "/file", "root join")
        for path in ["", "/outside", "../outside", "a/../b", "a//b", "./b", "a/", "a\0b"] {
            rejects("unsafe relative path admitted") { _ = try AtlasReaderInput(root: "/project", path: path) }
        }
        rejects("oversized path admitted") { _ = try AtlasReaderInput(root: "/project", path: String(repeating: "a", count: 16_384)) }
        let info = try AtlasReaderInfo.decode(json(header()), handle: 2, path: input.fullPath)
        check(info.identity.capturedBytes == 13, "capture size")
        rejects("foreign owner accepted") { _ = try AtlasReaderInfo.decode(json(header()), handle: 3, path: input.fullPath) }
        rejects("foreign path accepted") { _ = try AtlasReaderInfo.decode(json(header()), handle: 2, path: "/other/file") }
        rejects("Unicode path alias accepted") {
            _ = try AtlasReaderInfo.decode(json(header(path: "/project/é")), handle: 2, path: "/project/e\u{301}")
        }
        for change in [["captured_bytes": "18446744073709551615"], ["captured_bytes": "013"],
                       ["additional_source_bytes_read": "1"], ["source_revision": "0"]] {
            var value = header(); value.merge(change) { _, new in new }
            rejects("bad identity admitted") { _ = try AtlasReaderInfo.decode(json(value), handle: 2, path: input.fullPath) }
        }
        let first = try AtlasReaderPage.decode(json(window()), info: info, request: .firstPage)
        check(first.text == "zero\none\ntwo\n" && first.nextOffset == nil, "whole small page")
        let page = try AtlasReaderPage.decode(json(window(start: 5, end: 9)), info: info, request: .window(offset: 5, bytes: 4))
        check(page.text == "one\n" && page.nextOffset == 9 && page.originalHex == "6f6e650a", "byte page")
        let line = try AtlasReaderPage.decode(json(window(start: 5, end: 9, command: "lines", first: 2)),
            info: info, request: .lines(first: 2, count: 1, bytes: 64))
        check(line.firstPhysicalLine == 2 && line.start == 5, "physical-line page")
        var fragment = window(start: 0, end: 4); fragment["next_offset"] = NSNull()
        let fragmentPage = try AtlasReaderPage.decode(json(fragment), info: info, request: .window(offset: 0, bytes: 4))
        check(fragmentPage.nextOffset == 4,
              "completed fragment must not strand the rest of the capture")
        for (key, value) in [("owner", "3"), ("source_revision", "2"), ("original_hex", "ff"),
                             ("next_offset", "1"), ("command", "hit"), ("encoding", "utf16le")] {
            var bad = window(); bad[key] = value
            rejects("unbound page accepted: \(key)") { _ = try AtlasReaderPage.decode(json(bad), info: info, request: .firstPage) }
        }
        var selected = window(); selected["selection"] = ["original_range": ["start": "0", "end": "1"]]
        rejects("search selection borrowed by a page") { _ = try AtlasReaderPage.decode(json(selected), info: info, request: .firstPage) }
        rejects("wrong requested page accepted") { _ = try AtlasReaderPage.decode(json(window()), info: info, request: .window(offset: 1, bytes: 64)) }
        for request in [AtlasReaderRequest.window(offset: UInt64.max, bytes: 64), .window(offset: 0, bytes: 3),
                        .window(offset: 0, bytes: UInt64.max), .lines(first: 0, count: 1, bytes: 64),
                        .lines(first: 1, count: 1025, bytes: 64)] {
            rejects("invalid navigation admitted") { try request.validate(capturedBytes: 13) }
        }
        let emptyInfo = try AtlasReaderInfo.decode(json(header(length: 0)), handle: 2, path: input.fullPath)
        let empty = try AtlasReaderPage.decode(json(window(raw: [])), info: emptyInfo, request: .firstPage)
        check(empty.start == 0 && empty.end == 0 && empty.text.isEmpty && empty.nextOffset == nil, "empty file")
        let nul: [UInt8] = [97, 0, 98]
        let nulInfo = try AtlasReaderInfo.decode(json(header(length: 3)), handle: 2, path: input.fullPath)
        let nulPage = try AtlasReaderPage.decode(json(window(raw: nul)), info: nulInfo, request: .firstPage)
        check(Array(nulPage.text.utf8) == nul && nulPage.originalHex == "610062", "embedded NUL lost")
        let utf16: [UInt8] = [255, 254, 61, 216, 0, 222, 13, 0, 10, 0]
        let utf16Info = try AtlasReaderInfo.decode(json(header(length: 10, encoding: "utf16le")), handle: 2, path: input.fullPath)
        let utf16Page = try AtlasReaderPage.decode(json(window(raw: utf16, encoding: "utf16le", text: "😀\r\n")), info: utf16Info, request: .firstPage)
        check(utf16Page.text == "😀\r\n" && utf16Page.originalHex == "fffe3dd800de0d000a00", "UTF-16 text/byte domains mixed")
        var adjusted = window(raw: utf16, start: 2, end: 10, encoding: "utf16le", text: "😀\r\n")
        adjusted["requested_original_range"] = ["start": "3", "end": "7"]
        adjusted["boundaries_adjusted"] = true
        let aligned = try AtlasReaderPage.decode(json(adjusted), info: utf16Info, request: .window(offset: 3, bytes: 4))
        check(aligned.start == 2 && aligned.end == 10 && aligned.boundariesAdjusted, "scalar/CRLF adjustment lost")
        var limited = window(); limited["visible_range"] = ["start": "0", "end": "4"]
        limited["range_limited"] = true; limited["original_hex"] = "7a65726f"; limited["text"] = "zero"
        limited["command"] = "lines"; limited["first_physical_line"] = "1"; limited["next_offset"] = "4"
        let cut = try AtlasReaderPage.decode(json(limited), info: info, request: .lines(first: 1, count: 3, bytes: 4))
        check(cut.rangeLimited && cut.nextOffset == 4, "line byte limit disguised as complete")
        var replacement = window(raw: [255], text: "�"); replacement["has_replacements"] = true
        let replacementInfo = try AtlasReaderInfo.decode(json(header(length: 1)), handle: 2, path: input.fullPath)
        let repaired = try AtlasReaderPage.decode(json(replacement), info: replacementInfo, request: .firstPage)
        check(repaired.hasReplacements && repaired.originalHex == "ff", "replacement destroyed exact-byte copy")
        try retainedHighlighting()
        let engineError = json(["schema": "fcb.reader-session/1", "owner": "2", "status": "error", "error": ["code": "READER_SESSION_MISSING_LINE"]])
        do {
            _ = try AtlasReaderPage.decode(engineError, info: info, request: .firstPage)
            fatalError("engine failure became an empty page")
        } catch AtlasReaderError.engine(let code) { check(code == "READER_SESSION_MISSING_LINE", "engine code lost") }
        rejects("nil became an empty page") { _ = try AtlasReaderPage.decode(nil, info: info, request: .firstPage) }

        // Real production queue/coordinator: one open, retained windows, and
        // foreign work off the interaction thread. Failures retain the source.
        do {
            let driver = Driver()
            let coordinator = AtlasReaderCoordinator(transport: driver.transport)
            var done = false
            Task {
                do {
                    let page = try await coordinator.open(input: input)
                    check(page.end == 13, "initial retained page")
                    check(page.highlight?.runs.first?.range == NSRange(location: 0, length: 13),
                          "worker/coordinator discarded accepted complete-capture highlight metadata")
                    let line = try await coordinator.read(.lines(first: 2, count: 1, bytes: 64))
                    check(line.text == "one\n", "retained line navigation")
                    do { _ = try await coordinator.read(.window(offset: UInt64.max, bytes: 64)); fatalError("bad offset admitted") }
                    catch AtlasReaderError.invalidInput { }
                    let page2 = try await coordinator.read(.window(offset: 9, bytes: 4))
                    check(page2.text == "two\n", "bad input destroyed the retained capture")
                    coordinator.close(); done = true
                } catch { fatalError("reader lifecycle failed: \(error)") }
            }
            wait("retained navigation did not finish") { done }
            wait("capture did not retire") { driver.snapshot.closed == 1 }
            check(driver.snapshot.calls.filter { $0.hasPrefix("open:") }.count == 1, "navigation reopened source")
            check(!driver.snapshot.closeOnMain && driver.snapshot.failures == 0, "retired on interaction thread")
        }

        // Rapid navigation coalesces the pending descriptor and suppresses the
        // completed old page, rather than queuing every click or moving twice.
        do {
            let driver = Driver()
            let coordinator = AtlasReaderCoordinator(transport: driver.transport)
            var opened = false
            Task { _ = try! await coordinator.open(input: input); opened = true }
            wait("open for coalescing") { opened }
            driver.blockWindow()
            var canceled = 0, delivered: [UInt64] = []
            Task {
                do { let page = try await coordinator.read(.window(offset: 0, bytes: 4)); delivered.append(page.start) }
                catch AtlasReaderError.canceled { canceled += 1 } catch { fatalError("unexpected failure: \(error)") }
            }
            wait("active window did not begin") { driver.entered.wait(timeout: .now()) == .success }
            Task {
                do { let page = try await coordinator.read(.window(offset: 4, bytes: 4)); delivered.append(page.start) }
                catch AtlasReaderError.canceled { canceled += 1 } catch { fatalError("unexpected failure: \(error)") }
            }
            wait("middle request not admitted") { driver.snapshot.calls.filter { $0 == "cancel:2" }.count >= 2 }
            Task {
                do { let page = try await coordinator.read(.window(offset: 8, bytes: 4)); delivered.append(page.start) }
                catch AtlasReaderError.canceled { canceled += 1 } catch { fatalError("unexpected failure: \(error)") }
            }
            wait("pending request not coalesced") { canceled == 1 }
            driver.gate.signal()
            wait("newest window lost") { delivered == [8] && canceled == 2 }
            check(!driver.snapshot.calls.contains("window:2:4"), "superseded page reached the bridge")
            coordinator.close()
            wait("coalescing capture not retired") { driver.snapshot.closed == 1 }
        }

        // Closing during capture revokes delivery now, but holds the access
        // lease and slot until foreign work returns. Brief close contention is
        // retried off-main without duplicating a successful close.
        do {
            let driver = Driver(); driver.blockOpen(); driver.refuseClose(2)
            let coordinator = AtlasReaderCoordinator(transport: driver.transport)
            var lease: Lease? = Lease()
            weak var weakLease = lease
            var stopped = false
            Task { [access = lease] in
                do { _ = try await coordinator.open(input: input, accessLease: access); fatalError("closed source published") }
                catch AtlasReaderError.canceled { stopped = true } catch { fatalError("wrong close result: \(error)") }
            }
            lease = nil
            wait("capture did not enter foreign work") { driver.entered.wait(timeout: .now()) == .success }
            coordinator.close()
            check(weakLease != nil && driver.snapshot.closed == 0, "in-flight access/handle retired early")
            driver.gate.signal()
            wait("closed capture did not drain") { stopped && driver.snapshot.closed == 1 && weakLease == nil }
            check(!driver.snapshot.calls.contains("window:2:0"), "canceled open continued into source presentation")
            check(driver.snapshot.attempts == 3 && !driver.snapshot.closeOnMain, "close contention/lane handling")
        }

        // Exhausting one close pass is not terminal ownership. Preserve both
        // the grant and native handle, then recover on an explicit later open.
        do {
            let driver = Driver(); driver.refuseClose(8)
            let coordinator = AtlasReaderCoordinator(transport: driver.transport)
            var lease: Lease? = Lease()
            weak var weakLease = lease
            var opened = false
            Task { [access = lease] in
                _ = try! await coordinator.open(input: input, accessLease: access)
                opened = true
            }
            lease = nil
            wait("quarantine source did not open") { opened }
            coordinator.close()
            wait("refused retirement was not reported") { driver.snapshot.failures == 1 }
            check(driver.snapshot.closed == 0 && weakLease != nil,
                  "failed native close released the source grant or claimed retirement")
            check(driver.snapshot.attempts == 8 && !driver.snapshot.closeOnMain,
                  "retirement must be one bounded off-main pass")

            let replacement = AtlasReaderCoordinator(transport: driver.transport)
            var recovered = false
            Task { _ = try! await replacement.open(input: input); recovered = true }
            wait("explicit open did not retry the quarantined native handle") {
                recovered && driver.snapshot.closed == 1 && weakLease == nil
            }
            check(driver.snapshot.calls.filter { $0 == "close:2" }.count == 9,
                  "successful quarantined close was repeated or the old handle was forgotten")
            replacement.close()
            wait("replacement reader did not retire") { driver.snapshot.closed == 2 }
        }

        // A retry arriving while a pass is active must revisit records that
        // pass already refused. Block its SECOND record to make the ordering
        // deterministic; no unrelated retirement may rescue the first record.
        do {
            let driver = Driver(); driver.refuseClose(Int.max)
            let first = AtlasReaderCoordinator(transport: driver.transport)
            let second = AtlasReaderCoordinator(transport: driver.transport)
            var opened = false
            Task {
                _ = try! await first.open(input: input)
                _ = try! await second.open(input: input)
                opened = true
            }
            wait("retry-race sources did not open") { opened }
            first.close()
            wait("first retry-race source was not quarantined") { driver.snapshot.failures == 1 }
            second.close()
            wait("second retry-race source was not quarantined") { driver.snapshot.failures == 3 }

            driver.blockClose(3)
            let trigger = AtlasReaderCoordinator(transport: driver.transport)
            var triggered = false
            Task { _ = try! await trigger.open(input: input); triggered = true }
            wait("retry pass did not enter its second quarantined record") {
                driver.entered.wait(timeout: .now()) == .success
            }
            wait("opening waited for retirement") { triggered }
            let firstAttempts = driver.snapshot.calls.filter { $0 == "close:2" }.count
            driver.refuseClose(0)
            let followup = AtlasReaderCoordinator(transport: driver.transport)
            var retried = false
            Task { _ = try! await followup.open(input: input); retried = true }
            wait("follow-up open waited for an active retirement pass") { retried }
            driver.gate.signal()
            wait("explicit retry was lost against the already-running pass") { driver.snapshot.closed == 2 }
            check(driver.snapshot.calls.filter { $0 == "close:2" }.count == firstAttempts + 1,
                  "follow-up pass did not retire the earlier refused record exactly once")
            trigger.close(); followup.close()
            wait("retry-race readers did not all retire") { driver.snapshot.closed == 4 }
        }

        // Failed close records consume the same finite admission as active
        // readers. Repeated opens cannot manufacture an unbounded quarantine,
        // even with an injected transport whose create never refuses.
        do {
            let driver = Driver(); driver.refuseClose(Int.max)
            var coordinators: [AtlasReaderCoordinator] = []
            var grants: [WeakLease] = []
            for _ in 0..<8 {
                let coordinator = AtlasReaderCoordinator(transport: driver.transport)
                var lease: Lease? = Lease()
                grants.append(WeakLease(lease!))
                var opened = false
                Task { [access = lease] in
                    _ = try! await coordinator.open(input: input, accessLease: access)
                    opened = true
                }
                lease = nil
                wait("reader admission failed below the eight-owner limit") { opened }
                coordinators.append(coordinator)
            }
            for coordinator in coordinators { coordinator.close() }
            wait("failed readers did not reach quarantine") { driver.snapshot.failures >= 8 }
            let retry = AtlasReaderCoordinator(transport: driver.transport)
            var refused = 0
            Task {
                for _ in 0..<128 {
                    do { _ = try await retry.open(input: input); fatalError("quarantine admission was bypassed") }
                    catch AtlasReaderError.unavailable { refused += 1 }
                    catch { fatalError("wrong retirement pressure result: \(error)") }
                }
            }
            wait("bounded reader admission did not refuse repeated opens") { refused == 128 }
            check(driver.snapshot.calls.filter { $0.hasPrefix("create:") }.count == 8
                    && driver.snapshot.closed == 0 && grants.allSatisfy { $0.value != nil },
                  "quarantine lost grants or admitted extra native owners")
            check(!driver.snapshot.closeOnMain, "quarantine retry ran on the interaction thread")

            driver.refuseClose(0)
            var attempted = false, reopened = false
            Task {
                do { _ = try await retry.open(input: input); reopened = true }
                catch AtlasReaderError.unavailable { } // Retry drain never blocks admission.
                catch { fatalError("wrong quarantine recovery result: \(error)") }
                attempted = true
            }
            wait("recovered native owners were not reclaimed") {
                attempted && driver.snapshot.closed == 8 && grants.allSatisfy { $0.value == nil }
            }
            if !reopened {
                Task { _ = try! await retry.open(input: input); reopened = true }
                wait("reclaimed admission did not permit source reading") { reopened }
            }
            check(driver.snapshot.calls.filter { $0.hasPrefix("create:") }.count == 9,
                  "recovery did not create exactly one replacement")
            retry.close()
            wait("post-quarantine replacement did not retire") { driver.snapshot.closed == 9 }
            check(driver.snapshot.closed == driver.snapshot.calls.filter { $0.hasPrefix("create:") }.count,
                  "reader creation and successful retirement did not conserve ownership")
        }

        // The actual observable presentation model commits history only after
        // accepted navigation, preserves pages on errors, and clears on close.
        do {
            let driver = Driver()
            let model = AtlasPagedReaderModel(transport: driver.transport)
            model.open(root: "/project", path: "file", accessLease: nil)
            wait("model failed to open") { !model.busy && model.page != nil }
            check(model.source?.text == "zero\none\ntwo\n" && !model.canGoBack, "initial model source")
            model.lineInput = "2"; model.goToLine()
            wait("model line navigation") { !model.busy && model.page?.firstPhysicalLine == 2 }
            let accepted = model.source
            check(model.canGoBack && model.canGoNext, "line page navigation controls")
            model.lineInput = "999"; model.goToLine()
            wait("model missing-line refusal") { !model.busy }
            check(model.source === accepted && model.page?.start == 5 && model.canGoBack,
                  "failed line request replaced source/history")
            check(model.notice.contains("READER_SESSION_MISSING_LINE"), "missing-line error hidden")
            model.next()
            wait("model next") { !model.busy && model.page?.start == 9 }
            check(model.source?.text == "two\n" && !model.canGoNext, "EOF page")
            model.back()
            wait("model back to physical lines") { !model.busy && model.page?.firstPhysicalLine == 2 }
            check(model.page?.end == 9, "Back widened the previous line request into a byte window")
            model.back()
            wait("model back to beginning") { !model.busy && model.page?.start == 0 }
            check(!model.canGoBack && !model.canGoPrevious, "failed request polluted navigation history")
            model.lineInput = "2"; model.goToLine()
            wait("repeat direct jump") { !model.busy && model.page?.firstPhysicalLine == 2 }
            check(model.canGoPrevious, "preceding source unavailable after direct jump")
            model.previousPage()
            wait("model previous page") { !model.busy && model.page?.start == 0 }
            check(model.page?.end == 5 && model.source?.text == "zero\n" && !model.canGoPrevious,
                  "previous page replayed history instead of reading the preceding bytes")
            model.back()
            wait("Back after previous page") { !model.busy && model.page?.firstPhysicalLine == 2 }
            check(model.page?.start == 5 && model.page?.end == 9,
                  "backward paging lost the original line target")
            let original = model.source
            model.offsetInput = "18446744073709551615"; model.goToByte()
            check(model.source === original && !model.busy, "wide invalid offset revoked source")
            model.close()
            check(model.page == nil && model.source == nil && !model.canGoBack, "close retained visible source")
            wait("model handle did not retire") { driver.snapshot.closed == 1 }
        }

        // Window/view revocation is synchronous even while native work remains
        // active. A later completion cannot reinstall closed-reader content.
        do {
            let driver = Driver()
            let model = AtlasPagedReaderModel(transport: driver.transport)
            model.open(root: "/project", path: "file", accessLease: nil)
            wait("model revocation open") { !model.busy && model.page != nil }
            driver.blockWindow()
            model.offsetInput = "5"; model.goToByte()
            wait("model active page") { driver.entered.wait(timeout: .now()) == .success }
            model.close()
            check(model.page == nil && model.source == nil && !model.busy, "old page visible after revocation")
            driver.gate.signal()
            wait("model revoked work did not drain") { driver.snapshot.closed == 1 }
            pump()
            check(model.page == nil && model.source == nil, "stale page republished after close")
        }
        print("PASS: \(assertions) retained-reader decoder, paging, cancellation and lifetime checks")
    }
}
