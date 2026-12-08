import Foundation

enum AtlasSavedError: Error, Sendable {
    case unavailable, invalidInput, invalidResponse, canceled, engine(String)
    case staleDocumentLink, unindexedDocumentLink, unavailableDocumentTarget
    case unavailableTrailItem(String)
    var message: String {
        switch self {
        case .unavailable: return "The saved repository could not admit this operation."
        case .invalidInput: return "Choose a valid saved archive, member or documentation link."
        case .invalidResponse: return "The saved repository response could not be verified. Reload its accepted metadata before continuing."
        case .canceled: return "Saved repository work was canceled. Entered work may still be draining."
        case .staleDocumentLink: return "The saved archive or originating document preview changed. Return to that captured document and choose the link again."
        case .unindexedDocumentLink: return "This occurrence is outside the retained saved-link inventory. Its coverage may be partial; no target was opened."
        case .unavailableDocumentTarget: return "This link has no captured target in the opened archive. No working-tree file was opened."
        case .unavailableTrailItem(let reason): return "\(reason). The item's notes remain selected in the reading trail; this reader is unchanged."
        case .engine(let code): return "Saved repository operation unavailable (\(code))."
        }
    }
}

struct AtlasSavedNumber: Decodable, Sendable {
    let value: UInt64
    init(from decoder: Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        guard let number = AtlasReaderWire.integer(text) else { throw AtlasSavedError.invalidResponse }
        value = number
    }
}

struct AtlasSavedPath: Decodable, Sendable, Equatable {
    let bytes: [UInt8]
    let display: String
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        guard try c.decode(String.self, forKey: .encoding) == "unix-bytes" else { throw AtlasSavedError.invalidResponse }
        bytes = try AtlasReaderWire.pathBytes(c.decode(String.self, forKey: .hex))
        display = try c.decode(String.self, forKey: .display)
        guard !bytes.isEmpty, !bytes.contains(0), display.utf8.count <= 65_536 else { throw AtlasSavedError.invalidResponse }
    }
    var isMember: Bool {
        bytes.count <= 2048 && bytes.first != 47 &&
            !bytes.split(separator: 47, omittingEmptySubsequences: false).contains {
                $0.isEmpty || $0.elementsEqual([46]) || $0.elementsEqual([46, 46])
            }
    }
    enum CodingKeys: CodingKey { case encoding, hex, display }
}

struct AtlasSavedIdentity: Decodable, Sendable, Equatable {
    let owner: UInt64
    let digest: String
    let members: UInt64
    let captured: UInt64
    let discoveryComplete: Bool
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        owner = try c.decode(AtlasSavedNumber.self, forKey: .owner).value
        digest = try c.decode(String.self, forKey: .archive_digest)
        members = try c.decode(AtlasSavedNumber.self, forKey: .members_total).value
        captured = try c.decode(AtlasSavedNumber.self, forKey: .captured_members).value
        discoveryComplete = try c.decode(Bool.self, forKey: .discovery_complete)
        guard owner > 0, AtlasSavedWire.digest(digest), members <= 65_536, captured <= members,
              try !c.decode(Bool.self, forKey: .live_root_authority),
              try !c.decode(Bool.self, forKey: .native_presented) else { throw AtlasSavedError.invalidResponse }
    }
    enum CodingKeys: CodingKey {
        case owner, archive_digest, members_total, captured_members, discovery_complete, live_root_authority, native_presented
    }
}

enum AtlasSavedWire {
    static let maximumResponseBytes = 8 * 1024 * 1024
    // Mirrors the native SnapshotLimits::paged() admission profile.
    static let memberBytes: UInt64 = 32 * 1024 * 1024
    static let archiveBytes: UInt64 = 1024 * 1024 * 1024 + 16 * 1024 * 1024
    static let documentBytes: UInt64 = 256 * 1024
    static let relationshipBytes: UInt64 = 32 * 1024 * 1024
    static let evidencePrecision = "whole-captured-markdown-document"
    static func digest(_ text: String) -> Bool {
        text.utf8.count == 64 && text.utf8.allSatisfy { (48...57).contains($0) || (97...102).contains($0) }
    }
    static func admit(_ json: String?, handle: UInt64, command: String,
        identity: AtlasSavedIdentity? = nil) throws -> Data {
        guard let json, !json.isEmpty, json.utf8.count <= maximumResponseBytes else { throw AtlasSavedError.unavailable }
        let data = Data(json.utf8)
        struct Header: Decodable {
            let schema, status: String
            let owner: AtlasSavedNumber
            let command: String?
            let error: Failure?
        }
        struct Failure: Decodable { let code: String }
        do {
            let h = try JSONDecoder().decode(Header.self, from: data)
            guard handle > 0, h.schema == "fcb.saved-repository/1", h.owner.value == handle else {
                throw AtlasSavedError.invalidResponse
            }
            if h.status == "error" {
                guard let code = h.error?.code, !code.isEmpty, code.utf8.count <= 512,
                      code.unicodeScalars.allSatisfy({ $0.value >= 32 && $0.value != 127 }) else {
                    throw AtlasSavedError.invalidResponse
                }
                throw AtlasSavedError.engine(code)
            }
            guard h.status == "ok", h.error == nil, h.command == command else { throw AtlasSavedError.invalidResponse }
            let actual = try JSONDecoder().decode(AtlasSavedIdentity.self, from: data)
            guard identity == nil || actual == identity else { throw AtlasSavedError.invalidResponse }
            return data
        } catch let error as AtlasSavedError { throw error }
        catch { throw AtlasSavedError.invalidResponse }
    }
}

struct AtlasSavedInfo: Sendable {
    let identity: AtlasSavedIdentity
    let path: AtlasSavedPath
    let relationshipGeneration: UInt64?
    let queryGeneration: UInt64?
    let expressionGeneration: UInt64?
    let lastExpressionAttempt: UInt64
    /// Legacy transports can still serve literal queries. An omitted field
    /// cannot establish that an expression clear or failed attempt succeeded.
    let expressionStateKnown: Bool
    let structureGeneration: UInt64?
    let lastStructureAttempt: UInt64
    let structureStateKnown: Bool
    let importGeneration: UInt64?
    let lastImportAttempt: UInt64
    let importStateKnown: Bool
    let pathGeneration: UInt64?
    let lastPathAttempt: UInt64
    let pathStateKnown: Bool
    let trailGeneration: UInt64?
    let lastTrailAttempt: UInt64
    let trailStateKnown: Bool
    var trailContextGeneration: UInt64?
    var lastTrailContextAttempt: UInt64
    let trailContextStateKnown: Bool
    var lastTrailWriteAttempt: UInt64
    var lastTrailWriteOperation: UInt64?
    let trailWriteStateKnown: Bool
    var lastTrailExportAttempt: UInt64
    var lastTrailExportOperation: UInt64?
    let trailExportStateKnown: Bool
    var index: AtlasSavedIndex?
    var lastIndexAttempt: UInt64
    var lastIndexBuildAttempt: UInt64
    var lastIndexBuildOperation: UInt64?
    let indexBuildStateKnown: Bool
    let opening: AtlasSavedArchiveOpening?
    var lastCatalogWriteAttempt: UInt64
    var lastCatalogWriteOperation: UInt64?
    var catalogStateKnown: Bool { opening != nil }
    let initialArchiveBytes: UInt64
    let memberBytesRead: UInt64
    let memberReadCalls: UInt64

    static func decode(_ json: String?, handle: UInt64, expectedPath: [UInt8],
        identity: AtlasSavedIdentity? = nil, fresh: Bool = false,
        expectedCatalog: AtlasSavedCatalogOpenRequest? = nil) throws -> Self {
        let data = try AtlasSavedWire.admit(json, handle: handle, command: "info", identity: identity)
        do {
            let w = try JSONDecoder().decode(Wire.self, from: data)
            let actualIdentity = try JSONDecoder().decode(AtlasSavedIdentity.self, from: data)
            let catalog = try JSONDecoder().decode(AtlasSavedCatalogState.self, from: data)
            let index = try AtlasSavedIndex.current(data, identity: actualIdentity, generation: w.index)
            if let expectedCatalog {
                guard expectedCatalog.isValid, Array(expectedCatalog.archive.utf8) == expectedPath,
                      catalog.opening?.matches(expectedCatalog) == true else { throw AtlasSavedError.invalidResponse }
            } else if fresh, catalog.opening?.validation == .trustedCatalog {
                throw AtlasSavedError.invalidResponse
            }
            guard w.path.bytes == expectedPath, w.path.bytes.first == 47,
                  w.initial.value <= AtlasSavedWire.archiveBytes,
                  !fresh || (w.relationship == nil && w.query == nil && w.index == nil && w.expression == nil &&
                    w.expressionAttempt == 0 && w.structure == nil && w.structureAttempt == 0 && w.indexAttempt == 0 &&
                    w.indexBuildAttempt == 0 && w.indexBuildOperation == nil &&
                    w.importGeneration == nil && w.importAttempt == 0 && w.pathGeneration == nil && w.pathAttempt == 0 &&
                    w.trailGeneration == nil && w.trailAttempt == 0 &&
                    w.trailContextGeneration == nil && w.trailContextAttempt == 0 &&
                    w.trailWriteAttempt == 0 && w.trailWriteOperation == nil &&
                    w.trailExportAttempt == 0 && w.trailExportOperation == nil &&
                    catalog.lastAttempt == 0 && catalog.lastOperation == nil &&
                    w.memberBytes.value == 0 && w.memberCalls.value == 0) else { throw AtlasSavedError.invalidResponse }
            return Self(identity: actualIdentity,
                path: w.path, relationshipGeneration: w.relationship, queryGeneration: w.query,
                expressionGeneration: w.expression, lastExpressionAttempt: w.expressionAttempt,
                expressionStateKnown: w.expressionKnown, structureGeneration: w.structure,
                lastStructureAttempt: w.structureAttempt, structureStateKnown: w.structureKnown,
                importGeneration: w.importGeneration, lastImportAttempt: w.importAttempt, importStateKnown: w.importKnown,
                pathGeneration: w.pathGeneration, lastPathAttempt: w.pathAttempt, pathStateKnown: w.pathKnown,
                trailGeneration: w.trailGeneration, lastTrailAttempt: w.trailAttempt, trailStateKnown: w.trailKnown,
                trailContextGeneration: w.trailContextGeneration, lastTrailContextAttempt: w.trailContextAttempt,
                trailContextStateKnown: w.trailContextKnown,
                lastTrailWriteAttempt: w.trailWriteAttempt, lastTrailWriteOperation: w.trailWriteOperation,
                trailWriteStateKnown: w.trailWriteKnown,
                lastTrailExportAttempt: w.trailExportAttempt, lastTrailExportOperation: w.trailExportOperation,
                trailExportStateKnown: w.trailExportKnown,
                index: index, lastIndexAttempt: w.indexAttempt,
                lastIndexBuildAttempt: w.indexBuildAttempt, lastIndexBuildOperation: w.indexBuildOperation,
                indexBuildStateKnown: w.indexBuildKnown, opening: catalog.opening,
                lastCatalogWriteAttempt: catalog.lastAttempt, lastCatalogWriteOperation: catalog.lastOperation,
                initialArchiveBytes: w.initial.value,
                memberBytesRead: w.memberBytes.value, memberReadCalls: w.memberCalls.value)
        } catch let error as AtlasSavedError { throw error }
        catch { throw AtlasSavedError.invalidResponse }
    }
    private struct Wire: Decodable {
        let path: AtlasSavedPath
        let relationship, query, index: UInt64?
        let expression: UInt64?
        let expressionAttempt: UInt64
        let indexAttempt: UInt64
        let indexBuildAttempt: UInt64
        let indexBuildOperation: UInt64?
        let indexBuildKnown: Bool
        let expressionKnown: Bool
        let structure: UInt64?
        let structureAttempt: UInt64
        let structureKnown: Bool
        let importGeneration: UInt64?
        let importAttempt: UInt64
        let importKnown: Bool
        let pathGeneration: UInt64?
        let pathAttempt: UInt64
        let pathKnown: Bool
        let trailGeneration: UInt64?
        let trailAttempt: UInt64
        let trailKnown: Bool
        let trailContextGeneration: UInt64?
        let trailContextAttempt: UInt64
        let trailContextKnown: Bool
        let trailWriteAttempt: UInt64
        let trailWriteOperation: UInt64?
        let trailWriteKnown: Bool
        let trailExportAttempt: UInt64
        let trailExportOperation: UInt64?
        let trailExportKnown: Bool
        let initial, memberBytes, memberCalls: AtlasSavedNumber
        enum CodingKeys: CodingKey {
            case archive_path, accepted_relationship_generation, accepted_query_generation, accepted_index_generation,
                 accepted_expression_generation, last_expression_attempt, last_index_attempt,
                 last_index_build_attempt, last_index_build_operation,
                 accepted_structure_generation, last_structure_attempt,
                 accepted_import_generation, last_import_attempt,
                 accepted_path_generation, last_path_attempt,
                 accepted_trail_generation, last_trail_attempt,
                 accepted_trail_context_generation, last_trail_context_attempt,
                 last_trail_write_attempt, last_trail_write_operation,
                 last_trail_export_attempt, last_trail_export_operation,
                 initial_archive_bytes_read, member_bytes_read, member_read_calls
        }
        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            func generation(_ key: CodingKeys) throws -> UInt64? {
                guard c.contains(key) else { throw AtlasSavedError.invalidResponse }
                let value = try c.decodeIfPresent(AtlasSavedNumber.self, forKey: key)?.value
                guard value == nil || value! > 0 else { throw AtlasSavedError.invalidResponse }
                return value
            }
            path = try c.decode(AtlasSavedPath.self, forKey: .archive_path)
            relationship = try generation(.accepted_relationship_generation)
            query = try generation(.accepted_query_generation); index = try generation(.accepted_index_generation)
            indexAttempt = try c.decode(AtlasSavedNumber.self, forKey: .last_index_attempt).value
            guard index == nil || index! <= indexAttempt else { throw AtlasSavedError.invalidResponse }
            indexBuildKnown = c.contains(.last_index_build_attempt) && c.contains(.last_index_build_operation)
            guard c.contains(.last_index_build_attempt) == c.contains(.last_index_build_operation) else {
                throw AtlasSavedError.invalidResponse
            }
            if indexBuildKnown {
                indexBuildAttempt = try c.decode(AtlasSavedNumber.self, forKey: .last_index_build_attempt).value
                indexBuildOperation = try generation(.last_index_build_operation)
            } else { indexBuildAttempt = 0; indexBuildOperation = nil }
            guard indexBuildOperation == nil || indexBuildOperation! <= indexBuildAttempt else {
                throw AtlasSavedError.invalidResponse
            }
            expressionKnown = c.contains(.accepted_expression_generation) && c.contains(.last_expression_attempt)
            guard c.contains(.accepted_expression_generation) == c.contains(.last_expression_attempt) else {
                throw AtlasSavedError.invalidResponse
            }
            if expressionKnown {
                expression = try generation(.accepted_expression_generation)
                expressionAttempt = try c.decode(AtlasSavedNumber.self, forKey: .last_expression_attempt).value
            } else { expression = nil; expressionAttempt = 0 }
            guard expression == nil || expression! <= expressionAttempt else { throw AtlasSavedError.invalidResponse }
            structureKnown = c.contains(.accepted_structure_generation) && c.contains(.last_structure_attempt)
            guard c.contains(.accepted_structure_generation) == c.contains(.last_structure_attempt) else {
                throw AtlasSavedError.invalidResponse
            }
            if structureKnown {
                structure = try generation(.accepted_structure_generation)
                structureAttempt = try c.decode(AtlasSavedNumber.self, forKey: .last_structure_attempt).value
            } else { structure = nil; structureAttempt = 0 }
            guard structure == nil || structure! <= structureAttempt else { throw AtlasSavedError.invalidResponse }
            importKnown = c.contains(.accepted_import_generation) && c.contains(.last_import_attempt)
            guard c.contains(.accepted_import_generation) == c.contains(.last_import_attempt) else {
                throw AtlasSavedError.invalidResponse
            }
            if importKnown {
                importGeneration = try generation(.accepted_import_generation)
                importAttempt = try c.decode(AtlasSavedNumber.self, forKey: .last_import_attempt).value
            } else { importGeneration = nil; importAttempt = 0 }
            guard importGeneration == nil || importGeneration! <= importAttempt else { throw AtlasSavedError.invalidResponse }
            pathKnown = c.contains(.accepted_path_generation) && c.contains(.last_path_attempt)
            guard c.contains(.accepted_path_generation) == c.contains(.last_path_attempt) else {
                throw AtlasSavedError.invalidResponse
            }
            if pathKnown {
                pathGeneration = try generation(.accepted_path_generation)
                pathAttempt = try c.decode(AtlasSavedNumber.self, forKey: .last_path_attempt).value
            } else { pathGeneration = nil; pathAttempt = 0 }
            guard pathGeneration == nil || pathGeneration! <= pathAttempt else { throw AtlasSavedError.invalidResponse }
            trailKnown = c.contains(.accepted_trail_generation) && c.contains(.last_trail_attempt)
            guard c.contains(.accepted_trail_generation) == c.contains(.last_trail_attempt) else {
                throw AtlasSavedError.invalidResponse
            }
            if trailKnown {
                trailGeneration = try generation(.accepted_trail_generation)
                trailAttempt = try c.decode(AtlasSavedNumber.self, forKey: .last_trail_attempt).value
            } else { trailGeneration = nil; trailAttempt = 0 }
            guard trailGeneration == nil || trailGeneration! <= trailAttempt else { throw AtlasSavedError.invalidResponse }
            trailContextKnown = c.contains(.accepted_trail_context_generation) && c.contains(.last_trail_context_attempt)
            guard c.contains(.accepted_trail_context_generation) == c.contains(.last_trail_context_attempt) else {
                throw AtlasSavedError.invalidResponse
            }
            if trailContextKnown {
                trailContextGeneration = try generation(.accepted_trail_context_generation)
                trailContextAttempt = try c.decode(AtlasSavedNumber.self, forKey: .last_trail_context_attempt).value
            } else { trailContextGeneration = nil; trailContextAttempt = 0 }
            guard trailContextGeneration == nil || trailContextGeneration! <= trailContextAttempt else {
                throw AtlasSavedError.invalidResponse
            }
            trailWriteKnown = c.contains(.last_trail_write_attempt) && c.contains(.last_trail_write_operation)
            guard c.contains(.last_trail_write_attempt) == c.contains(.last_trail_write_operation) else {
                throw AtlasSavedError.invalidResponse
            }
            if trailWriteKnown {
                trailWriteAttempt = try c.decode(AtlasSavedNumber.self, forKey: .last_trail_write_attempt).value
                trailWriteOperation = try generation(.last_trail_write_operation)
            } else { trailWriteAttempt = 0; trailWriteOperation = nil }
            guard trailWriteOperation == nil || trailWriteOperation! <= trailWriteAttempt else { throw AtlasSavedError.invalidResponse }
            trailExportKnown = c.contains(.last_trail_export_attempt) && c.contains(.last_trail_export_operation)
            guard c.contains(.last_trail_export_attempt) == c.contains(.last_trail_export_operation) else {
                throw AtlasSavedError.invalidResponse
            }
            if trailExportKnown {
                trailExportAttempt = try c.decode(AtlasSavedNumber.self, forKey: .last_trail_export_attempt).value
                trailExportOperation = try generation(.last_trail_export_operation)
            } else { trailExportAttempt = 0; trailExportOperation = nil }
            guard trailExportOperation == nil || trailExportOperation! <= trailExportAttempt else { throw AtlasSavedError.invalidResponse }
            initial = try c.decode(AtlasSavedNumber.self, forKey: .initial_archive_bytes_read)
            memberBytes = try c.decode(AtlasSavedNumber.self, forKey: .member_bytes_read)
            memberCalls = try c.decode(AtlasSavedNumber.self, forKey: .member_read_calls)
        }
    }
}

/// The trusted pin identifies the FCBD page manifest, not a checksum of the
/// whole file. Coverage describes its recorded rows; short literals and text
/// encodings without matching postings still use exact saved-source scanning.
struct AtlasSavedIndex: Sendable, Decodable {
    let generation: UInt64
    let pin: String
    let members, indexed, uncovered, unavailable: UInt64
    let fileBytes, manifestBytes, pageBytes, pageLoads, cacheHits, cacheCapacity: UInt64

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        generation = try c.decode(AtlasSavedNumber.self, forKey: .index_generation).value
        pin = try c.decode(String.self, forKey: .index_pin)
        members = try c.decode(AtlasSavedNumber.self, forKey: .index_members).value
        indexed = try c.decode(AtlasSavedNumber.self, forKey: .index_indexed_files).value
        uncovered = try c.decode(AtlasSavedNumber.self, forKey: .index_uncovered_files).value
        unavailable = try c.decode(AtlasSavedNumber.self, forKey: .index_unavailable_files).value
        fileBytes = try c.decode(AtlasSavedNumber.self, forKey: .index_file_bytes).value
        manifestBytes = try c.decode(AtlasSavedNumber.self, forKey: .index_manifest_bytes_read).value
        pageBytes = try c.decode(AtlasSavedNumber.self, forKey: .index_page_bytes_read).value
        pageLoads = try c.decode(AtlasSavedNumber.self, forKey: .index_page_loads).value
        cacheHits = try c.decode(AtlasSavedNumber.self, forKey: .index_cache_hits).value
        cacheCapacity = try c.decode(AtlasSavedNumber.self, forKey: .index_cache_capacity_bytes).value
        guard generation > 0, AtlasSavedWire.digest(pin), members <= 65_536,
              indexed <= members, uncovered <= members - indexed, unavailable == members - indexed - uncovered,
              (32...UInt64(4 * 1024 * 1024 + 32)).contains(manifestBytes),
              manifestBytes <= fileBytes, fileBytes <= 24 * 1024 * 1024, cacheCapacity == 65_536,
              // Failed/canceled verification can read a page without ever
              // publishing it into the verified-page cache.
              pageLoads == 0 || pageBytes > 0,
              try c.decode(String.self, forKey: .index_kind) == "demand-paged-postings-v1",
              try c.decode(String.self, forKey: .index_pin_scope) == "page-manifest-envelope-sha256",
              try !c.decode(Bool.self, forKey: .index_body_verified_on_open) else {
            throw AtlasSavedError.invalidResponse
        }
    }
    private func validate(_ identity: AtlasSavedIdentity) throws {
        guard members == identity.members, indexed + uncovered == identity.captured,
              unavailable == identity.members - identity.captured else { throw AtlasSavedError.invalidResponse }
    }
    static func current(_ data: Data, identity: AtlasSavedIdentity, generation: UInt64?) throws -> Self? {
        // Detached info has no index fields. Reject contradictory metadata
        // instead of interpreting an omitted or null generation as an index.
        struct Presence: Decodable {
            let present: Bool
            init(from decoder: Decoder) throws {
                let c = try decoder.container(keyedBy: CodingKeys.self)
                present = CodingKeys.allCases.contains { c.contains($0) }
            }
        }
        guard let generation else {
            guard try !JSONDecoder().decode(Presence.self, from: data).present else { throw AtlasSavedError.invalidResponse }
            return nil
        }
        let index = try JSONDecoder().decode(Self.self, from: data)
        try index.validate(identity)
        guard index.generation == generation else { throw AtlasSavedError.invalidResponse }
        return index
    }
    static func decodeAttach(_ json: String?, identity: AtlasSavedIdentity, generation: UInt64, pin: String) throws -> Self {
        let data = try AtlasSavedWire.admit(json, handle: identity.owner, command: "index-attach", identity: identity)
        do {
            struct Attempt: Decodable { let last_index_attempt: AtlasSavedNumber }
            let index = try JSONDecoder().decode(Self.self, from: data)
            try index.validate(identity)
            guard index.generation == generation, index.pin == pin,
                  try JSONDecoder().decode(Attempt.self, from: data).last_index_attempt.value == generation,
                  index.pageBytes == 0, index.pageLoads == 0, index.cacheHits == 0 else { throw AtlasSavedError.invalidResponse }
            return index
        } catch let error as AtlasSavedError { throw error }
        catch { throw AtlasSavedError.invalidResponse }
    }
    static func decodeDetach(_ json: String?, identity: AtlasSavedIdentity, generation: UInt64) throws {
        let data = try AtlasSavedWire.admit(json, handle: identity.owner, command: "index-detach", identity: identity)
        struct Detached: Decodable {
            let accepted_index_generation: AtlasSavedSearchOptional<AtlasSavedNumber>
            let last_index_attempt: AtlasSavedNumber
        }
        do {
            let w = try JSONDecoder().decode(Detached.self, from: data)
            guard w.accepted_index_generation.value == nil, w.last_index_attempt.value == generation else {
                throw AtlasSavedError.invalidResponse
            }
            _ = try current(data, identity: identity, generation: nil)
        } catch let error as AtlasSavedError { throw error }
        catch { throw AtlasSavedError.invalidResponse }
    }
    private enum CodingKeys: CodingKey, CaseIterable {
        case index_generation, index_pin, index_kind, index_pin_scope, index_body_verified_on_open,
             index_members, index_indexed_files, index_uncovered_files, index_unavailable_files,
             index_file_bytes, index_manifest_bytes_read, index_page_bytes_read, index_page_loads,
             index_cache_hits, index_cache_capacity_bytes
    }
}

struct AtlasSavedMember: Decodable, Sendable, Identifiable {
    let id: UInt64
    let file: UInt64
    let path: AtlasSavedPath
    let observedBytes: UInt64
    let captured: Bool
    let digest: String?
    let reason: String?
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(AtlasSavedNumber.self, forKey: .member).value
        file = try c.decode(AtlasSavedNumber.self, forKey: .file_id).value
        path = try c.decode(AtlasSavedPath.self, forKey: .path)
        observedBytes = try c.decode(AtlasSavedNumber.self, forKey: .observed_bytes).value
        captured = try c.decode(Bool.self, forKey: .captured)
        digest = try c.decodeIfPresent(String.self, forKey: .source_digest)
        reason = try c.decodeIfPresent(String.self, forKey: .reason)
        guard id < 65_536, file == id + 1, path.isMember else { throw AtlasSavedError.invalidResponse }
        if captured {
            guard observedBytes <= AtlasSavedWire.memberBytes, let digest, AtlasSavedWire.digest(digest),
                  reason == nil else { throw AtlasSavedError.invalidResponse }
        } else {
            guard digest == nil, let reason, !reason.isEmpty, reason.utf8.count <= 96,
                  reason.utf8.allSatisfy({ (65...90).contains($0) || (48...57).contains($0) || $0 == 95 }) else {
                throw AtlasSavedError.invalidResponse
            }
        }
    }
    func matches(_ other: Self) -> Bool {
        id == other.id && file == other.file && path.bytes == other.path.bytes &&
            observedBytes == other.observedBytes && captured == other.captured && digest == other.digest && reason == other.reason
    }
    enum CodingKeys: CodingKey { case member, file_id, path, observed_bytes, captured, source_digest, reason }
}

struct AtlasSavedMembers: Sendable {
    let identity: AtlasSavedIdentity
    let start: UInt64
    let items: [AtlasSavedMember]
    let next: UInt64?
    static func decode(_ json: String?, identity: AtlasSavedIdentity, start: UInt64, limit: UInt64) throws -> Self {
        let data = try AtlasSavedWire.admit(json, handle: identity.owner, command: "members", identity: identity)
        struct Wire: Decodable { let members: [AtlasSavedMember]; let next_offset: AtlasSavedNumber? }
        do {
            let w = try JSONDecoder().decode(Wire.self, from: data)
            guard (1...128).contains(limit), start <= identity.members,
                  UInt64(w.members.count) == min(limit, identity.members - start) else { throw AtlasSavedError.invalidResponse }
            for (position, member) in w.members.enumerated() {
                guard member.id == start + UInt64(position) else { throw AtlasSavedError.invalidResponse }
            }
            let end = start + UInt64(w.members.count)
            guard w.next_offset?.value == (end < identity.members ? end : nil) else { throw AtlasSavedError.invalidResponse }
            return Self(identity: identity, start: start, items: w.members, next: w.next_offset?.value)
        } catch let error as AtlasSavedError { throw error }
        catch { throw AtlasSavedError.invalidResponse }
    }
}

enum AtlasSavedDirection: String, CaseIterable, Identifiable, Sendable {
    case all, outgoing, incoming, dependencies, dependents, cycle
    var id: String { rawValue }
    var isGraph: Bool { self == .dependencies || self == .dependents || self == .cycle }
    var label: String {
        switch self {
        case .all: return "All links"; case .outgoing: return "Outgoing"; case .incoming: return "Backlinks"
        case .dependencies: return "Linked descendants"; case .dependents: return "Link ancestors"; case .cycle: return "Link cycle"
        }
    }
    var selectionLabel: String {
        switch self {
        case .all: return "All documentation links"; case .outgoing: return "Links from"; case .incoming: return "Links to"
        case .dependencies: return "Documents reachable from"; case .dependents: return "Documents reaching"
        case .cycle: return "Documentation cycle containing"
        }
    }
    var code: UInt64 {
        switch self {
        case .all: return 0; case .outgoing: return 1; case .incoming: return 2
        case .dependencies: return 3; case .dependents: return 4; case .cycle: return 5
        }
    }
}
enum AtlasSavedLinkSide: String, Sendable { case evidence, target; var code: UInt64 { self == .evidence ? 0 : 1 } }

enum AtlasSavedFragmentResolution: String, Decodable, Sendable {
    case none, resolved, ambiguous, limited, unsupported, invalid, unresolved
    case documentStart = "document-start"
    case missingHeading = "missing-heading"
    case resolvedLines = "resolved-lines", missingLine = "missing-line"
}

struct AtlasSavedFragmentRange: Decodable, Sendable, Equatable {
    let start: UInt64
    let end: UInt64
    var contextStart: UInt64 { start > 128 ? start - 128 : 0 }
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        start = try c.decode(AtlasSavedNumber.self, forKey: .start).value
        end = try c.decode(AtlasSavedNumber.self, forKey: .end).value
        guard start < end, end <= AtlasSavedWire.memberBytes else { throw AtlasSavedError.invalidResponse }
    }
    static func matches(_ value: Any?, expected: Self?) -> Bool {
        guard let expected else { return value is NSNull }
        guard let range = value as? [String: Any] else { return false }
        return (range["start"] as? String).flatMap(AtlasReaderWire.integer) == expected.start &&
            (range["end"] as? String).flatMap(AtlasReaderWire.integer) == expected.end
    }
    private enum CodingKeys: CodingKey { case start, end }
}

struct AtlasSavedLink: Decodable, Sendable, Identifiable {
    let id: UInt64
    let sourceMember: UInt64
    let sourceFile: UInt64
    let sourceRevision: UInt64
    let sourceDigest: String
    let sourcePath: AtlasSavedPath
    let evidenceEnd: UInt64
    /// Parser occurrence and block order, never a link-token byte coordinate.
    let sourceOccurrence: UInt64
    let blockIndex: UInt64
    let destination: String
    let resolution: String
    let targetMember: UInt64?
    let targetPath: AtlasSavedPath?
    let suffix: String
    let fragmentResolution: AtlasSavedFragmentResolution
    let fragmentSlug: String?
    let targetRange: AtlasSavedFragmentRange?
    let graphDepth: UInt64?
    var fragmentUnresolved: Bool { ![.none, .documentStart, .resolved, .resolvedLines].contains(fragmentResolution) }
    var canOpenTarget: Bool { resolution == "captured" }
    var targetActionLabel: String {
        switch fragmentResolution {
        case .resolved: "Read captured heading"
        case .resolvedLines: "Read captured source lines"
        default: "Read captured target"
        }
    }
    var targetNavigationDescription: String {
        switch fragmentResolution {
        case .none: return "Captured target opens at byte 0."
        case .documentStart: return "Empty URL fragment selects the captured document's start."
        case .resolved:
            guard let targetRange, let fragmentSlug else { return "Captured heading unavailable." }
            return "Captured heading #\(fragmentSlug) · original bytes \(targetRange.start)..<\(targetRange.end)"
        case .resolvedLines:
            guard let targetRange, let lines = AtlasSourceLineFragment(fragmentSlug) else { return "Captured source line range unavailable." }
            return "Captured \(lines.label) · original bytes \(targetRange.start)..<\(targetRange.end)"
        case .missingLine: return "The requested source line range is absent from this capture. The target opens at byte 0."
        case .missingHeading: return "The requested heading is absent from the captured document. The target opens at byte 0."
        case .ambiguous: return "Multiple captured headings have this identity. The target opens at byte 0."
        case .limited: return "Fragment resolution reached a source or document limit. The target opens at byte 0."
        case .unsupported: return "This captured target has no supported navigation for the requested fragment. It opens at byte 0."
        case .invalid: return "The URL fragment is invalid. A captured target opens at byte 0."
        case .unresolved: return "The URL fragment is unresolved; no source destination is established."
        }
    }
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(AtlasSavedNumber.self, forKey: .link_id).value
        sourceMember = try c.decode(AtlasSavedNumber.self, forKey: .source_member).value
        sourceFile = try c.decode(AtlasSavedNumber.self, forKey: .source_file_id).value
        sourceRevision = try c.decode(AtlasSavedNumber.self, forKey: .source_revision).value
        sourceDigest = try c.decode(String.self, forKey: .source_digest)
        sourcePath = try c.decode(AtlasSavedPath.self, forKey: .source_path)
        let range = try c.decode(AtlasReaderWire.Range.self, forKey: .evidence_range).values()
        evidenceEnd = range.end
        destination = try c.decode(String.self, forKey: .destination)
        resolution = try c.decode(String.self, forKey: .resolution)
        guard c.contains(.target_member), c.contains(.target_path) else { throw AtlasSavedError.invalidResponse }
        targetMember = try c.decodeIfPresent(AtlasSavedNumber.self, forKey: .target_member)?.value
        targetPath = try c.decodeIfPresent(AtlasSavedPath.self, forKey: .target_path)
        suffix = try c.decode(String.self, forKey: .target_suffix)
        fragmentResolution = try c.decode(AtlasSavedFragmentResolution.self, forKey: .fragment_resolution)
        guard c.contains(.fragment_slug), c.contains(.target_range) else { throw AtlasSavedError.invalidResponse }
        fragmentSlug = try c.decodeIfPresent(String.self, forKey: .fragment_slug)
        targetRange = try c.decodeIfPresent(AtlasSavedFragmentRange.self, forKey: .target_range)
        sourceOccurrence = try c.decode(AtlasSavedNumber.self, forKey: .source_link_id).value
        blockIndex = try c.decode(AtlasSavedNumber.self, forKey: .block_index).value
        graphDepth = try c.decodeIfPresent(AtlasSavedNumber.self, forKey: .graph_depth)?.value
        guard (1...4096).contains(id), sourceMember < 65_536, sourceFile == sourceMember + 1,
              sourceRevision == sourceFile, AtlasSavedWire.digest(sourceDigest), sourcePath.isMember,
              range.start == 0, evidenceEnd > 0, evidenceEnd <= AtlasSavedWire.documentBytes,
              (1...131_072).contains(sourceOccurrence), blockIndex < 131_072, destination.utf8.count <= 4096,
              suffix.utf8.count <= destination.utf8.count,
              (fragmentResolution != .none) == suffix.contains("#"),
              ["captured", "unavailable", "missing", "external", "unresolved"].contains(resolution),
              graphDepth == nil || graphDepth! <= 8192 else {
            throw AtlasSavedError.invalidResponse
        }
        if resolution == "captured" || resolution == "unavailable" {
            guard let targetMember, targetMember < 65_536, let targetPath, targetPath.isMember else {
                throw AtlasSavedError.invalidResponse
            }
            if targetMember == sourceMember {
                guard resolution == "captured", targetPath.bytes == sourcePath.bytes else { throw AtlasSavedError.invalidResponse }
            }
        } else {
            guard targetMember == nil, targetPath == nil else { throw AtlasSavedError.invalidResponse }
        }
        if let fragmentSlug {
            guard !fragmentSlug.isEmpty, fragmentSlug.utf8.count <= 4096,
                  fragmentSlug.unicodeScalars.allSatisfy({ $0.value >= 32 && !(127...159).contains($0.value) }) else {
                throw AtlasSavedError.invalidResponse
            }
        }
        switch fragmentResolution {
        case .none, .invalid:
            guard fragmentSlug == nil, targetRange == nil else { throw AtlasSavedError.invalidResponse }
        case .documentStart:
            guard resolution == "captured", fragmentSlug == nil, targetRange == nil,
                  let mark = suffix.firstIndex(of: "#"), suffix.index(after: mark) == suffix.endIndex else {
                throw AtlasSavedError.invalidResponse
            }
        case .resolved:
            guard resolution == "captured", fragmentSlug != nil, let targetRange,
                  targetRange.end <= AtlasSavedWire.documentBytes,
                  targetMember != sourceMember || targetRange.end <= evidenceEnd else { throw AtlasSavedError.invalidResponse }
        case .resolvedLines:
            guard resolution == "captured", AtlasSourceLineFragment(fragmentSlug) != nil, let targetRange,
                  let targetPath, AtlasSourceLineFragment.admitsSourcePath(targetPath.bytes),
                  targetMember != sourceMember || targetRange.end <= evidenceEnd else { throw AtlasSavedError.invalidResponse }
        case .missingLine:
            guard resolution == "captured", AtlasSourceLineFragment(fragmentSlug) != nil, targetRange == nil,
                  let targetPath, AtlasSourceLineFragment.admitsSourcePath(targetPath.bytes) else { throw AtlasSavedError.invalidResponse }
        case .missingHeading, .ambiguous, .limited, .unsupported:
            guard resolution == "captured", fragmentSlug != nil, targetRange == nil else { throw AtlasSavedError.invalidResponse }
        case .unresolved:
            guard resolution != "captured", targetRange == nil else { throw AtlasSavedError.invalidResponse }
        }
    }
    func matches(_ other: Self) -> Bool {
        let sameSlug: Bool
        switch (fragmentSlug, other.fragmentSlug) {
        case (.none, .none): sameSlug = true
        case (.some(let lhs), .some(let rhs)): sameSlug = lhs.utf8.elementsEqual(rhs.utf8)
        default: sameSlug = false
        }
        return id == other.id && sourceMember == other.sourceMember && sourceDigest == other.sourceDigest &&
            sourcePath.bytes == other.sourcePath.bytes && evidenceEnd == other.evidenceEnd &&
            sourceOccurrence == other.sourceOccurrence && blockIndex == other.blockIndex &&
            destination.utf8.elementsEqual(other.destination.utf8) && resolution == other.resolution &&
            targetMember == other.targetMember && targetPath?.bytes == other.targetPath?.bytes &&
            suffix.utf8.elementsEqual(other.suffix.utf8) && fragmentResolution == other.fragmentResolution &&
            sameSlug &&
            targetRange == other.targetRange
    }
    /// Both inventories use the same upstream parser on the same immutable
    /// member. Equal URL text alone cannot substitute another occurrence.
    func matchesDocumentOccurrence(_ target: AtlasReaderDocumentLinkTarget, source: AtlasSavedMember) -> Bool {
        source.captured && sourceMember == source.id && sourceFile == source.file
            && sourceRevision == source.file && sourceDigest == source.digest
            && sourcePath.bytes == source.path.bytes && evidenceEnd == source.observedBytes
            && sourceOccurrence == target.link.id && blockIndex == target.link.blockIndex
            && target.link.evidence.start == 0 && target.link.evidence.end == evidenceEnd
            && target.link.kind == .local
            && destination.utf8.elementsEqual(target.link.destination.utf8)
            && target.inventory.identity.pathBytes == source.path.bytes
            && target.inventory.identity.capturedBytes == source.observedBytes
    }
    enum CodingKeys: CodingKey {
        case link_id, source_member, source_file_id, source_revision, source_digest, source_path, evidence_range,
             destination, resolution, target_member, target_path, target_suffix, fragment_resolution,
             fragment_slug, target_range, source_link_id, block_index, graph_depth
    }
}

struct AtlasSavedDocumentGraph: Sendable, Equatable {
    let nodes, edges, omitted, reachable: UInt64
    /// The selected root belongs to a cycle; downstream cycles alone do not qualify.
    let hasCycle: Bool
}

struct AtlasSavedRelationships: Sendable {
    let id = UUID()
    let identity: AtlasSavedIdentity
    let extractor: String
    let generation: UInt64
    let direction: AtlasSavedDirection
    let graph: AtlasSavedDocumentGraph?
    let member: UInt64?
    let start, limit: UInt64
    let links: [AtlasSavedLink]
    let next: UInt64?
    let complete: Bool
    let truncated: Bool
    let markdown, scanned, unavailable, unsupported, sourceLimited, diagnostics, retained, seen, matching, sourceBytes, readCalls: UInt64

    func matchesInventory(_ other: Self) -> Bool {
        identity == other.identity && extractor == other.extractor && generation == other.generation && direction == other.direction
            && graph == other.graph
            && member == other.member && complete == other.complete && truncated == other.truncated
            && markdown == other.markdown && scanned == other.scanned && unavailable == other.unavailable
            && unsupported == other.unsupported && sourceLimited == other.sourceLimited
            && diagnostics == other.diagnostics && retained == other.retained && seen == other.seen
            && matching == other.matching && sourceBytes == other.sourceBytes && readCalls == other.readCalls
    }

    static func decode(_ json: String?, identity: AtlasSavedIdentity, generation: UInt64,
        direction: AtlasSavedDirection, member: UInt64?, start: UInt64, limit: UInt64, preparing: Bool = false) throws -> Self {
        let data = try AtlasSavedWire.admit(json, handle: identity.owner,
            command: preparing ? "relationships-prepare" : "relationships", identity: identity)
        do {
            let w = try JSONDecoder().decode(Wire.self, from: data)
            let markdown = w.markdown_members.value, scanned = w.scanned_markdown_members.value
            let unavailable = w.unavailable_markdown_members.value, unsupported = w.unsupported_markdown_members.value
            let limited = w.source_limited_members.value, diagnostics = w.diagnostic_markdown_members.value
            guard generation > 0, w.relationship_generation.value == generation,
                  w.projection == "markdown-document-links", w.evidence_precision == AtlasSavedWire.evidencePrecision,
                  w.resolver == "fmd-exact-member-v1", !w.extractor.isEmpty, w.extractor.utf8.count <= 256,
                  w.completeness_scope == "parsed-document-links-in-saved-manifest",
                  w.direction == direction.rawValue, w.filter_member?.value == member,
                  (w.offset == nil) == (w.limit == nil),
                  w.offset == nil || (w.offset?.value == start && w.limit?.value == limit),
                  !direction.isGraph || (w.offset?.value == start && w.limit?.value == limit),
                  (direction == .all) == (member == nil), member == nil || member! < identity.members,
                  (1...128).contains(limit), markdown <= identity.members, scanned <= markdown,
                  unavailable <= markdown, unsupported <= markdown, limited <= markdown, diagnostics <= scanned,
                  scanned + unavailable + unsupported + limited == markdown,
                  w.retained_links.value <= 4096, w.links_seen.value >= w.retained_links.value,
                  w.matching_links.value <= w.retained_links.value,
                  w.retained_source_payload_bytes.value == 0, w.member_bytes_read.value <= AtlasSavedWire.relationshipBytes,
                  w.relationships_complete == (identity.discoveryComplete && scanned == markdown && diagnostics == 0 && !w.truncated),
                  start <= w.matching_links.value,
                  UInt64(w.links.count) <= min(limit, w.matching_links.value - start),
                  !w.links.isEmpty || start == w.matching_links.value else { throw AtlasSavedError.invalidResponse }
            let graph: AtlasSavedDocumentGraph?
            if direction.isGraph {
                guard w.graph_projection == "captured-document-links-v1",
                      let nodes = w.graph_nodes?.value, let edges = w.graph_edges?.value,
                      let omitted = w.graph_omitted_links?.value, let reachable = w.graph_reachable_files?.value,
                      let hasCycle = w.graph_has_cycle,
                      nodes > 0, nodes <= min(identity.captured, 8193), edges <= 4096,
                      omitted <= w.retained_links.value, edges <= w.retained_links.value - omitted,
                      (edges == 0) == (w.retained_links.value == omitted),
                      nodes <= edges * 2 + 1, reachable < nodes, reachable <= edges,
                      w.matching_links.value <= w.retained_links.value - omitted,
                      !hasCycle || edges > 0,
                      (w.matching_links.value == 0) == (reachable == 0 && !hasCycle),
                      direction != .cycle || hasCycle == (w.matching_links.value > 0),
                      direction != .cycle || hasCycle || reachable == 0 else { throw AtlasSavedError.invalidResponse }
                graph = AtlasSavedDocumentGraph(nodes: nodes, edges: edges, omitted: omitted,
                    reachable: reachable, hasCycle: hasCycle)
            } else {
                guard w.graph_projection == nil, w.graph_nodes == nil, w.graph_edges == nil,
                      w.graph_omitted_links == nil, w.graph_reachable_files == nil, w.graph_has_cycle == nil else {
                    throw AtlasSavedError.invalidResponse
                }
                graph = nil
            }
            var lastID: UInt64 = 0
            var observedReachable = Set<UInt64>()
            for (position, link) in w.links.enumerated() {
                guard link.id > lastID, link.id <= w.retained_links.value, link.sourceMember < identity.members,
                      link.targetMember == nil || link.targetMember! < identity.members else { throw AtlasSavedError.invalidResponse }
                switch direction {
                case .all: guard link.id == start + UInt64(position) + 1 else { throw AtlasSavedError.invalidResponse }
                case .outgoing: guard link.sourceMember == member else { throw AtlasSavedError.invalidResponse }
                case .incoming: guard link.targetMember == member else { throw AtlasSavedError.invalidResponse }
                case .dependencies, .dependents, .cycle: break
                }
                if let graph {
                    guard link.canOpenTarget, let target = link.targetMember, let depth = link.graphDepth,
                          depth < graph.nodes, depth <= graph.reachable,
                          (depth == 0) == (link.sourceMember == member) else { throw AtlasSavedError.invalidResponse }
                    if link.sourceMember != member { observedReachable.insert(link.sourceMember) }
                    if target != member { observedReachable.insert(target) }
                } else if link.graphDepth != nil { throw AtlasSavedError.invalidResponse }
                lastID = link.id
            }
            if let graph, UInt64(observedReachable.count) > graph.reachable { throw AtlasSavedError.invalidResponse }
            let end = start + UInt64(w.links.count)
            guard w.next_offset?.value == (end < w.matching_links.value ? end : nil) else { throw AtlasSavedError.invalidResponse }
            return Self(identity: identity, extractor: w.extractor, generation: generation, direction: direction, graph: graph, member: member,
                start: start, limit: limit, links: w.links, next: w.next_offset?.value, complete: w.relationships_complete,
                truncated: w.truncated, markdown: markdown, scanned: scanned, unavailable: unavailable,
                unsupported: unsupported, sourceLimited: limited, diagnostics: diagnostics,
                retained: w.retained_links.value, seen: w.links_seen.value, matching: w.matching_links.value,
                sourceBytes: w.member_bytes_read.value, readCalls: w.member_read_calls.value)
        } catch let error as AtlasSavedError { throw error }
        catch { throw AtlasSavedError.invalidResponse }
    }
    func matchesCoverage(_ w: Wire) -> Bool {
        generation == w.relationship_generation.value && extractor == w.extractor
            && w.projection == "markdown-document-links" && w.evidence_precision == AtlasSavedWire.evidencePrecision
            && w.resolver == "fmd-exact-member-v1" && w.completeness_scope == "parsed-document-links-in-saved-manifest"
            && complete == w.relationships_complete && truncated == w.truncated
            && markdown == w.markdown_members.value && scanned == w.scanned_markdown_members.value
            && unavailable == w.unavailable_markdown_members.value && unsupported == w.unsupported_markdown_members.value
            && sourceLimited == w.source_limited_members.value && diagnostics == w.diagnostic_markdown_members.value
            && retained == w.retained_links.value && seen == w.links_seen.value
            && sourceBytes == w.member_bytes_read.value && readCalls == w.member_read_calls.value
            && w.retained_source_payload_bytes.value == 0
    }
    struct Wire: Decodable {
        let relationship_generation: AtlasSavedNumber
        let projection, evidence_precision, resolver, extractor, completeness_scope, direction: String
        let relationships_complete, truncated: Bool
        let markdown_members, scanned_markdown_members, unavailable_markdown_members, unsupported_markdown_members: AtlasSavedNumber
        let source_limited_members, diagnostic_markdown_members, retained_links, links_seen, matching_links: AtlasSavedNumber
        let member_bytes_read, member_read_calls, retained_source_payload_bytes: AtlasSavedNumber
        let filter_member, next_offset: AtlasSavedNumber?
        let offset, limit: AtlasSavedNumber?
        let graph_projection: String?
        let graph_nodes, graph_edges, graph_omitted_links, graph_reachable_files: AtlasSavedNumber?
        let graph_has_cycle: Bool?
        let links: [AtlasSavedLink]
    }
}

/// Endpoints come from a captured member or an accepted captured-link row.
/// Link targets carry member/path identity; exact bytes are checked again by
/// the existing relationship-reader handoff before a reader is published.
struct AtlasSavedDocumentPathFile: Sendable, Equatable {
    let member: UInt64
    let path: AtlasSavedPath
    var file: UInt64 { member + 1 }
    init(_ member: AtlasSavedMember) throws {
        guard member.captured else { throw AtlasSavedError.invalidInput }
        self.member = member.id; path = member.path
    }
    init(_ link: AtlasSavedLink, side: AtlasSavedLinkSide) throws {
        if side == .evidence { member = link.sourceMember; path = link.sourcePath }
        else {
            guard link.canOpenTarget, let member = link.targetMember, let path = link.targetPath else {
                throw AtlasSavedError.invalidResponse
            }
            self.member = member; self.path = path
        }
    }
    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.member == rhs.member && lhs.path.bytes == rhs.path.bytes
    }
}

/// Hop order and parent-page authority are separate from ordinary link order.
struct AtlasSavedDocumentPath: Sendable, Identifiable {
    let id = UUID()
    let parent: AtlasSavedRelationships
    let source, target: AtlasSavedDocumentPathFile
    let nodes, edges, omitted: UInt64
    let found: Bool
    let hops: UInt64?
    let start, limit: UInt64
    let links: [AtlasSavedLink]
    let next: UInt64?
    var identity: AtlasSavedIdentity { parent.identity }
    var generation: UInt64 { parent.generation }
    var summary: String {
        let result: String
        if source.member == target.member {
            result = "The endpoints are the same captured file: zero hops. This is not evidence of a cycle."
        } else if let hops {
            result = "Shortest captured documentation path: \(hops) link \(hops == 1 ? "hop" : "hops")."
        } else { result = "No path was found between these files in the captured documentation links." }
        return result + " Each link costs one hop; ties follow ascending file IDs and the first retained occurrence of each edge. "
            + "\(edges) distinct captured edges; \(omitted) retained links have no captured destination. "
            + "Omitted or unparsed documentation can change the result. This describes Markdown navigation, not source-code dependencies."
    }
    func matchesRoute(_ other: Self) -> Bool {
        parent.id == other.parent.id && parent.matchesInventory(other.parent) && source == other.source && target == other.target
            && nodes == other.nodes && edges == other.edges && omitted == other.omitted && found == other.found && hops == other.hops
    }
    func validateContinuation(_ nextPage: Self) throws {
        guard matchesRoute(nextPage), next == nextPage.start, let last = links.last, let first = nextPage.links.first,
              try AtlasSavedDocumentPathFile(last, side: .target) == AtlasSavedDocumentPathFile(first, side: .evidence),
              Set(links.map(\.id)).isDisjoint(with: nextPage.links.map(\.id)),
              Set(links.map(\.sourceMember)).isDisjoint(with: nextPage.links.flatMap { [$0.sourceMember, $0.targetMember!] }) else {
            throw AtlasSavedError.invalidResponse
        }
    }
    static func decode(_ json: String?, parent: AtlasSavedRelationships, source: AtlasSavedDocumentPathFile,
        target: AtlasSavedDocumentPathFile, start: UInt64 = 0, limit: UInt64 = 64) throws -> Self {
        guard parent.generation > 0, source.member < parent.identity.members, target.member < parent.identity.members,
              (source.member == target.member) == (source.path.bytes == target.path.bytes),
              (1...128).contains(limit) else { throw AtlasSavedError.invalidInput }
        let data = try AtlasSavedWire.admit(json, handle: parent.identity.owner, command: "relationships-path", identity: parent.identity)
        do {
            let w = try JSONDecoder().decode(AtlasSavedRelationships.Wire.self, from: data)
            let route = try JSONDecoder().decode(Wire.self, from: data)
            guard parent.matchesCoverage(w), w.direction == "path", w.filter_member == nil,
                  w.offset?.value == start, w.limit?.value == limit,
                  route.path_policy == "unit-hop-bfs-ascending-file-id-first-occurrence-v1",
                  w.graph_projection == "captured-document-links-v1", w.graph_reachable_files == nil, w.graph_has_cycle == nil,
                  route.path_source_member.value == source.member, route.path_target_member.value == target.member,
                  route.path_source_file_id.value == source.file, route.path_target_file_id.value == target.file,
                  route.path_source_path.isMember, route.path_target_path.isMember,
                  route.path_source_path.bytes == source.path.bytes, route.path_target_path.bytes == target.path.bytes,
                  let nodes = w.graph_nodes?.value, let edges = w.graph_edges?.value, let omitted = w.graph_omitted_links?.value,
                  nodes > 0, nodes <= min(parent.identity.captured, 8193), edges <= 4096,
                  omitted <= parent.retained, edges <= parent.retained - omitted,
                  (edges == 0) == (parent.retained == omitted), nodes <= edges * 2 + 1 else {
                throw AtlasSavedError.invalidResponse
            }
            let found = route.path_found, hops = route.path_hops?.value, total = w.matching_links.value
            guard total == (hops ?? 0), found == (hops != nil), total <= edges,
                  !found || total < nodes, source.member != target.member || (found && total == 0),
                  !found || (total == 0) == (source.member == target.member),
                  start <= total, UInt64(w.links.count) <= min(limit, total - start),
                  start == total ? w.links.isEmpty : !w.links.isEmpty else { throw AtlasSavedError.invalidResponse }
            if let graph = parent.graph {
                guard edges == graph.edges, omitted == graph.omitted, nodes == graph.nodes else { throw AtlasSavedError.invalidResponse }
            }
            let end = start + UInt64(w.links.count), next = w.next_offset?.value
            guard next == (end < total ? end : nil) else { throw AtlasSavedError.invalidResponse }
            var ids = Set<UInt64>(), visited = Set<UInt64>(), files: [UInt64: AtlasSavedDocumentPathFile] = [:]
            var paths: [[UInt8]: UInt64] = [:], previous: AtlasSavedDocumentPathFile?
            for (position, link) in w.links.enumerated() {
                guard link.graphDepth == nil, link.canOpenTarget, link.id <= parent.retained,
                      ids.insert(link.id).inserted, link.sourceMember < parent.identity.members,
                      let targetMember = link.targetMember, targetMember < parent.identity.members else { throw AtlasSavedError.invalidResponse }
                if let original = parent.links.first(where: { $0.id == link.id }), !original.matches(link) {
                    throw AtlasSavedError.invalidResponse
                }
                for original in parent.links where original.sourceMember == link.sourceMember {
                    guard original.sourceDigest == link.sourceDigest, original.evidenceEnd == link.evidenceEnd,
                          original.sourcePath.bytes == link.sourcePath.bytes else { throw AtlasSavedError.invalidResponse }
                }
                let from = try AtlasSavedDocumentPathFile(link, side: .evidence)
                let to = try AtlasSavedDocumentPathFile(link, side: .target)
                guard previous == nil || previous == from else { throw AtlasSavedError.invalidResponse }
                if position == 0 { visited.insert(from.member) }
                guard visited.insert(to.member).inserted else { throw AtlasSavedError.invalidResponse }
                for file in [from, to] {
                    if let old = files[file.member], old != file { throw AtlasSavedError.invalidResponse }
                    if let old = paths[file.path.bytes], old != file.member { throw AtlasSavedError.invalidResponse }
                    for endpoint in [source, target] {
                        guard (file.member == endpoint.member) == (file.path.bytes == endpoint.path.bytes),
                              file.member != endpoint.member || file == endpoint else { throw AtlasSavedError.invalidResponse }
                    }
                    files[file.member] = file; paths[file.path.bytes] = file.member
                }
                guard from.member != target.member, to.member != source.member,
                      from.member != source.member || start + UInt64(position) == 0,
                      to.member != target.member || start + UInt64(position) + 1 == total else { throw AtlasSavedError.invalidResponse }
                previous = to
            }
            guard UInt64(visited.count) <= nodes,
                  start != 0 || w.links.first == nil || w.links.first?.sourceMember == source.member,
                  end != total || w.links.last == nil || w.links.last?.targetMember == target.member else { throw AtlasSavedError.invalidResponse }
            return Self(parent: parent, source: source, target: target, nodes: nodes, edges: edges, omitted: omitted,
                found: found, hops: hops, start: start, limit: limit, links: w.links, next: next)
        } catch let error as AtlasSavedError { throw error }
        catch { throw AtlasSavedError.invalidResponse }
    }
    private struct Wire: Decodable {
        let path_policy: String
        let path_source_member, path_target_member, path_source_file_id, path_target_file_id: AtlasSavedNumber
        let path_source_path, path_target_path: AtlasSavedPath
        let path_found: Bool
        let path_hops: AtlasSavedNumber?
        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            path_policy = try c.decode(String.self, forKey: .path_policy)
            path_source_member = try c.decode(AtlasSavedNumber.self, forKey: .path_source_member)
            path_target_member = try c.decode(AtlasSavedNumber.self, forKey: .path_target_member)
            path_source_file_id = try c.decode(AtlasSavedNumber.self, forKey: .path_source_file_id)
            path_target_file_id = try c.decode(AtlasSavedNumber.self, forKey: .path_target_file_id)
            path_source_path = try c.decode(AtlasSavedPath.self, forKey: .path_source_path)
            path_target_path = try c.decode(AtlasSavedPath.self, forKey: .path_target_path)
            path_found = try c.decode(Bool.self, forKey: .path_found)
            guard c.contains(.path_hops) else { throw AtlasSavedError.invalidResponse }
            path_hops = try c.decodeIfPresent(AtlasSavedNumber.self, forKey: .path_hops)
        }
        enum CodingKeys: CodingKey {
            case path_policy, path_source_member, path_target_member, path_source_file_id, path_target_file_id
            case path_source_path, path_target_path, path_found, path_hops
        }
    }
}

enum AtlasSavedDocumentGraphRequest: Sendable {
    case page(generation: UInt64, direction: AtlasSavedDirection, member: UInt64, start: UInt64, limit: UInt64)
    case path(generation: UInt64, source: UInt64, target: UInt64, start: UInt64, limit: UInt64)
}

enum AtlasSavedRequest: Sendable {
    case open(path: String), info
    case openWithCatalog(AtlasSavedCatalogOpenRequest)
    case writeCatalog(operation: UInt64, destination: String)
    case catalogReceipt(operation: UInt64)
    case members(start: UInt64, limit: UInt64)
    case attachIndex(generation: UInt64, path: String, pin: String)
    case detachIndex(generation: UInt64)
    case buildIndex(operation: UInt64, destination: String, limits: AtlasSavedIndexBuildLimits)
    case refreshIndex(operation: UInt64, base: AtlasSavedIndexRefreshBase, destination: String, limits: AtlasSavedIndexBuildLimits)
    case indexBuildReceipt(operation: UInt64)
    case search(generation: UInt64, needle: String, matches: UInt64)
    case countedSearch(generation: UInt64, needle: String, matches: UInt64)
    case matchingSearch(generation: UInt64, needle: String, caseSensitive: Bool, countAllMatches: Bool, matches: UInt64)
    case searchWindow(generation: UInt64, needle: String, caseSensitive: Bool, countAllMatches: Bool,
        matches: UInt64, skipMatches: UInt64)
    case scopedSearchWindow(generation: UInt64, needle: String, caseSensitive: Bool, countAllMatches: Bool,
        matches: UInt64, skipMatches: UInt64, scope: AtlasSavedStructureScope)
    case rawSearchWindow(generation: UInt64, needle: [UInt8], countAllMatches: Bool,
        matches: UInt64, skipMatches: UInt64, scope: AtlasSavedStructureScope)
    case results(generation: UInt64, start: UInt64, limit: UInt64)
    case clearResults(generation: UInt64)
    case openHit(reader: UInt64, generation: UInt64, hit: UInt64)
    case expressionSearch(generation: UInt64, query: String, matches: UInt64, scanBytes: UInt64)
    case countedExpressionSearch(generation: UInt64, query: String, matches: UInt64, scanBytes: UInt64)
    case matchingExpressionSearch(generation: UInt64, query: String, caseSensitive: Bool,
        countAllMatches: Bool, matches: UInt64, scanBytes: UInt64)
    case expressionWindow(generation: UInt64, query: String, caseSensitive: Bool, countAllMatches: Bool,
        matches: UInt64, scanBytes: UInt64, skipMatches: UInt64)
    case scopedExpressionWindow(generation: UInt64, query: String, caseSensitive: Bool, countAllMatches: Bool,
        matches: UInt64, scanBytes: UInt64, skipMatches: UInt64, scope: AtlasSavedStructureScope)
    case expressionResults(generation: UInt64, start: UInt64, limit: UInt64)
    case clearExpression(generation: UInt64)
    case openExpressionHit(reader: UInt64, generation: UInt64, hit: UInt64)
    case structureSearch(generation: UInt64, mode: AtlasSavedSearchMode, nameMode: AtlasSearchNameMode,
        query: String, matches: UInt64, sourceBytes: UInt64, policy: AtlasSavedStructurePolicy = .standard)
    case structureWindow(generation: UInt64, mode: AtlasSavedSearchMode, nameMode: AtlasSearchNameMode,
        query: String, matches: UInt64, sourceBytes: UInt64, skipMatches: UInt64,
        policy: AtlasSavedStructurePolicy = .standard)
    case structureResults(generation: UInt64, start: UInt64, limit: UInt64)
    case clearStructure(generation: UInt64)
    case openStructureHit(reader: UInt64, generation: UInt64, hit: UInt64)
    case prepareRelationships(generation: UInt64, links: UInt64, bytes: UInt64)
    case relationships(generation: UInt64, direction: AtlasSavedDirection, member: UInt64?, start: UInt64, limit: UInt64)
    case clearRelationships(generation: UInt64)
    case openMember(reader: UInt64, member: UInt64)
    case openRelationship(reader: UInt64, generation: UInt64, link: UInt64, side: AtlasSavedLinkSide)
    case prepareImports(generation: UInt64, imports: UInt64, bytes: UInt64)
    case imports(generation: UInt64, direction: AtlasSavedImportDirection, member: UInt64?, start: UInt64, limit: UInt64)
    case importPath(generation: UInt64, source: UInt64, target: UInt64, start: UInt64, limit: UInt64)
    case clearImports(generation: UInt64)
    case openImport(reader: UInt64, generation: UInt64, importID: UInt64, side: AtlasSavedLinkSide)
    case pathSearch(generation: UInt64, query: [UInt8], mode: AtlasSavedPathMode, caseSensitive: Bool, results: UInt64, work: UInt64)
    case pathResults(generation: UInt64, start: UInt64, limit: UInt64)
    case clearPaths(generation: UInt64)
    case openPathHit(reader: UInt64, generation: UInt64, hit: UInt64)
}

struct AtlasSavedTransport: Sendable {
    let create: @Sendable () -> UInt64
    let run: @Sendable (UInt64, AtlasSavedRequest) -> String?
    let cancel: @Sendable (UInt64) -> Bool
    let close: @Sendable (UInt64) -> Bool
    let retirementFailed: @Sendable () -> Void
    let readerDomain: UUID?
    // Archive/member authority is separate from the ordinary reader transport.
    // Optional closures keep older embedders/source-only fixture hosts valid.
    var imagesAuthorize: (@Sendable (UInt64, UInt64, UInt64, UInt64) -> String?)? = nil
    var imagePrepare: (@Sendable (UInt64, UInt64, UInt64, UInt64, UInt64, UInt64) -> String?)? = nil
    var regexSearch: (@Sendable (UInt64, AtlasSavedRegexRequest) -> String?)? = nil
    var documentationGraph: (@Sendable (UInt64, AtlasSavedDocumentGraphRequest) -> String?)? = nil
}
