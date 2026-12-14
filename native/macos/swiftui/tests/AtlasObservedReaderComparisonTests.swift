import Foundation

private enum ObservedComparisonFixture {
    static func source(_ selected: AtlasObservedReaderComparisonInput.Source) -> [String: Any] {
        let o = selected.observation
        var out = ObservedReaderFixture.common(o.identity.owner, selected.input, "compare-ranges")
        out["source_revision"] = String(o.id); out["observation"] = String(o.id)
        out["encoding"] = o.request.encoding.rawValue; out["encoding_basis"] = "explicit-for-this-observation"
        out["requested_offset"] = String(o.request.offset); out["requested_bytes"] = String(o.request.bytes)
        out["requested_visible_range"] = ObservedReaderFixture.range(o.requestedVisible.start, o.requestedVisible.end)
        out["requested_capture_range"] = ObservedReaderFixture.range(o.requestedCapture.start, o.requestedCapture.end)
        out["observed_length"] = String(o.observedLength)
        out["final_observed_length"] = o.finalObservedLength.map { String($0) as Any } ?? NSNull()
        out["captured_range"] = ObservedReaderFixture.range(o.capturedRange.start, o.capturedRange.end)
        out["captured_bytes"] = String(o.capturedRange.count); out["extent_sha256"] = o.extentSHA256
        out["consistency"] = o.consistency; out["requested_capture_filled"] = o.captureFilled
        out["whole_file_observed"] = o.wholeFileObserved
        out["observation_source_bytes_read"] = String(o.sourceBytesRead)
        out["observation_read_calls"] = String(o.readCalls)
        out["additional_source_bytes_read"] = "0"; out["additional_read_calls"] = "0"
        // Nested descriptors do not repeat a root response header.
        for key in ["schema", "status", "command", "native_presented"] { out.removeValue(forKey: key) }
        return out
    }

    static func receipt(_ request: AtlasObservedReaderComparisonRequest, partial: Bool = false) throws -> [String: Any] {
        let old = request.input.before, new = request.input.after
        let before = try AtlasObservedReaderComparedPassage.freeze(old)
        let after = try AtlasObservedReaderComparedPassage.freeze(new)
        let equal = before.window.originalHex == after.window.originalHex
        let empty = old.range.count == 0 && new.range.count == 0
        var out = ObservedReaderFixture.common(old.observation.identity.owner, old.input, "compare-ranges")
        out["comparison_scope"] = "retained-observed-ranges"
        out["before_input_range"] = ObservedReaderFixture.range(old.range.start, old.range.end)
        out["after_input_range"] = ObservedReaderFixture.range(new.range.start, new.range.end)
        out["comparison_owner"] = "9001"; out["comparison_generation"] = String(request.generation)
        out["comparison_complete"] = !partial
        out["comparison_quality"] = partial ? "edit-limit" : "exact"
        out["relation"] = partial ? "undetermined" : (equal ? "identical" : "different")
        out["coordinate_domain"] = "original-bytes-may-split-text"
        out["alignment_semantics"] = "deterministic-not-identity-proof"
        out["source_reopened"] = false; out["whole_file_comparison"] = false
        out["additional_source_bytes_read"] = "0"; out["additional_read_calls"] = "0"
        out["max_source_bytes"] = String(AtlasObservedReaderComparisonInput.maximumBytes)
        out["max_edit_distance"] = String(request.limits.edits); out["max_work"] = String(request.limits.work)
        out["work_units"] = "0"
        if partial { out["edit_distance"] = NSNull() }
        else { out["edit_distance"] = String(equal ? 0 : old.range.count + new.range.count) }
        out["before_source"] = source(old); out["after_source"] = source(new)
        let spans: [[String: Any]] = empty ? [] : [[
            "span": "0", "kind": partial ? "unresolved" : (equal ? "equal" : "changed"),
            "before_range": ObservedReaderFixture.range(old.range.start, old.range.end),
            "after_range": ObservedReaderFixture.range(new.range.start, new.range.end)]]
        out["total_spans"] = String(spans.count); out["spans"] = spans
        return out
    }

    static func withByteWindow(_ json: String?) throws -> String? {
        guard let json else { return nil }
        var value = try JSONSerialization.jsonObject(with: Data(json.utf8)) as! [String: Any]
        value["byte_window"] = ["original_range": value["visible_range"]!,
            "original_hex": value["original_hex"]!, "next_offset": value["next_offset"]!]
        return try ObservedReaderFixture.encode(value)
    }

    static func input(before: String = "old\n", after: String = "new\n",
        encoding: AtlasObservedReaderEncoding = .utf8, beforeRange: AtlasObservedByteRange? = nil,
        afterRange: AtlasObservedByteRange? = nil) throws -> AtlasObservedReaderComparisonInput {
        func selected(_ owner: UInt64, _ text: String, _ range: AtlasObservedByteRange?) throws
            -> AtlasObservedReaderComparisonInput.Source {
            let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.log".utf8))
            let bytes = AtlasObservedReaderSearchRequest.originalBytes(text, encoding: encoding)
            let request = try AtlasObservedReaderRequest(offset: 0, bytes: UInt64(max(4, bytes.count)), encoding: encoding)
            let wire = ObservedReaderFixture.page(owner, input, 1, request, length: UInt64(bytes.count),
                text: text, originalHex: ObservedReaderFixture.hex(bytes))
            let page = try AtlasObservedReaderPage.decode(
                withByteWindow(ObservedReaderFixture.encode(wire)), handle: owner, input: input, request: request)
            return try .init(input: input, page: page,
                range: range ?? AtlasObservedByteRange(start: 0, end: UInt64(bytes.count)))
        }
        return try .init(domain: UUID(), before: selected(41, before, beforeRange), after: selected(42, after, afterRange))
    }
}

private final class ObservedComparisonProbe: @unchecked Sendable {
    let readers = ObservedReaderProbe()
    let domain = UUID()
    private let lock = NSLock()
    private var requests: [AtlasObservedReaderComparisonRequest] = []
    private var nextGate: ObservedReaderGate?
    private var nextFailure = false
    private var partial = false
    var submitted: [AtlasObservedReaderComparisonRequest] { lock.lock(); defer { lock.unlock() }; return requests }
    func block(_ gate: ObservedReaderGate) { lock.lock(); nextGate = gate; lock.unlock() }
    func refuse() { lock.lock(); nextFailure = true; lock.unlock() }
    func setPartial(_ value: Bool) { lock.lock(); partial = value; lock.unlock() }

    var transport: AtlasObservedReaderTransport {
        let base = readers.transport
        return AtlasObservedReaderTransport(create: base.create, open: base.open, info: base.info,
            window: { owner, request, cancellation in
                try ObservedComparisonFixture.withByteWindow(base.window(owner, request, cancellation))
            }, retained: base.retained, copy: base.copy, cancel: base.cancel, close: base.close,
            retirementFailed: base.retirementFailed, search: base.search, lines: base.lines,
            position: base.position, resolveSelection: base.resolveSelection, tail: base.tail,
            domain: domain, compareRanges: { request in try self.compare(request) })
    }
    private func compare(_ request: AtlasObservedReaderComparisonRequest) throws -> String? {
        lock.lock()
        requests.append(request)
        let gate = nextGate, failure = nextFailure, isPartial = partial
        nextGate = nil; nextFailure = false
        lock.unlock()
        gate?.wait() // Deliberately returns a valid late receipt after cancellation.
        if failure { throw AtlasObservedReaderError.engine("OBSERVED_READER_OBSERVATION_UNAVAILABLE") }
        return try ObservedReaderFixture.encode(ObservedComparisonFixture.receipt(request, partial: isPartial))
    }
}

@main private enum AtlasObservedReaderComparisonTests {
    @MainActor private static var checks = 0
    @MainActor private static func check(_ value: Bool, _ message: String) {
        precondition(value, message); checks += 1
    }
    @MainActor private static func wait(_ message: String, _ ready: () -> Bool) async {
        for _ in 0..<4_000 {
            if ready() { return }
            try? await Task.sleep(nanoseconds: 1_000_000)
        }
        preconditionFailure(message)
    }

    @MainActor static func main() async throws {
        try admissionAndByteBoundaries()
        try await frozenLifecycleAndCancellation()
        print("Observed passage comparison: \(checks) checks passed")
    }

    @MainActor private static func admissionAndByteBoundaries() throws {
        let input = try ObservedComparisonFixture.input()
        let request = AtlasObservedReaderComparisonRequest(input: input, generation: 7, limits: .init())
        let original = try ObservedComparisonFixture.receipt(request)
        let decoded = try AtlasObservedReaderComparisonReport.decode(ObservedReaderFixture.encode(original), request: request)
        check(decoded.before.window.originalHex == "6f6c640a" && decoded.after.window.originalHex == "6e65770a"
            && decoded.before.text == "old\n" && decoded.changes.count == 1,
            "Accepted comparison retains exact old/new bytes and only independently qualified text")

        func rejects(_ mutate: (inout [String: Any]) -> Void, _ message: String) throws {
            var value = original; mutate(&value)
            do {
                _ = try AtlasObservedReaderComparisonReport.decode(ObservedReaderFixture.encode(value), request: request)
                preconditionFailure(message)
            } catch AtlasObservedReaderError.invalidResponse { checks += 1 }
        }
        try rejects({ $0["comparison_generation"] = "8" }, "A different generation was admitted")
        try rejects({ $0["whole_file_comparison"] = true }, "A passage became a whole-file comparison")
        try rejects({ $0["additional_read_calls"] = "1" }, "Comparison performed an additional source read")
        try rejects({ value in
            var source = value["before_source"] as! [String: Any]; source["observation"] = "2"; value["before_source"] = source
        }, "A different retained observation was admitted")
        try rejects({ value in
            var source = value["after_source"] as! [String: Any]; source["extent_sha256"] = String(repeating: "b", count: 64)
            value["after_source"] = source
        }, "A different extent witness was admitted")
        try rejects({ value in
            var source = value["after_source"] as! [String: Any]; source["additional_source_bytes_read"] = "1"
            value["after_source"] = source
        }, "Nested source I/O escaped validation")
        try rejects({ value in
            var spans = value["spans"] as! [[String: Any]]
            spans[0]["kind"] = "equal"; value["spans"] = spans
            value["relation"] = "identical"; value["edit_distance"] = "0"
        }, "Equal spans with different frozen bytes were accepted")
        try rejects({ value in
            var spans = value["spans"] as! [[String: Any]]
            spans[0]["before_range"] = ObservedReaderFixture.range(1, 4); value["spans"] = spans
        }, "A partition gap was accepted")
        try rejects({ $0["max_source_bytes"] = "1048576" }, "A larger retention bound was accepted")

        let partialUTF8 = try ObservedComparisonFixture.input(before: "éZ\n", after: "êZ\n",
            beforeRange: .init(start: 1, end: 2), afterRange: .init(start: 1, end: 2))
        let oldFragment = try AtlasObservedReaderComparedPassage.freeze(partialUTF8.before)
        check(oldFragment.text == nil && oldFragment.window.originalHex == "a9",
            "A selected UTF-8 continuation byte remains exact original bytes without invented text")
        let utf16 = try ObservedComparisonFixture.input(before: "A😀B", after: "A😀C", encoding: .utf16le)
        let fullUTF16 = try AtlasObservedReaderComparedPassage.freeze(utf16.before)
        let halfUTF16 = try fullUTF16.portion(.init(start: 3, end: 5))
        check(fullUTF16.text == "A😀B" && halfUTF16.text == nil && halfUTF16.window.originalHex == "d800",
            "UTF-16 code-unit and surrogate fragments stay hex while the verified complete passage remains text")
        let empty = try ObservedComparisonFixture.input(beforeRange: .init(start: 4, end: 4),
            afterRange: .init(start: 4, end: 4))
        let emptyRequest = AtlasObservedReaderComparisonRequest(input: empty, generation: 1, limits: .init())
        let emptyReport = try AtlasObservedReaderComparisonReport.decode(
            ObservedReaderFixture.encode(ObservedComparisonFixture.receipt(emptyRequest)), request: emptyRequest)
        check(emptyReport.spans.isEmpty && emptyReport.relation == "identical" && emptyReport.before.window.count == 0,
            "Known empty points are a valid empty partition, without claiming unobserved bytes")

        let changedPrefix = try AtlasObservedReaderComparisonInput.Source(input: input.before.input,
            page: input.before.page, range: .init(start: 0, end: 3))
        do {
            _ = try AtlasObservedReaderComparisonInput.Source(input: changedPrefix.input,
                page: changedPrefix.page, range: .init(start: 0, end: 5))
            preconditionFailure("Decoder-only or unretained bytes became comparison input")
        } catch AtlasObservedReaderError.invalidInput { checks += 1 }
    }

    @MainActor private static func frozenLifecycleAndCancellation() async throws {
        let probe = ObservedComparisonProbe()
        let sourceInput = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.log".utf8))
        let old = AtlasObservedReaderModel(transport: probe.transport)
        let new = AtlasObservedReaderModel(transport: probe.transport)
        old.pageBytes = 4; new.pageBytes = 4
        old.open(.init(input: sourceInput, project: UUID(), access: NSObject()))
        await wait("Before observation did not arrive") { old.canCompareObservedPassages }
        probe.readers.setContent("new\n")
        new.open(.init(input: sourceInput, project: UUID(), access: NSObject()))
        await wait("After observation did not arrive") { new.canCompareObservedPassages }
        old.updateTextSelection(source: old.source!, navigation: old.navigation, range: NSRange(location: 0, length: 3))
        new.updateTextSelection(source: new.source!, navigation: new.navigation, range: NSRange(location: 0, length: 3))
        await wait("Both text selections did not resolve") { old.canCopySelection && new.canCopySelection
            && old.canCompareObservedPassages && new.canCompareObservedPassages }
        let oldSelection = old.textSelection!.id, newSelection = new.textSelection!.id
        let selected = AtlasObservedReaderComparisonInput(before: old, after: new, selections: true)!
        check(selected.before.range.count == 3 && selected.after.range.count == 3,
            "Selection comparison freezes the entire resolved original intervals before the sheet runs")
        let initial = AtlasObservedReaderComparisonInput(before: old, after: new, selections: false)!
        let comparison = AtlasObservedReaderComparisonModel(input: initial, before: old, after: new)
        let offsets = probe.readers.windowOffsets, opens = probe.readers.openCount
        probe.setPartial(true)
        comparison.compare()
        await wait("Initial comparison did not finish") { !comparison.busy && comparison.report != nil }
        let accepted = comparison.report!
        check(accepted.generation == 1 && accepted.before.text == "old\n" && accepted.after.text == "new\n"
            && old.textSelection?.id == oldSelection && new.textSelection?.id == newSelection,
            "Comparing leaves both existing selections and independent owner pages intact")
        check(probe.readers.windowOffsets == offsets && probe.readers.openCount == opens,
            "Comparison cannot reopen a file or issue a source observation")

        let gate = ObservedReaderGate(); probe.block(gate)
        comparison.compare(refine: true)
        await wait("Refinement did not enter") { gate.entered }
        check(old.comparing && new.comparing && !old.canObserve && !new.canObserve,
            "The pair reserves both reader owners while foreign work is entered")
        comparison.cancel()
        comparison.compare(refine: true)
        check(comparison.busy && comparison.canceling && probe.submitted.count == 2,
            "Cancel/retry cannot release the pair before entered work drains")
        gate.release()
        await wait("Canceled refinement failed to drain") { !comparison.busy && !old.comparing && !new.comparing }
        check(comparison.report?.generation == accepted.generation
            && old.textSelection?.id == oldSelection && new.textSelection?.id == newSelection,
            "A valid late receipt cannot replace the accepted comparison or clear selections")

        let selectedComparison = AtlasObservedReaderComparisonModel(input: selected, before: old, after: new)
        selectedComparison.compare()
        await wait("A second sheet did not compare") { !selectedComparison.busy && selectedComparison.report != nil }
        check(selectedComparison.report?.generation == 3 && probe.submitted.map(\.generation) == [1, 2, 3],
            "Generations belong to the before reader across sheets and canceled attempts")
        check(old.selectOriginalBytes(start: 1, end: 3, navigation: old.navigation, observation: old.page!.observation)
            && new.selectOriginalBytes(start: 1, end: 3, navigation: new.navigation, observation: new.page!.observation),
            "Both owners still accept original-byte selections after comparison")
        let raw = AtlasObservedReaderComparisonInput(before: old, after: new, selections: true)!
        check(raw.before.range.start == 1 && raw.after.range.end == 3,
            "Raw selections retain byte coordinates without borrowing decoded text selection")

        probe.readers.setContent("now\n")
        old.observe(offset: 4)
        await wait("Before reader did not navigate") { !old.busy && old.page?.observation.id == 2 }
        let currentReads = probe.readers.windowOffsets
        probe.refuse()
        comparison.compare(refine: true)
        await wait("Unavailable refinement did not finish") { !comparison.busy }
        let attempted = probe.submitted.last!
        check(attempted.input.before.observation.id == initial.before.observation.id
            && attempted.input.before.range == initial.before.range
            && comparison.report?.generation == accepted.generation && probe.readers.windowOffsets == currentReads,
            "Refine reuses frozen observation IDs/ranges after navigation; unavailable history never becomes a live reread")
        check(comparison.report?.before.text == "old\n" && comparison.report?.after.text == "new\n",
            "Current content changes cannot replace the frozen bytes of an accepted comparison")

        let closingGate = ObservedReaderGate(); probe.block(closingGate)
        comparison.compare(refine: true)
        await wait("Close-race comparison did not enter") { closingGate.entered }
        old.close()
        check(new.comparing && probe.readers.closedCount == 0,
            "Closing one source retains both entered session leases until the pair worker drains")
        closingGate.release()
        await wait("Close-race comparison did not drain") { !comparison.busy && !new.comparing }
        await wait("Before owner did not retire after drain") { probe.readers.closedCount == 1 }
        check(comparison.report?.generation == accepted.generation && new.canCopy,
            "A valid late comparison cannot publish after either source closes; the surviving reader stays usable")
        new.close()
        await wait("Closed readers did not retire") { probe.readers.closedCount == 2 }
        check(!comparison.canCompare && comparison.report?.before.window.originalHex == "6f6c640a",
            "Closing source owners preserves the comparison and its exact copied bytes")
        comparison.select(0)
        await wait("Frozen span was unavailable after owner close") { !comparison.preparing && comparison.selectedSpanID == 0 }
        check(comparison.display?.before.text == "old\n" && comparison.display?.after.text == "new\n",
            "Both compared span presentations remain navigable without either source owner")
        comparison.compare(refine: true)
        check(!comparison.busy && comparison.report?.generation == accepted.generation,
            "A further attempt after close explicitly refuses while retaining the accepted report")
        comparison.close(); selectedComparison.close()
    }
}
