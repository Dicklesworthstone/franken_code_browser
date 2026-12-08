import Foundation

@_silgen_name("observed_export_fixture_reset") private func reset()
@_silgen_name("observed_export_fixture_mode") private func mode(_ value: Int32)
@_silgen_name("observed_export_fixture_calls") private func calls() -> UInt32
@_silgen_name("observed_export_fixture_allocations") private func allocations() -> UInt32
@_silgen_name("observed_export_fixture_frees") private func frees() -> UInt32

@_cdecl("observed_export_fixture_cancel")
func cancelObservedExportFixture(_ context: UnsafeMutableRawPointer?) {
    guard let context else { preconditionFailure("The writer must retain its cancellation callback context") }
    Unmanaged<AtlasSearchCancellation>.fromOpaque(context).takeUnretainedValue().cancel()
}

@main private enum AtlasObservedReaderExportBridgeTests {
    static func main() throws {
        reset()
        let transport = AtlasObservedReaderExportTransport.native
        precondition(transport.domain == AtlasObservedReaderTransport.nativeDomain)
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: [0xff, 0x2e, 0x62])
        let handle: UInt64 = 0xfedcba9876543210, start: UInt64 = 0x0020000100000047
        let target = try AtlasObservedReaderExportTarget(
            identity: .init(owner: handle, file: 1, path: input.absolutePath, displayPath: "source"),
            authority: .init(input: input, project: UUID(), grant: nil), navigation: UUID(), origin: .range,
            start: start, end: start + (1 << 32), observedLengthHint: 0)
        let request = try AtlasObservedReaderExportRequest(target: target, destination: "/exports/bytes-é.bin")
        let expected = "{\"fixture\":\"export-effects-survive-cancel\"}"
        let first = try transport.save(handle, request, AtlasSearchCancellation())
        precondition(first == expected && calls() == 1 && allocations() == 1 && frees() == 1,
            "Full-width handle/range and borrowed UTF-8 destination cross the actual C ABI")
        mode(1)
        let late = AtlasSearchCancellation()
        let completed = try transport.save(handle, request, late)
        precondition(late.isCanceled && completed == expected && calls() == 2 && allocations() == frees(),
            "A late cancellation cannot suppress the writer's terminal receipt")
        let canceledBefore = AtlasSearchCancellation(); canceledBefore.cancel()
        do { _ = try transport.save(handle, request, canceledBefore); preconditionFailure("Canceled request entered C") }
        catch AtlasObservedReaderExportError.notStarted { }
        precondition(calls() == 2)
        for badMode: Int32 in [3, 4] {
            mode(badMode)
            do { _ = try transport.save(handle, request, AtlasSearchCancellation()); preconditionFailure("Invalid response admitted") }
            catch AtlasObservedReaderExportError.unverifiedOutcome { }
            precondition(allocations() == frees(), "Malformed and oversized replies are freed exactly once")
        }
        mode(2)
        let lost = try transport.save(handle, request, AtlasSearchCancellation())
        precondition(lost == nil && allocations() == frees(), "Missing delivery is left for uncertain-outcome handling")
        mode(5)
        let canceledAndLost = AtlasSearchCancellation()
        let lostAfterCancel = try transport.save(handle, request, canceledAndLost)
        precondition(canceledAndLost.isCanceled && lostAfterCancel == nil && calls() == 6,
            "Late cancellation plus missing delivery is not mislabeled as a pre-writer refusal")
        precondition(allocations() == frees())
        print("AtlasObservedReaderExportBridgeTests: ABI, cancellation and ownership checks passed")
    }
}
