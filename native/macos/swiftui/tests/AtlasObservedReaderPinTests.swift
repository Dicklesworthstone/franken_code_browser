import Foundation

/// Production ownership transfer exercised with the observed reader's existing
/// bounded transport fixture. No UI redraw or filesystem snapshot is simulated.
@main private enum AtlasObservedReaderPinTests {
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
    @MainActor private static func store() -> AtlasPinnedReaders<AtlasObservedReaderPresentation> {
        AtlasPinnedReaders(canFork: { $0.canPinToWorkspace },
            fork: { _ in preconditionFailure("Observed pins must not fork or reopen a source") },
            retire: { $0.close() })
    }
    @MainActor private static func presentation(_ probe: ObservedReaderProbe,
        root: String = "/repo", name: String = "large.log", access: AnyObject? = nil)
        throws -> AtlasObservedReaderPresentation {
        let input = try AtlasObservedReaderInput(root: root, relativePath: Array(name.utf8))
        let source = AtlasObservedReaderSource(input: input, project: UUID(), access: access)
        let result = AtlasObservedReaderPresentation(source: source, transport: probe.transport)
        result.model.pageBytes = 4
        return result
    }
    @MainActor private static func open(_ presentation: AtlasObservedReaderPresentation) async {
        presentation.start()
        await wait("Observed file did not open") { presentation.canPinToWorkspace }
    }
    @MainActor private static func pin(_ presentation: AtlasObservedReaderPresentation,
        in pins: AtlasPinnedReaders<AtlasObservedReaderPresentation>, root: String = "/repo") -> Bool {
        presentation.pinToWorkspace {
            pins.adopt($0, root: root, label: $0.source.input.displayPath)
        }
    }

    @MainActor static func main() async throws {
        try await exactTransferAndHistory()
        try await originalByteTransfer()
        try await refusalAndCapacity()
        try await grantRevocationAndDraining()
        print("Observed reader pin transfer: \(checks) checks passed")
    }

    @MainActor private static func exactTransferAndHistory() async throws {
        let probe = ObservedReaderProbe(), pins = store(), grant = NSObject()
        pins.bind(root: "/repo", accessIdentity: ObjectIdentifier(grant))
        let first = try presentation(probe, access: grant)
        await open(first)
        let firstPage = first.model.page!
        first.model.observe(offset: 4)
        await wait("Second observation did not arrive") { !first.model.busy && first.model.page?.observation.id == 2 }
        let selectedPage = first.model.page!, selectedSource = first.model.source!
        let navigation = first.model.navigation
        first.model.updateTextSelection(source: selectedSource, navigation: navigation,
            range: NSRange(location: 0, length: 3))
        await wait("Selected passage did not resolve") { first.model.canCopySelection && first.canPinToWorkspace }
        let selected = first.model.textSelection!
        first.model.searchText = "old"
        first.model.searchMode = .occurrences
        let reads = probe.windowOffsets, opens = probe.openCount, creates = probe.createCount

        check(pin(first, in: pins), "A ready observed reader transfers into a workspace pin")
        check(pins.selected?.reader === first && first.isWorkspacePinned && !first.canPinToWorkspace,
            "Pinning transfers the exact owner once instead of constructing another reader")
        first.dismiss() // The old sheet's delayed onDisappear.
        first.start() // A newly mounted pin's onAppear.
        check(!first.model.closed && first.model.page?.matches(selectedPage) == true,
            "Sheet dismissal and pin appearance preserve the exact observation")
        check(first.model.source === selectedSource && first.model.navigation == navigation
            && first.model.textSelection?.id == selected.id && first.model.canCopySelection,
            "Transfer preserves the source object, navigation and exact selected passage")
        check(first.model.canBack && first.model.searchText == "old" && first.model.searchMode == .occurrences,
            "Find input and retained observation history survive transfer")
        check(probe.windowOffsets == reads && probe.openCount == opens && probe.createCount == creates,
            "Pin transfer and remount perform no payload read, file open or owner allocation")

        pins.bind(root: "/repo", accessIdentity: ObjectIdentifier(grant))
        check(pins.selected?.reader === first && !first.model.closed,
            "Catalog refresh under the same root and grant preserves the pin")
        probe.setContent("new\n")
        let current = try presentation(probe, name: "another.log", access: grant)
        await open(current)
        check(current.model.page?.text == "new\n" && first.model.page?.text == "old\n",
            "New source observations cannot change the pinned accepted bytes")
        let originalOwner = try await first.model.withRetainedObservation(selectionID: selected.id,
            observation: selected.observation) { $0 }
        check(originalOwner == selectedPage.observation.identity.owner,
            "Keeping a selected passage still leases its original observed owner after pinning")
        first.model.back()
        await wait("Pinned Back did not restore its observation") {
            !first.model.busy && first.model.page?.observation.id == firstPage.observation.id
        }
        check(first.model.page?.matches(firstPage) == true && first.model.page?.text == "old\n",
            "Back restores retained bytes after the live source has changed")
        check(probe.windowOffsets.count == reads.count + 1 && probe.restoreCount == 1,
            "Pinned Back makes no new source read")
        first.model.forward()
        await wait("Pinned Forward did not restore") { !first.model.busy && first.model.page?.observation.id == 2 }
        check(first.model.page?.matches(selectedPage) == true, "Forward restores the selected observation")

        check(pin(current, in: pins), "A second observed owner can be pinned independently")
        let selectedID = pins.selectedID!
        let firstID = pins.entries.first { $0.reader === first }!.id
        pins.select(firstID); first.dismiss(); pins.select(selectedID); current.dismiss()
        check(!first.model.closed && !current.model.closed && probe.createCount == 2,
            "Switching pin tabs never retires or reopens either owner")
        pins.close(firstID)
        await wait("First pin did not retire") { probe.closedCount == 1 }
        check(first.model.closed && !current.model.closed && current.model.page?.text == "new\n",
            "Closing one pin leaves the other observation and file authority intact")
        pins.close(firstID)
        check(probe.closedCount == 1 && pins.selectedID == selectedID,
            "Repeated close cannot affect the surviving pin")
        pins.closeAll()
        await wait("Surviving pin did not retire") { probe.closedCount == 2 }
    }

    @MainActor private static func originalByteTransfer() async throws {
        let probe = ObservedReaderProbe(firstUTF8WindowBytes: Array("old\n".utf8)), pins = store()
        pins.bind(root: "/repo")
        let source = try presentation(probe)
        await open(source)
        let observation = source.model.page!.observation, navigation = source.model.navigation
        check(source.model.selectOriginalBytes(start: 1, end: 3, navigation: navigation,
            observation: observation), "The original byte window accepts an exact raw selection")
        let selected = source.model.currentByteSelection!
        check(pin(source, in: pins), "A reader with selected original bytes can transfer")
        source.dismiss(); source.start()
        check(source.model.currentByteSelection == selected
            && source.model.selectedOriginalHex(selectionID: selected.id) == "6c64"
            && source.model.textSelection == nil && probe.openCount == 1,
            "Transfer preserves original-byte selection identity without inventing a text selection or reopening")
        pins.closeAll()
        await wait("Raw-selection pin did not retire") { probe.closedCount == 1 }
    }

    @MainActor private static func refusalAndCapacity() async throws {
        let probe = ObservedReaderProbe(), pins = store()
        pins.bind(root: "/repo")
        let first = try presentation(probe)
        var admissionCalls = 0
        check(!first.pinToWorkspace { _ in admissionCalls += 1; return true } && admissionCalls == 0,
            "An unopened reader cannot invoke ownership admission")
        await open(first)
        check(!pin(first, in: pins, root: "/stale") && !first.isWorkspacePinned && first.model.canCopy,
            "Stale-root refusal leaves ownership and the accepted source with the sheet")
        check(!first.pinToWorkspace { _ in false } && !first.isWorkspacePinned && !first.model.closed,
            "Refused transfer cannot orphan or close the caller's source")
        let gate = ObservedReaderGate(); probe.block(4, on: gate)
        first.model.observe(offset: 4)
        await wait("Busy pin refusal never entered its read") { gate.entered }
        check(!pin(first, in: pins) && pins.entries.isEmpty && !first.isWorkspacePinned,
            "An entered reader operation cannot be transferred during publication")
        gate.release()
        await wait("Busy source failed to finish") { first.canPinToWorkspace }
        check(pin(first, in: pins), "The same source can transfer after its operation drains")
        check(!pin(first, in: pins) && pins.entries.count == 1,
            "A duplicate transfer cannot create a second owner of one presentation")

        let second = try presentation(probe, name: "second.log")
        await open(second)
        check(pin(second, in: pins), "Two observed pin slots are admitted")
        let current = try presentation(probe, name: "current.log")
        await open(current)
        check(!pin(current, in: pins) && !current.isWorkspacePinned && current.model.canCopy,
            "A full pin store leaves the current reader usable and untransferred")
        let replacement = try presentation(probe, name: "replacement.log")
        await open(replacement)
        check(probe.createCount == 4, "Two pins leave room for current and replacement observed owners")
        let overLimit = try presentation(probe, name: "over-limit.log")
        overLimit.start()
        await wait("Over-limit open did not report refusal") { !overLimit.model.busy }
        check(probe.createCount == 4 && overLimit.model.page == nil && !overLimit.canPinToWorkspace,
            "A fifth observed owner remains refused by native-owner admission")
        overLimit.close(); replacement.dismiss(); current.dismiss()
        check(!first.model.closed && !second.model.closed,
            "Closing untransferred readers cannot retire accepted pins")
        pins.closeAll()
        await wait("Capacity test owners did not drain") { probe.closedCount == 4 }

        let selectedInput = try AtlasObservedReaderInput(selectedFile: Array("/large.log".utf8))
        let selectedSource = try AtlasObservedReaderSource(selectedFile: selectedInput, access: nil)
        let standalone = AtlasObservedReaderPresentation(source: selectedSource, transport: probe.transport)
        standalone.model.pageBytes = 4
        try await standalone.prepareSelectedFile()
        check(!standalone.canPinToWorkspace && !pin(standalone, in: pins),
            "A standalone file selection does not acquire workspace/project authority")
        standalone.dismiss()
        await wait("Standalone observed owner did not close") { probe.closedCount == 5 }
    }

    @MainActor private static func grantRevocationAndDraining() async throws {
        let probe = ObservedReaderProbe(), pins = store(), grant = NSObject(), replacementGrant = NSObject()
        pins.bind(root: "/repo", accessIdentity: ObjectIdentifier(grant))
        let first = try presentation(probe, access: grant)
        await open(first)
        check(pin(first, in: pins), "Grant-scoped observed source transfers")
        let gate = ObservedReaderGate(); probe.block(4, on: gate)
        first.model.observe(offset: 4)
        await wait("Pinned read did not enter") { gate.entered }
        pins.bind(root: "/repo", accessIdentity: ObjectIdentifier(replacementGrant))
        check(pins.entries.isEmpty && first.model.closed && first.model.page == nil,
            "Replacing the grant at the same path synchronously withdraws every old pin")
        first.dismiss(); first.start()
        check(probe.createCount == 1 && first.model.closed,
            "Delayed disappearance or appearance cannot resurrect revoked authority")
        gate.release()
        await wait("Revoked pin's worker did not drain") { probe.closedCount == 1 }
        check(first.model.page == nil && first.model.closed,
            "A valid late read cannot publish after the owning grant was revoked")

        let next = try presentation(probe, access: replacementGrant)
        await open(next)
        check(pin(next, in: pins), "A new explicitly authorized source can use the drained slot")
        pins.bind(root: "/different", accessIdentity: ObjectIdentifier(replacementGrant))
        check(pins.entries.isEmpty && next.model.closed,
            "A different root withdraws its observed pins even with the same access object")
        await wait("Changed-root owner did not close") { probe.closedCount == 2 }
    }
}
