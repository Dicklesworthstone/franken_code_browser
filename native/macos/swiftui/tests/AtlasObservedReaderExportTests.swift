import Foundation
import Dispatch

// Production target, receipt, source lease and worker orchestration with
// injected transport only. Rust regressions own actual filesystem effects.
private func observedExportJSON(_ value: [String: Any]) throws -> String {
    String(decoding: try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]), as: UTF8.self)
}
private func observedExportReceipt(_ request: AtlasObservedReaderExportRequest,
    effect: AtlasObservedReaderExportEffect = .parentSynced, error: String? = nil,
    written: UInt64? = nil, read: UInt64? = nil,
    consistency: AtlasObservedReaderExportConsistency = .unchanged) -> [String: Any] {
    let target = request.target, complete = effect.complete
    let written = written ?? (complete ? target.byteCount : 0)
    let read = read ?? written, before = max(target.observedLengthHint, target.end)
    func path(_ bytes: [UInt8]) -> [String: String] {
        ["encoding": "unix-bytes", "hex": AtlasObservedReaderWire.hex(bytes), "display": "display is not identity"]
    }
    return ["schema": "fcb.observed-reader-export/1", "command": "export-range", "status": error == nil ? "ok" : "error",
        "owner": String(target.identity.owner), "file_id": String(target.identity.file), "export_observation": "42",
        "path": path(target.identity.path), "destination": path(Array(request.destination.utf8)),
        "original_range": ["start": String(target.start), "end": String(target.end)],
        "export_bytes": String(target.byteCount), "observed_length": String(before),
        "final_observed_length": consistency == .unavailable ? NSNull() : String(before) as Any,
        "consistency": consistency.rawValue, "source_bytes_read": String(read),
        "read_calls": String((read + 65_535) / 65_536), "write_calls": String((written + 65_535) / 65_536),
        "bytes_written": String(written),
        "written_sha256": effect == .none ? NSNull() : (written == 0
            ? AtlasObservedReaderExportReceipt.emptySHA256 : String(repeating: "a", count: 64)) as Any,
        "export_domain": "original-bytes", "source_reopened": false, "whole_file_immutable": false,
        "overwritten": false, "power_loss_qualified": false, "effect": effect.rawValue, "complete": complete,
        "error": error.map { ["code": $0, "next_action": "Inspect the destination before another explicit attempt."] as Any } ?? NSNull()]
}

private final class ObservedExportCalls: @unchecked Sendable {
    private let lock = NSLock()
    private var calls = 0
    func entered() { lock.lock(); calls += 1; lock.unlock() }
    var count: Int { lock.lock(); defer { lock.unlock() }; return calls }
}

@main private enum AtlasObservedReaderExportTests {
    @MainActor private static var checks = 0
    @MainActor private static func check(_ condition: Bool, _ label: String) {
        precondition(condition, label); checks += 1
    }
    @MainActor private static func wait(_ label: String, _ ready: () -> Bool) async {
        for _ in 0..<4_000 {
            if ready() { return }
            try? await Task.sleep(nanoseconds: 1_000_000)
        }
        preconditionFailure(label)
    }
    @MainActor private static func rejected(_ request: AtlasObservedReaderExportRequest,
        _ object: [String: Any], _ label: String) throws {
        do {
            _ = try AtlasObservedReaderExportReceipt.decode(observedExportJSON(object), request: request)
            preconditionFailure(label)
        } catch AtlasObservedReaderExportError.unverifiedOutcome { checks += 1 }
    }
    @MainActor private static func target(start: UInt64, end: UInt64) throws -> AtlasObservedReaderExportTarget {
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: [0xff, 0x2e, 0x62, 0x69, 0x6e])
        return try .init(identity: .init(owner: 41, file: 1, path: input.absolutePath, displayPath: "binary source"),
            authority: .init(input: input, project: UUID(), grant: nil), navigation: UUID(), origin: .range,
            start: start, end: end, observedLengthHint: 16)
    }
    @MainActor private static func opened(_ probe: ObservedReaderProbe, domain: UUID,
                                         grant: String? = nil) async throws -> AtlasObservedReaderModel {
        var transport = probe.transport; transport.domain = domain
        let reader = AtlasObservedReaderModel(transport: transport)
        reader.pageBytes = 4
        let input = try AtlasObservedReaderInput(root: "/repo", relativePath: Array("large.bin".utf8))
        reader.open(.init(input: input, project: UUID(), access: grant.map { ObservedReaderGrant(probe, $0) }))
        await wait("initial observed page", { !reader.busy && reader.page != nil })
        return reader
    }

    @MainActor static func main() async throws {
        try targetsAndReceipts()
        try await lifecycleAndExclusivity()
        try await admissionAndUncertainDelivery()
        try await selectionAndNavigationIntent()
        print("AtlasObservedReaderExportTests: \(checks) checks passed")
    }

    @MainActor private static func targetsAndReceipts() throws {
        let far: UInt64 = (1 << 54) + 7
        let selected = try target(start: far, end: far + 33 * 1024 * 1024)
        check(selected.start == far && selected.byteCount > 32 * 1024 * 1024,
            "A cheap export intent spans retained windows and whole-reader limits without loading bytes")
        check(selected.end > selected.observedLengthHint, "An old length hint cannot forbid newly appended bytes")
        _ = try selected.replacingRange(start: UInt64.max - 3, end: UInt64.max)
        _ = try selected.replacingRange(start: 0, end: AtlasObservedReaderExportTarget.maximumBytes)
        for (start, end) in [(UInt64(9), UInt64(8)), (0, AtlasObservedReaderExportTarget.maximumBytes + 1)] {
            do { _ = try selected.replacingRange(start: start, end: end); preconditionFailure("Invalid range accepted") }
            catch AtlasObservedReaderError.invalidInput { checks += 1 }
        }
        for destination in ["", "relative", "/", "/tmp//out", "/tmp/../out", "/tmp/./out", "/tmp/out/", "/tmp/o\0ut"] {
            do { _ = try AtlasObservedReaderExportRequest(target: selected, destination: destination); preconditionFailure("Invalid destination accepted") }
            catch AtlasObservedReaderExportError.invalidInput { checks += 1 }
        }
        let request = try AtlasObservedReaderExportRequest(target: selected, destination: "/exports/bytes-é.bin")
        let object = observedExportReceipt(request)
        let receipt = try AtlasObservedReaderExportReceipt.decode(observedExportJSON(object), request: request)
        check(receipt.succeeded && receipt.complete && receipt.bytesWritten == selected.byteCount,
            "Far full-width ranges bind a separate fresh-read receipt")
        let changed = try AtlasObservedReaderExportReceipt.decode(observedExportJSON(observedExportReceipt(request,
            error: "OBSERVED_READER_EXPORT_SOURCE_CHANGED", consistency: .changed)), request: request)
        check(changed.complete && !changed.succeeded && changed.effect == .parentSynced,
            "Written completion and successful synchronization cannot hide changed source metadata")
        let unavailable = try AtlasObservedReaderExportReceipt.decode(observedExportJSON(observedExportReceipt(request,
            error: "OBSERVED_READER_EXPORT_METADATA_UNAVAILABLE", consistency: .unavailable)), request: request)
        check(unavailable.finalObservedLength == nil && unavailable.complete && !unavailable.succeeded,
            "Unavailable metadata preserves exact write effects without a consistency claim")
        var missingTimestamp = observedExportReceipt(request,
            error: "OBSERVED_READER_EXPORT_METADATA_UNAVAILABLE", consistency: .unavailable)
        missingTimestamp["final_observed_length"] = missingTimestamp["observed_length"]
        let partialMetadata = try AtlasObservedReaderExportReceipt.decode(observedExportJSON(missingTimestamp), request: request)
        check(partialMetadata.finalObservedLength == partialMetadata.observedLength && !partialMetadata.succeeded,
            "A known unchanged length can coexist with unavailable modification-time evidence")
        let shortRead = try AtlasObservedReaderExportReceipt.decode(observedExportJSON(observedExportReceipt(request,
            effect: .incomplete, error: "OBSERVED_READER_EXPORT_SHORT_READ", written: 4, read: 4,
            consistency: .shortRead)), request: request)
        check(shortRead.consistency == .shortRead && shortRead.bytesWritten == 4 && !shortRead.complete,
            "Early EOF preserves the observed written prefix without claiming a complete range")
        let canceled = try AtlasObservedReaderExportReceipt.decode(observedExportJSON(observedExportReceipt(request,
            effect: .incomplete, error: "OBSERVED_READER_EXPORT_CANCELED", written: 3, read: 65_536)), request: request)
        check(canceled.bytesWritten == 3 && canceled.sourceBytesRead == 65_536 && !canceled.complete,
            "A canceled read/write gap stays bounded by one chunk and preserves its written prefix")
        for effect in [AtlasObservedReaderExportEffect.written, .synced, .parentSynced] {
            let canceled = try AtlasObservedReaderExportReceipt.decode(observedExportJSON(observedExportReceipt(request,
                effect: effect, error: "OBSERVED_READER_EXPORT_CANCELED")), request: request)
            check(canceled.complete && canceled.bytesWritten == selected.byteCount && !canceled.succeeded,
                "Late cancellation cannot erase a completed destination")
        }
        let emptyRequest = try AtlasObservedReaderExportRequest(target: selected.replacingRange(start: far, end: far),
            destination: "/exports/empty.bin")
        let empty = try AtlasObservedReaderExportReceipt.decode(observedExportJSON(observedExportReceipt(emptyRequest)), request: emptyRequest)
        check(empty.succeeded && empty.bytesWritten == 0 && empty.readCalls == 0
            && empty.writtenSHA256 == AtlasObservedReaderExportReceipt.emptySHA256,
            "A complete empty new file is distinct from no destination creation")
        let refused = try AtlasObservedReaderExportReceipt.decode(observedExportJSON(observedExportReceipt(request,
            effect: .none, error: "OBSERVED_READER_EXPORT_DESTINATION_EXISTS")), request: request)
        check(refused.effect == .none && refused.writtenSHA256 == nil && !refused.complete,
            "Create-only refusal reports no write effects")

        let mutations: [(String, Any)] = [
            ("owner", "42"), ("file_id", "2"), ("export_observation", "0"), ("export_bytes", "01"),
            ("source_reopened", true), ("whole_file_immutable", true), ("overwritten", true), ("power_loss_qualified", true),
            ("complete", false), ("effect", "destination-created-incomplete"), ("source_revision", "1"),
            ("capture_sha256", NSNull()), ("written_sha256", String(repeating: "A", count: 64)),
            ("written_sha256", NSNull()), ("source_bytes_read", "0"), ("read_calls", "0"),
            ("read_calls", "1048577"), ("write_calls", "0"), ("write_calls", "1048577"),
            ("bytes_written", String(selected.byteCount + 1)), ("consistency", "host-supplied-sequence"),
            ("consistency", "changed-during-read"), ("final_observed_length", NSNull()),
            ("schema", "fcb.reader-export/1"), ("command", "copy-range")
        ]
        for (key, value) in mutations {
            var bad = object; bad[key] = value
            try rejected(request, bad, "Contradictory \(key) accepted")
        }
        for key in ["error", "written_sha256", "final_observed_length", "observed_length", "source_bytes_read", "path", "destination"] {
            var bad = object; bad.removeValue(forKey: key)
            try rejected(request, bad, "Missing \(key) accepted")
        }
        var bad = observedExportReceipt(request, effect: .incomplete,
            error: "OBSERVED_READER_EXPORT_CANCELED", written: 0, read: 65_537)
        try rejected(request, bad, "More than one unwritten chunk accepted")
        bad = object; bad["original_range"] = ["start": String(far + 1), "end": String(selected.end)]
        try rejected(request, bad, "A changed range cannot confirm the request")
        bad = object; bad["path"] = ["encoding": "unix-bytes", "hex": "2f78", "display": "binary source"]
        try rejected(request, bad, "Display labels cannot replace exact source-path identity")
        bad = object; bad["destination"] = ["encoding": "unix-bytes", "hex": "2f78", "display": request.destination]
        try rejected(request, bad, "Another destination cannot confirm an export")
        let admission: [String: Any] = ["schema": "fcb.observed-reader/1", "status": "error", "owner": "41",
            "exit_code": "130", "error": ["code": "OBSERVED_READER_HANDLE_CANCELED"]]
        let beforeWriter = try AtlasObservedReaderExportReceipt.decode(observedExportJSON(admission), request: request)
        check(beforeWriter.effect == .none && beforeWriter.exportObservation == nil,
            "Only the exact admission-error schema claims the writer was never entered")
        bad = admission; bad["bytes_written"] = "7"
        try rejected(request, bad, "Admission schema cannot conceal write effects")
        for value in [nil, "", "{\"status\":\"ok\"}"] as [String?] {
            do { _ = try AtlasObservedReaderExportReceipt.decode(value, request: request); preconditionFailure("Missing receipt accepted") }
            catch AtlasObservedReaderExportError.unverifiedOutcome { checks += 1 }
        }
    }

    @MainActor private static func lifecycleAndExclusivity() async throws {
        let probe = ObservedReaderProbe(), domain = UUID(), gate = ObservedReaderGate(), calls = ObservedExportCalls()
        let reader = try await opened(probe, domain: domain, grant: "export-source")
        let target = try reader.freshExportTarget()!.replacingRange(start: 1 << 33, end: (1 << 33) + 1024 * 1024)
        let exporter = AtlasObservedReaderExportModel(transport: .init(domain: domain) { _, request, flag in
            precondition(!Thread.isMainThread); calls.entered(); gate.wait()
            precondition(flag.isCanceled, "Close/cancel must reach the entered writer")
            return try observedExportJSON(observedExportReceipt(request, effect: .written,
                error: "OBSERVED_READER_EXPORT_CANCELED"))
        })
        check(exporter.save(reader: reader, target: target, destination: "/exports/large.bin",
            destinationAccess: ObservedReaderGrant(probe, "export-destination")), "Fresh export starts")
        await wait("writer entered", { gate.entered })
        check(reader.exporting && !reader.canObserve && !reader.canReopen && !reader.canCopy,
            "Model-level export ownership excludes competing source work")
        let priorWindows = probe.windowOffsets.count, priorOpens = probe.openCount
        reader.observe(offset: 8); reader.observeTail(); reader.reopenCurrentFile(); reader.back(); reader.forward()
        reader.searchText = "new"; reader.find(); reader.observeLineInput(); reader.observePositionInput()
        check(probe.windowOffsets.count == priorWindows && probe.openCount == priorOpens,
            "Programmatic navigation/search cannot compete with an export")
        check(!exporter.save(reader: reader, target: target, destination: "/exports/duplicate.bin", destinationAccess: nil),
            "One worker operation is admitted at a time")
        reader.cancel()
        check(reader.exporting && exporter.busy, "Cancel retains export ownership until the writer drains")
        reader.close()
        check(!probe.hasReleased("export-source") && !probe.hasReleased("export-destination") && probe.closedCount == 0,
            "Both grants and the opened descriptor survive model closure while the writer is active")
        gate.release()
        await wait("terminal export delivered", { !exporter.busy && !reader.exporting })
        check(calls.count == 1 && exporter.receipt?.complete == true && exporter.receipt?.effect == .written,
            "Late canceled complete receipt survives source closure without replay")
        await wait("source and destination retired", {
            probe.hasReleased("export-source") && probe.hasReleased("export-destination") && probe.closedCount == 1
        })
    }

    @MainActor private static func admissionAndUncertainDelivery() async throws {
        let probe = ObservedReaderProbe(), domain = UUID(), calls = ObservedExportCalls()
        let reader = try await opened(probe, domain: domain)
        let target = reader.freshExportTarget()!
        let wrong = AtlasObservedReaderExportModel(transport: .init(domain: UUID()) { _, _, _ in calls.entered(); return nil })
        check(!wrong.save(reader: reader, target: target, destination: "/exports/wrong.bin", destinationAccess: nil)
            && !reader.exporting && calls.count == 0, "A foreign registry cannot enter the writer or lock the reader")
        let exporter = AtlasObservedReaderExportModel(transport: .init(domain: domain) { _, _, _ in calls.entered(); return nil })
        check(!exporter.save(reader: reader, target: target, destination: "relative", destinationAccess: nil)
            && !reader.exporting, "Destination validation happens before source ownership transfer")
        check(exporter.save(reader: reader, target: target, destination: "/exports/lost.bin", destinationAccess: nil), "Writer entered for lost receipt")
        await wait("lost receipt delivered", { !exporter.busy })
        check(calls.count == 1 && !reader.exporting && exporter.receipt == nil
            && exporter.notice.contains("could not be verified"), "Lost reply reports uncertainty, releases ownership and never retries")
        let throwing = AtlasObservedReaderExportModel(transport: .init(domain: domain) { _, _, _ in
            calls.entered(); throw AtlasObservedReaderExportError.unverifiedOutcome
        })
        check(throwing.save(reader: reader, target: reader.freshExportTarget()!, destination: "/exports/thrown.bin", destinationAccess: nil),
            "Thrown transport is exercised after handoff")
        await wait("thrown transport drained", { !throwing.busy })
        check(!reader.exporting && calls.count == 2 && throwing.receipt == nil,
            "Thrown transport releases exactly the matching export operation")
        let beforeStart = AtlasObservedReaderExportModel(transport: .init(domain: domain) { _, _, _ in
            preconditionFailure("Synchronous pre-worker cancellation must prevent FFI entry")
        })
        check(beforeStart.save(reader: reader, target: reader.freshExportTarget()!, destination: "/exports/canceled.bin", destinationAccess: nil),
            "Export admission can precede worker scheduling")
        beforeStart.cancel()
        await wait("pre-worker cancellation drained", { !beforeStart.busy })
        check(!reader.exporting && beforeStart.notice.contains("before the writer started"),
            "Pre-worker cancellation reports no effects and releases source ownership")
        reader.close()
    }

    @MainActor private static func selectionAndNavigationIntent() async throws {
        let probe = ObservedReaderProbe(), domain = UUID(), calls = ObservedExportCalls()
        let reader = try await opened(probe, domain: domain)
        let target = reader.freshExportTarget()!
        reader.observe(offset: 4)
        await wait("new observation", { !reader.busy && reader.page?.visibleRange.start == 4 })
        let exporter = AtlasObservedReaderExportModel(transport: .init(domain: domain) { _, _, _ in calls.entered(); return nil })
        check(!reader.acceptsFreshExport(target) && !exporter.save(reader: reader, target: target,
            destination: "/exports/stale.bin", destinationAccess: nil) && calls.count == 0,
            "Navigation invalidates the source intent before destination handoff")
        let source = reader.source!, navigation = reader.navigation
        reader.updateTextSelection(source: source, navigation: navigation, range: NSRange(location: 0, length: 1))
        await wait("selected export seed", { reader.textSelection != nil && !reader.resolvingTextSelection })
        let selected = reader.freshExportTarget()!, selectedID = reader.textSelection!.id
        reader.updateTextSelection(source: source, navigation: navigation, range: nil)
        reader.updateTextSelection(source: source, navigation: navigation, range: NSRange(location: 0, length: 1))
        await wait("replacement selection", { reader.textSelection != nil && reader.textSelection?.id != selectedID })
        check(!reader.acceptsFreshExport(selected) && !exporter.save(reader: reader, target: selected,
            destination: "/exports/replaced-selection.bin", destinationAccess: nil) && calls.count == 0,
            "A new selection at the same offsets cannot borrow an earlier export intent")
        let current = reader.freshExportTarget()!
        reader.close()
        check(!exporter.save(reader: reader, target: current, destination: "/exports/closed.bin", destinationAccess: nil)
            && calls.count == 0, "Source closure before writer admission preserves the destination")
    }
}
