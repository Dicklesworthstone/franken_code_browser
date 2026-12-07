import Foundation

/// Add byte receipts around the existing observation probe so lifecycle tests
/// exercise the production model, cancellation lane and retained-history checks.
private enum ObservedByteWindowFixture {
    static func addWindow(_ json: String?) throws -> String? {
        guard let json, let data = json.data(using: .utf8),
              var object = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw AtlasObservedReaderError.invalidResponse
        }
        guard object["status"] as? String == "ok" else { return json }
        guard let range = object["requested_visible_range"] as? [String: String],
              let start = range["start"].flatMap(UInt64.init),
              let end = range["end"].flatMap(UInt64.init),
              let length = (object["observed_length"] as? String).flatMap(UInt64.init),
              let originalHex = object["original_hex"] as? String else {
            throw AtlasObservedReaderError.invalidResponse
        }
        var window: [String: Any] = [
            "original_range": range, "original_hex": originalHex, "next_offset": NSNull()
        ]
        if start < end && end < length { window["next_offset"] = String(end) }
        object["byte_window"] = window

        // Text excludes a leading BOM; its byte receipt must retain it.
        if start == 0 && originalHex == "efbbbf0a" {
            object["visible_range"] = ObservedReaderFixture.range(3, end)
            object["text"] = "\n"; object["original_hex"] = "0a"
            object["boundaries_adjusted"] = true
        }
        // A CR at the requested end can belong to a CRLF crossing that end.
        // The admitted raw window still owns the CR, even when text omits it.
        if start == 4 && originalHex == "6f6c640d" {
            object["visible_range"] = ObservedReaderFixture.range(start, end - 1)
            object["text"] = "old"; object["original_hex"] = "6f6c64"
            object["next_offset"] = String(end - 1)
            object["boundaries_adjusted"] = true
        }
        return try ObservedReaderFixture.encode(object)
    }

    static func transport(_ probe: ObservedReaderProbe) -> AtlasObservedReaderTransport {
        let base = probe.transport
        return .init(create: base.create, open: base.open, info: base.info,
            window: { owner, request, flag in
                try addWindow(base.window(owner, request, flag))
            },
            retained: { owner, id in try addWindow(base.retained(owner, id)) },
            copy: base.copy, cancel: base.cancel, close: base.close,
            retirementFailed: base.retirementFailed)
    }
}

@MainActor enum AtlasObservedReaderByteWindowTests {
    private static var checks = 0
    private static func check(_ value: @autoclosure () -> Bool, _ label: String) {
        precondition(value(), label); checks += 1
    }
    private static func rejects(_ body: () throws -> Void) {
        do { try body(); preconditionFailure("Invalid observed byte witness was accepted") }
        catch AtlasObservedReaderError.invalidResponse { checks += 1 }
        catch { preconditionFailure("Unexpected byte-witness error: \(error)") }
    }
    private static func wait(_ label: String, _ ready: () -> Bool) async {
        for _ in 0..<4_000 {
            if ready() { return }
            try? await Task.sleep(nanoseconds: 1_000_000)
        }
        preconditionFailure(label)
    }
    private static func makeInput() throws -> AtlasObservedReaderInput {
        try .init(root: "/repo", relativePath: Array("raw.bin".utf8))
    }

    private static func wireAdmission() throws {
        let input = try makeInput(), request = try AtlasObservedReaderRequest(offset: 0, bytes: 4)
        let original = ObservedReaderFixture.page(41, input, 1, request,
            text: "\u{feff}\n", originalHex: "efbbbf0a")
        let json = try ObservedByteWindowFixture.addWindow(ObservedReaderFixture.encode(original))!
        let page = try AtlasObservedReaderPage.decode(json, handle: 41, input: input, request: request)
        check(page.visibleRange.start == 3 && page.visibleRange.end == 4
            && page.text == "\n" && page.originalHex == "0a",
            "Text keeps its decoded boundary independently of the raw witness")
        check(page.byteWindow?.start == 0 && page.byteWindow?.end == 4
            && page.byteWindow?.originalHex == "efbbbf0a" && page.byteWindow?.nextOffset == 4,
            "An observed byte window includes every requested original byte, including the BOM")

        var object = try JSONSerialization.jsonObject(with: Data(json.utf8)) as! [String: Any]
        let restored = try AtlasObservedReaderPage.decode(
            ObservedReaderFixture.encode(ObservedReaderFixture.retained(object)),
            handle: 41, input: input, retained: page)
        check(restored.matches(page) && restored.byteWindow == page.byteWindow,
            "Retained observation history attests the identical raw witness without new source reads")

        var altered = ObservedReaderFixture.retained(object)
        var alteredWindow = altered["byte_window"] as! [String: Any]
        alteredWindow["original_hex"] = "ffbbbf0a"
        altered["byte_window"] = alteredWindow
        rejects {
            _ = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(altered),
                handle: 41, input: input, retained: page)
        }

        var trimmed = object
        trimmed["byte_window"] = ["original_range": ObservedReaderFixture.range(3, 4),
            "original_hex": "0a", "next_offset": "4"] as [String: Any]
        rejects {
            _ = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(trimmed),
                handle: 41, input: input, request: request)
        }
        object.removeValue(forKey: "byte_window")
        let legacy = try AtlasObservedReaderPage.decode(ObservedReaderFixture.encode(object),
            handle: 41, input: input, request: request)
        check(legacy.byteWindow == nil && legacy.text == page.text,
            "Legacy text receipts remain usable without inventing absent raw coverage")
    }

    private static func selectionAndNavigation() async throws {
        let probe = ObservedReaderProbe(firstUTF8WindowBytes: [0xef, 0xbb, 0xbf, 0x0a])
        probe.setContent("old\r")
        let reader = AtlasObservedReaderModel(transport: ObservedByteWindowFixture.transport(probe))
        reader.pageBytes = 4
        reader.open(.init(input: try makeInput(), project: UUID(), access: nil))
        await wait("Observed raw fixture did not open") { !reader.busy && reader.page != nil }
        let original = reader.page!, originalNavigation = reader.navigation
        let initialReads = probe.windowOffsets
        check(original.visibleRange.start == 3 && original.byteWindow?.start == 0
            && !reader.canPreviousBytePage && reader.canNextBytePage,
            "Leading decoder adjustment cannot create a previous raw page")
        check(reader.selectOriginalBytes(start: 0, end: 3, navigation: originalNavigation,
                observation: original.observation),
            "The raw grid can select a BOM omitted from decoded text")
        let selected = reader.currentByteSelection!
        check(reader.selectedOriginalHex(selectionID: selected.id) == "efbbbf"
            && probe.windowOffsets == initialReads && probe.copyCount == 0,
            "Selected original-byte copy uses the admitted witness without filesystem or copy RPC work")
        check(!reader.canCopySelection && reader.selectionForRetention == nil,
            "An observed raw selection cannot impersonate a resolved Unicode passage for Keep")
        check(!reader.selectOriginalBytes(start: 0, end: 1, navigation: UUID(),
                observation: original.observation)
            && !reader.selectOriginalBytes(start: 3, end: 5, navigation: originalNavigation,
                observation: original.observation)
            && !reader.selectOriginalBytes(start: 1, end: 1, navigation: originalNavigation,
                observation: original.observation)
            && reader.currentByteSelection?.id == selected.id,
            "Stale, empty and out-of-window grid callbacks cannot replace an accepted byte selection")
        check(reader.selectedOriginalHex(selectionID: UUID()) == nil,
            "A stale copy callback cannot borrow another selection")

        probe.failWindow("OBSERVED_READER_INVALID_RANGE")
        reader.nextBytePage()
        await wait("Failed raw navigation did not settle") { !reader.busy }
        check(reader.navigation == originalNavigation && reader.page?.matches(original) == true
            && reader.currentByteSelection?.id == selected.id
            && reader.selectedOriginalHex(selectionID: selected.id) == "efbbbf",
            "A refused observation preserves the accepted raw page and its exact selection")
        check(probe.windowOffsets.last == 4,
            "Next raw page starts at the raw next offset, not a text-derived offset")

        let gate = ObservedReaderGate()
        probe.block(4, on: gate); reader.nextBytePage()
        await wait("Cancelable raw navigation never entered") { gate.entered }
        check(reader.currentByteSelection?.id == selected.id
            && reader.selectedOriginalHex(selectionID: selected.id) == nil,
            "Pending navigation preserves selection metadata while disabling copy effects")
        reader.cancel()
        check(!reader.busy && reader.navigation == originalNavigation
            && reader.page?.matches(original) == true && reader.currentByteSelection?.id == selected.id
            && reader.selectedOriginalHex(selectionID: selected.id) == "efbbbf",
            "Cancellation immediately restores the accepted raw selection and local copy")
        gate.release()
        reader.nextBytePage()
        await wait("Fresh raw page did not replace the canceled operation") {
            !reader.busy && reader.page?.byteWindow?.start == 4 && probe.activeReads == 0
        }
        let second = reader.page!, secondNavigation = reader.navigation
        check(second.observation.id != original.observation.id && reader.currentByteSelection == nil
            && reader.selectedOriginalHex(selectionID: selected.id) == nil,
            "Successful observation navigation revokes the previous observation-bound byte selection")
        check(second.visibleRange.end == 7 && second.byteWindow?.end == 8
            && second.nextOffset == 7 && second.byteWindow?.nextOffset == 8,
            "Text and raw paging remain distinct when decoding trims the requested end")
        check(!reader.selectOriginalBytes(start: 4, end: 5, navigation: secondNavigation,
                observation: original.observation)
            && !reader.selectOriginalBytes(start: 4, end: 5, navigation: originalNavigation,
                observation: second.observation),
            "Both observation and presentation identity are required for a delayed grid callback")
        check(reader.selectOriginalBytes(start: 4, end: 5, navigation: secondNavigation,
                observation: second.observation),
            "The current accepted observation can grant a new contained byte selection")
        let secondSelection = reader.currentByteSelection!
        let beforeCopy = probe.windowOffsets
        check(reader.selectedOriginalHex(selectionID: secondSelection.id) == "6f"
            && probe.windowOffsets == beforeCopy && probe.copyCount == 0,
            "Copying the new raw selection remains local to its verified witness")

        reader.nextBytePage()
        await wait("Raw end was not used for the next page") {
            !reader.busy && reader.page?.byteWindow?.start == 8
        }
        let third = reader.page!
        check(probe.windowOffsets.last == 8 && reader.currentByteSelection == nil,
            "Next raw page neither duplicates decoder-trimmed bytes nor carries an old observation selection")
        reader.previousBytePage()
        await wait("Previous raw page did not use the raw start") {
            !reader.busy && reader.page?.byteWindow?.start == 4
        }
        check(probe.windowOffsets.suffix(2) == [8, 4],
            "Previous and Next use the requested byte page size and exact raw window bounds")
        let beforeHistory = probe.windowOffsets
        reader.back()
        await wait("History did not restore the retained raw witness") {
            !reader.busy && reader.page?.matches(third) == true
        }
        check(reader.page?.byteWindow == third.byteWindow && probe.windowOffsets == beforeHistory
            && probe.restoreCount == 1 && reader.currentByteSelection == nil,
            "Back restores exact observation bytes through retained history without a pathname reread")

        let current = reader.page!, navigation = reader.navigation
        check(reader.selectOriginalBytes(start: 8, end: 9, navigation: navigation,
                observation: current.observation), "History-restored raw selection remains available")
        let rawID = reader.currentByteSelection!.id
        reader.updateTextSelection(source: reader.source!, navigation: navigation, range: nil)
        check(reader.currentByteSelection?.id == rawID,
            "A cleared hidden native text selection does not erase an explicit raw selection")
        reader.updateTextSelection(source: reader.source!, navigation: navigation,
            range: NSRange(location: 0, length: 1))
        check(reader.currentByteSelection == nil && reader.hasTextSelectionIntent
            && reader.selectedOriginalHex(selectionID: rawID) == nil,
            "A new nonempty text intent explicitly replaces the raw selection")
        check(reader.selectOriginalBytes(start: 8, end: 9, navigation: navigation,
                observation: current.observation), "A fresh raw choice can replace text intent")
        reader.close()
        check(reader.currentByteSelection == nil && reader.page == nil
            && !reader.canNextBytePage && !reader.canPreviousBytePage
            && reader.selectedOriginalHex(selectionID: rawID) == nil,
            "Closing revokes all byte presentation and copy authority")
        await wait("Observed raw fixture did not retire") { probe.closedCount == probe.createCount }
    }

    private static func legacyConnection() async throws {
        let probe = ObservedReaderProbe()
        let reader = AtlasObservedReaderModel(transport: probe.transport)
        reader.pageBytes = 4
        reader.open(.init(input: try makeInput(), project: UUID(), access: nil))
        await wait("Legacy observed text fixture did not open") { !reader.busy && reader.page != nil }
        let page = reader.page!
        check(page.byteWindow == nil && page.text == "old\n" && reader.canNext
            && !reader.canPreviousBytePage && !reader.canNextBytePage,
            "A legacy connection keeps ordinary text navigation while Hex navigation remains unavailable")
        check(!reader.selectOriginalBytes(start: 0, end: 1, navigation: reader.navigation,
                observation: page.observation) && reader.currentByteSelection == nil,
            "A text-only receipt cannot grant raw selection coverage")
        reader.close()
        await wait("Legacy observed fixture did not retire") { probe.closedCount == probe.createCount }
    }

    static func run() async throws -> Int {
        checks = 0
        try wireAdmission()
        try await selectionAndNavigation()
        try await legacyConnection()
        return checks
    }
}
