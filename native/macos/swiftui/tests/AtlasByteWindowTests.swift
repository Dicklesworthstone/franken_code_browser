// Original-byte presentation regressions. Injected page receipts exercise the
// production decoder and model; Rust decoding and physical Mac UI need their
// independent execution lanes.
import Foundation
import Dispatch

private enum RetainedByteWindowFixture {
    static let path = "/project/raw"
    static let pageBytes = Int(AtlasReaderLimits.pageBytes)
    // A BOM at the beginning and CRLF across the first raw page boundary.
    static let bytes: [UInt8] = [0xef, 0xbb, 0xbf]
        + Array(repeating: 0x61, count: pageBytes - 4) + [13, 10] + Array("tail123".utf8)
    static func hex(_ bytes: some Sequence<UInt8>) -> String {
        bytes.map { String(format: "%02x", $0) }.joined()
    }
    static func json(_ packet: [String: Any]) -> String {
        String(decoding: try! JSONSerialization.data(withJSONObject: packet), as: UTF8.self)
    }
    static func header(_ command: String) -> [String: Any] {
        ["schema": "fcb.reader-session/1", "status": "ok", "command": command,
         "owner": "7", "file_id": "1", "source_revision": "1",
         "captured_bytes": String(bytes.count), "encoding": "utf8",
         "additional_source_bytes_read": "0", "native_presented": false,
         "path": ["encoding": "unix-bytes", "hex": hex(path.utf8), "display": path],
         "capture_origin": "regular-file-observation-not-atomic"]
    }
    static func page(offset: UInt64, count: UInt64, byteWindow: Bool = true) -> [String: Any] {
        let end = min(UInt64(bytes.count), offset + count)
        let textStart = offset < 3 ? min(3, end) : offset
        let textEnd = end == UInt64(pageBytes) ? end - 1 : end
        let textBytes = bytes[Int(textStart)..<Int(textEnd)]
        var packet = header("window")
        packet["text_kind"] = "logical-captured-text-not-shaped"
        packet["requested_original_range"] = ["start": String(offset), "end": String(end)]
        packet["visible_range"] = ["start": String(textStart), "end": String(textEnd)]
        packet["range_limited"] = false
        packet["boundaries_adjusted"] = offset != textStart || end != textEnd
        packet["first_physical_line"] = NSNull()
        packet["text"] = String(decoding: textBytes, as: UTF8.self)
        packet["original_hex"] = hex(textBytes)
        packet["has_replacements"] = false
        packet["next_offset"] = textEnd < UInt64(bytes.count) ? String(textEnd) as Any : NSNull()
        packet["selection"] = NSNull()
        if byteWindow {
            packet["byte_window"] = ["original_range": ["start": String(offset), "end": String(end)],
                "original_hex": hex(bytes[Int(offset)..<Int(end)]),
                "next_offset": offset < end && end < UInt64(bytes.count) ? String(end) as Any : NSNull()]
        }
        return packet
    }
}

private final class RetainedByteWindowGate: @unchecked Sendable {
    private let lock = NSLock()
    private let semaphore = DispatchSemaphore(value: 0)
    private var didEnter = false
    var entered: Bool { lock.lock(); defer { lock.unlock() }; return didEnter }
    func wait() {
        lock.lock(); didEnter = true; lock.unlock()
        precondition(semaphore.wait(timeout: .now() + .seconds(5)) == .success)
    }
    func release() { semaphore.signal() }
}

private final class RetainedByteWindowProbe: @unchecked Sendable {
    private let lock = NSLock()
    private var offsets: [UInt64] = []
    private var failure = false
    private var gate: RetainedByteWindowGate?
    private var active = 0
    private var closed = false
    let includesByteWindow: Bool
    init(includesByteWindow: Bool = true) { self.includesByteWindow = includesByteWindow }
    var requestedOffsets: [UInt64] { lock.lock(); defer { lock.unlock() }; return offsets }
    var activeReads: Int { lock.lock(); defer { lock.unlock() }; return active }
    var didClose: Bool { lock.lock(); defer { lock.unlock() }; return closed }
    func failNext() { lock.lock(); failure = true; lock.unlock() }
    func blockNext(_ value: RetainedByteWindowGate) { lock.lock(); gate = value; lock.unlock() }
    private func window(offset: UInt64, count: UInt64) -> String? {
        lock.lock()
        offsets.append(offset); active += 1
        let shouldFail = failure, pending = gate
        failure = false; gate = nil
        lock.unlock()
        defer { lock.lock(); active -= 1; lock.unlock() }
        pending?.wait()
        guard !shouldFail else { return nil }
        return RetainedByteWindowFixture.json(RetainedByteWindowFixture.page(
            offset: offset, count: count, byteWindow: includesByteWindow))
    }
    var transport: AtlasReaderTransport {
        .init(create: { 7 },
            open: { _, _, _ in RetainedByteWindowFixture.json(RetainedByteWindowFixture.header("info")) },
            window: { [self] _, offset, count in window(offset: offset, count: count) },
            lines: { _, _, _, _ in nil }, cancel: { _ in true },
            close: { [self] _ in lock.lock(); closed = true; lock.unlock(); return true },
            retirementFailed: { preconditionFailure("Unexpected byte-window retirement failure") })
    }
}

@MainActor enum AtlasByteWindowTests {
    private static var checks = 0
    private static func check(_ value: @autoclosure () -> Bool, _ label: String) {
        checks += 1; precondition(value(), label)
    }
    private static func rejects(_ label: String, _ work: () throws -> Void) {
        do { try work(); preconditionFailure("Accepted invalid byte window: " + label) }
        catch { checks += 1 }
    }
    private static func wait(_ label: String, _ ready: () -> Bool) {
        let deadline = Date().addingTimeInterval(5)
        while !ready(), Date() < deadline {
            _ = RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.005))
        }
        check(ready(), label)
    }
    private static func packet(start: UInt64, end: UInt64, hex: String, next: UInt64?) -> [String: Any] {
        ["original_range": ["start": String(start), "end": String(end)],
         "original_hex": hex, "next_offset": next.map { String($0) as Any } ?? NSNull()]
    }
    private static func wire(_ packet: [String: Any]) throws -> AtlasByteWindow.Wire {
        try JSONDecoder().decode(AtlasByteWindow.Wire.self,
            from: JSONSerialization.data(withJSONObject: packet))
    }
    private static func rowsAndRanges() throws {
        let first: [UInt8] = [0, 9, 10, 13, 31, 32, 33, 65, 90, 126, 127, 128, 255, 239, 187, 191]
        let bytes = first + Array("0123456789abcdef".utf8) + [255]
        let value = try AtlasByteWindow(start: 37, end: 70,
            originalHex: RetainedByteWindowFixture.hex(bytes), nextOffset: 70)
        check(value.count == 33 && value.rowCount == 3, "Rows must be bounded original bytes, not source lines")
        check(value.row(at: 0)?.offset == 37 && value.row(at: 0)?.bytes == first,
            "A nonaligned absolute start must not be rounded down")
        check(value.row(at: 0)?.hex == "00 09 0a 0d 1f 20 21 41 5a 7e 7f 80 ff ef bb bf",
            "Hex row omitted or reordered control or encoding bytes")
        check(value.row(at: 0)?.ascii == "..... !AZ~......", "ASCII gutter interpreted non-ASCII or control bytes")
        check(value.row(at: 1)?.offset == 53 && value.row(at: 1)?.ascii == "0123456789abcdef",
            "The second row did not keep its original offset")
        check(value.row(at: 2)?.offset == 69 && value.row(at: 2)?.hex == "ff",
            "A short final row must not invent padding bytes")
        check(value.row(at: -1) == nil && value.row(at: 3) == nil && value.row(at: Int.max) == nil,
            "Out-of-range row access must refuse before offset arithmetic")
        check(value.sliceHex(start: 42, end: 46) == "2021415a", "Copy used formatted columns instead of byte offsets")
        check(value.sliceHex(start: 37, end: 37) == "" && value.sliceHex(start: 70, end: 70) == "",
            "Valid empty ranges must remain empty")
        check(value.sliceHex(start: 36, end: 37) == nil && value.sliceHex(start: 69, end: 71) == nil
            && value.sliceHex(start: 46, end: 42) == nil, "A copy range escaped its admitted byte window")
        let hugeOffset = try AtlasByteWindow(start: UInt64.max - 2, end: UInt64.max,
            originalHex: "ff00", nextOffset: nil)
        check(hugeOffset.row(at: 0)?.offset == UInt64.max - 2
            && hugeOffset.sliceHex(start: UInt64.max - 1, end: UInt64.max) == "00",
            "Full-width offsets were truncated into native indices")
        let empty = try AtlasByteWindow(start: 9, end: 9, originalHex: "", nextOffset: nil)
        check(empty.count == 0 && empty.rowCount == 0 && empty.row(at: 0) == nil,
            "An empty window cannot invent a byte row")
        let maximum = try AtlasByteWindow(start: 0, end: 256 * 1024,
            originalHex: String(repeating: "00", count: 256 * 1024), nextOffset: nil)
        check(maximum.rowCount == 16 * 1024 && maximum.row(at: maximum.rowCount - 1)?.bytes.count == 16,
            "The largest admitted window lost its last bytes")
        for invalid in ["Ff", "f", "gg", "00 ", "００"] {
            rejects("noncanonical hex " + invalid) {
                _ = try AtlasByteWindow(start: 0, end: 1, originalHex: invalid, nextOffset: nil)
            }
        }
        rejects("reversed range") { _ = try AtlasByteWindow(start: 1, end: 0, originalHex: "", nextOffset: nil) }
        rejects("wrong hex length") { _ = try AtlasByteWindow(start: 0, end: 2, originalHex: "00", nextOffset: nil) }
        rejects("next is not end") { _ = try AtlasByteWindow(start: 0, end: 1, originalHex: "00", nextOffset: 2) }
        rejects("empty range progresses") { _ = try AtlasByteWindow(start: 9, end: 9, originalHex: "", nextOffset: 9) }
        rejects("allocation bound") {
            _ = try AtlasByteWindow(start: 0, end: 256 * 1024 + 1,
                originalHex: String(repeating: "00", count: 256 * 1024 + 1), nextOffset: nil)
        }
    }
    private static func admission() throws {
        let bom = packet(start: 0, end: 4, hex: "efbbbf41", next: nil)
        let value = try AtlasByteWindow.decode(wire(bom), expectedStart: 0, expectedEnd: 4,
            sourceLength: 4, textStart: 3, textEnd: 4, textHex: "41")
        check(value.sliceHex(start: 0, end: 3) == "efbbbf", "Decoded text trimming erased the source BOM")
        let partial = try AtlasByteWindow.decode(wire(packet(start: 3, end: 7, hex: "d800de41", next: 7)),
            expectedStart: 3, expectedEnd: 7, sourceLength: 8,
            textStart: 2, textEnd: 6, textHex: "3dd800de")
        check(partial.originalHex == "d800de41" && partial.nextOffset == 7,
            "Raw ranges must preserve both partial UTF-16 units and their own next offset")
        let empty = try AtlasByteWindow.decode(wire(packet(start: 4, end: 4, hex: "", next: nil)),
            expectedStart: 4, expectedEnd: 4, sourceLength: 8, textStart: 4, textEnd: 4, textHex: "")
        check(empty.nextOffset == nil, "An empty observation does not prove forward progress")
        rejects("overlap disagrees") {
            _ = try AtlasByteWindow.decode(wire(packet(start: 0, end: 4, hex: "efbbbf42", next: nil)),
                expectedStart: 0, expectedEnd: 4, sourceLength: 4, textStart: 3, textEnd: 4, textHex: "41")
        }
        rejects("raw range differs from request") {
            _ = try AtlasByteWindow.decode(wire(bom), expectedStart: 1, expectedEnd: 4,
                sourceLength: 4, textStart: 3, textEnd: 4, textHex: "41")
        }
        rejects("raw range exceeds source") {
            _ = try AtlasByteWindow.decode(wire(bom), expectedStart: 0, expectedEnd: 4,
                sourceLength: 3, textStart: 0, textEnd: 0, textHex: "")
        }
        rejects("interior window hides remaining bytes") {
            _ = try AtlasByteWindow.decode(wire(bom), expectedStart: 0, expectedEnd: 4,
                sourceLength: 8, textStart: 3, textEnd: 4, textHex: "41")
        }
        rejects("EOF claims a next page") {
            _ = try AtlasByteWindow.decode(wire(packet(start: 0, end: 4, hex: "efbbbf41", next: 4)),
                expectedStart: 0, expectedEnd: 4, sourceLength: 4, textStart: 3, textEnd: 4, textHex: "41")
        }
        let invalidOffsets: [Any] = ["00", "-1", "18446744073709551616", "", 0]
        for invalid in invalidOffsets {
            var changed = bom
            changed["original_range"] = ["start": invalid, "end": "4"]
            rejects("noncanonical wire offset") { _ = try wire(changed) }
        }
        var missingNext = bom; missingNext.removeValue(forKey: "next_offset")
        rejects("missing next-offset evidence") { _ = try wire(missingNext) }

        let info = try AtlasReaderInfo.decode(RetainedByteWindowFixture.json(RetainedByteWindowFixture.header("info")),
            handle: 7, path: RetainedByteWindowFixture.path)
        let pagePacket = RetainedByteWindowFixture.page(offset: 0, count: AtlasReaderLimits.pageBytes)
        let page = try AtlasReaderPage.decode(RetainedByteWindowFixture.json(pagePacket), info: info, request: .firstPage)
        check(page.start == 3 && page.end == AtlasReaderLimits.pageBytes - 1
            && page.byteWindow?.start == 0 && page.byteWindow?.end == AtlasReaderLimits.pageBytes,
            "Retained page conflated decoder-trimmed text and exact original-byte windows")
        let legacy = try AtlasReaderPage.decode(RetainedByteWindowFixture.json(
            RetainedByteWindowFixture.page(offset: 0, count: AtlasReaderLimits.pageBytes, byteWindow: false)),
            info: info, request: .firstPage)
        check(legacy.byteWindow == nil && legacy.text == page.text,
            "A legacy text page must not invent a raw window from trimmed bytes")
        var changed = pagePacket
        changed["byte_window"] = Self.packet(start: 0, end: 4, hex: "efbbbf41", next: 4)
        rejects("page accepts a short fabricated byte window") {
            _ = try AtlasReaderPage.decode(RetainedByteWindowFixture.json(changed), info: info, request: .firstPage)
        }
    }
    private static func navigationAndSelection() throws {
        let probe = RetainedByteWindowProbe()
        let reader = AtlasPagedReaderModel(transport: probe.transport)
        reader.open(root: "/project", path: "raw", accessLease: nil)
        wait("Retained byte reader did not open") { !reader.busy && reader.page != nil }
        let first = reader.page!, navigation = reader.navigation, source = reader.source
        check(!reader.canPreviousBytePage && reader.canNextBytePage, "BOM created a phantom previous byte page")
        check(reader.selectOriginalBytes(start: 0, end: 3, navigation: navigation, identity: first.identity),
            "The raw grid cannot select a stripped BOM")
        let selectionID = reader.currentByteSelection!.id, calls = probe.requestedOffsets.count
        reader.updateTextSelection(source: source!, navigation: navigation, range: nil)
        check(reader.currentByteSelection?.id == selectionID,
            "A hidden text view's empty callback discarded the retained raw selection")
        reader.updateTextSelection(source: source!, navigation: navigation, range: NSRange(location: 0, length: 0))
        check(reader.currentByteSelection?.id == selectionID,
            "Resetting native text selection discarded the retained raw selection")
        check(first.byteWindow?.sliceHex(start: 0, end: 3) == "efbbbf"
            && probe.requestedOffsets.count == calls, "Copying retained raw bytes performed another read")
        check(!reader.selectOriginalBytes(start: 0, end: 1, navigation: UUID(), identity: first.identity),
            "A stale grid callback borrowed the current capture")
        check(!reader.selectOriginalBytes(start: AtlasReaderLimits.pageBytes, end: AtlasReaderLimits.pageBytes + 1,
            navigation: navigation, identity: first.identity), "A grid selection escaped its rendered window")
        check(reader.currentByteSelection?.id == selectionID, "Refused selection destroyed the accepted range")

        probe.failNext(); reader.nextBytePage()
        wait("Failed raw navigation did not finish") { !reader.busy }
        check(reader.source === source && reader.navigation == navigation
            && reader.currentByteSelection?.id == selectionID,
            "Failed navigation replaced the retained source or original-byte selection")
        check(probe.requestedOffsets.last == AtlasReaderLimits.pageBytes,
            "Hex Next followed decoder-trimmed text instead of the raw endpoint")

        let gate = RetainedByteWindowGate(); probe.blockNext(gate)
        reader.nextBytePage()
        wait("Cancelable raw navigation did not enter") { gate.entered }
        reader.cancel()
        check(reader.source === source && reader.currentByteSelection?.id == selectionID,
            "Cancel discarded the accepted raw selection")
        gate.release()
        reader.offsetInput = "4"; reader.goToByte()
        wait("A replacement request did not drain canceled raw navigation") {
            !reader.busy && reader.page?.byteWindow?.start == 4 && probe.activeReads == 0
        }
        check(reader.currentByteSelection?.id == selectionID,
            "Same-capture paging lost the existing cross-page original range")
        check(!reader.selectOriginalBytes(start: 4, end: 5, navigation: navigation, identity: first.identity),
            "An old page callback selected bytes in the newer presentation")
        reader.previousBytePage()
        wait("Raw Previous did not return to byte zero") { !reader.busy && reader.page?.byteWindow?.start == 0 }
        reader.nextBytePage()
        wait("Raw Next did not reach its exact endpoint") {
            !reader.busy && reader.page?.byteWindow?.start == AtlasReaderLimits.pageBytes
        }
        check(probe.requestedOffsets.suffix(2).elementsEqual([0, AtlasReaderLimits.pageBytes]),
            "Raw paging introduced a decoder-boundary overlap or gap")
        reader.updateTextSelection(source: reader.source!, navigation: reader.navigation,
            range: NSRange(location: 0, length: 1))
        check(reader.currentByteSelection == nil && reader.hasTextSelectionIntent,
            "A new nonempty text intent did not replace the retained raw selection")
        reader.close()
        wait("Retained byte reader did not retire") { probe.didClose }
        check(reader.currentByteSelection == nil && !reader.canNextBytePage, "Closed reader retained byte actions")

        let oldProbe = RetainedByteWindowProbe(includesByteWindow: false)
        let oldReader = AtlasPagedReaderModel(transport: oldProbe.transport)
        oldReader.open(root: "/project", path: "raw", accessLease: nil)
        wait("Legacy retained reader did not open") { !oldReader.busy && oldReader.page != nil }
        check(oldReader.source != nil && !oldReader.canNextBytePage && !oldReader.canPreviousBytePage,
            "Legacy text receipt exposed fabricated Hex paging")
        oldReader.close()
        wait("Legacy retained reader did not retire") { oldProbe.didClose }
    }
    static func run() throws -> Int {
        try rowsAndRanges()
        try admission()
        try navigationAndSelection()
        return checks
    }
}
