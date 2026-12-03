import Foundation

/// The full FCBC artifact pin comes from a trusted catalog-write receipt.
/// Selecting an archive never authorizes guessing a sidecar or its checksum.
struct AtlasSavedCatalogOpenRequest: Sendable, Equatable {
    let archive, catalog, pin: String
    static let maximumBytes: UInt64 = 16 * 1024 * 1024
    static let maximumReadCalls: UInt64 = 131_072
    var isValid: Bool {
        AtlasSavedIndexBuildRequest.validDestination(archive)
            && AtlasSavedIndexBuildRequest.validDestination(catalog)
            && !archive.utf8.elementsEqual(catalog.utf8) && AtlasSavedWire.digest(pin)
    }
}

enum AtlasSavedArchiveValidation: String, Decodable, Sendable {
    case fullArchive = "full-archive"
    case trustedCatalog = "trusted-catalog-and-boundaries"
}

/// Immutable evidence about this native archive open. A catalog authenticates
/// metadata; selected member bytes are still verified before publication.
struct AtlasSavedArchiveOpening: Sendable, Equatable {
    let validation: AtlasSavedArchiveValidation
    let archiveBytes: UInt64
    let catalogPath: AtlasSavedPath?
    let catalogDigest: String?
    let catalogBytes, catalogReadCalls: UInt64
    var bodyVerified: Bool { validation == .fullArchive }
    var canWriteCatalog: Bool { bodyVerified }

    func matches(_ request: AtlasSavedCatalogOpenRequest) -> Bool {
        validation == .trustedCatalog && catalogPath?.bytes == Array(request.catalog.utf8)
            && catalogDigest == request.pin
    }
}

/// Legacy info carries no opening proof and cannot authorize catalog creation.
/// Once any field is present, the complete group must agree; omission is not a
/// fallback from a requested trusted-catalog open to ordinary archive loading.
struct AtlasSavedCatalogState: Decodable, Sendable {
    let opening: AtlasSavedArchiveOpening?
    let lastAttempt: UInt64
    let lastOperation: UInt64?

    private enum CodingKeys: CodingKey, CaseIterable {
        case archive_open_validation, archive_body_verified_on_open, member_verification
        case catalog_path, catalog_digest, catalog_bytes_read, catalog_read_calls, can_write_catalog
        case last_catalog_write_attempt, last_catalog_write_operation
        case initial_archive_bytes_read
    }
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let proofKeys = CodingKeys.allCases.filter { $0 != .initial_archive_bytes_read }
        guard proofKeys.contains(where: { c.contains($0) }) else {
            opening = nil; lastAttempt = 0; lastOperation = nil; return
        }
        guard proofKeys.allSatisfy({ c.contains($0) }) else { throw AtlasSavedError.invalidResponse }
        let validation = try c.decode(AtlasSavedArchiveValidation.self, forKey: .archive_open_validation)
        let bodyVerified = try c.decode(Bool.self, forKey: .archive_body_verified_on_open)
        let canWrite = try c.decode(Bool.self, forKey: .can_write_catalog)
        let archiveBytes = try c.decode(AtlasSavedNumber.self, forKey: .initial_archive_bytes_read).value
        let path = try c.decodeIfPresent(AtlasSavedPath.self, forKey: .catalog_path)
        let pin = try c.decodeIfPresent(String.self, forKey: .catalog_digest)
        let bytes = try c.decode(AtlasSavedNumber.self, forKey: .catalog_bytes_read).value
        let calls = try c.decode(AtlasSavedNumber.self, forKey: .catalog_read_calls).value
        lastAttempt = try c.decode(AtlasSavedNumber.self, forKey: .last_catalog_write_attempt).value
        lastOperation = try c.decodeIfPresent(AtlasSavedNumber.self, forKey: .last_catalog_write_operation)?.value
        guard try c.decode(String.self, forKey: .member_verification) == "digest-before-publication",
              bodyVerified == (validation == .fullArchive), canWrite == bodyVerified,
              archiveBytes >= 56, archiveBytes <= AtlasSavedWire.archiveBytes,
              lastOperation == nil || (lastOperation! > 0 && lastOperation! <= lastAttempt) else {
            throw AtlasSavedError.invalidResponse
        }
        switch validation {
        case .fullArchive:
            guard archiveBytes >= 75, path == nil, pin == nil, bytes == 0, calls == 0 else { throw AtlasSavedError.invalidResponse }
        case .trustedCatalog:
            guard archiveBytes == 56, let path, path.bytes.first == 47, path.bytes.count <= 16_384,
                  let pin, AtlasSavedWire.digest(pin), bytes > 0,
                  bytes <= AtlasSavedCatalogOpenRequest.maximumBytes,
                  calls >= (bytes + 65_535) / 65_536 + 1, calls <= AtlasSavedCatalogOpenRequest.maximumReadCalls else {
                throw AtlasSavedError.invalidResponse
            }
        }
        opening = AtlasSavedArchiveOpening(validation: validation, archiveBytes: archiveBytes,
            catalogPath: path, catalogDigest: pin, catalogBytes: bytes, catalogReadCalls: calls)
    }
}

struct AtlasSavedCatalogWriteRequest: Sendable {
    let identity: AtlasSavedIdentity
    let opening: AtlasSavedArchiveOpening
    let operation: UInt64
    let destination: String

    init(info: AtlasSavedInfo, operation: UInt64, destination: String) throws {
        guard operation > 0, let opening = info.opening,
              AtlasSavedIndexBuildRequest.validDestination(destination),
              Array(destination.utf8) != info.path.bytes,
              opening.catalogPath?.bytes != Array(destination.utf8) else { throw AtlasSavedError.invalidInput }
        identity = info.identity; self.opening = opening
        self.operation = operation; self.destination = destination
    }
}

enum AtlasSavedCatalogWriteEffect: String, Decodable, Sendable, CaseIterable {
    case none
    case incomplete = "destination-created-incomplete"
    case fileSyncUnconfirmed = "complete-file-sync-unconfirmed"
    case fileSyncRequested = "complete-file-sync-requested"
    case fileAndParentSyncRequested = "complete-file-and-parent-sync-requested"
    var completeFile: Bool {
        switch self {
        case .none, .incomplete: return false
        case .fileSyncUnconfirmed, .fileSyncRequested, .fileAndParentSyncRequested: return true
        }
    }
}

/// Reconciliation reads this immutable terminal record. A missing reply never
/// authorizes replaying the writer, inferring a pin, or opening its destination.
struct AtlasSavedCatalogWriteReceipt: Sendable {
    let identity: AtlasSavedIdentity
    let operation: UInt64
    let destination: AtlasSavedPath
    let effect: AtlasSavedCatalogWriteEffect
    let succeeded: Bool
    let catalogBytes, bytesWritten: UInt64
    let digest: String?
    let openEligible: Bool
    let errorCode: String?
    let nextAction: String?

    var message: String {
        if succeeded { return "Saved the opening catalog. Retain its full-artifact SHA-256 separately in trusted state to reopen this archive without another full-body scan." }
        let reason = errorCode ?? "unknown outcome"
        switch effect {
        case .none:
            return "No opening catalog was created (\(reason)). Choose a new filename for an explicit retry."
        case .incomplete:
            return "An incomplete catalog remains at the destination (\(reason)). Inspect it before retrying with a new filename."
        case .fileSyncUnconfirmed:
            return "Complete catalog bytes were written, but file synchronization was not confirmed (\(reason)). Its verified receipt remains available."
        case .fileSyncRequested, .fileAndParentSyncRequested:
            return "The complete catalog was written and synchronization requested, but the operation reported \(reason). Its verified receipt remains available."
        }
    }

    static func decode(_ json: String?, request: AtlasSavedCatalogWriteRequest) throws -> Self {
        guard let json, !json.isEmpty, json.utf8.count <= 256 * 1024 else { throw AtlasSavedError.unavailable }
        do {
            let data = Data(json.utf8), decoder = JSONDecoder()
            let w = try decoder.decode(Wire.self, from: data)
            let identity = try decoder.decode(AtlasSavedIdentity.self, from: data)
            guard identity == request.identity, w.schema == "fcb.saved-repository/1", w.command == "catalog-write",
                  w.status == "ok" || w.status == "error",
                  w.operation.value == request.operation, w.last_catalog_write_attempt.value == request.operation,
                  w.destination.bytes == Array(request.destination.utf8),
                  w.catalog_kind == "saved-source-catalog-v1", w.catalog_pin_scope == "full-artifact-sha256",
                  w.max_catalog_bytes.value == AtlasSavedCatalogOpenRequest.maximumBytes,
                  w.catalog_bytes.value <= AtlasSavedCatalogOpenRequest.maximumBytes,
                  w.bytes_written.value <= w.catalog_bytes.value,
                  w.archive_open_validation == request.opening.validation,
                  w.archive_body_verified_on_open == request.opening.bodyVerified,
                  w.archive_validation_bytes.value == request.opening.archiveBytes,
                  w.member_verification == "digest-before-publication",
                  !w.archive_path_reopened, w.member_bytes_read.value == 0, w.member_read_calls.value == 0,
                  w.accepted_index_unchanged, w.accepted_query_unchanged, !w.source_payload_in_catalog,
                  w.source_derived_sensitive, !w.encrypted, !w.overwritten, !w.power_loss_qualified else {
                throw AtlasSavedError.invalidResponse
            }
            let succeeded = w.status == "ok", error = w.error.value, digest = w.catalog_digest.value
            guard succeeded == (error == nil), !succeeded ||
                    w.effect == .fileSyncRequested || w.effect == .fileAndParentSyncRequested,
                  (w.catalog_bytes.value == 0) == (digest == nil), digest.map(AtlasSavedWire.digest) != false,
                  w.effect != .none || w.bytes_written.value == 0,
                  w.effect == .none || (w.catalog_bytes.value > 0 && digest != nil),
                  !w.effect.completeFile || (w.catalog_bytes.value > 0 && w.bytes_written.value == w.catalog_bytes.value),
                  w.open_eligible == (w.effect.completeFile && digest != nil),
                  request.opening.canWriteCatalog || (!succeeded && w.effect == .none && w.catalog_bytes.value == 0) else {
                throw AtlasSavedError.invalidResponse
            }
            if let error {
                guard !error.code.isEmpty, error.code.utf8.count <= 512,
                      error.code.unicodeScalars.allSatisfy({ $0.value >= 32 && $0.value != 127 }),
                      !error.next_action.isEmpty, error.next_action.utf8.count <= 4096,
                      error.next_action.unicodeScalars.allSatisfy({ $0.value >= 32 && $0.value != 127 }) else {
                    throw AtlasSavedError.invalidResponse
                }
            }
            return Self(identity: identity, operation: w.operation.value, destination: w.destination, effect: w.effect,
                succeeded: succeeded, catalogBytes: w.catalog_bytes.value, bytesWritten: w.bytes_written.value,
                digest: digest, openEligible: w.open_eligible, errorCode: error?.code, nextAction: error?.next_action)
        } catch let error as AtlasSavedError { throw error }
        catch { throw AtlasSavedError.invalidResponse }
    }

    private struct Failure: Decodable { let code, next_action: String }
    private struct Wire: Decodable {
        let schema, status, command, catalog_kind, catalog_pin_scope, member_verification: String
        let operation, last_catalog_write_attempt, catalog_bytes, max_catalog_bytes, bytes_written: AtlasSavedNumber
        let destination: AtlasSavedPath
        let effect: AtlasSavedCatalogWriteEffect
        let catalog_digest: AtlasSavedSearchOptional<String>
        let archive_open_validation: AtlasSavedArchiveValidation
        let archive_body_verified_on_open: Bool
        let archive_validation_bytes, member_bytes_read, member_read_calls: AtlasSavedNumber
        let archive_path_reopened, accepted_index_unchanged, accepted_query_unchanged: Bool
        let source_payload_in_catalog, source_derived_sensitive, encrypted, overwritten, power_loss_qualified: Bool
        let open_eligible: Bool
        let error: AtlasSavedSearchOptional<Failure>
    }
}
