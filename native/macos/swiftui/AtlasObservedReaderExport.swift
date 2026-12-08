import Foundation
import Observation
import Dispatch

enum AtlasObservedReaderExportError: Error, Sendable {
    case invalidInput, sourceChanged, notStarted, unverifiedOutcome
}

struct AtlasObservedReaderExportRequest: Sendable {
    let target: AtlasObservedReaderExportTarget
    let destination: String
    init(target: AtlasObservedReaderExportTarget, destination: String) throws {
        let bytes = destination.utf8
        guard bytes.first == 47, bytes.count > 1, bytes.count <= 16_384, !bytes.contains(0),
              !bytes.dropFirst().split(separator: 47, omittingEmptySubsequences: false).contains(where: {
                  $0.isEmpty || $0.elementsEqual([46]) || $0.elementsEqual([46, 46])
              }) else { throw AtlasObservedReaderExportError.invalidInput }
        self.target = target; self.destination = destination
    }
}

struct AtlasObservedReaderExportTransport: Sendable {
    let domain: UUID?
    let save: @Sendable (UInt64, AtlasObservedReaderExportRequest, AtlasSearchCancellation) throws -> String?
}

enum AtlasObservedReaderExportEffect: String, Decodable, Sendable {
    case none
    case incomplete = "destination-created-incomplete"
    case written = "complete-file-sync-unconfirmed"
    case synced = "complete-file-sync-requested"
    case parentSynced = "complete-file-and-parent-sync-requested"
    var complete: Bool { self == .written || self == .synced || self == .parentSynced }
}

enum AtlasObservedReaderExportConsistency: String, Decodable, Sendable {
    case unchanged = "unchanged-metadata-not-atomic"
    case changed = "changed-during-read"
    case shortRead = "short-read"
    case unavailable = "metadata-unavailable"
}

/// Filesystem effects remain authoritative even when cancellation, source
/// closure or metadata changes prevent a successful complete export.
struct AtlasObservedReaderExportReceipt: Sendable {
    static let maximumResponseBytes = 256 * 1024
    static let maximumCalls: UInt64 = 1_048_576
    static let chunkBytes: UInt64 = 64 * 1024
    static let emptySHA256 = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    let effect: AtlasObservedReaderExportEffect
    let exportObservation: UInt64?
    let bytesWritten, sourceBytesRead, readCalls, writeCalls: UInt64
    let writtenSHA256: String?
    let observedLength, finalObservedLength: UInt64?
    let consistency: AtlasObservedReaderExportConsistency?
    let complete: Bool
    let errorCode: String?
    var succeeded: Bool { complete && errorCode == nil && consistency == .unchanged }
    var message: String {
        if succeeded {
            return "Exported \(bytesWritten) newly observed original bytes. Source metadata was unchanged during the read; this is not an atomic file snapshot."
        }
        let code = errorCode ?? "unverified"
        switch effect {
        case .none:
            return "No export file was created (\(code)). Choose a new filename for another explicit attempt."
        case .incomplete:
            return "The destination contains an incomplete export: \(bytesWritten) bytes were written (\(code)). Inspect it before choosing another destination."
        case .written:
            return "All \(bytesWritten) requested bytes were written, but file synchronization was not confirmed (\(code)). Inspect the destination before another attempt."
        case .synced, .parentSynced:
            return "All \(bytesWritten) requested bytes were written and synchronization was requested, but the operation reported \(code). Source consistency: \(consistency?.rawValue ?? "unverified"). Inspect the destination before another attempt."
        }
    }

    static func decode(_ json: String?, request: AtlasObservedReaderExportRequest) throws -> Self {
        guard let json, !json.isEmpty, json.utf8.count <= maximumResponseBytes else {
            throw AtlasObservedReaderExportError.unverifiedOutcome
        }
        do {
            let data = Data(json.utf8)
            guard let object = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
                throw AtlasObservedReaderExportError.unverifiedOutcome
            }
            let decoder = JSONDecoder()
            let header = try decoder.decode(Header.self, from: data)
            if header.schema == "fcb.observed-reader/1" {
                // Only this exact admission schema can promise no effects.
                // Export errors with partial effects use the distinct schema.
                let failure = try decoder.decode(AdmissionFailure.self, from: data)
                guard Set(object.keys) == Set(["schema", "status", "owner", "exit_code", "error"]),
                      failure.status == "error", failure.owner.value == request.target.identity.owner,
                      failure.exit_code.value == 2 || failure.exit_code.value == 130,
                      validCode(failure.error.code) else { throw AtlasObservedReaderExportError.unverifiedOutcome }
                return Self(effect: .none, exportObservation: nil, bytesWritten: 0, sourceBytesRead: 0,
                    readCalls: 0, writeCalls: 0, writtenSHA256: nil, observedLength: nil,
                    finalObservedLength: nil, consistency: nil, complete: false, errorCode: failure.error.code)
            }
            let wire = try decoder.decode(Wire.self, from: data)
            let target = request.target
            guard wire.schema == "fcb.observed-reader-export/1", wire.command == "export-range",
                  wire.owner.value == target.identity.owner, wire.file_id.value == target.identity.file,
                  wire.export_observation.value > 0,
                  wire.path.matches(target.identity.path), wire.destination.matches(Array(request.destination.utf8)),
                  wire.original_range.start.value == target.start, wire.original_range.end.value == target.end,
                  wire.export_bytes.value == target.byteCount, target.end <= wire.observed_length.value,
                  wire.export_domain == "original-bytes", !wire.source_reopened, !wire.whole_file_immutable,
                  !wire.overwritten, !wire.power_loss_qualified,
                  object["final_observed_length"] != nil, object["written_sha256"] != nil, object["error"] != nil,
                  object["source_revision"] == nil, object["capture_sha256"] == nil,
                  object["whole_file_sha256"] == nil,
                  wire.bytes_written.value <= wire.source_bytes_read.value,
                  wire.source_bytes_read.value <= target.byteCount,
                  wire.source_bytes_read.value - wire.bytes_written.value <= chunkBytes,
                  wire.read_calls.value <= maximumCalls, wire.write_calls.value <= maximumCalls,
                  wire.source_bytes_read.value <= wire.read_calls.value * chunkBytes,
                  wire.bytes_written.value <= wire.write_calls.value * chunkBytes else {
                throw AtlasObservedReaderExportError.unverifiedOutcome
            }
            if wire.effect == .none {
                guard !wire.complete, wire.bytes_written.value == 0, wire.source_bytes_read.value == 0,
                      wire.read_calls.value == 0, wire.write_calls.value == 0,
                      wire.written_sha256 == nil else { throw AtlasObservedReaderExportError.unverifiedOutcome }
            } else {
                guard let digest = wire.written_sha256, AtlasObservedReaderWire.validHex(digest, bytes: 32),
                      wire.bytes_written.value != 0 || digest == emptySHA256,
                      wire.complete == wire.effect.complete,
                      !wire.complete || wire.bytes_written.value == target.byteCount else {
                    throw AtlasObservedReaderExportError.unverifiedOutcome
                }
            }
            switch wire.consistency {
            case .unchanged:
                guard wire.final_observed_length?.value == wire.observed_length.value else {
                    throw AtlasObservedReaderExportError.unverifiedOutcome
                }
            case .changed:
                guard wire.final_observed_length != nil else { throw AtlasObservedReaderExportError.unverifiedOutcome }
            case .shortRead:
                guard !wire.complete, wire.source_bytes_read.value < target.byteCount,
                      wire.read_calls.value > 0 else { throw AtlasObservedReaderExportError.unverifiedOutcome }
            case .unavailable:
                // The stat can supply a length while its modification-time
                // evidence remains unavailable. A known length change uses
                // the stronger changed-during-read state instead.
                guard wire.final_observed_length == nil
                    || wire.final_observed_length?.value == wire.observed_length.value else {
                    throw AtlasObservedReaderExportError.unverifiedOutcome
                }
            }
            if wire.status == "ok" {
                guard wire.error == nil, wire.complete, wire.consistency == .unchanged,
                      wire.effect == .synced || wire.effect == .parentSynced else {
                    throw AtlasObservedReaderExportError.unverifiedOutcome
                }
            } else {
                guard wire.status == "error", let error = wire.error, validCode(error.code),
                      error.code.hasPrefix("OBSERVED_READER_EXPORT_"),
                      !error.next_action.isEmpty, error.next_action.utf8.count <= 4096 else {
                    throw AtlasObservedReaderExportError.unverifiedOutcome
                }
            }
            return Self(effect: wire.effect, exportObservation: wire.export_observation.value,
                bytesWritten: wire.bytes_written.value, sourceBytesRead: wire.source_bytes_read.value,
                readCalls: wire.read_calls.value, writeCalls: wire.write_calls.value,
                writtenSHA256: wire.written_sha256, observedLength: wire.observed_length.value,
                finalObservedLength: wire.final_observed_length?.value, consistency: wire.consistency,
                complete: wire.complete, errorCode: wire.error?.code)
        } catch { throw AtlasObservedReaderExportError.unverifiedOutcome }
    }

    private static func validCode(_ code: String) -> Bool {
        !code.isEmpty && code.utf8.count <= 512 && code.utf8.allSatisfy { (33...126).contains($0) }
    }
    private typealias Number = AtlasObservedReaderWire.Number
    private struct Header: Decodable { let schema: String }
    private struct Range: Decodable { let start, end: Number }
    private struct Path: Decodable {
        let encoding, hex, display: String
        func matches(_ bytes: [UInt8]) -> Bool {
            encoding == "unix-bytes" && hex == AtlasObservedReaderWire.hex(bytes) && display.utf8.count <= 65_536
        }
    }
    private struct Failure: Decodable { let code, next_action: String }
    private struct AdmissionFailure: Decodable {
        struct Detail: Decodable { let code: String }
        let status: String
        let owner, exit_code: Number
        let error: Detail
    }
    private struct Wire: Decodable {
        let schema, command, status, export_domain: String
        let owner, file_id, export_observation, export_bytes, observed_length: Number
        let path, destination: Path
        let original_range: Range
        let final_observed_length: Number?
        let consistency: AtlasObservedReaderExportConsistency
        let source_bytes_read, read_calls, write_calls, bytes_written: Number
        let written_sha256: String?
        let effect: AtlasObservedReaderExportEffect
        let complete, source_reopened, whole_file_immutable, overwritten, power_loss_qualified: Bool
        let error: Failure?
    }
}

private final class AtlasObservedReaderExportLease: @unchecked Sendable {
    let objects: [AnyObject]
    init(_ objects: [AnyObject]) { self.objects = objects }
}

@MainActor private final class AtlasObservedReaderExportIO {
    private let queue = DispatchQueue(label: "dev.frankencode.browser.observed-export", qos: .userInitiated)
    func perform(keepingAlive: [AnyObject], cancellation: AtlasSearchCancellation,
        _ work: @escaping @Sendable () throws -> AtlasObservedReaderExportReceipt) async throws -> AtlasObservedReaderExportReceipt {
        let lease = AtlasObservedReaderExportLease(keepingAlive)
        return try await withCheckedThrowingContinuation { continuation in
            queue.async {
                let result = withExtendedLifetime(lease) { Result {
                    guard !cancellation.isCanceled else { throw AtlasObservedReaderExportError.notStarted }
                    return try work()
                } }
                continuation.resume(with: result) // An entered writer's effects survive cancellation.
            }
        }
    }
}

@Observable @MainActor final class AtlasObservedReaderExportModel {
    private(set) var busy = false
    private(set) var cancellationRequested = false
    private(set) var request: AtlasObservedReaderExportRequest?
    private(set) var receipt: AtlasObservedReaderExportReceipt?
    private(set) var notice = ""
    @ObservationIgnored private let transport: AtlasObservedReaderExportTransport
    @ObservationIgnored private let io = AtlasObservedReaderExportIO()
    @ObservationIgnored private var cancellation: AtlasSearchCancellation?
    @ObservationIgnored private var task: Task<Void, Never>?

    init(transport: AtlasObservedReaderExportTransport) { self.transport = transport }
    var domain: UUID? { transport.domain }

    @discardableResult
    func save(reader: AtlasObservedReaderModel, target: AtlasObservedReaderExportTarget,
              destination: String, destinationAccess: AnyObject?) -> Bool {
        guard !busy else { return false }
        let request: AtlasObservedReaderExportRequest
        do { request = try .init(target: target, destination: destination) }
        catch {
            notice = "The destination path is unavailable. No export was started."
            return false
        }
        let flag = AtlasSearchCancellation()
        guard let domain, let source = reader.beginFreshExport(target, registryDomain: domain, cancellation: flag) else {
            notice = "The opened source or export intent changed. Review the current reader and choose Export again. No export was started."
            return false
        }
        self.request = request; receipt = nil; busy = true; cancellationRequested = false
        cancellation = flag
        notice = "Reading and exporting \(target.byteCount) new original bytes from the opened file…"
        let transport = transport, handle = source.handle
        let lifetime = [source.lifetime, destinationAccess].compactMap { $0 }
        task = Task {
            defer {
                withExtendedLifetime(lifetime) { source.finish() }
                busy = false; cancellation = nil; task = nil
            }
            do {
                let accepted = try await io.perform(keepingAlive: lifetime, cancellation: flag) {
                    try AtlasObservedReaderExportReceipt.decode(transport.save(handle, request, flag), request: request)
                }
                receipt = accepted; notice = accepted.message
            } catch AtlasObservedReaderExportError.notStarted {
                notice = "Export canceled before the writer started. No export file was created by this request."
            } catch {
                notice = "The export outcome could not be verified. The selected destination may contain complete or incomplete bytes. Inspect it before another explicit attempt, and choose a new filename."
            }
        }
        return true
    }

    func cancel() {
        guard busy, !cancellationRequested else { return }
        cancellationRequested = true; cancellation?.cancel()
        notice = "Cancellation requested. Waiting for the writer's final receipt; the destination may already contain bytes."
        // Do not cancel the task or release grants before the writer drains.
    }
}
