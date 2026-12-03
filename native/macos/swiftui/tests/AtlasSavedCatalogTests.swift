import Foundation
import Dispatch

/// Only the foreign boundary is injected. Production opening-proof admission,
/// candidate publication, retained-reader ownership and write reconciliation run.
/// Rust tests own actual FCBC hashing, filesystem effects and member integrity.
private final class SavedCatalogFixture: @unchecked Sendable {
    struct Write: Sendable { let owner, operation: UInt64; let destination: String }
    private enum Route: Sendable { case full, catalog(AtlasSavedCatalogOpenRequest) }
    let base = SavedRepositoryFixture(searchVectors: true)
    let pin = String(repeating: "a", count: 64)
    let entered = DispatchSemaphore(value: 0), resume = DispatchSemaphore(value: 0)
    private let lock = NSLock()
    private var routes: [UInt64: Route] = [:]
    private var faults: [UInt64: String] = [:]
    private var attempts: [UInt64: UInt64] = [:]
    private var receipts: [UInt64: (UInt64, String)] = [:]
    private var operations: [Write] = []
    private var receiptOperations: [UInt64] = []
    private var requestedCatalogs: [AtlasSavedCatalogOpenRequest] = []
    private var normalOpens = 0
    private var nextOpenFault: String?
    private var nextWriteFault: String?
    private var failedReceiptReads = 0
    private var blocked: String?
    private func locked<T>(_ body: () -> T) -> T { lock.lock(); defer { lock.unlock() }; return body() }
    var writes: [Write] { locked { operations } }
    var receiptReads: [UInt64] { locked { receiptOperations } }
    var catalogOpens: [AtlasSavedCatalogOpenRequest] { locked { requestedCatalogs } }
    var fullOpens: Int { locked { normalOpens } }
    func corruptNextOpen(_ kind: String) { locked { nextOpenFault = kind } }
    func corruptInfo(_ owner: UInt64, _ kind: String) { locked { faults[owner] = kind } }
    func corruptNextWrite(_ kind: String, receiptFailures: Int = 0) {
        locked { nextWriteFault = kind; failedReceiptReads = receiptFailures }
    }
    func blockNext(_ stage: String) { locked { blocked = stage } }
    private func pause(_ stage: String) {
        let shouldPause = locked { let same = blocked == stage; if same { blocked = nil }; return same }
        if shouldPause {
            entered.signal()
            precondition(resume.wait(timeout: .now() + .seconds(5)) == .success)
        }
    }
    func object(_ json: String) -> [String: Any] {
        try! JSONSerialization.jsonObject(with: Data(json.utf8)) as! [String: Any]
    }
    static let proofKeys = ["archive_open_validation", "archive_body_verified_on_open", "member_verification",
        "catalog_path", "catalog_digest", "catalog_bytes_read", "catalog_read_calls", "can_write_catalog",
        "last_catalog_write_attempt", "last_catalog_write_operation"]
    func proof(_ original: [String: Any], catalog: AtlasSavedCatalogOpenRequest? = nil,
        attempt: UInt64 = 0, operation: UInt64? = nil) -> [String: Any] {
        var out = original
        out.merge([
            "archive_open_validation": catalog == nil ? "full-archive" : "trusted-catalog-and-boundaries",
            "archive_body_verified_on_open": catalog == nil, "member_verification": "digest-before-publication",
            "initial_archive_bytes_read": catalog == nil ? "2048" : "56",
            "catalog_path": catalog.map { base.path(Array($0.catalog.utf8), $0.catalog) as Any } ?? NSNull(),
            "catalog_digest": catalog.map { $0.pin as Any } ?? NSNull(),
            "catalog_bytes_read": catalog == nil ? "0" : "512", "catalog_read_calls": catalog == nil ? "0" : "2",
            "can_write_catalog": catalog == nil, "last_catalog_write_attempt": String(attempt),
            "last_catalog_write_operation": operation.map { String($0) as Any } ?? NSNull()
        ]) { _, next in next }
        return out
    }
    func info(_ owner: UInt64, path: String, catalog: AtlasSavedCatalogOpenRequest? = nil) -> [String: Any] {
        proof(base.info(owner, path: path), catalog: catalog)
    }
    private func decorate(_ json: String, owner: UInt64) -> String {
        let state = locked { (routes[owner], attempts[owner] ?? 0, receipts[owner]?.0, faults[owner]) }
        let catalog: AtlasSavedCatalogOpenRequest?
        if case .some(.catalog(let request)) = state.0 { catalog = request } else { catalog = nil }
        var out = proof(object(json), catalog: catalog, attempt: state.1, operation: state.2)
        switch state.3 {
        case "legacy": for key in Self.proofKeys { out.removeValue(forKey: key) }
        case "pin": out["catalog_digest"] = String(repeating: "b", count: 64)
        case "catalog": out["catalog_path"] = base.path(Array("/other.fcbc".utf8), "/other.fcbc")
        case "fallback": out = proof(out, attempt: state.1, operation: state.2)
        case "policy": out.removeValue(forKey: "member_verification")
        case "body": out["archive_body_verified_on_open"] = true
        case "calls": out["catalog_read_calls"] = String(UInt64.max)
        default: break
        }
        return base.encode(out)
    }
    private func open(_ owner: UInt64, path: String, catalog: AtlasSavedCatalogOpenRequest?,
        upstream: AtlasSavedTransport) -> String? {
        let fault = locked {
            if let catalog { requestedCatalogs.append(catalog) } else { normalOpens += 1 }
            let value = nextOpenFault; nextOpenFault = nil; return value
        }
        pause("open")
        guard fault != "refused", catalog?.pin == nil || catalog?.pin == pin else {
            return base.encode(["schema": "fcb.saved-repository/1", "status": "error", "owner": String(owner),
                "error": ["code": "SNAPSHOT_CATALOG_DIGEST_MISMATCH"]])
        }
        guard let json = upstream.run(owner, .open(path: path)) else { return nil }
        locked {
            routes[owner] = catalog.map { Route.catalog($0) } ?? .full
            if let fault, fault != "lost" { faults[owner] = fault }
        }
        return fault == "lost" ? nil : decorate(json, owner: owner)
    }
    func receipt(_ call: Write, catalog: AtlasSavedCatalogOpenRequest? = nil,
        effect: AtlasSavedCatalogWriteEffect = .fileAndParentSyncRequested,
        succeeded: Bool = true, encoded: Bool = true) -> [String: Any] {
        var out = base.header(call.owner, "catalog-write")
        let bytes: UInt64 = encoded ? 4096 : 0
        out.merge([
            "status": succeeded ? "ok" : "error", "operation": String(call.operation),
            "last_catalog_write_attempt": String(call.operation),
            "destination": base.path(Array(call.destination.utf8), call.destination),
            "catalog_kind": "saved-source-catalog-v1", "catalog_pin_scope": "full-artifact-sha256",
            "catalog_digest": encoded ? pin as Any : NSNull(), "catalog_bytes": String(bytes),
            "max_catalog_bytes": "16777216", "effect": effect.rawValue,
            "bytes_written": String(effect.completeFile ? bytes : (effect == .incomplete ? 17 : 0)),
            "archive_open_validation": catalog == nil ? "full-archive" : "trusted-catalog-and-boundaries",
            "archive_body_verified_on_open": catalog == nil, "archive_validation_bytes": catalog == nil ? "2048" : "56",
            "member_verification": "digest-before-publication", "archive_path_reopened": false,
            "member_bytes_read": "0", "member_read_calls": "0", "accepted_index_unchanged": true,
            "accepted_query_unchanged": true, "source_payload_in_catalog": false, "source_derived_sensitive": true,
            "encrypted": false, "overwritten": false, "power_loss_qualified": false,
            "open_eligible": effect.completeFile && encoded,
            "error": succeeded ? NSNull() : ["code": catalog == nil ? "SAVED_CATALOG_WRITE_CANCELED" : "CATALOG_FULL_VALIDATION_REQUIRED",
                "next_action": "Inspect the selected destination before choosing a new filename."]
        ]) { _, next in next }
        return out
    }
    private func write(_ call: Write) -> String? {
        let state: (String?, Route?)? = locked {
            guard call.operation > (attempts[call.owner] ?? 0) else { return nil }
            attempts[call.owner] = call.operation; operations.append(call)
            let state = (nextWriteFault, routes[call.owner]); nextWriteFault = nil; return state
        }
        guard let state else { return nil }
        pause("write")
        let catalog: AtlasSavedCatalogOpenRequest?
        if case .some(.catalog(let request)) = state.1 { catalog = request } else { catalog = nil }
        let effect: AtlasSavedCatalogWriteEffect = state.0 == "none" || catalog != nil ? .none
            : state.0 == "partial" ? .incomplete : state.0 == "unsynced" ? .fileSyncUnconfirmed : .fileAndParentSyncRequested
        let value = receipt(call, catalog: catalog, effect: effect,
            succeeded: effect == .fileAndParentSyncRequested, encoded: effect != .none)
        let json = base.encode(value)
        locked { receipts[call.owner] = (call.operation, json) }
        if state.0 == "lost" { return nil }
        if state.0 == "wrong-reply" {
            var corrupt = value; corrupt["operation"] = String(call.operation + 1); return base.encode(corrupt)
        }
        return json
    }
    var transport: AtlasSavedTransport {
        let upstream = base.savedTransport
        return AtlasSavedTransport(create: upstream.create, run: { [self] owner, request in
            precondition(!Thread.isMainThread)
            switch request {
            case .open(let path): return open(owner, path: path, catalog: nil, upstream: upstream)
            case .openWithCatalog(let request): return open(owner, path: request.archive, catalog: request, upstream: upstream)
            case .info:
                guard let json = upstream.run(owner, request) else { return nil }
                return decorate(json, owner: owner)
            case .members:
                pause("members")
                guard locked({ faults[owner] != "members" }) else { return nil }
                return upstream.run(owner, request)
            case .writeCatalog(let operation, let destination): return write(.init(owner: owner, operation: operation, destination: destination))
            case .catalogReceipt(let operation):
                return locked {
                    receiptOperations.append(operation)
                    if failedReceiptReads > 0 { failedReceiptReads -= 1; return nil }
                    guard let (retained, json) = receipts[owner], retained == operation else { return nil }
                    return json
                }
            default: return upstream.run(owner, request)
            }
        }, cancel: upstream.cancel, close: upstream.close, retirementFailed: upstream.retirementFailed,
            readerDomain: base.domain)
    }
}

private final class CatalogGrant {}

@main private enum AtlasSavedCatalogTests {
    private static let archive = "/saved/archive-e\u{301}.fcbs", destination = "/exports/catalog-e\u{301}.fcbc"
    @MainActor private static func wait(_ message: String, _ ready: () -> Bool) async {
        for _ in 0..<4000 { if ready() { return }; try? await Task.sleep(nanoseconds: 1_000_000) }
        preconditionFailure(message)
    }
    private static func reject(_ work: () throws -> Void) {
        do { try work(); preconditionFailure("invalid catalog proof or receipt accepted") } catch {}
    }
    private static func catalog(_ f: SavedCatalogFixture) -> AtlasSavedCatalogOpenRequest {
        .init(archive: archive, catalog: "/saved/catalog-e\u{301}.fcbc", pin: f.pin)
    }
    @MainActor private static func opened(_ f: SavedCatalogFixture, access: AnyObject? = nil) async -> AtlasSavedRepositoryModel {
        let model = AtlasSavedRepositoryModel(transport: f.transport)
        model.open(path: archive, accessLease: access)
        await wait("normal archive did not open") { !model.busy }
        precondition(model.info != nil && model.canWriteCatalog)
        return model
    }
    static func testOpeningProofs() throws {
        let f = SavedCatalogFixture(), request = catalog(f)
        let full = try AtlasSavedInfo.decode(f.base.encode(f.info(40, path: archive)),
            handle: 40, expectedPath: Array(archive.utf8), fresh: true)
        precondition(full.opening?.bodyVerified == true && full.opening?.archiveBytes == 2048)
        let value = f.info(40, path: archive, catalog: request)
        let decode: ([String: Any]) throws -> AtlasSavedInfo = {
            try AtlasSavedInfo.decode(f.base.encode($0), handle: 40, expectedPath: Array(archive.utf8),
                fresh: true, expectedCatalog: request)
        }
        let pinned = try decode(value)
        precondition(pinned.opening?.bodyVerified == false && pinned.opening?.canWriteCatalog == false)
        precondition(pinned.initialArchiveBytes == 56 && pinned.opening?.catalogBytes == 512)
        precondition(pinned.opening?.catalogReadCalls == 2 && pinned.opening?.matches(request) == true)
        reject { _ = try AtlasSavedInfo.decode(f.base.encode(value), handle: 40, expectedPath: Array(archive.utf8), fresh: true) }
        reject { _ = try decode(f.info(40, path: archive)) }
        reject { _ = try decode(f.base.info(40, path: archive)) }
        let legacy = try AtlasSavedInfo.decode(f.base.encode(f.base.info(40, path: archive)),
            handle: 40, expectedPath: Array(archive.utf8), fresh: true)
        precondition(legacy.opening == nil && !legacy.catalogStateKnown)
        for key in SavedCatalogFixture.proofKeys {
            var missing = value; missing.removeValue(forKey: key)
            reject { _ = try decode(missing) }
        }
        for (key, wrong) in [
            ("archive_open_validation", "full-archive" as Any), ("archive_body_verified_on_open", true),
            ("member_verification", "unchecked"), ("can_write_catalog", true),
            ("catalog_digest", String(repeating: "b", count: 64)),
            ("catalog_path", f.base.path(Array("/other.fcbc".utf8), "/other.fcbc")),
            ("archive_path", f.base.path(Array("/saved/archive-é.fcbs".utf8), "/saved/archive-é.fcbs")),
            ("initial_archive_bytes_read", "2048"), ("catalog_bytes_read", "16777217"),
            ("catalog_read_calls", "0"), ("catalog_read_calls", "1"), ("last_catalog_write_attempt", "1"),
            ("last_catalog_write_operation", "0")
        ] {
            var corrupt = value; corrupt[key] = wrong
            reject { _ = try decode(corrupt) }
        }
        var excessiveCalls = value; excessiveCalls["catalog_read_calls"] = "131073"
        reject { _ = try decode(excessiveCalls) }
        var tooFewCalls = value; tooFewCalls["catalog_bytes_read"] = "65537"
        reject { _ = try decode(tooFewCalls) }
        var contradictoryFull = f.info(40, path: archive); contradictoryFull["initial_archive_bytes_read"] = "56"
        reject { _ = try AtlasSavedInfo.decode(f.base.encode(contradictoryFull), handle: 40, expectedPath: Array(archive.utf8)) }
    }
    static func testWriteReceipts() throws {
        let f = SavedCatalogFixture()
        let info = try AtlasSavedInfo.decode(f.base.encode(f.info(40, path: archive)), handle: 40, expectedPath: Array(archive.utf8))
        let request = try AtlasSavedCatalogWriteRequest(info: info, operation: UInt64.max, destination: destination)
        let call = SavedCatalogFixture.Write(owner: 40, operation: request.operation, destination: destination)
        let decode: ([String: Any]) throws -> AtlasSavedCatalogWriteReceipt = {
            try AtlasSavedCatalogWriteReceipt.decode(f.base.encode($0), request: request)
        }
        let receipt = try decode(f.receipt(call))
        precondition(receipt.succeeded && receipt.openEligible && receipt.digest == f.pin && receipt.operation == UInt64.max)
        for effect in AtlasSavedCatalogWriteEffect.allCases {
            let outcome = try decode(f.receipt(call, effect: effect, succeeded: false))
            precondition(outcome.effect == effect && outcome.openEligible == effect.completeFile)
        }
        let early = try decode(f.receipt(call, effect: .none, succeeded: false, encoded: false))
        precondition(early.catalogBytes == 0 && early.digest == nil && !early.openEligible)
        for (key, wrong) in [
            ("command", "index-build" as Any), ("operation", "1"), ("last_catalog_write_attempt", "1"),
            ("owner", "41"), ("catalog_pin_scope", "page-manifest-envelope-sha256"),
            ("catalog_digest", String(repeating: "g", count: 64)), ("catalog_bytes", "16777217"),
            ("max_catalog_bytes", "16777217"), ("bytes_written", "4097"), ("open_eligible", false),
            ("archive_open_validation", "trusted-catalog-and-boundaries"), ("archive_body_verified_on_open", false),
            ("archive_validation_bytes", "56"), ("member_verification", "unverified"),
            ("archive_path_reopened", true), ("member_bytes_read", "1"), ("member_read_calls", "1"),
            ("accepted_query_unchanged", false), ("accepted_index_unchanged", false),
            ("source_payload_in_catalog", true), ("encrypted", true), ("overwritten", true),
            ("destination", f.base.path(Array("/other.fcbc".utf8), "/other.fcbc"))
        ] {
            var corrupt = f.receipt(call); corrupt[key] = wrong
            reject { _ = try decode(corrupt) }
        }
        var missingPolicy = f.receipt(call); missingPolicy.removeValue(forKey: "member_verification")
        reject { _ = try decode(missingPolicy) }
        reject { _ = try AtlasSavedCatalogWriteRequest(info: info, operation: 1, destination: archive) }
        let pinnedInput = catalog(f)
        let pinnedInfo = try AtlasSavedInfo.decode(f.base.encode(f.info(40, path: archive, catalog: pinnedInput)),
            handle: 40, expectedPath: Array(archive.utf8), fresh: true, expectedCatalog: pinnedInput)
        let pinnedRequest = try AtlasSavedCatalogWriteRequest(info: pinnedInfo, operation: request.operation, destination: destination)
        let refused = try AtlasSavedCatalogWriteReceipt.decode(f.base.encode(f.receipt(call, catalog: pinnedInput,
            effect: .none, succeeded: false, encoded: false)), request: pinnedRequest)
        precondition(!refused.openEligible && refused.errorCode == "CATALOG_FULL_VALIDATION_REQUIRED")
        reject { _ = try AtlasSavedCatalogWriteReceipt.decode(f.base.encode(f.receipt(call, catalog: pinnedInput)), request: pinnedRequest) }
    }

    @MainActor static func testReplacement() async throws {
        let f = SavedCatalogFixture(), model = await opened(f)
        model.searchInput = "ana"; model.search()
        await wait("search before catalog open") { !model.busy }
        let info = model.info!, query = model.searchPage!.generation, members = model.members!, selected = model.selectedMember!.id
        let retained = try await model.openMember(members.items[1], from: info.identity, readerTransport: f.base.readerTransport())
        let source = retained.reader.page!
        for fault in ["refused", "legacy", "pin", "catalog", "fallback", "policy", "body", "calls", "members"] {
            f.corruptNextOpen(fault)
            model.openWithCatalog(request: catalog(f), archiveAccessLease: nil, catalogAccessLease: nil)
            await wait("failed catalog candidate did not drain: \(fault)") { !model.busy }
            precondition(model.info?.identity == info.identity && model.searchPage?.generation == query)
            precondition(model.members?.identity == members.identity && model.selectedMember?.id == selected)
            precondition(retained.reader.page?.identity.matches(source.identity) == true && retained.reader.page?.originalHex == source.originalHex)
            precondition(f.fullOpens == 1, "catalog failure performed a full archive fallback")
        }
        let invalid = AtlasSavedCatalogOpenRequest(archive: archive, catalog: "/saved/catalog.fcbc", pin: "not a pin")
        let calls = f.catalogOpens.count
        model.openWithCatalog(request: invalid, archiveAccessLease: nil, catalogAccessLease: nil)
        precondition(!model.busy && f.catalogOpens.count == calls && model.info?.identity == info.identity)
        f.corruptNextOpen("lost")
        model.openWithCatalog(request: catalog(f), archiveAccessLease: nil, catalogAccessLease: nil)
        await wait("lost catalog-open reply did not recover") { !model.busy }
        precondition(model.info?.opening?.matches(catalog(f)) == true && model.info?.identity != info.identity)
        precondition(!model.canWriteCatalog && model.searchPage == nil && f.fullOpens == 1)
        let writes = f.writes.count
        model.writeCatalog(destination: destination, accessLease: nil)
        precondition(!model.busy && f.writes.count == writes, "catalog-opened session could mint another catalog")
        retained.reader.offsetInput = "0"; retained.reader.goToByte()
        await wait("old independent source stopped after catalog replacement") { !retained.reader.busy }
        precondition(retained.reader.page?.identity.matches(source.identity) == true)
        let opening = model.info!.opening, owner = model.info!.identity.owner
        f.corruptInfo(owner, "legacy"); model.reloadIndex()
        await wait("opening-proof downgrade did not finish") { !model.busy }
        precondition(model.info?.opening == opening && !model.indexStateKnown,
            "info recovery silently downgraded a trusted opening proof")
        retained.reader.close(); model.close()
    }
    @MainActor static func testOpeningLifetime() async {
        for stage in ["open", "members"] {
            for closing in [false, true] {
                let f = SavedCatalogFixture(), model = await opened(f)
                let previous = model.info!.identity
                var archiveGrant: CatalogGrant? = CatalogGrant(), catalogGrant: CatalogGrant? = CatalogGrant()
                weak var archiveHeld = archiveGrant, catalogHeld = catalogGrant
                f.blockNext(stage)
                model.openWithCatalog(request: catalog(f), archiveAccessLease: archiveGrant, catalogAccessLease: catalogGrant)
                archiveGrant = nil; catalogGrant = nil
                await wait("catalog candidate did not enter \(stage)") { f.entered.wait(timeout: .now()) == .success }
                if closing { model.close() } else { model.cancel() }
                precondition(model.busy && archiveHeld != nil && catalogHeld != nil)
                let opens = f.catalogOpens.count
                model.openWithCatalog(request: catalog(f), archiveAccessLease: nil, catalogAccessLease: nil)
                precondition(f.catalogOpens.count == opens, "cancel released an occupied catalog-open slot")
                f.resume.signal()
                await wait("canceled catalog grants did not drain") { !model.busy && archiveHeld == nil && catalogHeld == nil }
                precondition(closing ? model.info == nil : model.info?.identity == previous)
                precondition(f.fullOpens == 1)
                model.close()
            }
        }
        let f = SavedCatalogFixture(), model = AtlasSavedRepositoryModel(transport: f.transport)
        var archiveGrant: CatalogGrant? = CatalogGrant(), catalogGrant: CatalogGrant? = CatalogGrant()
        weak var archiveHeld = archiveGrant, catalogHeld = catalogGrant
        model.openWithCatalog(request: catalog(f), archiveAccessLease: archiveGrant, catalogAccessLease: catalogGrant)
        archiveGrant = nil; catalogGrant = nil
        await wait("catalog-only opening did not publish") { !model.busy && catalogHeld == nil }
        precondition(model.info?.opening?.bodyVerified == false && archiveHeld != nil && f.fullOpens == 0)
        model.close()
        await wait("accepted archive grant did not retire") { archiveHeld == nil }
    }
    @MainActor static func testPublication() async throws {
        for fault in ["success", "lost", "wrong-reply", "partial", "unsynced", "none"] {
            let f = SavedCatalogFixture(), model = await opened(f)
            model.searchInput = "ana"; model.search()
            await wait("search before catalog save") { !model.busy }
            let identity = model.info!.identity, query = model.searchPage!.generation
            if fault != "success" { f.corruptNextWrite(fault) }
            model.writeCatalog(destination: destination, accessLease: nil)
            await wait("catalog write did not finish: \(fault)") { !model.busy }
            precondition(model.catalogWriteOutcomeKnown && model.catalogWriteReceipt != nil && f.writes.count == 1)
            precondition(model.info?.identity == identity && model.searchPage?.generation == query && model.index == nil)
            precondition(f.fullOpens == 1 && f.catalogOpens.isEmpty)
            precondition(model.catalogWriteReceipt?.openEligible == !["partial", "none"].contains(fault))
            if model.catalogWriteReceipt!.openEligible { precondition(model.catalogPinInput == f.pin) }
            if fault == "lost" || fault == "wrong-reply" { precondition(f.receiptReads == [1]) }
            let retained = model.catalogWriteReceipt!.operation
            model.reloadCatalogWriteReceipt()
            await wait("catalog receipt reread did not finish") { !model.busy }
            precondition(model.catalogWriteReceipt?.operation == retained && f.writes.count == 1)
            model.close()
        }
        let f = SavedCatalogFixture(), model = await opened(f)
        f.corruptNextWrite("lost", receiptFailures: 2)
        model.writeCatalog(destination: destination, accessLease: nil)
        await wait("uncertain catalog write did not drain") { !model.busy }
        precondition(!model.catalogWriteOutcomeKnown && model.catalogWriteReceipt == nil)
        model.writeCatalog(destination: destination, accessLease: nil)
        precondition(!model.busy && f.writes.count == 1)
        model.reloadCatalogWriteReceipt()
        await wait("unavailable catalog receipt did not return") { !model.busy }
        precondition(!model.catalogWriteOutcomeKnown && f.writes.count == 1)
        model.reloadCatalogWriteReceipt()
        await wait("catalog receipt did not recover") { !model.busy }
        precondition(model.catalogWriteOutcomeKnown && model.catalogWriteReceipt?.openEligible == true && f.writes.count == 1)
        model.close()
    }
    @MainActor static func testPublicationLifetime() async {
        for closing in [false, true] {
            let f = SavedCatalogFixture(), model = await opened(f)
            var grant: CatalogGrant? = CatalogGrant()
            weak var held = grant
            f.blockNext("write")
            model.writeCatalog(destination: destination, accessLease: grant); grant = nil
            await wait("catalog writer did not enter") { f.entered.wait(timeout: .now()) == .success }
            if closing { model.close() } else { model.cancel() }
            precondition(model.busy && held != nil)
            model.writeCatalog(destination: "/exports/another.fcbc", accessLease: nil)
            precondition(f.writes.count == 1)
            f.resume.signal()
            await wait("catalog destination grant did not drain") { !model.busy && held == nil }
            if closing { precondition(model.info == nil && model.catalogWriteReceipt == nil && f.receiptReads.isEmpty) }
            else {
                precondition(model.catalogWriteOutcomeKnown && model.catalogWriteReceipt?.openEligible == true)
                precondition(f.receiptReads == [1] && f.writes.count == 1)
            }
            model.close()
        }
        let legacy = AtlasSavedRepositoryModel(transport: SavedRepositoryFixture().savedTransport)
        legacy.open(path: archive, accessLease: nil)
        await wait("legacy archive did not open") { !legacy.busy }
        precondition(legacy.info != nil && !legacy.canWriteCatalog)
        legacy.close()
    }
    @MainActor static func main() async throws {
        try testOpeningProofs(); try testWriteReceipts()
        try await testReplacement(); await testOpeningLifetime()
        try await testPublication(); await testPublicationLifetime()
        print("AtlasSavedCatalogTests: pinned opening proof, staged replacement, immutable reader/query state, full catalog receipts, lost/canceled outcomes and grant draining passed")
    }
}
