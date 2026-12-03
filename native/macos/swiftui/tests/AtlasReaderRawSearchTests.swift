// Deferred production-path regressions for retained-file raw-byte Find.
// Swift admits bounded receipts; matching and source decoding remain in Rust.
import Foundation
import Dispatch

private let rawFindBytes: [UInt8] = [255, 0, 170, 0, 170, 0, 255]
private let rawFindText = "\u{FFFD}\u{0}\u{FFFD}\u{0}\u{FFFD}\u{0}\u{FFFD}"
private let rawFindNeedle = "00aa00"
private let rawFindOptions = AtlasReaderFindOptions(countAllMatches: true, mode: .hexBytes)
private func rawFindHex(_ bytes: some Sequence<UInt8>) -> String {
    bytes.map { String(format: "%02x", $0) }.joined()
}
private func rawFindJSON(_ packet: [String: Any]) -> String {
    String(data: try! JSONSerialization.data(withJSONObject: packet), encoding: .utf8)!
}
private func rawFindHeader(_ command: String, owner: UInt64 = 7,
                           bytes: [UInt8] = rawFindBytes, encoding: String = "utf8") -> [String: Any] {
    ["schema": "fcb.reader-session/1", "status": "ok", "command": command, "owner": String(owner),
     "file_id": "1", "source_revision": "1", "captured_bytes": String(bytes.count),
     "encoding": encoding, "additional_source_bytes_read": "0", "native_presented": false,
     "path": ["encoding": "unix-bytes", "hex": rawFindHex("/project/raw".utf8), "display": "/project/raw"],
     "capture_origin": owner == 7 ? "regular-file-observation-not-atomic" : "host-supplied"]
}
/// Explicit overlapping fixture ranges, not a second source matcher.
private let rawFindRanges: [(UInt64, UInt64)] = [(1, 4), (3, 6)]
private func rawFindPacket(generation: UInt64 = 1, startAfter: UInt64 = 0,
                           countAll: Bool = true, owner: UInt64 = 7) -> [String: Any] {
    let skipped = min(startAfter, UInt64(rawFindRanges.count))
    let selected = Array(rawFindRanges.dropFirst(Int(skipped)).prefix(1))
    let more = UInt64(rawFindRanges.count) - skipped > UInt64(selected.count)
    let complete = countAll || !more
    var packet = rawFindHeader("find", owner: owner)
    packet["query_generation"] = String(generation)
    packet["mode"] = "raw-bytes"; packet["needle"] = rawFindNeedle; packet["needle_hex"] = rawFindNeedle
    packet["case_sensitive"] = true; packet["count_all_matches"] = countAll
    packet["retained_limit"] = "1"; packet["page_start_after"] = String(startAfter)
    packet["skipped_matches"] = String(skipped); packet["has_more_matches"] = more
    packet["state"] = complete ? "complete-observed-input" : "match-limit"
    packet["search_complete"] = complete; packet["match_count_complete"] = complete
    packet["scanned_bytes"] = complete ? String(rawFindBytes.count) : "6"
    packet["matches_seen"] = String(rawFindRanges.count); packet["retained_hits"] = String(selected.count)
    packet["rows_truncated"] = rawFindRanges.count > selected.count
    packet["unsupported_at"] = NSNull()
    packet["literal_original_hex"] = selected.isEmpty ? NSNull() : rawFindNeedle as Any
    packet["hits"] = selected.enumerated().map { index, hit in
        ["hit_index": String(index), "occurrence_id": String(skipped + UInt64(index) + 1),
         "original_range": ["start": String(hit.0), "end": String(hit.1)]] as [String: Any]
    }
    return packet
}
private func rawFindPage(owner: UInt64 = 7, generation: UInt64? = nil, occurrence: UInt64 = 0,
                         offset: UInt64 = 0, count: UInt64 = AtlasReaderLimits.pageBytes) -> [String: Any] {
    var packet = rawFindHeader(generation == nil ? "window" : "hit", owner: owner)
    let end = min(UInt64(rawFindBytes.count), offset + count)
    packet["text_kind"] = "logical-captured-text-not-shaped"; packet["text"] = rawFindText
    packet["original_hex"] = rawFindHex(rawFindBytes[Int(offset)..<Int(end)])
    packet["requested_original_range"] = ["start": String(offset), "end": String(end)]
    packet["visible_range"] = ["start": String(offset), "end": String(end)]
    packet["range_limited"] = false; packet["boundaries_adjusted"] = false
    packet["has_replacements"] = true; packet["first_physical_line"] = NSNull()
    packet["next_offset"] = NSNull(); packet["selection"] = NSNull()
    if let generation {
        let range = rawFindRanges[Int(occurrence)]
        packet["selection_namespace"] = "raw-byte-search"; packet["mode"] = "raw-bytes"
        packet["raw_selection"] = ["query_generation": String(generation),
            "original_range": ["start": String(range.0), "end": String(range.1)],
            "original_hex": rawFindNeedle]
    }
    return packet
}

private final class RawFindTransport: @unchecked Sendable {
    private let lock = NSLock()
    private var calls: [String] = []
    private var nextHandle: UInt64 = 7
    private var pageStart: UInt64 = 0
    private var paused = false
    private var malformed = false
    let entered = DispatchSemaphore(value: 0), gate = DispatchSemaphore(value: 0)
    var log: [String] { lock.lock(); defer { lock.unlock() }; return calls }
    func pause() { lock.lock(); paused = true; lock.unlock() }
    func reject() { lock.lock(); malformed = true; lock.unlock() }
    private func record(_ value: String) { lock.lock(); calls.append(value); lock.unlock() }
    private func create() -> UInt64 {
        lock.lock(); defer { lock.unlock() }
        let result = nextHandle; nextHandle += 1
        return result
    }
    var source: AtlasReaderTransport {
        var transport = AtlasReaderTransport(create: { [self] in create() },
            open: { [self] handle, _, _ in record("open"); return rawFindJSON(rawFindHeader("info", owner: handle)) },
            window: { handle, offset, bytes in rawFindJSON(rawFindPage(owner: handle, offset: offset, count: bytes)) },
            lines: { _, _, _, _ in nil },
            cancel: { [self] _ in record("cancel"); return true },
            close: { [self] handle in precondition(!Thread.isMainThread); record("close:\(handle)"); return true },
            retirementFailed: { preconditionFailure("unexpected raw reader retirement failure") })
        transport.fork = { [self] source, destination in
            precondition(!Thread.isMainThread && source != destination)
            record("fork")
            return rawFindJSON(rawFindHeader("info", owner: destination))
        }
        return transport
    }
    func search() -> AtlasReaderSearchTransport {
        .init(find: { [self] _, _, _, _, _ in record("legacy"); return nil },
              hit: { [self] owner, generation, index, context in
                  precondition(!Thread.isMainThread && context == AtlasReaderHitTarget.contextBytes)
                  lock.lock(); let occurrence = pageStart + index
                  calls.append("hit:\(generation):\(index)"); lock.unlock()
                  return rawFindJSON(rawFindPage(owner: owner, generation: generation, occurrence: occurrence))
              }, findBytesPage: { [self] owner, generation, needle, start, count, bytes, countAll in
                  precondition(!Thread.isMainThread && needle == [0, 170, 0]
                      && count == AtlasReaderFindReport.maxHits && bytes == UInt64(rawFindBytes.count))
                  lock.lock(); pageStart = start
                  let block = paused, bad = malformed; paused = false; malformed = false
                  calls.append("raw:\(generation):\(start)"); calls.append("count:\(countAll)"); lock.unlock()
                  if block { entered.signal(); precondition(gate.wait(timeout: .now() + .seconds(5)) == .success) }
                  var packet = rawFindPacket(generation: generation, startAfter: start, countAll: countAll, owner: owner)
                  if bad { packet["needle_hex"] = "00aa01" }
                  return rawFindJSON(packet)
              })
    }
}

@MainActor enum AtlasReaderRawSearchTests {
    private static var checks = 0
    private static func check(_ value: @autoclosure () -> Bool, _ message: String) {
        checks += 1; precondition(value(), message)
    }
    private static func rejects(_ message: String, _ body: () throws -> Void) {
        do { try body(); check(false, message) }
        catch let error as AtlasReaderError {
            switch error {
            case .invalidInput, .invalidResponse, .unavailable: checks += 1
            default: check(false, "unexpected raw refusal: \(error)")
            }
        } catch { check(false, "unexpected raw error: \(error)") }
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
        let parsed = try AtlasReaderFindReport.rawNeedle(" \t00 AA\r\n00 ")
        let canonical = try AtlasReaderFindReport.canonicalNeedle("00 AA 00", mode: .hexBytes)
        check(parsed == [0, 170, 0] && canonical == rawFindNeedle, "raw input lost NUL or canonical bytes")
        for value in ["", " \t", "0", "0 0", "0x00", "GG", "00-ff", "??", "00\u{0}",
                      String(repeating: "00", count: 4097), String(repeating: " ", count: 16_385)] {
            rejects("invalid raw needle admitted: \(value.prefix(12))") {
                try AtlasReaderFindReport.validateNeedle(value, mode: .hexBytes)
            }
        }
        let maximum = try AtlasReaderFindReport.rawNeedle(String(repeating: "ff", count: 4096))
        check(maximum.count == 4096, "raw needle bound confused hexadecimal characters with bytes")
        let info = try AtlasReaderInfo.decode(rawFindJSON(rawFindHeader("info")), handle: 7, path: "/project/raw")
        func decode(_ packet: [String: Any], generation: UInt64 = 1, start: UInt64 = 0,
                    options: AtlasReaderFindOptions = rawFindOptions) throws -> AtlasReaderFindReport {
            try AtlasReaderFindReport.decode(rawFindJSON(packet), info: info, generation: generation,
                needle: "00 AA 00", options: options, startAfter: start)
        }
        let report = try decode(rawFindPacket())
        let target = report.target(at: 0)!
        check(report.needle == rawFindNeedle && report.options.mode == .hexBytes && report.expression == nil
            && report.complete && report.matchesSeen == 2 && report.hits.count == 1 && report.hasMoreMatches,
            "raw report lost byte semantics, exact count or later-page authority")
        check(target.mode == .hexBytes && target.start == 1 && target.end == 4
            && target.needle == rawFindNeedle && target.originalHex == rawFindNeedle,
            "raw target was reinterpreted as a decoded literal")
        check(report.summary.contains("exact byte") && report.summary.contains("Matches 1–1"),
              "raw count summary failed to name original-byte semantics")
        let normalized = try decode(rawFindPacket(),
            options: .init(caseSensitive: false, countAllMatches: true, mode: .hexBytes))
        check(normalized.options.caseSensitive, "raw mode inherited text case folding")
        let partial = try decode(rawFindPacket(countAll: false), options: .init(mode: .hexBytes))
        check(!partial.complete && partial.state == "match-limit" && partial.hasMoreMatches,
              "bounded byte scan claimed a complete count")
        let next = try decode(rawFindPacket(generation: 2, startAfter: 1), generation: 2, start: 1)
        check(next.hits[0].occurrence == 2 && next.target(at: 0)?.start == 3
            && !next.hasMoreMatches, "overlapping byte occurrence disappeared on the next page")
        let beyond = try decode(rawFindPacket(startAfter: 2), start: 2)
        check(beyond.hits.isEmpty && beyond.originalHex == nil && beyond.complete,
              "empty byte result page retained an unrelated witness")
        let badFields: [(String, Any)] = [
            ("mode", "exact-decoded-literal"), ("needle", "00 AA 00"), ("needle_hex", "00aa01"),
            ("case_sensitive", false), ("count_all_matches", false), ("query_generation", "2"),
            ("literal_original_hex", "00aa01"), ("page_start_after", "1"),
            ("retained_limit", "0"), ("rows_truncated", false), ("has_more_matches", false),
            ("state", "unsupported-text"), ("unsupported_at", "1"), ("expression_qualified", NSNull())
        ]
        for (key, value) in badFields {
            var packet = rawFindPacket(); packet[key] = value
            rejects("raw receipt accepted forged \(key)") { _ = try decode(packet) }
        }
        var missing = rawFindPacket(); missing.removeValue(forKey: "needle_hex")
        rejects("raw receipt did not require exact query witness") { _ = try decode(missing) }
        var wrongRange = rawFindPacket()
        wrongRange["hits"] = [["hit_index": "0", "occurrence_id": "1",
            "original_range": ["start": "1", "end": "5"]]]
        rejects("raw hit range widened beyond the matched needle") { _ = try decode(wrongRange) }
        let page = try AtlasReaderPage.decode(rawFindJSON(rawFindPage(generation: 1)), info: info, request: .hit(target))
        check(page.rawSelection == target && page.selection == nil && page.hasReplacements,
              "raw hit invented a Unicode highlight for binary source")
        let pageBad: [(String, Any)] = [
            ("selection_namespace", "reference"), ("mode", "exact-decoded-literal"), ("raw_selection", NSNull()),
            ("original_hex", "ff00ab00aa00ff"), ("text_kind", "raw-byte-hex-not-shaped"),
            ("selection", ["query_generation": "1", "original_range": ["start": "1", "end": "4"],
                "window_utf8_range": ["start": "0", "end": "1"], "original_hex": rawFindNeedle])
        ]
        for (key, value) in pageBad {
            var packet = rawFindPage(generation: 1); packet[key] = value
            rejects("raw navigation accepted forged \(key)") {
                _ = try AtlasReaderPage.decode(rawFindJSON(packet), info: info, request: .hit(target))
            }
        }
        for (key, value) in [("query_generation", "2"), ("original_hex", "00aa01")] {
            var packet = rawFindPage(generation: 1)
            var selection = packet["raw_selection"] as! [String: Any]
            selection[key] = value; packet["raw_selection"] = selection
            rejects("raw selection accepted stale \(key)") {
                _ = try AtlasReaderPage.decode(rawFindJSON(packet), info: info, request: .hit(target))
            }
        }
        var borrowed = rawFindPage(); borrowed["raw_selection"] = rawFindPage(generation: 1)["raw_selection"]
        borrowed["selection_namespace"] = "raw-byte-search"
        rejects("ordinary page borrowed raw query selection authority") {
            _ = try AtlasReaderPage.decode(rawFindJSON(borrowed), info: info, request: .firstPage)
        }
        var textTarget = target; textTarget.mode = .literal
        rejects("decoded target admitted a raw-byte selection") {
            _ = try AtlasReaderPage.decode(rawFindJSON(rawFindPage(generation: 1)), info: info, request: .hit(textTarget))
        }
        try utf16Boundaries()
        let legacyDriver = RawFindTransport()
        var legacy = legacyDriver.search(); legacy.findBytesPage = nil
        rejects("legacy host silently searched hexadecimal as text") {
            _ = try legacy.performFind(7, 1, rawFindNeedle, 4096, UInt64(rawFindBytes.count), options: rawFindOptions)
        }
        check(!legacy.supportsPages(for: .hexBytes) && legacyDriver.log.isEmpty,
              "unsupported byte mode reached the legacy text transport")
        navigation()
        cancellationAndFailure()
        return checks
    }

    private static func utf16Boundaries() throws {
        let bytes: [UInt8] = [255, 254, 61, 216, 0, 222, 0, 0, 61, 216, 0, 222]
        let info = try AtlasReaderInfo.decode(rawFindJSON(rawFindHeader("info", bytes: bytes, encoding: "utf16le")),
            handle: 7, path: "/project/raw")
        for (start, end) in [(UInt64(0), UInt64(2)), (UInt64(3), UInt64(5))] {
            let hex = rawFindHex(bytes[Int(start)..<Int(end)])
            let target = AtlasReaderHitTarget(generation: 1, index: 0, start: start, end: end,
                needle: hex, originalHex: hex, mode: .hexBytes)
            var packet = rawFindHeader("hit", bytes: bytes, encoding: "utf16le")
            packet["text_kind"] = "logical-captured-text-not-shaped"; packet["text"] = "😀\u{0}😀"
            packet["requested_original_range"] = ["start": "0", "end": "12"]
            packet["visible_range"] = ["start": "2", "end": "12"]
            packet["original_hex"] = rawFindHex(bytes.dropFirst(2))
            packet["range_limited"] = false; packet["boundaries_adjusted"] = true
            packet["has_replacements"] = false; packet["first_physical_line"] = NSNull()
            packet["selection"] = NSNull(); packet["selection_namespace"] = "raw-byte-search"; packet["mode"] = "raw-bytes"
            packet["raw_selection"] = ["query_generation": "1",
                "original_range": ["start": String(start), "end": String(end)], "original_hex": hex]
            let page = try AtlasReaderPage.decode(rawFindJSON(packet), info: info, request: .hit(target))
            check(page.rawSelection == target && page.selection == nil && page.start == 2,
                  "BOM or partial-surrogate byte target was lost to decoded boundaries")
        }
    }

    private static func navigation() {
        let driver = RawFindTransport()
        let model = AtlasPagedReaderModel(transport: driver.source, search: driver.search())
        model.open(root: "/project", path: "raw", accessLease: nil)
        wait("raw reader failed to open") { !model.busy && model.page != nil }
        model.findOptions = .init(caseSensitive: false, countAllMatches: true, mode: .hexBytes)
        model.fileQuery = "00 AA 00"
        check(model.canFindBytes && model.canFind && model.canConfigureFind,
              "raw-only capability required a decoded paging capability")
        model.find()
        wait("first byte hit not selected") { !model.busy && model.findReport?.generation == 1 && model.selectedHitIndex == 0 }
        check(model.findIsCurrent && model.findPositionLabel == "Match 1 of 2" && model.matchHex == rawFindNeedle
            && model.nativeSelectionRange == nil && model.currentByteSelection?.start == 1
            && model.currentByteSelection?.end == 4 && model.rangeForReadingDesk?.start == 1,
            "raw hit did not install exact selectable/exportable original bytes")
        check(model.canPin && model.canKeep && model.rawHitEvidence?.originalHex == rawFindNeedle,
              "raw match lost Keep or byte witness")
        var forked: AtlasPagedReaderModel?
        var forkError: Error?
        Task {
            do { forked = try await model.fork() }
            catch { forkError = error }
        }
        wait("raw selection pin did not drain") { forked != nil || forkError != nil }
        check(forkError == nil && forked?.currentByteSelection?.start == 1
            && forked?.currentByteSelection?.end == 4 && forked?.page?.identity.owner != model.page?.identity.owner
            && forked?.findReport == nil && forked?.nativeSelectionRange == nil,
            "pin copied query authority or lost the exact captured byte range")
        forked?.close()
        model.goToFindOccurrence("2")
        wait("later byte page not selected") { !model.busy && model.findReport?.generation == 2 && model.selectedHitIndex == 0 }
        check(model.findPositionLabel == "Match 2 of 2" && model.currentByteSelection?.start == 3
            && model.currentByteSelection?.end == 6 && model.nativeSelectionRange == nil,
            "later overlapping byte occurrence changed coordinates")
        model.moveHit(backwards: true)
        wait("previous byte page not selected") { !model.busy && model.findReport?.generation == 3 && model.selectedHitIndex == 0 }
        model.moveHit(backwards: true)
        wait("byte match wrap did not select last page") { !model.busy && model.findReport?.generation == 4 && model.selectedHitIndex == 0 }
        check(model.findReport?.pageStartAfter == 1
            && driver.log.filter { $0.hasPrefix("raw:") } == ["raw:1:0", "raw:2:1", "raw:3:0", "raw:4:1"],
            "byte paging reused a stale table or decoded transport")
        model.close()
        wait("raw reader retirement") { driver.log.contains("close:7") && driver.log.contains("close:8") }
        check(driver.log.filter { $0 == "open" }.count == 1 && !driver.log.contains("legacy"),
              "byte navigation or pin reopened disk")
    }

    private static func cancellationAndFailure() {
        for malformed in [false, true] {
            let driver = RawFindTransport()
            let model = AtlasPagedReaderModel(transport: driver.source, search: driver.search())
            model.open(root: "/project", path: "raw", accessLease: nil)
            wait("raw retry fixture open") { !model.busy && model.page != nil }
            model.findOptions = rawFindOptions; model.fileQuery = rawFindNeedle; model.find()
            wait("raw retry fixture first hit") { !model.busy && model.selectedHitIndex == 0 }
            let retained = model.source, selection = model.currentByteSelection
            if malformed { driver.reject() } else { driver.pause() }
            model.moveHit(backwards: false)
            if malformed {
                wait("malformed byte receipt did not drain") { !model.busy }
            } else {
                wait("byte worker did not pause") { driver.entered.wait(timeout: .now()) == .success }
                model.cancel()
            }
            check(model.findReport == nil && model.matchHex == nil && !model.canMoveHit
                && model.source === retained && model.currentByteSelection?.id == selection?.id
                && model.rawHitEvidence?.originalHex == rawFindNeedle && model.nativeSelectionRange == nil,
                "failed/canceled raw replacement changed accepted source or retained old result authority")
            model.find()
            if !malformed { driver.gate.signal() }
            wait("raw search did not recover after refusal/cancel") {
                !model.busy && model.findReport?.generation == 3 && model.selectedHitIndex == 0
            }
            check(!driver.log.contains("hit:2:0") && model.currentByteSelection?.start == 1,
                  "late raw replacement activated stale byte coordinates")
            model.fileQuery = "0x00"
            model.find()
            check(model.findReport == nil && model.rawHitEvidence != nil && !model.busy
                && model.notice.contains("complete hexadecimal byte pairs"),
                "invalid hex dispatch discarded accepted evidence or searched text instead")
            model.close()
            wait("raw retry reader retirement") { driver.log.contains("close:7") }
        }
    }
}
