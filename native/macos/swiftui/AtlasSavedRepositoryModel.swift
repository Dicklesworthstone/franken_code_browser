import Foundation
import Observation
import Dispatch

/// The reader initializer owns this opaque native grant through its complete
/// worker call. Cancellation never operates on or prematurely releases it.
private final class AtlasSavedTrailSourceAccess: @unchecked Sendable {
    let reference: AnyObject?
    init(_ reference: AnyObject?) { self.reference = reference }
}

private final class AtlasSavedIndexAccess: @unchecked Sendable {
    let generation: UInt64
    let pin, path: String
    let reference: AnyObject?
    init(generation: UInt64, pin: String, path: String, reference: AnyObject?) {
        self.generation = generation; self.pin = pin; self.path = path; self.reference = reference
    }
    func matches(_ index: AtlasSavedIndex) -> Bool { generation == index.generation && pin == index.pin }
}

/// At most one accepted and one pending index grant accompany the archive.
/// A missing reply never releases either grant until info identifies the
/// accepted generation, or the archive descriptor drains during retirement.
private final class AtlasSavedAccess: @unchecked Sendable {
    let reference: AnyObject?
    private let lock = NSLock()
    private static let retirement = DispatchQueue(label: "dev.frankencode.browser.saved-index-access-retirement", qos: .utility)
    private var index: AtlasSavedIndexAccess?
    private var candidate: AtlasSavedIndexAccess?
    init(_ reference: AnyObject?) { self.reference = reference }
    func stage(_ access: AtlasSavedIndexAccess) {
        lock.lock(); defer { lock.unlock() }
        precondition(candidate == nil)
        candidate = access
    }
    func resolve(_ accepted: AtlasSavedIndex?) throws -> String? {
        lock.lock(); defer { lock.unlock() }
        guard let accepted else {
            let retired = (index, candidate); index = nil; candidate = nil
            Self.retirement.async { withExtendedLifetime(retired) {} }
            return nil
        }
        if let candidate, candidate.matches(accepted) {
            let retired = index; index = candidate; self.candidate = nil
            Self.retirement.async { withExtendedLifetime(retired) {} }
        } else if index?.matches(accepted) == true {
            let retired = candidate; candidate = nil
            Self.retirement.async { withExtendedLifetime(retired) {} }
        } else { throw AtlasSavedError.invalidResponse }
        return index?.path
    }
}
/// Revocation is independent of ARC. An already entered worker may retain the
/// archive lease while it drains, but no later image operation may acquire it.
private final class AtlasSavedImageRevocation: @unchecked Sendable {
    private let lock = NSLock()
    private var active = true
    var isActive: Bool { lock.lock(); defer { lock.unlock() }; return active }
    @discardableResult func revoke() -> Bool {
        lock.lock(); defer { lock.unlock() }
        let wasActive = active; active = false; return wasActive
    }
}
private final class AtlasSavedSession: @unchecked Sendable {
    let handle: UInt64
    let transport: AtlasSavedTransport
    private let access: AtlasSavedAccess
    private let images = AtlasSavedImageRevocation()
    private static let retirement = DispatchQueue(label: "dev.frankencode.browser.saved-retirement", qos: .utility)
    init(transport: AtlasSavedTransport, access: AnyObject?) throws {
        let handle = transport.create()
        guard handle != 0 else { throw AtlasSavedError.unavailable }
        self.handle = handle; self.transport = transport; self.access = AtlasSavedAccess(access)
    }
    func cancel() { _ = transport.cancel(handle) }
    func stageIndex(_ candidate: AtlasSavedIndexAccess) { access.stage(candidate) }
    func resolveIndex(_ accepted: AtlasSavedIndex?) throws -> String? { try access.resolve(accepted) }
    func revokeDocumentImages() {
        if images.revoke() { cancel() }
    }
    func documentTransport(_ document: AtlasReaderDocumentTransport?, archive: AtlasSavedIdentity,
        sourceMember: UInt64) throws -> AtlasReaderDocumentTransport? {
        guard var document else { return nil }
        // Never inherit another archive's provider when following a saved link.
        document.savedImages = nil
        guard let authorize = transport.imagesAuthorize, let prepare = transport.imagePrepare else { return document }
        guard archive.owner == handle else { throw AtlasSavedError.invalidResponse }
        let source = try AtlasSavedDocumentImageSource(archiveOwner: handle, archiveDigest: archive.digest,
            sourceMember: sourceMember, members: archive.members)
        let gate = images
        document.savedImages = .init(source: source,
            isAvailable: { [weak self] in gate.isActive && self != nil },
            authorize: { [weak self] reader, generation in
                guard gate.isActive, let lease = self else { return nil }
                return withExtendedLifetime(lease) {
                    let result = authorize(lease.handle, reader, sourceMember, generation)
                    return gate.isActive ? result : nil
                }
            },
            prepare: { [weak self] reader, generation, item, request in
                guard gate.isActive, let lease = self else { return nil }
                return withExtendedLifetime(lease) {
                    let result = prepare(lease.handle, reader, sourceMember, generation, item, request)
                    return gate.isActive ? result : nil
                }
            })
        return document
    }
    deinit {
        images.revoke()
        let handle = handle, transport = transport, access = access
        Self.retirement.async {
            withExtendedLifetime(access) {
                for attempt in 0..<8 {
                    if transport.close(handle) { return }
                    if attempt < 7 { Thread.sleep(forTimeInterval: 0.001) }
                }
                transport.retirementFailed()
            }
        }
    }
}

/// One accepted archive, one pending replacement and one worker operation.
/// Member/link pagination owns bounded metadata; opened readers independently
/// own verified source bytes. The archive pathname is never used after opening.
@Observable @MainActor final class AtlasSavedRepositoryModel {
    private(set) var info: AtlasSavedInfo?
    private(set) var members: AtlasSavedMembers?
    private(set) var selectedMember: AtlasSavedMember?
    private(set) var relationships: AtlasSavedRelationships? {
        didSet {
            clearDocumentPath()
            if let oldValue, let relationships, oldValue.matchesInventory(relationships) { return }
            relationshipPages.removeAll()
        }
    }
    private var relationshipPages: [AtlasSavedRelationships] = []
    var previousRelationshipStart: UInt64? { relationshipPages.last?.start }
    private(set) var documentationPath: AtlasSavedDocumentPath?
    private(set) var documentationPathPending = false
    private var documentationPathPages: [AtlasSavedDocumentPath] = []
    var previousDocumentationPathStart: UInt64? { documentationPathPages.last?.start }
    var documentationGraphAvailable: Bool { transport.documentationGraph != nil }
    var documentationPathIsCurrent: Bool {
        guard !closed, relationshipsAreCurrent, let path = documentationPath, let relationships else { return false }
        return relationships.id == path.parent.id && info?.identity == path.identity && relationshipGeneration == path.generation
    }
    private(set) var direction: AtlasSavedDirection = .all
    private(set) var relationshipGeneration: UInt64?
    private(set) var imports: AtlasSavedImports? { didSet { clearImportPath() } }
    private(set) var importPath: AtlasSavedImportPath?
    private(set) var importPathPending = false
    private var importPathPages: [AtlasSavedImportPath] = []
    var previousImportPathStart: UInt64? { importPathPages.last?.start }
    var importPathIsCurrent: Bool {
        guard !closed, importsAreCurrent, let path = importPath, let imports else { return false }
        return imports.id == path.parent.id && info?.identity == path.identity && importGeneration == path.generation
    }
    private(set) var importDirection: AtlasSavedImportDirection = .all
    private(set) var importGeneration: UInt64?
    private(set) var pathPage: AtlasSavedPaths?
    private(set) var pathGeneration: UInt64?
    private(set) var trailPage: AtlasSavedTrailPage?
    private(set) var trailGeneration: UInt64?
    private(set) var trailStateKnown = true
    private(set) var selectedTrailItem: UInt64?
    private(set) var trailWriteRequest: AtlasSavedTrailWriteRequest?
    private(set) var trailWriteReceipt: AtlasSavedTrailWriteReceipt?
    private(set) var trailEditRequest: AtlasSavedTrailEditRequest?
    private(set) var trailEditReceipt: AtlasSavedTrailEditReceipt?
    private(set) var trailContextRequest: AtlasSavedTrailContextRequest?
    private(set) var trailContextPlan: AtlasSavedTrailContextPlan?
    private(set) var trailContextRowsAuthorized = false
    private(set) var trailContextPreparing = false
    private(set) var trailContextNotice = "Review nearby declarations and Markdown headings beside your exact selection."
    private(set) var trailContextWriteRequest: AtlasSavedTrailContextWriteRequest?
    private(set) var trailContextWriteReceipt: AtlasSavedTrailContextWriteReceipt?
    private(set) var trailWriteOutcomeKnown = true
    private(set) var trailWriteInProgress = false
    private(set) var trailWriteCancellationRequested = false
    private(set) var trailWriteNotice = "Save a new reading trail from an exact saved source range."
    private(set) var trailExportRequest: AtlasSavedTrailExportRequest?
    private(set) var trailExportReceipt: AtlasSavedTrailExportReceipt?
    private(set) var trailExportOutcomeKnown = true
    private(set) var trailExportInProgress = false
    private(set) var trailExportNotice = "Export the attached trail’s notes and exact saved-source selections."
    private(set) var searchPage: AtlasSavedSearchPage?
    private(set) var queryGeneration: UInt64?
    private(set) var regexPage: AtlasSavedRegexPage?
    private var lastRegexAttempt: UInt64 = 0
    private(set) var expressionPage: AtlasSavedExpressionPage?
    private(set) var expressionGeneration: UInt64?
    private(set) var structurePage: AtlasSavedStructurePage?
    private(set) var structureGeneration: UInt64?
    private(set) var indexStateKnown = true
    private(set) var indexPath: String?
    private(set) var indexBuildRequest: AtlasSavedIndexBuildRequest?
    private(set) var indexBuildReceipt: AtlasSavedIndexBuildReceipt?
    private(set) var indexBuildOutcomeKnown = true
    private(set) var indexBuildInProgress = false
    private(set) var indexBuildCancellationRequested = false
    private(set) var indexBuildNotice = "Build an index from this opened archive and save it to a new file."
    private(set) var catalogWriteRequest: AtlasSavedCatalogWriteRequest?
    private(set) var catalogWriteReceipt: AtlasSavedCatalogWriteReceipt?
    private(set) var catalogWriteOutcomeKnown = true
    private(set) var catalogWriteInProgress = false
    private(set) var catalogWriteCancellationRequested = false
    private(set) var catalogWriteNotice = "Save an opening catalog after a full archive validation."
    private(set) var busy = false
    private(set) var closed = false
    private(set) var notice = "Open an FCBS saved repository to browse its captured members and documentation links."
    var memberOffsetInput = "0"
    var pathInput = ""
    var pathMode: AtlasSavedPathMode = .fuzzy
    var pathCaseSensitive = false
    var searchInput = ""
    var searchMode: AtlasSavedSearchMode = .literal
    // One draft scope applies to literal, expression and structural searches.
    var structureScope: AtlasSavedStructureScope = .archive
    var searchNameMode: AtlasSearchNameMode = .contains
    var countAllMatches = true
    var searchCaseSensitive = true
    var indexPinInput = ""
    var catalogPinInput = ""
    @ObservationIgnored private let transport: AtlasSavedTransport
    @ObservationIgnored private let trails: AtlasSavedTrailTransport?
    @ObservationIgnored private let io = AtlasProjectIO()
    @ObservationIgnored private var session: AtlasSavedSession?
    @ObservationIgnored private var pending: AtlasSavedSession?
    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored private var cancellation: AtlasSearchCancellation?
    @ObservationIgnored private var lastRelationshipAttempt: UInt64 = 0
    @ObservationIgnored private var lastImportAttempt: UInt64 = 0
    @ObservationIgnored private var lastPathAttempt: UInt64 = 0
    @ObservationIgnored private var lastTrailAttempt: UInt64 = 0
    @ObservationIgnored private var lastTrailWriteAttempt: UInt64 = 0
    @ObservationIgnored private var lastTrailContextAttempt: UInt64 = 0
    @ObservationIgnored private var lastTrailExportAttempt: UInt64 = 0
    @ObservationIgnored private var lastQueryAttempt: UInt64 = 0
    @ObservationIgnored private var lastExpressionAttempt: UInt64 = 0
    @ObservationIgnored private var requiresExpressionIndexReceipt = false
    @ObservationIgnored private var requiresRegexIndexReceipt = false
    @ObservationIgnored private var lastStructureAttempt: UInt64 = 0
    @ObservationIgnored private var lastIndexAttempt: UInt64 = 0
    @ObservationIgnored private var lastIndexBuildAttempt: UInt64 = 0
    @ObservationIgnored private var indexBuildAccess: AnyObject?
    @ObservationIgnored private var lastCatalogWriteAttempt: UInt64 = 0

    init(transport: AtlasSavedTransport, trails: AtlasSavedTrailTransport? = nil) {
        self.transport = transport; self.trails = trails
    }
    var canOperate: Bool { !busy && !closed }
    var readerDomain: UUID? { transport.readerDomain }
    var canOpenTrail: Bool {
        canOperate && trails != nil && info?.trailStateKnown == true && trailStateKnown &&
            max(lastTrailAttempt, info?.lastTrailAttempt ?? 0) < UInt64.max
    }
    var trailIsCurrent: Bool {
        guard trailStateKnown, let trailPage else { return false }
        return trailPage.identity == info?.identity && trailPage.generation == trailGeneration
    }
    var selectedTrailEntry: AtlasSavedTrailEntry? {
        guard trailIsCurrent, let selectedTrailItem else { return nil }
        return trailPage?.items.first { $0.id == selectedTrailItem }
    }
    var canWriteTrail: Bool {
        canOperate && trails?.write != nil && trails?.writeReceipt != nil && info?.trailWriteStateKnown == true &&
            max(lastTrailWriteAttempt, info?.lastTrailWriteAttempt ?? 0) < UInt64.max
    }
    var canEditTrail: Bool {
        canOperate && trailIsCurrent && trails?.edit != nil && trails?.writeReceipt != nil &&
            info?.trailWriteStateKnown == true && max(lastTrailWriteAttempt, info?.lastTrailWriteAttempt ?? 0) < UInt64.max
    }
    func trailEditDraft(kind: AtlasSavedTrailEditKind, entry: AtlasSavedTrailEntry? = nil) throws -> AtlasSavedTrailEditDraft {
        guard canEditTrail, let page = trailPage else { throw AtlasSavedError.unavailable }
        return try AtlasSavedTrailEditDraft(page: page, entry: entry, kind: kind)
    }
    private var lastTrailWriteDestination: String? {
        trailWriteRequest?.destination ?? trailEditRequest?.destination ?? trailContextWriteRequest?.destination
    }
    var trailContextIsCurrent: Bool {
        guard trailContextRowsAuthorized, info?.trailContextStateKnown == true, let plan = trailContextPlan else { return false }
        return plan.identity == info?.identity && plan.generation == info?.trailContextGeneration
    }
    func canPrepareTrailContext(from source: AtlasSavedReaderCapture) -> Bool {
        canAuthorTrail(from: source) && trails?.prepareContext != nil && trails?.contextPage != nil &&
            trails?.writeContext != nil && info?.trailContextStateKnown == true &&
            max(lastTrailContextAttempt, info?.lastTrailContextAttempt ?? 0) < UInt64.max
    }
    func canWriteTrailContext(from source: AtlasSavedReaderCapture) -> Bool {
        canAuthorTrail(from: source) && trails?.writeContext != nil && trailContextIsCurrent
    }
    func trailContextDraft(from source: AtlasSavedReaderCapture) throws -> AtlasSavedTrailContextDraft {
        guard canPrepareTrailContext(from: source) else { throw AtlasSavedError.unavailable }
        return try AtlasSavedTrailContextDraft(source: source,
            parent: trailIsCurrent ? trailPage.map(AtlasSavedTrailParent.init) : nil)
    }
    @discardableResult func previewTrailContext(_ candidate: AtlasSavedTrailContextCandidate,
        plan: AtlasSavedTrailContextPlan, from source: AtlasSavedReaderCapture) -> Bool {
        guard canWriteTrailContext(from: source), plan.generation == trailContextPlan?.generation,
              plan.identity == info?.identity, plan.request.selection.member.matches(source.member),
              source.reader.retainedCaptureSHA256 == plan.request.selection.member.digest,
              source.reader.page?.identity.matches(plan.request.selection.readerIdentity) == true,
              plan.candidates.contains(where: { $0.id == candidate.id && $0.range == candidate.range }),
              source.reader.selectOriginalBytes(start: candidate.range.start, end: candidate.range.end) else { return false }
        source.reader.offsetInput = String(candidate.range.contextStart)
        source.reader.goToByte()
        return true
    }
    var canExportTrail: Bool {
        canOperate && trailIsCurrent && trails?.export != nil && trails?.exportReceipt != nil &&
            info?.trailExportStateKnown == true && max(lastTrailExportAttempt, info?.lastTrailExportAttempt ?? 0) < UInt64.max
    }
    var canExportTrailWithArchives: Bool { canExportTrail && trails?.exportWithArchives != nil }
    func canAuthorTrail(from source: AtlasSavedReaderCapture) -> Bool {
        canWriteTrail && ownsDocumentSource(source) && source.reader.canAuthorSavedTrailReference
    }
    func trailDraft(from source: AtlasSavedReaderCapture) throws -> AtlasSavedTrailDraft {
        guard canAuthorTrail(from: source) else { throw AtlasSavedError.unavailable }
        return try AtlasSavedTrailDraft(source: source,
            parent: trailIsCurrent ? trailPage.map(AtlasSavedTrailParent.init) : nil)
    }
    var validPathInput: Bool { AtlasSavedPathWire.validQuery(Array(pathInput.utf8)) }
    var pathSearchIsCurrent: Bool {
        guard let pathPage, info?.identity == pathPage.identity, pathGeneration == pathPage.generation else { return false }
        return Array(pathInput.utf8) == pathPage.query && pathMode == pathPage.mode && pathCaseSensitive == pathPage.caseSensitive
    }
    var importsAreCurrent: Bool {
        guard let imports, info?.identity == imports.identity, importGeneration == imports.generation,
              importDirection == imports.direction else { return false }
        return imports.direction == .all || imports.member == selectedMember?.id
    }
    var relationshipsAreCurrent: Bool {
        guard let relationships, info?.identity == relationships.identity, relationshipGeneration == relationships.generation,
              direction == relationships.direction else { return false }
        return relationships.direction == .all || relationships.member == selectedMember?.id
    }
    var validSearchInput: Bool { searchMode == .hexBytes
        ? AtlasSavedSearchWire.rawNeedle(searchInput) != nil : AtlasSavedSearchWire.validNeedle(searchInput) }
    var index: AtlasSavedIndex? { info?.index }
    var canChangeIndex: Bool { canOperate && info != nil && indexStateKnown }
    var canBuildIndex: Bool {
        canOperate && info?.indexBuildStateKnown == true &&
            max(lastIndexBuildAttempt, info?.lastIndexBuildAttempt ?? 0) < UInt64.max
    }
    var canWriteCatalog: Bool {
        canOperate && info?.opening?.canWriteCatalog == true &&
            max(lastCatalogWriteAttempt, info?.lastCatalogWriteAttempt ?? 0) < UInt64.max
    }
    var canAttachBuiltIndex: Bool {
        guard canChangeIndex, let request = indexBuildRequest, let receipt = indexBuildReceipt else { return false }
        return indexBuildOutcomeKnown && request.identity == info?.identity && receipt.identity == request.identity &&
            receipt.operation == request.operation && receipt.attachEligible && receipt.pin != nil
    }
    var canSearch: Bool {
        guard canOperate, info != nil else { return false }
        return searchMode == .regex ? transport.regexSearch != nil && indexStateKnown : searchMode.structure != nil || indexStateKnown
    }
    var regexIsCurrent: Bool {
        guard searchMode == .regex, let page = regexPage, page.identity == info?.identity else { return false }
        return page.request.pattern.utf8.elementsEqual(searchInput.utf8) && page.request.scope == structureScope
    }
    var canContinueRegexSearch: Bool {
        guard canSearch, regexIsCurrent, let page = regexPage else { return false }
        return page.index.matchesSubmittedIndex(generation: info?.index?.generation, pin: info?.index?.pin)
    }
    var searchIsCurrent: Bool {
        guard let searchPage, searchMode == searchPage.searchMode, info?.identity == searchPage.identity,
              queryGeneration == searchPage.generation else { return false }
        let needle = searchPage.isRaw ? AtlasSavedSearchWire.rawNeedleHex(searchInput) : searchInput
        return needle?.utf8.elementsEqual(searchPage.needle.utf8) == true && countAllMatches == searchPage.counting.all
            && (searchPage.isRaw || searchCaseSensitive == searchPage.caseSensitive) && structureScope == searchPage.scope.scope
    }
    var expressionIsCurrent: Bool {
        guard searchMode == .expression, let expressionPage, info?.identity == expressionPage.identity,
              expressionGeneration == expressionPage.generation else { return false }
        return searchInput.utf8.elementsEqual(expressionPage.expression.utf8) && countAllMatches == expressionPage.counting.all
            && searchCaseSensitive == expressionPage.caseSensitive && structureScope == expressionPage.scope.scope
    }

    private var structurePolicy: AtlasSavedStructurePolicy {
        .init(caseSensitive: searchCaseSensitive, countAllMatches: countAllMatches, scope: structureScope)
    }

    var structureIsCurrent: Bool {
        guard let structurePage, searchMode == structurePage.mode, structurePolicy == structurePage.policy,
              searchMode.effectiveNameMode(searchNameMode) == structurePage.nameMode,
              info?.identity == structurePage.identity, structureGeneration == structurePage.generation else { return false }
        return searchInput.utf8.elementsEqual(structurePage.needle.utf8)
    }

    func open(path: String, accessLease: AnyObject?, expectedDigest: String? = nil) {
        guard canOperate, path.hasPrefix("/"), path.utf8.count <= 16_384, !path.utf8.contains(0),
              expectedDigest.map({ AtlasSavedWire.digest($0) }) != false else { return }
        openCandidate(path: path, archiveAccess: accessLease, expectedDigest: expectedDigest,
            catalog: nil, catalogAccess: nil)
    }
    func openWithCatalog(request: AtlasSavedCatalogOpenRequest,
        archiveAccessLease: AnyObject?, catalogAccessLease: AnyObject?) {
        guard canOperate else { return }
        guard request.isValid else {
            notice = "Choose an archive, its opening catalog, and the trusted full catalog SHA-256. No archive was opened."; return
        }
        openCandidate(path: request.archive, archiveAccess: archiveAccessLease, expectedDigest: nil,
            catalog: request, catalogAccess: catalogAccessLease)
    }
    private func openCandidate(path: String, archiveAccess: AnyObject?, expectedDigest: String?,
        catalog: AtlasSavedCatalogOpenRequest?, catalogAccess: AnyObject?) {
        perform { model, flag in
            let candidate = try AtlasSavedSession(transport: model.transport, access: archiveAccess)
            model.pending = candidate
            model.notice = catalog == nil ? "Validating the selected saved archive…"
                : "Verifying the trusted opening catalog and selected archive boundaries…"
            do {
                // The archive grant belongs to the retained descriptor. The
                // catalog grant covers this entered worker and is then released;
                // neither displayed path is permission for a fallback reopen.
                let lifetime: [AnyObject] = [candidate] + [catalogAccess].compactMap { $0 }
                defer { withExtendedLifetime(lifetime) {} }
                let request = catalog.map { AtlasSavedRequest.openWithCatalog($0) } ?? .open(path: path)
                let json = try await model.io.perform(cancellation: flag, keepingAlive: lifetime) {
                    candidate.transport.run(candidate.handle, request)
                }
                let opened: AtlasSavedInfo
                do { opened = try AtlasSavedInfo.decode(json, handle: candidate.handle,
                    expectedPath: Array(path.utf8), fresh: true, expectedCatalog: catalog) }
                catch {
                    // An initial open can accept before its reply is lost. Read
                    // info once on that same handle; never replay a pathname open.
                    guard !flag.isCanceled, !model.closed else { throw AtlasSavedError.canceled }
                    opened = try AtlasSavedInfo.decode(await model.run(candidate, .info, flag: flag),
                        handle: candidate.handle, expectedPath: Array(path.utf8), fresh: true, expectedCatalog: catalog)
                }
                if let expectedDigest, opened.identity.digest != expectedDigest {
                    // The saved pathname may now name a different valid archive.
                    // Keep the previous browser and never publish unrelated rows
                    // as the result of this exact export receipt.
                    if model.pending === candidate { model.pending = nil; candidate.cancel() }
                    model.notice = "The selected destination now contains a different archive from the saved result. The previously opened repository is unchanged. Choose Open archive to inspect it explicitly."
                    return
                }
                let page = try AtlasSavedMembers.decode(await model.run(candidate, .members(start: 0, limit: 64), flag: flag),
                    identity: opened.identity, start: 0, limit: 64)
                guard !flag.isCanceled, !model.closed, model.pending === candidate else { throw AtlasSavedError.canceled }
                model.session?.revokeDocumentImages()
                model.session = candidate; model.pending = nil
                model.structureScope = .archive; model.info = opened; model.members = page; model.selectedMember = page.items.first
                model.relationships = nil; model.relationshipGeneration = nil; model.direction = .all
                model.imports = nil; model.importGeneration = nil; model.importDirection = .all; model.lastImportAttempt = 0
                model.pathPage = nil; model.pathGeneration = nil; model.lastPathAttempt = 0; model.pathInput = ""
                model.trailPage = nil; model.trailGeneration = nil; model.lastTrailAttempt = 0
                model.trailStateKnown = true; model.selectedTrailItem = nil
                model.clearTrailWrite()
                model.clearTrailExport()
                model.lastRelationshipAttempt = 0; model.memberOffsetInput = "0"
                model.searchPage = nil; model.queryGeneration = nil; model.lastQueryAttempt = 0; model.searchInput = ""
                model.regexPage = nil; model.lastRegexAttempt = 0
                model.expressionPage = nil; model.expressionGeneration = nil; model.lastExpressionAttempt = 0
                model.requiresExpressionIndexReceipt = false
                model.requiresRegexIndexReceipt = false
                model.structurePage = nil; model.structureGeneration = nil; model.lastStructureAttempt = 0
                model.indexStateKnown = true; model.indexPath = nil; model.lastIndexAttempt = 0; model.indexPinInput = ""
                model.clearIndexBuild()
                model.clearCatalogWrite()
                model.notice = catalog == nil
                    ? "Opened the saved manifest. Search captured text, or build documentation links and source imports when ready."
                    : "Opened with the trusted catalog and archive boundary checks. Selected member bytes are verified before use; the archive body was not rescanned."
            } catch {
                if model.pending === candidate { model.pending = nil; candidate.cancel() }
                throw error
            }
        }
    }

    func writeCatalog(destination: String, accessLease: AnyObject?) {
        guard canWriteCatalog, let info else { return }
        guard AtlasSavedIndexBuildRequest.validDestination(destination), Array(destination.utf8) != info.path.bytes else {
            notice = "Choose a new absolute catalog filename. The opened archive is not a catalog destination."; return
        }
        if !catalogWriteOutcomeKnown, let previous = catalogWriteRequest,
            previous.destination.utf8.elementsEqual(destination.utf8) {
            notice = "The earlier catalog write outcome is unconfirmed. Reload its receipt or choose a different new filename."; return
        }
        perform { model, flag in
            guard let lease = model.session, model.info?.identity == info.identity else { throw AtlasSavedError.unavailable }
            let operation = try model.nextCatalogWriteOperation()
            let request = try AtlasSavedCatalogWriteRequest(info: info, operation: operation, destination: destination)
            model.catalogWriteRequest = request; model.catalogWriteReceipt = nil
            model.catalogWriteOutcomeKnown = false; model.catalogWriteInProgress = true
            model.catalogWriteCancellationRequested = false
            model.catalogWriteNotice = "Saving an opening catalog from the fully validated held archive…"
            model.notice = model.catalogWriteNotice
            defer { model.catalogWriteInProgress = false }
            do {
                let lifetime: [AnyObject] = [lease] + [accessLease].compactMap { $0 }
                let json = try await model.io.perform(cancellation: flag, keepingAlive: lifetime) {
                    lease.transport.run(lease.handle, .writeCatalog(operation: operation, destination: request.destination))
                }
                let receipt = try AtlasSavedCatalogWriteReceipt.decode(json, request: request)
                guard !model.closed, model.session === lease else { return }
                try model.acceptCatalogWrite(receipt, request: request)
            } catch {
                guard !model.closed, model.session === lease else { return }
                // Cancellation drains the entered writer first. Recovery reads
                // its terminal receipt on this owner; it never repeats a write.
                if await model.reconcileCatalogWrite(lease, request: request) {
                    model.catalogWriteNotice = "Recovered the retained catalog receipt. \(model.catalogWriteReceipt!.message)"
                } else {
                    model.catalogWriteNotice = "The catalog write outcome is unconfirmed. The destination may contain complete or incomplete bytes. Reload its receipt before using it; a new write requires a different filename."
                }
                model.notice = model.catalogWriteNotice
            }
        }
    }
    func reloadCatalogWriteReceipt() {
        guard let request = catalogWriteRequest else { return }
        perform { model, _ in
            guard let lease = model.session, model.info?.identity == request.identity else { throw AtlasSavedError.unavailable }
            if await model.reconcileCatalogWrite(lease, request: request) {
                model.catalogWriteNotice = "Recovered the retained catalog receipt. \(model.catalogWriteReceipt!.message)"
            } else {
                model.catalogWriteNotice = model.catalogWriteOutcomeKnown
                    ? "The latest catalog receipt read failed. The previously verified receipt remains available."
                    : "The catalog write outcome is still unconfirmed. No writer was retried. Inspect the selected destination before choosing another filename."
            }
            model.notice = model.catalogWriteNotice
        }
    }
    private func acceptCatalogWrite(_ receipt: AtlasSavedCatalogWriteReceipt, request: AtlasSavedCatalogWriteRequest) throws {
        guard info?.identity == request.identity, info?.opening == request.opening,
              receipt.identity == request.identity, receipt.operation == request.operation,
              catalogWriteRequest?.operation == request.operation else { throw AtlasSavedError.invalidResponse }
        catalogWriteReceipt = receipt; catalogWriteOutcomeKnown = true
        lastCatalogWriteAttempt = max(lastCatalogWriteAttempt, request.operation)
        let acceptedAttempt = max(info?.lastCatalogWriteAttempt ?? 0, request.operation)
        info?.lastCatalogWriteAttempt = acceptedAttempt
        info?.lastCatalogWriteOperation = request.operation
        if receipt.openEligible, let digest = receipt.digest { catalogPinInput = digest }
        catalogWriteNotice = receipt.message; notice = receipt.message
    }
    private func reconcileCatalogWrite(_ lease: AtlasSavedSession, request: AtlasSavedCatalogWriteRequest) async -> Bool {
        guard !closed, session === lease, info?.identity == request.identity,
              catalogWriteRequest?.operation == request.operation else { return false }
        do {
            let receipt = try AtlasSavedCatalogWriteReceipt.decode(await run(lease,
                .catalogReceipt(operation: request.operation), flag: AtlasSearchCancellation()), request: request)
            guard !closed, session === lease else { return false }
            try acceptCatalogWrite(receipt, request: request); return true
        } catch {
            catalogWriteOutcomeKnown = catalogWriteReceipt?.operation == request.operation
            return false
        }
    }

    func buildIndex(destination: String, accessLease: AnyObject?, limits: AtlasSavedIndexBuildLimits = .standard) {
        publishIndex(destination: destination, accessLease: accessLease, limits: limits,
            refreshBase: nil, baseAccessLease: nil)
    }
    func refreshIndex(base: AtlasSavedIndexRefreshBase, destination: String,
        accessLease: AnyObject?, baseAccessLease: AnyObject?, limits: AtlasSavedIndexBuildLimits = .standard) {
        publishIndex(destination: destination, accessLease: accessLease, limits: limits,
            refreshBase: base, baseAccessLease: baseAccessLease)
    }
    private func publishIndex(destination: String, accessLease: AnyObject?, limits: AtlasSavedIndexBuildLimits,
        refreshBase: AtlasSavedIndexRefreshBase?, baseAccessLease: AnyObject?) {
        guard canBuildIndex, let info else { return }
        guard AtlasSavedIndexBuildRequest.validDestination(destination), limits.isValid,
              refreshBase?.isValid != false,
              refreshBase.map({ !destination.utf8.elementsEqual($0.archive.utf8)
                  && !destination.utf8.elementsEqual($0.index.utf8) }) != false,
              Array(destination.utf8) != info.path.bytes else {
            notice = "Choose valid index inputs, a trusted prior pin for refresh, and a new absolute output filename. No build was started."; return
        }
        if !indexBuildOutcomeKnown, let previous = indexBuildRequest,
            previous.destination.utf8.elementsEqual(destination.utf8) {
            notice = "The earlier write outcome for this destination is unconfirmed. Reload its receipt or choose a different new filename."; return
        }
        perform { model, flag in
            guard let lease = model.session, model.info?.identity == info.identity else { throw AtlasSavedError.unavailable }
            let operation = try model.nextIndexBuildOperation()
            let request = try AtlasSavedIndexBuildRequest(identity: info.identity, operation: operation,
                destination: destination, limits: limits, refreshBase: refreshBase)
            model.indexBuildRequest = request; model.indexBuildReceipt = nil; model.indexBuildAccess = accessLease
            model.indexBuildOutcomeKnown = false; model.indexBuildInProgress = true
            model.indexBuildCancellationRequested = false
            model.indexBuildNotice = refreshBase == nil
                ? "Building bounded postings from verified captured members, then creating the selected index file…"
                : "Verifying the prior archive and every index page, then reusing unchanged members and saving a new index…"
            model.notice = model.indexBuildNotice
            defer { model.indexBuildInProgress = false }
            do {
                // Keep input and destination authority through the actual worker return,
                // even if closing the view clears the model's references.
                let lifetime: [AnyObject] = [lease] + [accessLease, baseAccessLease].compactMap { $0 }
                let json = try await model.io.perform(cancellation: flag, keepingAlive: lifetime) {
                    if let base = request.refreshBase {
                        return lease.transport.run(lease.handle, .refreshIndex(operation: operation, base: base,
                            destination: request.destination, limits: request.limits))
                    }
                    return lease.transport.run(lease.handle, .buildIndex(operation: operation,
                        destination: request.destination, limits: request.limits))
                }
                let receipt = try AtlasSavedIndexBuildReceipt.decode(json, request: request)
                guard !model.closed, model.session === lease else { return }
                try model.acceptIndexBuild(receipt, request: request)
            } catch {
                guard !model.closed, model.session === lease else { return }
                // The generic I/O queue discards a canceled delivery only after
                // its entered call has drained. Reconcile that operation on the
                // same session with a fresh flag; never repeat the writer.
                let recovered = await model.reconcileIndexBuild(lease, request: request)
                if recovered {
                    model.indexBuildNotice = "Recovered the retained write receipt. \(model.indexBuildReceipt!.message)"
                } else {
                    model.indexBuildNotice = "The write outcome could not be verified. The selected destination may contain a complete or incomplete index. Reload the retained receipt before using that file; a new build requires a different filename."
                }
                model.notice = model.indexBuildNotice
            }
        }
    }
    func reloadIndexBuildReceipt() {
        guard let request = indexBuildRequest else { return }
        perform { model, _ in
            guard let lease = model.session, model.info?.identity == request.identity else { throw AtlasSavedError.unavailable }
            if await model.reconcileIndexBuild(lease, request: request) {
                model.indexBuildNotice = "Recovered the retained write receipt. \(model.indexBuildReceipt!.message)"
            } else {
                model.indexBuildNotice = model.indexBuildOutcomeKnown
                    ? "The latest receipt read failed. The previously verified write receipt remains available."
                    : "The write outcome is still unconfirmed. No build was retried. Inspect the selected destination before explicitly choosing another filename."
            }
            model.notice = model.indexBuildNotice
        }
    }
    func attachBuiltIndex() {
        guard canAttachBuiltIndex, let request = indexBuildRequest, let pin = indexBuildReceipt?.pin else { return }
        attachIndex(path: request.destination, pin: pin, accessLease: indexBuildAccess)
    }
    private func acceptIndexBuild(_ receipt: AtlasSavedIndexBuildReceipt, request: AtlasSavedIndexBuildRequest) throws {
        guard info?.identity == request.identity, receipt.identity == request.identity,
              receipt.operation == request.operation, indexBuildRequest?.operation == request.operation else {
            throw AtlasSavedError.invalidResponse
        }
        indexBuildReceipt = receipt; indexBuildOutcomeKnown = true
        lastIndexBuildAttempt = max(lastIndexBuildAttempt, request.operation)
        let acceptedAttempt = max(info?.lastIndexBuildAttempt ?? 0, request.operation)
        info?.lastIndexBuildAttempt = acceptedAttempt
        info?.lastIndexBuildOperation = request.operation
        if receipt.attachEligible, let pin = receipt.pin { indexPinInput = pin }
        indexBuildNotice = receipt.message; notice = receipt.message
    }
    private func reconcileIndexBuild(_ lease: AtlasSavedSession, request: AtlasSavedIndexBuildRequest) async -> Bool {
        guard !closed, session === lease, info?.identity == request.identity,
              indexBuildRequest?.operation == request.operation else { return false }
        do {
            let receipt = try AtlasSavedIndexBuildReceipt.decode(await run(lease,
                .indexBuildReceipt(operation: request.operation), flag: AtlasSearchCancellation()), request: request)
            guard !closed, session === lease else { return false }
            try acceptIndexBuild(receipt, request: request); return true
        } catch {
            // Missing/stale receipts are not proof that the destination was
            // untouched. Preserve any already verified immutable receipt.
            indexBuildOutcomeKnown = indexBuildReceipt?.operation == request.operation
            return false
        }
    }

    func attachIndex(path: String, pin: String, accessLease: AnyObject?) {
        guard canChangeIndex, let info else { return }
        guard path.hasPrefix("/"), path.utf8.count <= 16_384, !path.utf8.contains(0), AtlasSavedWire.digest(pin) else {
            notice = "Choose an FCBD index and enter the 64 lowercase hexadecimal characters from its trusted build receipt."; return
        }
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let generation = try model.nextIndexGeneration()
            lease.stageIndex(AtlasSavedIndexAccess(generation: generation, pin: pin, path: path, reference: accessLease))
            model.notice = "Checking the selected index against the saved archive and trusted page-manifest pin…"
            do {
                let index = try AtlasSavedIndex.decodeAttach(await model.run(lease,
                    .attachIndex(generation: generation, path: path, pin: pin), flag: flag),
                    identity: info.identity, generation: generation, pin: pin)
                guard model.session === lease, !model.closed else { throw AtlasSavedError.canceled }
                try model.acceptIndex(index, attempt: generation, lease: lease)
                model.notice = "Attached the saved index. Text, Expression and Regex searches use verified postings and exact captured-source checks."
            } catch {
                let failure = Self.message(error)
                let recovered = await model.reconcileIndex(lease)
                model.notice = recovered ? "\(failure) Recovered the accepted index without reopening its path."
                    : "\(failure) Index acceptance is unconfirmed. Reload index status before attaching another index or starting a text search."
            }
        }
    }
    func detachIndex() {
        guard canChangeIndex, let info, info.index != nil else { return }
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let generation = try model.nextIndexGeneration()
            do {
                try AtlasSavedIndex.decodeDetach(await model.run(lease, .detachIndex(generation: generation), flag: flag),
                    identity: info.identity, generation: generation)
                guard model.session === lease, !model.closed else { throw AtlasSavedError.canceled }
                try model.acceptIndex(nil, attempt: generation, lease: lease)
                model.notice = "Detached the index. New text searches scan captured source directly; accepted results remain available."
            } catch {
                let failure = Self.message(error)
                let recovered = await model.reconcileIndex(lease)
                model.notice = recovered ? "\(failure) Recovered the accepted index after the detach request."
                    : "\(failure) Detach is unconfirmed. Reload index status to inspect the accepted state."
            }
        }
    }
    func reloadIndex() {
        guard info != nil else { return }
        perform { model, _ in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let recovered = await model.reconcileIndex(lease)
            model.notice = recovered ? "Reloaded index coverage and page I/O without reopening source or index paths."
                : "Index acceptance is unconfirmed. Its file grants remain held until status is recovered or the archive is closed."
        }
    }
    /// Freeze the entire reviewed write before scheduling it. A destination is
    /// always a new file, and even a lost terminal reply cannot replay a writer.
    @discardableResult func writeTrail(from source: AtlasSavedReaderCapture, selection: AtlasSavedTrailSelection,
        parent: AtlasSavedTrailParent?, title: String, rationale: String,
        destination: String, accessLease: AnyObject?) -> AtlasSavedTrailWriteRequest? {
        guard canAuthorTrail(from: source), let info, selection.identity == info.identity,
              selection.member.matches(source.member), let page = source.reader.page,
              selection.readerIdentity.matches(page.identity) else { return nil }
        guard AtlasSavedIndexBuildRequest.validDestination(destination), Array(destination.utf8) != info.path.bytes,
              trailPage?.path.bytes != Array(destination.utf8) else {
            trailWriteNotice = "Choose a new trail filename distinct from the archive and attached trail. No write was started."
            notice = trailWriteNotice; return nil
        }
        if let parent {
            guard trailIsCurrent, let current = trailPage, parent.matches(current) else {
                trailWriteNotice = "The attached trail changed. Reopen the editor or choose New trail; your rationale remains available."
                notice = trailWriteNotice; return nil
            }
        }
        if !trailWriteOutcomeKnown, let prior = lastTrailWriteDestination, prior.utf8.elementsEqual(destination.utf8) {
            trailWriteNotice = "The previous write outcome for this destination is unknown. Reload its receipt or choose a different new filename."
            notice = trailWriteNotice; return nil
        }
        let request: AtlasSavedTrailWriteRequest
        do {
            request = try AtlasSavedTrailWriteRequest(selection: selection, operation: nextTrailWriteOperation(),
                parent: parent, title: title, rationale: rationale, destination: destination)
        } catch {
            trailWriteNotice = Self.message(error); notice = trailWriteNotice; return nil
        }
        trailEditRequest = nil; trailEditReceipt = nil
        trailContextWriteRequest = nil; trailContextWriteReceipt = nil
        trailWriteRequest = request; trailWriteReceipt = nil; trailWriteOutcomeKnown = false
        trailWriteInProgress = true; trailWriteCancellationRequested = false
        trailWriteNotice = "Verifying the selected archived source, then creating the new reading trail…"
        notice = trailWriteNotice
        perform { model, flag in
            defer { model.trailWriteInProgress = false }
            guard let lease = model.session, model.info?.identity == request.identity,
                  let write = model.trails?.write else { throw AtlasSavedError.unavailable }
            do {
                let lifetime: [AnyObject] = [lease] + [accessLease].compactMap { $0 }
                let json = try await model.io.perform(cancellation: flag, keepingAlive: lifetime) {
                    write(lease.handle, request)
                }
                let receipt = try AtlasSavedTrailWriteReceipt.decode(json, request: request)
                guard !model.closed, model.session === lease else { return }
                try model.acceptTrailWrite(receipt, request: request)
            } catch {
                guard !model.closed, model.session === lease else { return }
                // Cancellation discards delivery only after the entered writer
                // drains. Read its retained terminal receipt with a fresh flag.
                if await model.reconcileTrailWrite(lease, request: request) {
                    model.trailWriteNotice = "Recovered the retained write receipt. \(model.trailWriteReceipt!.message)"
                } else {
                    model.trailWriteNotice = "The trail write outcome is unknown. The destination may contain a complete or incomplete file. Reload the retained receipt before using it; any new write needs a different filename."
                }
                model.notice = model.trailWriteNotice
            }
        }
        return request
    }
    func reloadTrailWriteReceipt() {
        if trailContextWriteRequest != nil { reloadTrailContextWriteReceipt(); return }
        if trailEditRequest != nil { reloadTrailEditReceipt(); return }
        guard let request = trailWriteRequest else { return }
        perform { model, _ in
            guard let lease = model.session, model.info?.identity == request.identity else { throw AtlasSavedError.unavailable }
            if await model.reconcileTrailWrite(lease, request: request) {
                model.trailWriteNotice = "Recovered the retained write receipt. \(model.trailWriteReceipt!.message)"
            } else {
                model.trailWriteNotice = model.trailWriteOutcomeKnown
                    ? "The latest receipt read failed. The previously verified write receipt remains available."
                    : "The write outcome is still unknown. No write was retried. Inspect the destination before explicitly choosing another new filename."
            }
            model.notice = model.trailWriteNotice
        }
    }
    private func acceptTrailWrite(_ receipt: AtlasSavedTrailWriteReceipt, request: AtlasSavedTrailWriteRequest) throws {
        guard info?.identity == request.identity, receipt.identity == request.identity,
              receipt.operation == request.operation, trailWriteRequest?.operation == request.operation else {
            throw AtlasSavedError.invalidResponse
        }
        trailWriteReceipt = receipt; trailWriteOutcomeKnown = true
        lastTrailWriteAttempt = max(lastTrailWriteAttempt, request.operation)
        info?.lastTrailWriteAttempt = max(info?.lastTrailWriteAttempt ?? 0, request.operation)
        info?.lastTrailWriteOperation = request.operation
        trailWriteNotice = receipt.message; notice = receipt.message
    }
    private func reconcileTrailWrite(_ lease: AtlasSavedSession, request: AtlasSavedTrailWriteRequest) async -> Bool {
        guard !closed, session === lease, info?.identity == request.identity,
              trailWriteRequest?.operation == request.operation, let receipt = trails?.writeReceipt else { return false }
        do {
            let json = try await io.perform(cancellation: AtlasSearchCancellation(), keepingAlive: [lease]) {
                receipt(lease.handle, request.operation)
            }
            let accepted = try AtlasSavedTrailWriteReceipt.decode(json, request: request)
            guard !closed, session === lease else { return false }
            try acceptTrailWrite(accepted, request: request); return true
        } catch {
            trailWriteOutcomeKnown = trailWriteReceipt?.operation == request.operation
            return false
        }
    }

    /// Preparation retains metadata in the host. Cancellation may race with
    /// its publication, so only a fresh state read and page can restore rows.
    @discardableResult func prepareTrailContext(from source: AtlasSavedReaderCapture,
        selection: AtlasSavedTrailSelection) -> AtlasSavedTrailContextRequest? {
        guard canPrepareTrailContext(from: source), let info, selection.identity == info.identity,
              selection.member.matches(source.member),
              source.reader.page?.identity.matches(selection.readerIdentity) == true else { return nil }
        guard selection.range.end - selection.range.start <= 256 * 1024 else {
            trailContextNotice = "The exact selection exceeds the 262,144-byte review allowance. Select a smaller range in the reader before building a contextual trail; this range has not been shortened."
            notice = trailContextNotice; return nil
        }
        let request: AtlasSavedTrailContextRequest
        do {
            let previous = max(lastTrailContextAttempt, info.lastTrailContextAttempt)
            guard previous < UInt64.max else { throw AtlasSavedError.unavailable }
            request = try .init(selection: selection, generation: previous + 1)
            lastTrailContextAttempt = request.generation
        } catch {
            trailContextNotice = Self.message(error); notice = trailContextNotice; return nil
        }
        trailContextRequest = request; trailContextRowsAuthorized = false; trailContextPreparing = true
        trailContextNotice = "Verifying the captured member and collecting bounded source context…"
        notice = trailContextNotice
        perform { model, flag in
            defer { model.trailContextPreparing = false }
            guard let lease = model.session, model.info?.identity == request.identity,
                  let prepare = model.trails?.prepareContext else { throw AtlasSavedError.unavailable }
            do {
                let plan = try await model.io.perform(cancellation: flag, keepingAlive: [lease]) {
                    try AtlasSavedTrailContextPlan.decode(prepare(lease.handle, request, flag), request: request)
                }
                guard !model.closed, model.session === lease else { return }
                try model.acceptTrailContext(plan, request: request)
            } catch {
                guard !model.closed, model.session === lease else { return }
                if await model.reconcileTrailContext(lease, request: request) {
                    model.trailContextNotice = "Recovered the accepted contextual plan. Review each optional visit before saving."
                } else {
                    model.trailContextRowsAuthorized = false
                    model.trailContextNotice = "Context preparation is unconfirmed. Reload the plan or prepare again; displayed choices cannot be saved until their acceptance is verified."
                }
                model.notice = model.trailContextNotice
            }
        }
        return request
    }
    func reloadTrailContext() {
        guard let request = trailContextRequest else { return }
        perform { model, _ in
            guard let lease = model.session, model.info?.identity == request.identity else { throw AtlasSavedError.unavailable }
            let recovered = await model.reconcileTrailContext(lease, request: request)
            model.trailContextNotice = recovered ? "Reloaded the accepted contextual plan without rereading source."
                : "The contextual plan is unconfirmed. Its displayed rows remain unavailable for writing."
            model.notice = model.trailContextNotice
        }
    }
    private func acceptTrailContext(_ plan: AtlasSavedTrailContextPlan, request: AtlasSavedTrailContextRequest) throws {
        guard info?.identity == request.identity, trailContextRequest?.generation == request.generation,
              plan.generation == request.generation, plan.identity == request.identity else { throw AtlasSavedError.invalidResponse }
        trailContextPlan = plan; trailContextRowsAuthorized = true
        lastTrailContextAttempt = max(lastTrailContextAttempt, plan.lastAttempt)
        info?.lastTrailContextAttempt = max(info?.lastTrailContextAttempt ?? 0, plan.lastAttempt)
        info?.trailContextGeneration = plan.generation
        trailContextNotice = "Prepared \(plan.candidates.count) exact source candidates. The explicit selection is required; optional visits need your review."
        notice = trailContextNotice
    }
    private func reconcileTrailContext(_ lease: AtlasSavedSession, request: AtlasSavedTrailContextRequest) async -> Bool {
        trailContextRowsAuthorized = false
        guard !closed, session === lease, let previous = info, previous.identity == request.identity,
              trailContextRequest?.generation == request.generation, let page = trails?.contextPage else { return false }
        do {
            let current = try await io.perform(cancellation: AtlasSearchCancellation(), keepingAlive: [lease]) {
                try AtlasSavedInfo.decode(lease.transport.run(lease.handle, .info), handle: lease.handle,
                    expectedPath: previous.path.bytes, identity: previous.identity)
            }
            guard !closed, session === lease else { return false }
            try acceptInfo(current, lease: lease)
            guard current.trailContextStateKnown, current.trailContextGeneration == request.generation,
                  current.lastTrailContextAttempt >= request.generation else { return false }
            let plan = try await io.perform(cancellation: AtlasSearchCancellation(), keepingAlive: [lease]) {
                try AtlasSavedTrailContextPlan.decode(page(lease.handle, request.generation), request: request, replay: true)
            }
            guard !closed, session === lease, plan.lastAttempt >= current.lastTrailContextAttempt else { return false }
            try acceptTrailContext(plan, request: request); return true
        } catch { return false }
    }

    @discardableResult func writeTrailContext(from source: AtlasSavedReaderCapture, plan: AtlasSavedTrailContextPlan,
        selectedMask: UInt64, parent: AtlasSavedTrailParent?, title: String, rationale: String,
        destination: String, accessLease: AnyObject?) -> AtlasSavedTrailContextWriteRequest? {
        guard canWriteTrailContext(from: source), let info, plan.identity == info.identity,
              plan.generation == trailContextPlan?.generation,
              plan.request.selection.member.matches(source.member),
              source.reader.page?.identity.matches(plan.request.selection.readerIdentity) == true else { return nil }
        guard AtlasSavedIndexBuildRequest.validDestination(destination), Array(destination.utf8) != info.path.bytes,
              trailPage?.path.bytes != Array(destination.utf8) else {
            trailWriteNotice = "Choose a new trail filename distinct from the archive and attached trail. No write was started."
            notice = trailWriteNotice; return nil
        }
        if let parent {
            guard trailIsCurrent, let current = trailPage, parent.matches(current) else {
                trailWriteNotice = "The attached trail changed. Choose New trail or reopen this review."
                notice = trailWriteNotice; return nil
            }
        }
        if !trailWriteOutcomeKnown, let prior = lastTrailWriteDestination, prior.utf8.elementsEqual(destination.utf8) {
            trailWriteNotice = "A previous write to this destination is unconfirmed. Reload its receipt or choose a different filename."
            notice = trailWriteNotice; return nil
        }
        let request: AtlasSavedTrailContextWriteRequest
        do {
            request = try .init(plan: plan, operation: nextTrailWriteOperation(), selectedMask: selectedMask,
                parent: parent, title: title, rationale: rationale, destination: destination)
        } catch { trailWriteNotice = Self.message(error); notice = trailWriteNotice; return nil }
        trailWriteRequest = nil; trailWriteReceipt = nil; trailEditRequest = nil; trailEditReceipt = nil
        trailContextWriteRequest = request; trailContextWriteReceipt = nil
        trailWriteOutcomeKnown = false; trailWriteInProgress = true; trailWriteCancellationRequested = false
        trailWriteNotice = "Reverifying the captured source and saving \(request.selected.count) reviewed visits…"
        notice = trailWriteNotice
        perform { model, flag in
            defer { model.trailWriteInProgress = false }
            guard let lease = model.session, model.info?.identity == request.identity,
                  let write = model.trails?.writeContext else { throw AtlasSavedError.unavailable }
            do {
                let lifetime: [AnyObject] = [lease] + [accessLease].compactMap { $0 }
                let receipt = try await model.io.perform(cancellation: flag, keepingAlive: lifetime) {
                    try AtlasSavedTrailContextWriteReceipt.decode(write(lease.handle, request, flag), request: request)
                }
                guard !model.closed, model.session === lease else { return }
                try model.acceptTrailContextWrite(receipt, request: request)
            } catch {
                guard !model.closed, model.session === lease else { return }
                if await model.reconcileTrailContextWrite(lease, request: request) {
                    model.trailWriteNotice = "Recovered the retained contextual write receipt. \(model.trailContextWriteReceipt!.message)"
                } else {
                    model.trailWriteNotice = "The contextual write outcome is unknown. The destination may contain a complete or incomplete file. Reload its receipt before another write; no publication was retried."
                }
                model.notice = model.trailWriteNotice
            }
        }
        return request
    }
    private func reloadTrailContextWriteReceipt() {
        guard let request = trailContextWriteRequest else { return }
        perform { model, _ in
            guard let lease = model.session, model.info?.identity == request.identity else { throw AtlasSavedError.unavailable }
            if await model.reconcileTrailContextWrite(lease, request: request) {
                model.trailWriteNotice = "Recovered the retained contextual write receipt. \(model.trailContextWriteReceipt!.message)"
            } else {
                model.trailWriteNotice = model.trailWriteOutcomeKnown
                    ? "The receipt read failed. The previously verified write receipt remains available."
                    : "The write outcome is still unknown. No write was retried; inspect the destination before choosing another filename."
            }
            model.notice = model.trailWriteNotice
        }
    }
    private func acceptTrailContextWrite(_ receipt: AtlasSavedTrailContextWriteReceipt,
        request: AtlasSavedTrailContextWriteRequest) throws {
        guard info?.identity == request.identity, receipt.identity == request.identity,
              receipt.operation == request.operation, trailContextWriteRequest?.operation == request.operation else {
            throw AtlasSavedError.invalidResponse
        }
        trailContextWriteReceipt = receipt; trailWriteOutcomeKnown = true
        lastTrailWriteAttempt = max(lastTrailWriteAttempt, request.operation)
        info?.lastTrailWriteAttempt = max(info?.lastTrailWriteAttempt ?? 0, request.operation)
        info?.lastTrailWriteOperation = request.operation
        trailWriteNotice = receipt.message; notice = receipt.message
    }
    private func reconcileTrailContextWrite(_ lease: AtlasSavedSession, request: AtlasSavedTrailContextWriteRequest) async -> Bool {
        guard !closed, session === lease, info?.identity == request.identity,
              trailContextWriteRequest?.operation == request.operation, let lookup = trails?.writeReceipt else { return false }
        do {
            let receipt = try await io.perform(cancellation: AtlasSearchCancellation(), keepingAlive: [lease]) {
                try AtlasSavedTrailContextWriteReceipt.decode(lookup(lease.handle, request.operation), request: request)
            }
            guard !closed, session === lease else { return false }
            try acceptTrailContextWrite(receipt, request: request); return true
        } catch {
            trailWriteOutcomeKnown = trailContextWriteReceipt?.operation == request.operation
            return false
        }
    }

    /// Edit the retained parent document in the host. No source reader or
    /// complete native inventory is needed, including unavailable/foreign visits.
    @discardableResult func editTrail(parent: AtlasSavedTrailParent, entry: AtlasSavedTrailEntry?,
        edit: AtlasSavedTrailEdit, destination: String, accessLease: AnyObject?) -> AtlasSavedTrailEditRequest? {
        guard canEditTrail, let info, let current = trailPage, parent.matches(current) else {
            trailWriteNotice = "The attached trail changed or is busy. Your edit draft remains available."
            notice = trailWriteNotice; return nil
        }
        guard AtlasSavedIndexBuildRequest.validDestination(destination), Array(destination.utf8) != info.path.bytes,
              current.path.bytes != Array(destination.utf8) else {
            trailWriteNotice = "Choose a new trail filename distinct from the archive and attached trail. No edit was started."
            notice = trailWriteNotice; return nil
        }
        if !trailWriteOutcomeKnown, let prior = lastTrailWriteDestination, prior.utf8.elementsEqual(destination.utf8) {
            trailWriteNotice = "The previous write outcome for this destination is unknown. Reload its receipt or choose a different new filename."
            notice = trailWriteNotice; return nil
        }
        let request: AtlasSavedTrailEditRequest
        do {
            request = try AtlasSavedTrailEditRequest(operation: nextTrailWriteOperation(), parent: parent,
                entry: entry, edit: edit, destination: destination)
        } catch {
            trailWriteNotice = Self.message(error); notice = trailWriteNotice; return nil
        }
        trailWriteRequest = nil; trailWriteReceipt = nil
        trailContextWriteRequest = nil; trailContextWriteReceipt = nil
        trailEditRequest = request; trailEditReceipt = nil; trailWriteOutcomeKnown = false
        trailWriteInProgress = true; trailWriteCancellationRequested = false
        trailWriteNotice = "Creating a new reading trail with the reviewed edit…"; notice = trailWriteNotice
        perform { model, flag in
            defer { model.trailWriteInProgress = false }
            guard let lease = model.session, model.info?.identity == request.identity,
                  let edit = model.trails?.edit else { throw AtlasSavedError.unavailable }
            do {
                let lifetime: [AnyObject] = [lease] + [accessLease].compactMap { $0 }
                let json = try await model.io.perform(cancellation: flag, keepingAlive: lifetime) {
                    edit(lease.handle, request, flag)
                }
                let receipt = try AtlasSavedTrailEditReceipt.decode(json, request: request)
                guard !model.closed, model.session === lease else { return }
                try model.acceptTrailEdit(receipt, request: request)
            } catch {
                guard !model.closed, model.session === lease else { return }
                if await model.reconcileTrailEdit(lease, request: request) {
                    model.trailWriteNotice = "Recovered the retained edit receipt. \(model.trailEditReceipt!.message)"
                } else {
                    model.trailWriteNotice = "The trail edit outcome is unknown. The destination may contain a complete or incomplete file. Reload the retained receipt before using it; any new write needs a different filename."
                }
                model.notice = model.trailWriteNotice
            }
        }
        return request
    }
    private func reloadTrailEditReceipt() {
        guard let request = trailEditRequest else { return }
        perform { model, _ in
            guard let lease = model.session, model.info?.identity == request.identity else { throw AtlasSavedError.unavailable }
            if await model.reconcileTrailEdit(lease, request: request) {
                model.trailWriteNotice = "Recovered the retained edit receipt. \(model.trailEditReceipt!.message)"
            } else {
                model.trailWriteNotice = model.trailWriteOutcomeKnown
                    ? "The latest receipt read failed. The previously verified edit receipt remains available."
                    : "The edit outcome is still unknown. No edit was retried. Inspect the destination before explicitly choosing another new filename."
            }
            model.notice = model.trailWriteNotice
        }
    }
    private func acceptTrailEdit(_ receipt: AtlasSavedTrailEditReceipt, request: AtlasSavedTrailEditRequest) throws {
        guard info?.identity == request.identity, receipt.identity == request.identity,
              receipt.operation == request.operation, trailEditRequest?.operation == request.operation else {
            throw AtlasSavedError.invalidResponse
        }
        trailEditReceipt = receipt; trailWriteOutcomeKnown = true
        lastTrailWriteAttempt = max(lastTrailWriteAttempt, request.operation)
        info?.lastTrailWriteAttempt = max(info?.lastTrailWriteAttempt ?? 0, request.operation)
        info?.lastTrailWriteOperation = request.operation
        trailWriteNotice = receipt.message; notice = receipt.message
    }
    private func reconcileTrailEdit(_ lease: AtlasSavedSession, request: AtlasSavedTrailEditRequest) async -> Bool {
        guard !closed, session === lease, info?.identity == request.identity,
              trailEditRequest?.operation == request.operation, let receipt = trails?.writeReceipt else { return false }
        do {
            let json = try await io.perform(cancellation: AtlasSearchCancellation(), keepingAlive: [lease]) {
                receipt(lease.handle, request.operation)
            }
            let accepted = try AtlasSavedTrailEditReceipt.decode(json, request: request)
            guard !closed, session === lease else { return false }
            try acceptTrailEdit(accepted, request: request); return true
        } catch {
            trailWriteOutcomeKnown = trailEditReceipt?.operation == request.operation
            return false
        }
    }

    @discardableResult func exportTrail(_ parent: AtlasSavedTrailParent, destination: String,
        limits: AtlasSavedTrailExportLimits, accessLease: AnyObject?, additionalArchives: [String] = [],
        archiveAccessLease: AnyObject? = nil) -> AtlasSavedTrailExportRequest? {
        guard canExportTrail, additionalArchives.isEmpty || canExportTrailWithArchives,
              let info, let page = trailPage, parent.matches(page) else { return nil }
        guard AtlasSavedIndexBuildRequest.validDestination(destination), Array(destination.utf8) != info.path.bytes,
              page.path.bytes != Array(destination.utf8) else {
            trailExportNotice = "Choose a new source-pack filename distinct from the archive and trail. No export was started."
            notice = trailExportNotice; return nil
        }
        if !trailExportOutcomeKnown, let prior = trailExportRequest,
           prior.destination.utf8.elementsEqual(destination.utf8) {
            trailExportNotice = "The previous export outcome for this destination is unknown. Reload its receipt or choose a different new filename."
            notice = trailExportNotice; return nil
        }
        let request: AtlasSavedTrailExportRequest
        do {
            let previous = max(lastTrailExportAttempt, info.lastTrailExportAttempt)
            guard previous < UInt64.max else { throw AtlasSavedError.unavailable }
            request = try AtlasSavedTrailExportRequest(trail: parent, operation: previous + 1,
                destination: destination, limits: limits, additionalArchives: additionalArchives)
            lastTrailExportAttempt = request.operation
        } catch { trailExportNotice = Self.message(error); notice = trailExportNotice; return nil }
        trailExportRequest = request; trailExportReceipt = nil; trailExportOutcomeKnown = false
        trailExportInProgress = true
        trailExportNotice = additionalArchives.isEmpty
            ? "Verifying saved selections and creating a bounded source pack. Entries for other archives keep their notes and unavailable status…"
            : "Validating \(additionalArchives.count) selected archives and verifying trail sources. Missing archives keep their notes and unavailable status…"
        notice = trailExportNotice
        perform { model, flag in
            defer { model.trailExportInProgress = false }
            guard let lease = model.session, model.info?.identity == request.identity,
                  let transport = model.trails else { throw AtlasSavedError.unavailable }
            do {
                // Supplemental grants share one holder, keeping the bounded
                // worker lease list small even for seven selected archives.
                // Cancellation never releases any grant before the call drains.
                let lifetime: [AnyObject] = [lease] + [accessLease, archiveAccessLease].compactMap { $0 }
                let json = try await model.io.perform(cancellation: flag, keepingAlive: lifetime) {
                    if request.additionalArchives.isEmpty { return transport.export?(lease.handle, request) }
                    return transport.exportWithArchives?(lease.handle, request, flag)
                }
                let receipt = try AtlasSavedTrailExportReceipt.decode(json, request: request)
                guard !model.closed, model.session === lease else { return }
                try model.acceptTrailExport(receipt, request: request)
            } catch {
                guard !model.closed, model.session === lease else { return }
                if await model.reconcileTrailExport(lease, request: request) {
                    model.trailExportNotice = "Recovered the retained export receipt. \(model.trailExportReceipt!.message)"
                } else {
                    model.trailExportNotice = "The source-pack write outcome is unknown. The destination may contain a complete or incomplete file. Reload its retained receipt before using it; a new export needs a different filename."
                }
                model.notice = model.trailExportNotice
            }
        }
        return request
    }
    func reloadTrailExportReceipt() {
        guard let request = trailExportRequest else { return }
        perform { model, _ in
            guard let lease = model.session, model.info?.identity == request.identity else { throw AtlasSavedError.unavailable }
            if await model.reconcileTrailExport(lease, request: request) {
                model.trailExportNotice = "Recovered the retained export receipt. \(model.trailExportReceipt!.message)"
            } else {
                model.trailExportNotice = model.trailExportOutcomeKnown
                    ? "The receipt read failed. The previously verified export outcome remains available."
                    : "The export outcome is still unknown. No export was retried. Inspect the destination before choosing another new filename."
            }
            model.notice = model.trailExportNotice
        }
    }
    private func acceptTrailExport(_ receipt: AtlasSavedTrailExportReceipt, request: AtlasSavedTrailExportRequest) throws {
        guard info?.identity == request.identity, receipt.identity == request.identity,
              receipt.operation == request.operation, trailExportRequest?.operation == request.operation else {
            throw AtlasSavedError.invalidResponse
        }
        trailExportReceipt = receipt; trailExportOutcomeKnown = true
        lastTrailExportAttempt = max(lastTrailExportAttempt, request.operation)
        info?.lastTrailExportAttempt = max(info?.lastTrailExportAttempt ?? 0, request.operation)
        info?.lastTrailExportOperation = request.operation
        trailExportNotice = receipt.message; notice = receipt.message
    }
    private func reconcileTrailExport(_ lease: AtlasSavedSession, request: AtlasSavedTrailExportRequest) async -> Bool {
        guard !closed, session === lease, info?.identity == request.identity,
              trailExportRequest?.operation == request.operation, let receipt = trails?.exportReceipt else { return false }
        do {
            let json = try await io.perform(cancellation: AtlasSearchCancellation(), keepingAlive: [lease]) {
                receipt(lease.handle, request.operation)
            }
            let accepted = try AtlasSavedTrailExportReceipt.decode(json, request: request)
            guard !closed, session === lease else { return false }
            try acceptTrailExport(accepted, request: request); return true
        } catch {
            trailExportOutcomeKnown = trailExportReceipt?.operation == request.operation
            return false
        }
    }

    func attachTrail(path: String, accessLease: AnyObject?) {
        guard canOpenTrail, let info, path.hasPrefix("/"), path.utf8.count <= 16_384,
              !path.utf8.contains(0) else { return }
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let generation = try model.nextTrailGeneration()
            model.trailStateKnown = false
            model.notice = "Reading the selected trail and checking its anchors against this saved manifest…"
            do {
                let page = try AtlasSavedTrailPage.decode(await model.runTrail(lease,
                    .attach(generation: generation, path: path), flag: flag, access: accessLease),
                    identity: info.identity, generation: generation, start: 0, attachingPath: Array(path.utf8))
                guard !flag.isCanceled, !model.closed, model.session === lease else { throw AtlasSavedError.canceled }
                model.acceptTrail(page, selected: page.items.first?.id)
                model.notice = "Opened \(page.total) ordered trail items. \(page.ready) match this saved archive; source bytes are verified when an item opens."
            } catch {
                let recovered = await model.reconcileTrail(lease)
                model.notice = recovered
                    ? "Recovered the accepted reading trail after the open reply was unavailable. Review its filename and title before continuing."
                    : "The accepted trail is unknown. Reload its state before opening an item or replacing it. Previously opened readers remain available."
            }
        }
    }
    func loadTrailPage(start: UInt64, selecting item: UInt64? = nil) {
        guard trailIsCurrent, let previous = trailPage, start <= previous.total,
              item == nil || (item! >= start && item! < min(previous.total, start + AtlasSavedTrailPage.pageSize)) else { return }
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let page = try AtlasSavedTrailPage.decode(await model.runTrail(lease,
                .page(generation: previous.generation, start: start, limit: AtlasSavedTrailPage.pageSize), flag: flag),
                identity: previous.identity, generation: previous.generation, start: start)
            guard !flag.isCanceled, !model.closed, model.session === lease, model.trailIsCurrent,
                  page.matchesAttachment(previous) else { throw AtlasSavedError.invalidResponse }
            model.acceptTrail(page, selected: item ?? page.items.first?.id)
            model.notice = "Showing ordered trail items \(start)..<\(start + UInt64(page.items.count)). This page reads retained references and notes only."
        }
    }
    func selectTrailItem(_ item: UInt64) {
        guard canOperate, trailIsCurrent, let page = trailPage, item < page.total else { return }
        if page.items.contains(where: { $0.id == item }) { selectedTrailItem = item }
        else { loadTrailPage(start: item / AtlasSavedTrailPage.pageSize * AtlasSavedTrailPage.pageSize, selecting: item) }
    }
    func reloadTrail() {
        guard trails != nil, info?.trailStateKnown == true else { return }
        perform { model, _ in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            model.notice = await model.reconcileTrail(lease)
                ? "Reloaded the accepted trail without reopening its filename or reading source payloads."
                : "The accepted trail state is unavailable. Opened source readers remain usable."
        }
    }
    func detachTrail() {
        guard canOpenTrail, let info, trailGeneration != nil else { return }
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let generation = try model.nextTrailGeneration()
            model.trailStateKnown = false
            do {
                try AtlasSavedTrailPage.decodeDetach(await model.runTrail(lease, .detach(generation: generation), flag: flag),
                    identity: info.identity, generation: generation)
                guard !flag.isCanceled, !model.closed, model.session === lease else { throw AtlasSavedError.canceled }
                model.trailPage = nil; model.trailGeneration = nil; model.selectedTrailItem = nil
                model.trailStateKnown = true
                model.notice = "Closed the reading trail. Independent source readers keep their verified captures."
            } catch {
                model.notice = await model.reconcileTrail(lease)
                    ? "Recovered the accepted trail state after the close reply was unavailable."
                    : "The accepted trail state is unknown. Reload the trail before continuing."
            }
        }
    }
    private func acceptTrail(_ page: AtlasSavedTrailPage, selected: UInt64?) {
        trailPage = page; trailGeneration = page.generation; trailStateKnown = true
        lastTrailAttempt = max(lastTrailAttempt, page.lastAttempt); selectedTrailItem = selected
    }
    private func reconcileTrail(_ lease: AtlasSavedSession) async -> Bool {
        guard !closed, session === lease, let previous = info else { return false }
        let flag = AtlasSearchCancellation()
        do {
            let current = try AtlasSavedInfo.decode(await run(lease, .info, flag: flag), handle: lease.handle,
                expectedPath: previous.path.bytes, identity: previous.identity)
            guard !closed, session === lease, current.trailStateKnown,
                  current.lastTrailAttempt >= previous.lastTrailAttempt else { throw AtlasSavedError.invalidResponse }
            try acceptInfo(current, lease: lease)
            lastTrailAttempt = max(lastTrailAttempt, current.lastTrailAttempt)
            guard let generation = current.trailGeneration else {
                trailPage = nil; trailGeneration = nil; selectedTrailItem = nil; trailStateKnown = true; return true
            }
            let old = trailPage
            let start = old?.generation == generation ? old!.start : 0
            let page = try AtlasSavedTrailPage.decode(await runTrail(lease,
                .page(generation: generation, start: start, limit: AtlasSavedTrailPage.pageSize), flag: flag),
                identity: current.identity, generation: generation, start: start)
            guard !closed, session === lease,
                  old?.generation != generation || page.matchesAttachment(old!) else { throw AtlasSavedError.invalidResponse }
            let selection = selectedTrailItem.flatMap { wanted in page.items.contains { $0.id == wanted } ? wanted : nil }
            acceptTrail(page, selected: selection ?? page.items.first?.id)
            return true
        } catch {
            // Keep the last verified notes visible, but they cannot authorize
            // a handoff until the actual accepted attachment is recovered.
            trailStateKnown = false; return false
        }
    }
    func canNavigateTrail(from capture: AtlasSavedReaderCapture) -> Bool {
        guard canOperate, trailIsCurrent, let page = trailPage,
              capture.trailNavigationIdentity == page.identity,
              case .trail(let generation, let digest, _) = capture.origin else { return false }
        return generation == page.generation && digest == page.digest
    }
    func openTrailItem(_ entry: AtlasSavedTrailEntry, from page: AtlasSavedTrailPage,
        readerTransport: AtlasReaderTransport, search: AtlasReaderSearchTransport? = nil,
        outline: AtlasReaderOutlineTransport? = nil, document: AtlasReaderDocumentTransport? = nil) async throws -> AtlasSavedReaderCapture {
        guard trailIsCurrent, let current = trailPage, current.matchesAttachment(page), current.start == page.start,
              current.items.contains(where: { $0.matches(entry) }), page.items.contains(where: { $0.matches(entry) }),
              entry.canOpen, let ordinal = entry.member else { throw AtlasSavedError.invalidInput }
        selectedTrailItem = entry.id
        return try await openReader(saved: page.identity, ordinal: ordinal, expected: nil,
            origin: .trail(generation: page.generation, digest: page.digest, entry: entry),
            readerTransport: readerTransport, search: search, outline: outline, document: document)
    }
    func canOpenTrailArchive(_ entry: AtlasSavedTrailEntry, from page: AtlasSavedTrailPage) -> Bool {
        canOperate && trailIsCurrent && trails?.openArchiveReader != nil && entry.readiness == .otherArchive &&
            trailPage?.matchesAttachment(page) == true && trailPage?.start == page.start &&
            trailPage?.items.contains(where: { $0.matches(entry) }) == true &&
            page.items.contains(where: { $0.matches(entry) })
    }
    func openTrailArchive(_ entry: AtlasSavedTrailEntry, from page: AtlasSavedTrailPage, path: String,
        accessLease: AnyObject?, validationBytes: UInt64 = AtlasSavedTrailArchiveReaderRequest.maximumValidationBytes,
        readerTransport: AtlasReaderTransport, search: AtlasReaderSearchTransport? = nil,
        outline: AtlasReaderOutlineTransport? = nil, document: AtlasReaderDocumentTransport? = nil) async throws -> AtlasSavedReaderCapture {
        guard canOpenTrailArchive(entry, from: page), let lease = session, let open = trails?.openArchiveReader,
              let domain = readerDomain, readerTransport.comparison?.domain == domain else { throw AtlasSavedError.unavailable }
        let request = try AtlasSavedTrailArchiveReaderRequest(trail: AtlasSavedTrailParent(page), entry: entry,
            path: path, validationBytes: validationBytes)
        try Task.checkCancellation()
        let access = AtlasSavedTrailSourceAccess(accessLease), flag = AtlasSearchCancellation()
        // This one-shot archive closes after capture. It cannot inherit the
        // primary archive's image provider or manufacture a live-root grant.
        var capturedDocument = document
        capturedDocument?.savedImages = nil
        let reader = AtlasPagedReaderModel(transport: readerTransport, search: search, outline: outline, document: capturedDocument)
        let origin = AtlasSavedReaderOrigin.trail(generation: page.generation, digest: page.digest, entry: entry)
        cancellation = flag; busy = true; selectedTrailItem = entry.id
        notice = "Validating the selected archive and opening the exact saved trail range…"
        defer { finish() }
        do {
            return try await withTaskCancellationHandler(operation: {
                let receipt = AtlasSavedTrailArchiveReaderReceiptBox()
                // Empty-reader admission precedes archive validation and member
                // I/O. No preliminary open consumes the grant outside its owner.
                try await reader.openRetained(pathBytes: entry.path.bytes, offset: entry.range.contextStart,
                    registryDomain: domain) { destination in
                    guard !flag.isCanceled else { throw AtlasSavedError.canceled }
                    return try withExtendedLifetime((lease, access)) {
                        let accepted = try AtlasSavedTrailArchiveReaderReceipt.decode(
                            open(lease.handle, destination, request, flag), request: request, destination: destination)
                        try receipt.set(accepted)
                        return accepted.reader.readerJSON
                    }
                }
                try Task.checkCancellation()
                guard !closed, !flag.isCanceled, session === lease, info?.identity == page.identity,
                      trailIsCurrent, let current = trailPage, request.trail.matches(current) else {
                    throw AtlasSavedError.canceled
                }
                let accepted = try receipt.accepted()
                try accepted.reader.validateInitialPage(reader.page)
                let capture = AtlasSavedReaderCapture(reader: reader, owner: page.identity.owner,
                    member: accepted.member, origin: origin, supplementalTrailSource: accepted.source)
                notice = "Opened the exact trail range from the selected saved archive. The primary archive and trail are unchanged."
                return capture
            }, onCancel: { flag.cancel(); lease.cancel() })
        } catch {
            // A malformed or canceled reply may follow reader initialization.
            // Retire that exact destination; never replay the selected pathname.
            reader.close(); notice = Self.message(error); throw error
        }
    }
    /// Sequence navigation deliberately visits unavailable entries too. It
    /// leaves their notes selected in the trail instead of silently skipping.
    func openTrailItem(at item: UInt64, from capture: AtlasSavedReaderCapture,
        readerTransport: AtlasReaderTransport, search: AtlasReaderSearchTransport? = nil,
        outline: AtlasReaderOutlineTransport? = nil, document: AtlasReaderDocumentTransport? = nil) async throws -> AtlasSavedReaderCapture {
        guard canNavigateTrail(from: capture), let previous = trailPage, item < previous.total else { throw AtlasSavedError.unavailable }
        try Task.checkCancellation()
        if !previous.items.contains(where: { $0.id == item }) {
            try await fetchTrailPage(item: item, previous: previous)
        }
        guard canNavigateTrail(from: capture), let page = trailPage,
              let entry = page.items.first(where: { $0.id == item }) else { throw AtlasSavedError.invalidResponse }
        selectedTrailItem = item
        guard entry.canOpen else { throw AtlasSavedError.unavailableTrailItem(entry.readiness.label) }
        return try await openTrailItem(entry, from: page, readerTransport: readerTransport,
            search: search, outline: outline, document: document)
    }
    private func fetchTrailPage(item: UInt64, previous: AtlasSavedTrailPage) async throws {
        guard canOperate, let lease = session else { throw AtlasSavedError.unavailable }
        let flag = AtlasSearchCancellation(); cancellation = flag; busy = true
        defer { finish() }
        let start = item / AtlasSavedTrailPage.pageSize * AtlasSavedTrailPage.pageSize
        try await withTaskCancellationHandler(operation: {
            let page = try AtlasSavedTrailPage.decode(await runTrail(lease,
                .page(generation: previous.generation, start: start, limit: AtlasSavedTrailPage.pageSize), flag: flag),
                identity: previous.identity, generation: previous.generation, start: start)
            try Task.checkCancellation()
            guard !closed, !flag.isCanceled, session === lease, trailIsCurrent,
                  page.matchesAttachment(previous) else { throw AtlasSavedError.canceled }
            acceptTrail(page, selected: item)
        }, onCancel: { flag.cancel(); lease.cancel() })
    }

    private func acceptIndex(_ index: AtlasSavedIndex?, attempt: UInt64, lease: AtlasSavedSession) throws {
        indexPath = try lease.resolveIndex(index)
        self.info?.index = index; self.info?.lastIndexAttempt = attempt
        lastIndexAttempt = max(lastIndexAttempt, attempt); indexStateKnown = true
    }
    private func acceptInfo(_ current: AtlasSavedInfo, lease: AtlasSavedSession) throws {
        guard current.lastIndexAttempt >= (info?.lastIndexAttempt ?? 0),
              current.opening == info?.opening,
              current.lastCatalogWriteAttempt >= (info?.lastCatalogWriteAttempt ?? 0),
              !current.trailContextStateKnown || current.lastTrailContextAttempt >= (info?.lastTrailContextAttempt ?? 0),
              !current.trailWriteStateKnown || current.lastTrailWriteAttempt >= (info?.lastTrailWriteAttempt ?? 0),
              !current.trailExportStateKnown || current.lastTrailExportAttempt >= (info?.lastTrailExportAttempt ?? 0),
              !current.indexBuildStateKnown || current.lastIndexBuildAttempt >= (info?.lastIndexBuildAttempt ?? 0) else {
            throw AtlasSavedError.invalidResponse
        }
        indexPath = try lease.resolveIndex(current.index)
        info = current; lastIndexAttempt = max(lastIndexAttempt, current.lastIndexAttempt); indexStateKnown = true
        lastIndexBuildAttempt = max(lastIndexBuildAttempt, current.lastIndexBuildAttempt)
        lastCatalogWriteAttempt = max(lastCatalogWriteAttempt, current.lastCatalogWriteAttempt)
        lastTrailWriteAttempt = max(lastTrailWriteAttempt, current.lastTrailWriteAttempt)
        lastTrailContextAttempt = max(lastTrailContextAttempt, current.lastTrailContextAttempt)
        if !current.trailContextStateKnown || current.trailContextGeneration != trailContextPlan?.generation {
            trailContextRowsAuthorized = false
        }
        lastTrailExportAttempt = max(lastTrailExportAttempt, current.lastTrailExportAttempt)
    }
    private func reconcileIndex(_ lease: AtlasSavedSession) async -> Bool {
        guard !closed, session === lease, let previous = info else { return false }
        do {
            let current = try AtlasSavedInfo.decode(await run(lease, .info, flag: AtlasSearchCancellation()),
                handle: lease.handle, expectedPath: previous.path.bytes, identity: previous.identity)
            guard !closed, session === lease else { return false }
            try acceptInfo(current, lease: lease); return true
        } catch {
            indexStateKnown = false
            return false
        }
    }

    func loadMembers(start: UInt64) {
        guard let info, start <= info.identity.members else { return }
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let page = try AtlasSavedMembers.decode(await model.run(lease, .members(start: start, limit: 64), flag: flag),
                identity: info.identity, start: start, limit: 64)
            guard model.session === lease, !model.closed else { throw AtlasSavedError.canceled }
            model.members = page; model.memberOffsetInput = String(start)
            model.notice = "Showing saved member metadata \(start)..<\(start + UInt64(page.items.count)). No member payloads were read."
        }
    }
    func goToMemberPage() {
        guard let start = AtlasReaderWire.integer(memberOffsetInput), let info, start <= info.identity.members else {
            notice = "Enter a member ordinal from 0 through \(info?.identity.members ?? 0)."; return
        }
        loadMembers(start: start)
    }
    func selectMember(_ member: AtlasSavedMember, from identity: AtlasSavedIdentity, forImports: Bool = false) {
        guard canOperate, info?.identity == identity, members?.identity == identity,
              members?.items.contains(where: { $0.matches(member) }) == true else { return }
        selectAcceptedMember(member, forImports: forImports)
    }
    private func selectAcceptedMember(_ member: AtlasSavedMember, forImports: Bool) {
        selectedMember = member
        if direction != .all { relationships = nil }
        if importDirection != .all { imports = nil }
        if forImports, importDirection != .all, importGeneration != nil {
            loadImports(direction: importDirection)
        } else if !forImports, direction != .all, relationshipGeneration != nil {
            loadRelationships(direction: direction)
        }
    }

    func searchPaths() {
        guard canOperate, info != nil else { return }
        if pathInput.isEmpty { clearPaths(); return }
        guard validPathInput else { notice = "Enter a filename or path using up to 256 UTF-8 bytes, without NUL."; return }
        submitPaths(query: Array(pathInput.utf8), mode: pathMode, caseSensitive: pathCaseSensitive, work: AtlasSavedPathWire.defaultWork)
    }
    func searchMorePaths() {
        guard pathSearchIsCurrent, let page = pathPage, page.canSearchMore else { return }
        submitPaths(query: page.query, mode: page.mode, caseSensitive: page.caseSensitive, work: page.expandedWork)
    }
    private func submitPaths(query: [UInt8], mode: AtlasSavedPathMode, caseSensitive: Bool, work: UInt64) {
        guard let info else { return }
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let generation = try model.nextPathGeneration()
            model.notice = "Finding filenames across the saved manifest…"
            do {
                let page = try AtlasSavedPaths.decode(await model.run(lease,
                    .pathSearch(generation: generation, query: query, mode: mode, caseSensitive: caseSensitive,
                        results: AtlasSavedPathWire.maximumResults, work: work), flag: flag), identity: info.identity,
                    generation: generation, query: query, mode: mode, caseSensitive: caseSensitive,
                    maxResults: AtlasSavedPathWire.maximumResults, maxWorkUnits: work, start: 0, limit: 64)
                guard !model.closed, !flag.isCanceled, model.session === lease else { throw AtlasSavedError.canceled }
                model.pathGeneration = generation; model.pathPage = page
                model.notice = page.complete ? "Searched filenames throughout the saved manifest without reading source payloads."
                    : "Filename results are partial. Search more to inspect additional candidates, or narrow the query."
            } catch {
                let recovered = await model.reconcilePaths(lease)
                model.notice = recovered ? "Recovered the accepted filename results without repeating the search."
                    : "The accepted filename results could not be verified. Reload names before opening a result."
            }
        }
    }
    func loadPaths(start: UInt64) {
        guard pathSearchIsCurrent, let page = pathPage else { return }
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let next = try AtlasSavedPaths.decode(await model.run(lease,
                .pathResults(generation: page.generation, start: start, limit: 64), flag: flag), identity: page.identity,
                generation: page.generation, query: page.query, mode: page.mode, caseSensitive: page.caseSensitive,
                maxResults: page.maxResults, maxWorkUnits: page.maxWorkUnits, start: start, limit: 64)
            guard !model.closed, !flag.isCanceled, model.session === lease, model.pathGeneration == page.generation,
                  next.matchesInventory(page) else { throw AtlasSavedError.canceled }
            model.pathPage = next
            model.notice = "Showing retained filename results. Paging does not repeat the search or load source payloads."
        }
    }
    func reloadPaths() {
        perform { model, _ in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let recovered = await model.reconcilePaths(lease)
            model.notice = recovered ? "Reloaded accepted filename results from the retained saved query."
                : "Filename results are unavailable. Search names again when ready."
        }
    }
    func clearPaths() {
        guard let info else { return }
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let generation = try model.nextPathGeneration()
            do {
                try AtlasSavedPathWire.clear(await model.run(lease, .clearPaths(generation: generation), flag: flag),
                    identity: info.identity, generation: generation)
                guard !model.closed, !flag.isCanceled, model.session === lease else { throw AtlasSavedError.canceled }
                model.pathGeneration = nil; model.pathPage = nil
                model.notice = "Cleared filename results. Source search and relationship inventories are unchanged."
            } catch {
                let recovered = await model.reconcilePaths(lease)
                model.notice = recovered ? "Recovered the accepted filename state after the clear reply was unavailable."
                    : "Filename state is unknown. Reload names before continuing."
            }
        }
    }
    private func reconcilePaths(_ lease: AtlasSavedSession) async -> Bool {
        guard !closed, session === lease, let previous = info else { return false }
        let flag = AtlasSearchCancellation()
        do {
            let current = try AtlasSavedInfo.decode(await run(lease, .info, flag: flag), handle: lease.handle,
                expectedPath: previous.path.bytes, identity: previous.identity)
            guard !closed, session === lease, current.pathStateKnown,
                  current.lastPathAttempt >= previous.lastPathAttempt else { throw AtlasSavedError.invalidResponse }
            try acceptInfo(current, lease: lease); lastPathAttempt = max(lastPathAttempt, current.lastPathAttempt)
            pathGeneration = current.pathGeneration
            guard let generation = current.pathGeneration else { pathPage = nil; return true }
            if pathPage?.generation == generation { return true }
            let page = try AtlasSavedPaths.decode(await run(lease, .pathResults(generation: generation, start: 0, limit: 64), flag: flag),
                identity: current.identity, generation: generation, start: 0, limit: 64)
            guard !closed, session === lease else { return false }
            pathPage = page; return true
        } catch { pathGeneration = nil; pathPage = nil; return false }
    }
    private func ownsPathHit(_ hit: AtlasSavedPathHit, from page: AtlasSavedPaths) -> Bool {
        guard pathSearchIsCurrent, let current = pathPage, current.matchesInventory(page), current.start == page.start else { return false }
        return current.hits.contains { $0.matches(hit) } && page.hits.contains { $0.matches(hit) }
    }
    func selectPathHit(_ hit: AtlasSavedPathHit, from page: AtlasSavedPaths, forImports: Bool = false) {
        guard canOperate, ownsPathHit(hit, from: page) else { return }
        selectAcceptedMember(hit.member, forImports: forImports)
    }
    func openPathHit(_ hit: AtlasSavedPathHit, from page: AtlasSavedPaths, readerTransport: AtlasReaderTransport,
        search: AtlasReaderSearchTransport? = nil, outline: AtlasReaderOutlineTransport? = nil,
        document: AtlasReaderDocumentTransport? = nil) async throws -> AtlasSavedReaderCapture {
        guard ownsPathHit(hit, from: page), hit.member.captured else { throw AtlasSavedError.invalidInput }
        return try await openReader(saved: page.identity, ordinal: hit.member.id, expected: hit.member,
            origin: .pathHit(generation: page.generation, hit: hit), readerTransport: readerTransport,
            search: search, outline: outline, document: document)
    }

    func prepareImports() {
        guard let info else { return }
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let generation = try model.nextImportGeneration()
            model.notice = "Parsing captured Rust, JavaScript/TypeScript, Python, C/C++ and Go imports…"
            do {
                let page = try AtlasSavedImports.decode(await model.run(lease,
                    .prepareImports(generation: generation, imports: AtlasSavedImportWire.maximumLinks,
                        bytes: AtlasSavedImportWire.maximumSourceBytes), flag: flag), identity: info.identity,
                    generation: generation, direction: .all, member: nil, start: 0, limit: 64, preparing: true)
                guard model.session === lease, !model.closed, !flag.isCanceled else { throw AtlasSavedError.canceled }
                model.importGeneration = generation; model.imports = page; model.importDirection = .all
                model.notice = page.complete ? "Lexical imports are complete within this saved manifest; targets are catalog candidates."
                    : "Source import coverage is partial. Missing incoming imports cannot be ruled out; inspect the omission counts."
            } catch {
                let restored = await model.reconcileImports(lease)
                model.notice = restored
                    ? "The build reply was not accepted. Recovered the accepted import inventory without rebuilding."
                    : "The import generation could not be verified. Reload imports before navigating results."
            }
        }
    }
    func loadImports(direction: AtlasSavedImportDirection, start: UInt64 = 0) {
        guard let info, let generation = importGeneration else { return }
        let member = direction == .all ? nil : selectedMember?.id
        guard direction == .all || member != nil else { return }
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let page = try AtlasSavedImports.decode(await model.run(lease,
                .imports(generation: generation, direction: direction, member: member, start: start, limit: 64), flag: flag),
                identity: info.identity, generation: generation, direction: direction, member: member, start: start, limit: 64)
            guard model.session === lease, !model.closed, !flag.isCanceled,
                  model.importGeneration == generation else { throw AtlasSavedError.canceled }
            model.imports = page; model.importDirection = direction
            model.notice = "Showing \(page.links.count) of \(page.matching) matching imports. Pagination reads retained metadata only."
        }
    }
    func reloadImports() {
        perform { model, _ in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let recovered = await model.reconcileImports(lease)
            model.notice = recovered ? "Reloaded the accepted import generation without parsing source again."
                : "The accepted import generation is unavailable. Saved members remain readable independently."
        }
    }
    func clearImports() {
        guard let info, importGeneration != nil else { return }
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let generation = try model.nextImportGeneration()
            do {
                try AtlasSavedImportWire.clear(await model.run(lease, .clearImports(generation: generation), flag: flag),
                    identity: info.identity, generation: generation)
                guard model.session === lease, !model.closed, !flag.isCanceled else { throw AtlasSavedError.canceled }
                model.imports = nil; model.importGeneration = nil; model.importDirection = .all
                model.notice = "Cleared retained import metadata. Open source readers keep their captured bytes."
            } catch {
                let recovered = await model.reconcileImports(lease)
                model.notice = recovered ? "Recovered the accepted import state after the clear reply was unavailable."
                    : "The accepted import state is unknown. Reload imports before continuing."
            }
        }
    }
    private func reconcileImports(_ lease: AtlasSavedSession) async -> Bool {
        guard !closed, session === lease, let previous = info else { return false }
        let flag = AtlasSearchCancellation()
        do {
            let current = try AtlasSavedInfo.decode(await run(lease, .info, flag: flag), handle: lease.handle,
                expectedPath: previous.path.bytes, identity: previous.identity)
            guard !closed, session === lease, current.importStateKnown,
                  current.lastImportAttempt >= previous.lastImportAttempt else { throw AtlasSavedError.invalidResponse }
            try acceptInfo(current, lease: lease)
            lastImportAttempt = max(lastImportAttempt, current.lastImportAttempt)
            importGeneration = current.importGeneration
            guard let generation = current.importGeneration else { imports = nil; importDirection = .all; return true }
            if importsAreCurrent { return true }
            let page = try AtlasSavedImports.decode(await run(lease,
                .imports(generation: generation, direction: .all, member: nil, start: 0, limit: 64), flag: flag),
                identity: current.identity, generation: generation, direction: .all, member: nil, start: 0, limit: 64)
            guard !closed, session === lease else { return false }
            imports = page; importDirection = .all; return true
        } catch {
            importGeneration = nil; imports = nil
            return false
        }
    }


    func explainDependency(_ link: AtlasSavedImport, from parent: AtlasSavedImports) {
        guard canOperate, importsAreCurrent, imports?.id == parent.id, parent.direction.isGraph,
              parent.links.contains(where: { $0.matches(link) }), link.canOpenTarget,
              let selectedMember, selectedMember.id == parent.member,
              let root = try? AtlasSavedImportPathFile(selectedMember),
              let from = try? AtlasSavedImportPathFile(link, side: .evidence),
              let to = try? AtlasSavedImportPathFile(link, side: .target) else { return }
        let source = parent.direction == .dependents ? from : root
        let target = parent.direction == .dependents ? root : to
        importPathPending = true
        perform { model, flag in
            defer { model.importPathPending = false }
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            model.notice = "Finding the shortest path through saved import candidates…"
            let result = try AtlasSavedImportPath.decode(await model.run(lease,
                .importPath(generation: parent.generation, source: source.member, target: target.member, start: 0, limit: 64),
                flag: flag), parent: parent, source: source, target: target)
            guard !model.closed, !flag.isCanceled, model.session === lease,
                  model.importsAreCurrent, model.imports?.id == parent.id else { throw AtlasSavedError.canceled }
            model.importPathPages.removeAll()
            model.importPath = result; model.notice = result.summary
        }
    }
    func loadImportPathPage(start: UInt64) {
        guard canOperate, importPathIsCurrent, let current = importPath else { return }
        let prior = importPathPages.last, forward = current.next == start
        guard forward || prior?.start == start else { return }
        importPathPending = true
        perform { model, flag in
            defer { model.importPathPending = false }
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let result = try AtlasSavedImportPath.decode(await model.run(lease,
                .importPath(generation: current.generation, source: current.source.member,
                    target: current.target.member, start: start, limit: 64), flag: flag),
                parent: current.parent, source: current.source, target: current.target, start: start)
            guard !model.closed, !flag.isCanceled, model.session === lease, model.importsAreCurrent,
                  model.imports?.id == current.parent.id, result.matchesRoute(current) else { throw AtlasSavedError.invalidResponse }
            if forward {
                try current.validateContinuation(result)
                for visited in model.importPathPages {
                    guard Set(visited.links.map(\.id)).isDisjoint(with: result.links.map(\.id)),
                          Set(visited.links.map(\.sourceMember)).isDisjoint(with: result.links.flatMap { [$0.sourceMember, $0.targetMember!] }) else {
                        throw AtlasSavedError.invalidResponse
                    }
                }
                model.importPathPages.append(current)
            } else {
                guard let prior, result.start == prior.start, result.next == prior.next,
                      result.links.count == prior.links.count,
                      zip(result.links, prior.links).allSatisfy({ $0.0.matches($0.1) }) else { throw AtlasSavedError.invalidResponse }
                model.importPathPages.removeLast()
            }
            model.importPath = result; model.notice = result.summary
        }
    }
    func dismissImportPath() {
        guard canOperate else { return }
        clearImportPath()
    }
    private func clearImportPath() {
        importPath = nil; importPathPending = false; importPathPages.removeAll()
    }
    func openImportPathStep(_ link: AtlasSavedImport, from path: AtlasSavedImportPath, side: AtlasSavedLinkSide,
        readerTransport: AtlasReaderTransport, search: AtlasReaderSearchTransport? = nil,
        outline: AtlasReaderOutlineTransport? = nil, document: AtlasReaderDocumentTransport? = nil) async throws -> AtlasSavedReaderCapture {
        guard canOperate, importPathIsCurrent, importPath?.id == path.id,
              path.links.contains(where: { $0.matches(link) }), side == .evidence || link.canOpenTarget,
              let ordinal = side == .evidence ? link.sourceMember : link.targetMember else { throw AtlasSavedError.invalidInput }
        let capture = try await openReader(saved: path.identity, ordinal: ordinal, expected: nil,
            origin: .importLink(generation: path.generation, link: link, side: side), readerTransport: readerTransport,
            search: search, outline: outline, document: document)
        guard importPathIsCurrent, importPath?.id == path.id else {
            capture.reader.close(); throw AtlasSavedError.canceled
        }
        return capture
    }

    func openImport(_ link: AtlasSavedImport, from page: AtlasSavedImports, side: AtlasSavedLinkSide,
        readerTransport: AtlasReaderTransport, search: AtlasReaderSearchTransport? = nil,
        outline: AtlasReaderOutlineTransport? = nil, document: AtlasReaderDocumentTransport? = nil) async throws -> AtlasSavedReaderCapture {
        guard importsAreCurrent, let current = imports, current.matchesInventory(page), current.start == page.start,
              current.links.contains(where: { $0.matches(link) }), page.links.contains(where: { $0.matches(link) }),
              side == .evidence || link.canOpenTarget,
              let ordinal = side == .evidence ? link.sourceMember : link.targetMember else { throw AtlasSavedError.invalidInput }
        return try await openReader(saved: page.identity, ordinal: ordinal, expected: nil,
            origin: .importLink(generation: page.generation, link: link, side: side), readerTransport: readerTransport,
            search: search, outline: outline, document: document)
    }

    func prepareRelationships() {
        guard let info else { return }
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let generation = try model.nextRelationshipGeneration()
            model.notice = "Parsing captured Markdown documents for links and backlinks…"
            do {
                let page = try AtlasSavedRelationships.decode(await model.run(lease,
                    .prepareRelationships(generation: generation, links: 4096, bytes: AtlasSavedWire.relationshipBytes), flag: flag),
                    identity: info.identity, generation: generation, direction: .all, member: nil, start: 0, limit: 64, preparing: true)
                guard model.session === lease, !model.closed else { throw AtlasSavedError.canceled }
                model.relationshipGeneration = generation; model.relationships = page; model.direction = .all
                model.notice = page.complete ? "Documentation links are complete for the parsed saved manifest."
                    : "Documentation link coverage is partial. Missing backlinks cannot be ruled out; inspect the omission counts."
            } catch {
                let restored = await model.reconcileRelationships(lease)
                model.notice = restored
                    ? "The build reply was not accepted. The currently accepted link generation has been recovered without rebuilding."
                    : "The link generation could not be verified. Reload links before navigating relationship results."
            }
        }
    }
    func loadRelationships(direction: AtlasSavedDirection, start: UInt64 = 0) {
        guard canOperate, let info, let generation = relationshipGeneration else { return }
        let member = direction == .all ? nil : selectedMember?.id
        guard direction == .all || member != nil,
              !direction.isGraph || (documentationGraphAvailable && selectedMember?.captured == true) else { return }
        let previous = relationshipsAreCurrent ? relationships : nil
        let sameScope = previous?.direction == direction && previous?.member == member
        let prior = sameScope ? relationshipPages.last : nil
        let forward = sameScope && previous?.next == start
        let backward = sameScope && !forward && prior?.start == start
        guard start == 0 || forward || backward else { return }
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let json: String?
            if direction.isGraph, let member {
                json = try await model.runDocumentGraph(lease,
                    .page(generation: generation, direction: direction, member: member, start: start, limit: 64), flag: flag)
            } else {
                json = try await model.run(lease,
                    .relationships(generation: generation, direction: direction, member: member, start: start, limit: 64), flag: flag)
            }
            let page = try AtlasSavedRelationships.decode(json,
                identity: info.identity, generation: generation, direction: direction, member: member, start: start, limit: 64)
            guard model.session === lease, !model.closed, !flag.isCanceled, model.relationshipGeneration == generation,
                  direction == .all || model.selectedMember?.id == member else { throw AtlasSavedError.canceled }
            if sameScope, let previous {
                guard previous.matchesInventory(page), model.relationships?.id == previous.id else { throw AtlasSavedError.invalidResponse }
                if forward {
                    guard let last = previous.links.last, let first = page.links.first, last.id < first.id else {
                        throw AtlasSavedError.invalidResponse
                    }
                } else if backward {
                    guard let prior, page.start == prior.start, page.next == prior.next, page.links.count == prior.links.count,
                          zip(page.links, prior.links).allSatisfy({ $0.0.matches($0.1) && $0.0.graphDepth == $0.1.graphDepth }) else {
                        throw AtlasSavedError.invalidResponse
                    }
                }
            }
            model.relationships = page; model.direction = direction
            if forward, let previous { model.relationshipPages.append(previous) }
            else if backward { model.relationshipPages.removeLast() }
            else { model.relationshipPages.removeAll() }
            model.notice = "Showing \(page.links.count) of \(page.matching) matching saved links. Pagination does not read member payloads."
        }
    }

    func explainDocumentationLink(_ link: AtlasSavedLink, from parent: AtlasSavedRelationships) {
        guard canOperate, documentationGraphAvailable, relationshipsAreCurrent, relationships?.id == parent.id,
              parent.direction.isGraph, parent.links.contains(where: { $0.matches(link) }), link.canOpenTarget,
              let selectedMember, selectedMember.id == parent.member,
              let root = try? AtlasSavedDocumentPathFile(selectedMember),
              let from = try? AtlasSavedDocumentPathFile(link, side: .evidence),
              let to = try? AtlasSavedDocumentPathFile(link, side: .target) else { return }
        let source = parent.direction == .dependents ? from : root
        let target = parent.direction == .dependents ? root : to
        documentationPathPending = true
        perform { model, flag in
            defer { model.documentationPathPending = false }
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            model.notice = "Finding the shortest path through captured documentation links…"
            let result = try AtlasSavedDocumentPath.decode(await model.runDocumentGraph(lease,
                .path(generation: parent.generation, source: source.member, target: target.member, start: 0, limit: 64), flag: flag),
                parent: parent, source: source, target: target)
            guard !model.closed, !flag.isCanceled, model.session === lease,
                  model.relationshipsAreCurrent, model.relationships?.id == parent.id else { throw AtlasSavedError.canceled }
            model.documentationPathPages.removeAll()
            model.documentationPath = result; model.notice = result.summary
        }
    }
    func loadDocumentationPathPage(start: UInt64) {
        guard canOperate, documentationPathIsCurrent, let current = documentationPath else { return }
        let prior = documentationPathPages.last, forward = current.next == start
        guard forward || prior?.start == start else { return }
        documentationPathPending = true
        perform { model, flag in
            defer { model.documentationPathPending = false }
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let result = try AtlasSavedDocumentPath.decode(await model.runDocumentGraph(lease,
                .path(generation: current.generation, source: current.source.member, target: current.target.member,
                    start: start, limit: 64), flag: flag),
                parent: current.parent, source: current.source, target: current.target, start: start)
            guard !model.closed, !flag.isCanceled, model.session === lease, model.relationshipsAreCurrent,
                  model.relationships?.id == current.parent.id, result.matchesRoute(current) else { throw AtlasSavedError.invalidResponse }
            if forward {
                try current.validateContinuation(result)
                for visited in model.documentationPathPages {
                    guard Set(visited.links.map(\.id)).isDisjoint(with: result.links.map(\.id)),
                          Set(visited.links.map(\.sourceMember)).isDisjoint(with: result.links.flatMap { [$0.sourceMember, $0.targetMember!] }) else {
                        throw AtlasSavedError.invalidResponse
                    }
                }
                model.documentationPathPages.append(current)
            } else {
                guard let prior, result.start == prior.start, result.next == prior.next, result.links.count == prior.links.count,
                      zip(result.links, prior.links).allSatisfy({ $0.0.matches($0.1) }) else { throw AtlasSavedError.invalidResponse }
                model.documentationPathPages.removeLast()
            }
            model.documentationPath = result; model.notice = result.summary
        }
    }
    func dismissDocumentationPath() {
        guard canOperate else { return }
        clearDocumentPath()
    }
    private func clearDocumentPath() {
        documentationPath = nil; documentationPathPending = false; documentationPathPages.removeAll()
    }
    func openDocumentationPathStep(_ link: AtlasSavedLink, from path: AtlasSavedDocumentPath, side: AtlasSavedLinkSide,
        readerTransport: AtlasReaderTransport, search: AtlasReaderSearchTransport? = nil,
        outline: AtlasReaderOutlineTransport? = nil, document: AtlasReaderDocumentTransport? = nil) async throws -> AtlasSavedReaderCapture {
        guard canOperate, documentationPathIsCurrent, documentationPath?.id == path.id,
              path.links.contains(where: { $0.matches(link) }), side == .evidence || link.canOpenTarget,
              let ordinal = side == .evidence ? link.sourceMember : link.targetMember else { throw AtlasSavedError.invalidInput }
        let capture = try await openReader(saved: path.identity, ordinal: ordinal, expected: nil,
            origin: .relationship(generation: path.generation, link: link, side: side), readerTransport: readerTransport,
            search: search, outline: outline, document: document)
        guard documentationPathIsCurrent, documentationPath?.id == path.id else {
            capture.reader.close(); throw AtlasSavedError.canceled
        }
        return capture
    }
    func reloadRelationships() {
        perform { model, _ in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let recovered = await model.reconcileRelationships(lease)
            model.notice = recovered ? "Reloaded the accepted link generation without parsing or reopening source paths."
                : "The accepted link generation is unavailable. Saved members remain available independently."
        }
    }
    private func reconcileRelationships(_ lease: AtlasSavedSession) async -> Bool {
        guard !closed, session === lease, let previous = info else { return false }
        let flag = AtlasSearchCancellation()
        do {
            let current = try AtlasSavedInfo.decode(await run(lease, .info, flag: flag),
                handle: lease.handle, expectedPath: previous.path.bytes, identity: previous.identity)
            guard !closed, session === lease else { return false }
            try acceptInfo(current, lease: lease); relationshipGeneration = current.relationshipGeneration
            guard let generation = current.relationshipGeneration else { relationships = nil; direction = .all; return true }
            lastRelationshipAttempt = max(lastRelationshipAttempt, generation)
            if relationships?.generation == generation { return true }
            let page = try AtlasSavedRelationships.decode(await run(lease,
                .relationships(generation: generation, direction: .all, member: nil, start: 0, limit: 64), flag: flag),
                identity: current.identity, generation: generation, direction: .all, member: nil, start: 0, limit: 64)
            guard !closed, session === lease else { return false }
            relationships = page; direction = .all; return true
        } catch {
            relationshipGeneration = nil; relationships = nil
            return false
        }
    }

    /// Explicit submission freezes text UTF-8 or the admitted original bytes. Editing the draft
    /// never changes the label or navigation authority of an accepted query.
    func search() {
        if searchMode == .regex {
            if searchInput.isEmpty { clearSearch() } else { searchRegex(offset: 0) }
            return
        }
        if searchMode == .expression { searchExpression(); return }
        if searchMode.structure != nil { searchStructure(); return }
        guard canSearch, let info else { return }
        if searchInput.isEmpty { clearSearch(); return }
        guard validSearchInput else {
            notice = searchMode == .hexBytes
                ? "Enter 1–1024 bytes as hexadecimal pairs. ASCII whitespace may separate complete pairs."
                : "Enter 1–1024 UTF-8 bytes of literal text, without NUL. Matching does not normalize Unicode."
            return
        }
        let raw = searchMode == .hexBytes ? AtlasSavedSearchWire.rawNeedle(searchInput) : nil
        let isRaw = searchMode == .hexBytes
        guard !isRaw || raw != nil else { return }
        let needle = isRaw ? AtlasSavedSearchWire.rawNeedleHex(searchInput)! : searchInput
        let counting = countAllMatches, caseSensitive = isRaw || searchCaseSensitive, scope = structureScope
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let generation = try model.nextQueryGeneration()
            model.notice = isRaw ? "Searching original bytes in the selected saved scope…"
                : "Searching decoded text in the selected saved scope…"
            do {
                let request: AtlasSavedRequest
                if let raw {
                    request = .rawSearchWindow(generation: generation, needle: raw, countAllMatches: counting,
                        matches: 4096, skipMatches: 0, scope: scope)
                } else if scope != .archive {
                    request = .scopedSearchWindow(generation: generation, needle: needle, caseSensitive: caseSensitive,
                        countAllMatches: counting, matches: 4096, skipMatches: 0, scope: scope)
                } else if caseSensitive {
                    request = counting ? .countedSearch(generation: generation, needle: needle, matches: 4096)
                        : .search(generation: generation, needle: needle, matches: 4096)
                } else {
                    request = .matchingSearch(generation: generation, needle: needle,
                        caseSensitive: false, countAllMatches: counting, matches: 4096)
                }
                let page = try AtlasSavedSearchPage.decode(await model.run(lease, request, flag: flag),
                    identity: info.identity, generation: generation, needle: needle, start: 0, limit: 64,
                    searching: true, countAllMatches: counting, caseSensitive: caseSensitive, scope: scope, rawBytes: isRaw)
                guard page.counting.maximum == 4096, page.window.offset == 0,
                      page.indexGeneration == info.index?.generation,
                      page.indexPin == info.index?.pin else {
                    throw AtlasSavedError.invalidResponse
                }
                guard model.session === lease, !model.closed else { throw AtlasSavedError.canceled }
                model.queryGeneration = generation; model.searchPage = page
                model.notice = page.complete ? "Search finished in the complete selected saved scope."
                    : isRaw ? "Byte-search coverage is partial. Inspect unavailable files and the retained-match limit."
                    : "Search coverage is partial. Inspect unavailable files, unsupported decoding and the retained-match limit."
            } catch {
                let recovered = await model.reconcileSearch(lease)
                model.notice = recovered
                    ? "Recovered the accepted search state after an unconfirmed reply. The archive was not searched a second time."
                    : "The accepted search could not be verified. Reload results before navigating search hits."
            }
        }
    }
    func clearSearch() {
        if searchMode == .regex {
            guard canOperate else { return }
            regexPage = nil; searchInput = ""; notice = "Cleared the saved regex results."
            return
        }
        if searchMode == .expression { clearExpression(); return }
        if searchMode.structure != nil { clearStructure(); return }
        guard canOperate, let info else { return }
        searchInput = ""
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let generation = try model.nextQueryGeneration()
            do {
                try AtlasSavedSearchPage.decodeClear(await model.run(lease, .clearResults(generation: generation), flag: flag),
                    identity: info.identity)
                guard model.session === lease, !model.closed else { throw AtlasSavedError.canceled }
                model.queryGeneration = nil; model.searchPage = nil
                model.notice = "Cleared saved literal and byte-search results. Documentation links and captured readers remain available."
            } catch {
                let recovered = await model.reconcileSearch(lease)
                model.notice = recovered ? "Recovered the accepted search state after the clear request."
                    : "The clear outcome is unconfirmed. Reload results to inspect the accepted search."
            }
        }
    }
    /// A later window is a fresh bounded search over the opened archive. Freeze
    /// the accepted query and policy; mutable draft controls never enter it.
    func loadSearchWindow(offset: UInt64, from page: AtlasSavedSearchPage) {
        guard canSearch, searchIsCurrent, let info, let accepted = searchPage,
              page.hasSameSummary(as: accepted), page.start == accepted.start,
              page.counting.maximum > 0, offset != page.window.offset,
              offset == page.window.next || offset < page.window.offset else { return }
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let generation = try model.nextQueryGeneration()
            model.notice = "Finding the saved result window after \(offset) matches…"
            do {
                let request: AtlasSavedRequest
                if page.isRaw {
                    guard let bytes = AtlasSavedSearchWire.rawNeedle(page.needle) else { throw AtlasSavedError.invalidResponse }
                    request = .rawSearchWindow(generation: generation, needle: bytes, countAllMatches: page.counting.all,
                        matches: page.counting.maximum, skipMatches: offset, scope: page.scope.scope)
                } else if page.scope.scope == .archive {
                    request = .searchWindow(generation: generation, needle: page.needle, caseSensitive: page.caseSensitive,
                        countAllMatches: page.counting.all, matches: page.counting.maximum, skipMatches: offset)
                } else {
                    request = .scopedSearchWindow(generation: generation, needle: page.needle, caseSensitive: page.caseSensitive,
                        countAllMatches: page.counting.all, matches: page.counting.maximum, skipMatches: offset, scope: page.scope.scope)
                }
                let next = try AtlasSavedSearchPage.decode(await model.run(lease, request, flag: flag),
                    identity: page.identity, generation: generation, needle: page.needle, start: 0, limit: 64,
                    searching: true, countAllMatches: page.counting.all, caseSensitive: page.caseSensitive,
                    resultOffset: offset, scope: page.scope.scope, rawBytes: page.isRaw)
                guard next.scope == page.scope, next.counting.maximum == page.counting.maximum,
                      next.indexGeneration == info.index?.generation,
                      next.indexPin == info.index?.pin else {
                    throw AtlasSavedError.invalidResponse
                }
                guard model.session === lease, !model.closed else { throw AtlasSavedError.canceled }
                model.queryGeneration = generation; model.searchPage = next
                model.notice = next.complete ? "Loaded the saved result window with complete captured-source coverage."
                    : "Loaded a result window with partial coverage. Inspect unavailable sources and search limits."
            } catch {
                let failure = Self.message(error)
                let recovered = await model.reconcileSearch(lease)
                model.notice = recovered ? "\(failure) Reloaded the accepted result window without repeating its scan."
                    : "\(failure) The accepted result window is unconfirmed. Reload before opening matches."
            }
        }
    }

    func loadSearchResults(start: UInt64, from page: AtlasSavedSearchPage? = nil) {
        guard searchIsCurrent, let info, let accepted = searchPage, let generation = queryGeneration,
              start <= accepted.retained else { return }
        if let page {
            guard page.hasSameSummary(as: accepted) else { return }
        }
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let next = try AtlasSavedSearchPage.decode(await model.run(lease,
                .results(generation: generation, start: start, limit: 64), flag: flag),
                identity: info.identity, generation: generation, needle: accepted.needle, start: start, limit: 64,
                countAllMatches: accepted.counting.all, caseSensitive: accepted.caseSensitive,
                scope: accepted.scope.scope, rawBytes: accepted.isRaw)
            guard next.hasSameSummary(as: accepted) else {
                throw AtlasSavedError.invalidResponse
            }
            guard model.session === lease, !model.closed, model.queryGeneration == generation else { throw AtlasSavedError.canceled }
            model.searchPage = next
            model.notice = "Showing \(next.hits.count) of \(next.retained) retained matches. Result pages read metadata only."
        }
    }
    func reloadSearchResults() {
        if searchMode == .regex {
            // These verified results are already retained in this window.
            // Only an explicit Search or window action rereads saved members.
            return
        }
        if searchMode == .expression { reloadExpressionResults(); return }
        if searchMode.structure != nil { reloadStructureResults(); return }
        perform { model, _ in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let recovered = await model.reconcileSearch(lease)
            model.notice = recovered ? "Reloaded the accepted search without rescanning source."
                : "The accepted search is unavailable. Saved members and documentation links remain available independently."
        }
    }
    private func reconcileSearch(_ lease: AtlasSavedSession) async -> Bool {
        guard !closed, session === lease, let previous = info else { return false }
        let flag = AtlasSearchCancellation()
        do {
            let current = try AtlasSavedInfo.decode(await run(lease, .info, flag: flag),
                handle: lease.handle, expectedPath: previous.path.bytes, identity: previous.identity)
            guard !closed, session === lease else { return false }
            try acceptInfo(current, lease: lease); queryGeneration = current.queryGeneration
            guard let generation = current.queryGeneration else { searchPage = nil; return true }
            lastQueryAttempt = max(lastQueryAttempt, generation)
            if searchPage?.generation == generation && searchPage?.identity == current.identity { return true }
            let accepted = try AtlasSavedSearchPage.decode(await run(lease,
                .results(generation: generation, start: 0, limit: 64), flag: flag),
                identity: current.identity, generation: generation, needle: nil, start: 0, limit: 64)
            guard !closed, session === lease else { return false }
            searchPage = accepted; return true
        } catch {
            queryGeneration = nil; searchPage = nil
            return false
        }
    }

    /// An older service may start with direct-only expression receipts. Once
    /// this archive handle supplies modern index evidence, new generations and
    /// recovery may not erase it; clearing results does not erase that fact.
    private func acceptExpressionIndexReceipt(_ receipt: AtlasSavedExpressionIndexReceipt) throws {
        guard !requiresExpressionIndexReceipt || receipt.hasReceipt else { throw AtlasSavedError.invalidResponse }
        requiresExpressionIndexReceipt = requiresExpressionIndexReceipt || receipt.hasReceipt
    }

    func loadRegexWindow(offset: UInt64, from page: AtlasSavedRegexPage) {
        guard canContinueRegexSearch, let accepted = regexPage, accepted.request == page.request,
              page.identity == info?.identity, offset != accepted.request.offset,
              offset == accepted.nextOffset || offset == 0 ||
                (accepted.request.offset >= accepted.request.matches && offset == accepted.request.offset - accepted.request.matches) else { return }
        searchRegex(offset: offset, previous: accepted)
    }

    private func searchRegex(offset: UInt64, previous: AtlasSavedRegexPage? = nil) {
        guard canSearch, let info, let lease = session, let scan = transport.regexSearch,
              validSearchInput, lastRegexAttempt < UInt64.max else { return }
        lastRegexAttempt += 1
        let request = AtlasSavedRegexRequest(generation: lastRegexAttempt, pattern: searchInput,
            caseSensitive: true, matches: AtlasSavedRegexRequest.hitLimit, scanBytes: AtlasSavedRegexRequest.scanLimit,
            transitions: AtlasSavedRegexRequest.transitionLimit, offset: offset, scope: structureScope)
        perform { model, flag in
            model.notice = "Searching the verified archive for regex matches…"
            let page = try await model.io.perform(cancellation: flag, keepingAlive: [lease]) {
                let reply = scan(lease.handle, request)
                guard !flag.isCanceled else { throw AtlasSavedError.canceled }
                return try AtlasSavedRegexPage.decode(reply, identity: info.identity, request: request)
            }
            try Task.checkCancellation()
            guard !flag.isCanceled, !model.closed, model.session === lease,
                  model.info?.identity == info.identity, model.searchMode == .regex,
                  model.structureScope == request.scope, model.searchInput.utf8.elementsEqual(request.pattern.utf8) else {
                throw AtlasSavedError.canceled
            }
            guard (!model.requiresRegexIndexReceipt || page.index.hasReceipt),
                  page.index.matchesSubmittedIndex(generation: info.index?.generation, pin: info.index?.pin) else {
                throw AtlasSavedError.invalidResponse
            }
            if let previous, !page.sameSearch(as: previous) { throw AtlasSavedError.invalidResponse }
            model.requiresRegexIndexReceipt = model.requiresRegexIndexReceipt || page.index.hasReceipt
            model.regexPage = page
            model.notice = page.complete ? "Finished counting regex matches in the selected saved scope."
                : "Regex coverage is partial. The reported count covers the searched source."
        }
    }

    private func searchExpression() {
        guard canSearch, let info else { return }
        if searchInput.isEmpty { clearExpression(); return }
        guard validSearchInput else {
            notice = "Enter 1–1024 UTF-8 bytes of expression syntax without NUL. The first positive term names matches."; return
        }
        let query = searchInput, counting = countAllMatches, caseSensitive = searchCaseSensitive, scope = structureScope
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let generation = try model.nextExpressionGeneration()
            model.notice = "Checking required and excluded terms across captured members…"
            do {
                let request: AtlasSavedRequest
                if scope != .archive {
                    request = .scopedExpressionWindow(generation: generation, query: query, caseSensitive: caseSensitive,
                        countAllMatches: counting, matches: 4096, scanBytes: AtlasSavedSearchWire.maximumSourceBytes,
                        skipMatches: 0, scope: scope)
                } else if caseSensitive {
                    request = counting
                        ? .countedExpressionSearch(generation: generation, query: query, matches: 4096,
                            scanBytes: AtlasSavedSearchWire.maximumSourceBytes)
                        : .expressionSearch(generation: generation, query: query, matches: 4096,
                            scanBytes: AtlasSavedSearchWire.maximumSourceBytes)
                } else {
                    request = .matchingExpressionSearch(generation: generation, query: query, caseSensitive: false,
                        countAllMatches: counting, matches: 4096, scanBytes: AtlasSavedSearchWire.maximumSourceBytes)
                }
                let page = try AtlasSavedExpressionPage.decode(await model.run(lease, request, flag: flag),
                    identity: info.identity, generation: generation, expression: query, start: 0, limit: 64,
                    countAllMatches: counting, caseSensitive: caseSensitive, scope: scope)
                guard page.counting.maximum == 4096, page.window.offset == 0,
                      page.index.matchesSubmittedIndex(generation: info.index?.generation, pin: info.index?.pin) else { throw AtlasSavedError.invalidResponse }
                guard model.session === lease, !model.closed else { throw AtlasSavedError.canceled }
                try model.acceptExpressionIndexReceipt(page.index)
                model.expressionGeneration = generation; model.expressionPage = page
                model.notice = page.complete ? "Expression search finished over the captured scope."
                    : "Expression coverage is partial. Inspect source availability, work budget and retained-match limits."
            } catch {
                let failure = Self.message(error)
                let recovered = await model.reconcileExpression(lease)
                model.notice = recovered
                    ? "\(failure) Reloaded the accepted expression without repeating its scan."
                    : "\(failure) The accepted expression could not be verified; reload results before opening matches."
            }
        }
    }
    private func clearExpression() {
        guard canOperate, let info else { return }
        searchInput = ""
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let generation = try model.nextExpressionGeneration()
            do {
                try AtlasSavedExpressionPage.decodeClear(await model.run(lease, .clearExpression(generation: generation), flag: flag),
                    identity: info.identity, generation: generation)
                guard model.session === lease, !model.closed else { throw AtlasSavedError.canceled }
                model.expressionPage = nil; model.expressionGeneration = nil
                model.notice = "Cleared expression results. Literal results, documentation links and captured readers remain available."
            } catch {
                let recovered = await model.reconcileExpression(lease)
                model.notice = recovered ? "Reloaded the accepted expression state after the clear request."
                    : "The expression clear outcome is unconfirmed. Reload results to inspect it."
            }
        }
    }
    func loadExpressionWindow(offset: UInt64, from page: AtlasSavedExpressionPage) {
        guard canSearch, expressionIsCurrent, let info, let accepted = expressionPage,
              page.hasSameSummary(as: accepted), page.start == accepted.start,
              page.counting.maximum > 0, offset != page.window.offset,
              offset == page.window.next || offset < page.window.offset else { return }
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let generation = try model.nextExpressionGeneration()
            model.notice = "Checking the saved expression window after \(offset) primary matches…"
            do {
                let request: AtlasSavedRequest = page.scope.scope == .archive
                    ? .expressionWindow(generation: generation, query: page.expression, caseSensitive: page.caseSensitive,
                        countAllMatches: page.counting.all, matches: page.counting.maximum,
                        scanBytes: page.scanLimit, skipMatches: offset)
                    : .scopedExpressionWindow(generation: generation, query: page.expression, caseSensitive: page.caseSensitive,
                        countAllMatches: page.counting.all, matches: page.counting.maximum,
                        scanBytes: page.scanLimit, skipMatches: offset, scope: page.scope.scope)
                let next = try AtlasSavedExpressionPage.decode(await model.run(lease, request, flag: flag),
                    identity: page.identity, generation: generation, expression: page.expression, start: 0, limit: 64,
                    countAllMatches: page.counting.all, caseSensitive: page.caseSensitive, resultOffset: offset, scope: page.scope.scope)
                guard next.scope == page.scope, next.counting.maximum == page.counting.maximum, next.scanLimit == page.scanLimit,
                      next.index.matchesSubmittedIndex(generation: info.index?.generation, pin: info.index?.pin),
                      next.primaryNeedle.utf8.elementsEqual(page.primaryNeedle.utf8) else {
                    throw AtlasSavedError.invalidResponse
                }
                guard model.session === lease, !model.closed else { throw AtlasSavedError.canceled }
                try model.acceptExpressionIndexReceipt(next.index)
                model.expressionGeneration = generation; model.expressionPage = next
                model.notice = next.complete ? "Loaded the expression window with complete captured-scope coverage."
                    : "Loaded an expression window with partial coverage. Skipped work uses the same scan budget."
            } catch {
                let failure = Self.message(error)
                let recovered = await model.reconcileExpression(lease)
                model.notice = recovered ? "\(failure) Reloaded the accepted expression window without repeating its scan."
                    : "\(failure) The expression window is unconfirmed. Reload before opening matches."
            }
        }
    }

    func loadExpressionResults(start: UInt64, from page: AtlasSavedExpressionPage) {
        guard expressionIsCurrent, let accepted = expressionPage, page.hasSameSummary(as: accepted),
              page.start == accepted.start, start <= accepted.retained else { return }
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let next = try AtlasSavedExpressionPage.decode(await model.run(lease,
                .expressionResults(generation: page.generation, start: start, limit: 64), flag: flag),
                identity: page.identity, generation: page.generation, expression: page.expression, start: start, limit: 64,
                countAllMatches: page.counting.all, caseSensitive: page.caseSensitive, scope: page.scope.scope)
            guard next.hasSameSummary(as: accepted) else { throw AtlasSavedError.invalidResponse }
            guard model.session === lease, !model.closed, model.expressionGeneration == page.generation,
                  next.primaryNeedle.utf8.elementsEqual(page.primaryNeedle.utf8) else { throw AtlasSavedError.canceled }
            model.expressionPage = next
            model.notice = "Showing \(next.hits.count) of \(next.retained) retained expression matches. Pagination reads metadata only."
        }
    }
    private func reloadExpressionResults() {
        perform { model, _ in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let recovered = await model.reconcileExpression(lease)
            model.notice = recovered ? "Reloaded the accepted expression without rescanning source."
                : "Expression state is unavailable. Literal results and documentation links remain independent."
        }
    }
    private func reconcileExpression(_ lease: AtlasSavedSession) async -> Bool {
        guard !closed, session === lease, let previous = info else { return false }
        let flag = AtlasSearchCancellation()
        do {
            let current = try AtlasSavedInfo.decode(await run(lease, .info, flag: flag), handle: lease.handle,
                expectedPath: previous.path.bytes, identity: previous.identity)
            guard !closed, session === lease, current.expressionStateKnown else { throw AtlasSavedError.invalidResponse }
            try acceptInfo(current, lease: lease); expressionGeneration = current.expressionGeneration
            lastExpressionAttempt = max(lastExpressionAttempt, current.lastExpressionAttempt)
            guard let generation = current.expressionGeneration else { expressionPage = nil; return true }
            if expressionPage?.generation == generation && expressionPage?.identity == current.identity { return true }
            let page = try AtlasSavedExpressionPage.decode(await run(lease,
                .expressionResults(generation: generation, start: 0, limit: 64), flag: flag),
                identity: current.identity, generation: generation, expression: nil, start: 0, limit: 64)
            guard !closed, session === lease else { throw AtlasSavedError.canceled }
            try acceptExpressionIndexReceipt(page.index)
            expressionPage = page; return true
        } catch {
            expressionGeneration = nil; expressionPage = nil; return false
        }
    }
    private func searchStructure() {
        guard canOperate, let info, searchMode.structure != nil else { return }
        if searchInput.isEmpty { clearStructure(); return }
        guard validSearchInput else {
            notice = "Enter 1–1024 UTF-8 bytes without NUL. Occurrences require one exact identifier token."; return
        }
        let needle = searchInput, mode = searchMode, nameMode = searchMode.effectiveNameMode(searchNameMode)
        let policy = structurePolicy
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let generation = try model.nextStructureGeneration()
            model.notice = "Extracting \(mode.label.lowercased()) from verified saved members…"
            do {
                let page = try AtlasSavedStructurePage.decode(await model.run(lease,
                    .structureSearch(generation: generation, mode: mode, nameMode: nameMode, query: needle,
                        matches: AtlasSavedSearchWire.maximumHits, sourceBytes: AtlasSavedSearchWire.maximumSourceBytes,
                        policy: policy), flag: flag),
                    identity: info.identity, generation: generation, mode: mode, nameMode: nameMode,
                    needle: needle, start: 0, limit: 64, policy: policy)
                guard page.window.offset == 0, page.maximum == AtlasSavedSearchWire.maximumHits,
                      page.sourceLimit == AtlasSavedSearchWire.maximumSourceBytes else { throw AtlasSavedError.invalidResponse }
                guard model.session === lease, !model.closed else { throw AtlasSavedError.canceled }
                model.structureGeneration = generation; model.structurePage = page
                model.notice = page.complete ? "Finished extraction in the selected saved scope. Results retain their stated evidence level."
                    : "Extraction coverage is partial. Inspect unsupported members, limits and omitted metadata."
            } catch {
                let failure = Self.message(error)
                let recovered = await model.reconcileStructure(lease)
                model.notice = recovered ? "\(failure) Reloaded accepted structural results without repeating extraction."
                    : "\(failure) Structural state could not be verified. Reload before opening results."
            }
        }
    }
    private func clearStructure() {
        guard canOperate, let info else { return }
        searchInput = ""
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let generation = try model.nextStructureGeneration()
            do {
                try AtlasSavedStructurePage.decodeClear(await model.run(lease, .clearStructure(generation: generation), flag: flag),
                    identity: info.identity, generation: generation)
                guard model.session === lease, !model.closed else { throw AtlasSavedError.canceled }
                model.structurePage = nil; model.structureGeneration = nil
                model.notice = "Cleared structural results. Text results, documentation links and independent readers remain available."
            } catch {
                let recovered = await model.reconcileStructure(lease)
                model.notice = recovered ? "Reloaded structural state after the clear request."
                    : "The structural clear outcome is unconfirmed. Reload results to inspect it."
            }
        }
    }
    func loadStructureWindow(offset: UInt64, from page: AtlasSavedStructurePage) {
        guard canOperate, structureIsCurrent, let accepted = structurePage,
              page.hasSameSummary(as: accepted), page.start == accepted.start,
              offset != page.window.offset, offset == page.window.next || offset < page.window.offset else { return }
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let generation = try model.nextStructureGeneration()
            model.notice = "Finding saved \(page.mode.label.lowercased()) after \(offset) qualified matches…"
            do {
                let next = try AtlasSavedStructurePage.decode(await model.run(lease,
                    .structureWindow(generation: generation, mode: page.mode, nameMode: page.nameMode,
                        query: page.needle, matches: page.maximum,
                        sourceBytes: page.sourceLimit, skipMatches: offset, policy: page.policy), flag: flag),
                    identity: page.identity, generation: generation, mode: page.mode, nameMode: page.nameMode,
                    needle: page.needle, start: 0, limit: 64, resultOffset: offset, policy: page.policy)
                guard next.sourceLimit == page.sourceLimit, next.maximum == page.maximum else {
                    throw AtlasSavedError.invalidResponse
                }
                guard model.session === lease, !model.closed else { throw AtlasSavedError.canceled }
                model.structureGeneration = generation; model.structurePage = next
                model.notice = next.complete ? "Loaded the structural window at its stated evidence level."
                    : "Loaded a structural window with partial coverage. Inspect extraction and metadata omissions."
            } catch {
                let failure = Self.message(error)
                let recovered = await model.reconcileStructure(lease)
                model.notice = recovered ? "\(failure) Reloaded the accepted structural window without repeating extraction."
                    : "\(failure) The structural window is unconfirmed. Reload before opening a result."
            }
        }
    }

    func loadStructureResults(start: UInt64, from page: AtlasSavedStructurePage) {
        guard structureIsCurrent, let accepted = structurePage, page.hasSameSummary(as: accepted),
              page.start == accepted.start, start <= accepted.retained else { return }
        perform { model, flag in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let next = try AtlasSavedStructurePage.decode(await model.run(lease,
                .structureResults(generation: page.generation, start: start, limit: 64), flag: flag),
                identity: page.identity, generation: page.generation, mode: page.mode, nameMode: page.nameMode,
                needle: page.needle, start: start, limit: 64, policy: page.policy)
            guard next.hasSameSummary(as: accepted) else {
                throw AtlasSavedError.invalidResponse
            }
            guard model.session === lease, !model.closed, model.structureGeneration == page.generation else {
                throw AtlasSavedError.canceled
            }
            model.structurePage = next
            model.notice = "Showing \(next.hits.count) of \(next.retained) structural results. Pagination reads metadata only."
        }
    }
    private func reloadStructureResults() {
        perform { model, _ in
            guard let lease = model.session else { throw AtlasSavedError.unavailable }
            let recovered = await model.reconcileStructure(lease)
            model.notice = recovered ? "Reloaded structural results without repeating extraction or reading live paths."
                : "Structural state is unavailable. Text results and documentation links remain independent."
        }
    }
    private func reconcileStructure(_ lease: AtlasSavedSession) async -> Bool {
        guard !closed, session === lease, let previous = info else { return false }
        let flag = AtlasSearchCancellation()
        do {
            let current = try AtlasSavedInfo.decode(await run(lease, .info, flag: flag), handle: lease.handle,
                expectedPath: previous.path.bytes, identity: previous.identity)
            guard !closed, session === lease, current.structureStateKnown else { throw AtlasSavedError.invalidResponse }
            try acceptInfo(current, lease: lease); structureGeneration = current.structureGeneration
            lastStructureAttempt = max(lastStructureAttempt, current.lastStructureAttempt)
            guard let generation = current.structureGeneration else { structurePage = nil; return true }
            if structurePage?.generation == generation && structurePage?.identity == current.identity { return true }
            let page = try AtlasSavedStructurePage.decode(await run(lease,
                .structureResults(generation: generation, start: 0, limit: 64), flag: flag),
                identity: current.identity, generation: generation, mode: nil, nameMode: nil, needle: nil, start: 0, limit: 64)
            guard !closed, session === lease else { throw AtlasSavedError.canceled }
            structurePage = page; return true
        } catch {
            structureGeneration = nil; structurePage = nil; return false
        }
    }
    func openStructureHit(_ item: AtlasSavedStructureHit, from page: AtlasSavedStructurePage,
        readerTransport: AtlasReaderTransport, search: AtlasReaderSearchTransport? = nil,
        outline: AtlasReaderOutlineTransport? = nil, document: AtlasReaderDocumentTransport? = nil) async throws -> AtlasSavedReaderCapture {
        guard structureIsCurrent, let accepted = structurePage, info?.identity == page.identity,
              structureGeneration == page.generation, accepted.hasSameSummary(as: page), accepted.start == page.start,
              page.hits.contains(where: { $0.matches(item) }), accepted.hits.contains(where: { $0.matches(item) }) else {
            throw AtlasSavedError.invalidInput
        }
        return try await openReader(saved: page.identity, ordinal: item.hit.member, expected: nil,
            origin: .structureHit(generation: page.generation, mode: page.mode, nameMode: page.nameMode,
                needle: page.needle, hit: item, policy: page.policy),
            readerTransport: readerTransport, search: search, outline: outline, document: document)
    }

    func openExpressionHit(_ hit: AtlasSavedHit, from page: AtlasSavedExpressionPage, readerTransport: AtlasReaderTransport,
        search: AtlasReaderSearchTransport? = nil, outline: AtlasReaderOutlineTransport? = nil,
        document: AtlasReaderDocumentTransport? = nil) async throws -> AtlasSavedReaderCapture {
        guard expressionIsCurrent, let accepted = expressionPage, info?.identity == page.identity,
              page.hasSameSummary(as: accepted),
              accepted.identity == page.identity, expressionGeneration == page.generation, accepted.generation == page.generation,
              accepted.start == page.start, accepted.expression.utf8.elementsEqual(page.expression.utf8),
              accepted.primaryNeedle.utf8.elementsEqual(page.primaryNeedle.utf8),
              page.hits.contains(where: { $0.matches(hit) }), accepted.hits.contains(where: { $0.matches(hit) }) else {
            throw AtlasSavedError.invalidInput
        }
        return try await openReader(saved: page.identity, ordinal: hit.member, expected: nil,
            origin: .expressionHit(generation: page.generation, expression: page.expression,
                primaryNeedle: page.primaryNeedle, hit: hit, caseSensitive: page.caseSensitive, scope: page.scope.scope, index: page.index),
            readerTransport: readerTransport, search: search, outline: outline, document: document)
    }

    func openRegexHit(_ hit: AtlasSavedRegexHit, from page: AtlasSavedRegexPage, readerTransport: AtlasReaderTransport,
        search: AtlasReaderSearchTransport? = nil, outline: AtlasReaderOutlineTransport? = nil,
        document: AtlasReaderDocumentTransport? = nil) async throws -> AtlasSavedReaderCapture {
        guard regexIsCurrent, let accepted = regexPage, accepted.identity == page.identity,
              accepted.request == page.request, accepted.hits.contains(where: { $0.matches(hit) }) else {
            throw AtlasSavedError.invalidInput
        }
        let capture = try await openReader(saved: accepted.identity, ordinal: hit.member, expected: nil,
            origin: .regexHit(request: accepted.request, hit: hit),
            readerTransport: readerTransport, search: search, outline: outline, document: document)
        guard !Task.isCancelled, regexIsCurrent, regexPage?.request == accepted.request else {
            capture.reader.close()
            throw AtlasSavedError.canceled
        }
        return capture
    }

    func openHit(_ hit: AtlasSavedHit, from page: AtlasSavedSearchPage, readerTransport: AtlasReaderTransport,
        search: AtlasReaderSearchTransport? = nil, outline: AtlasReaderOutlineTransport? = nil,
        document: AtlasReaderDocumentTransport? = nil) async throws -> AtlasSavedReaderCapture {
        guard searchIsCurrent, let accepted = searchPage, info?.identity == page.identity,
              page.hasSameSummary(as: accepted),
              accepted.identity == page.identity, queryGeneration == page.generation, accepted.generation == page.generation,
              accepted.start == page.start, accepted.needle.utf8.elementsEqual(page.needle.utf8),
              page.hits.contains(where: { $0.matches(hit) }),
              accepted.hits.contains(where: { $0.matches(hit) }) else { throw AtlasSavedError.invalidInput }
        return try await openReader(saved: page.identity, ordinal: hit.member, expected: nil,
            origin: page.isRaw
                ? .rawHit(generation: page.generation, needleHex: page.needle, hit: hit, scope: page.scope.scope,
                    indexGeneration: page.indexGeneration, indexPin: page.indexPin)
                : .hit(generation: page.generation, needle: page.needle, hit: hit, caseSensitive: page.caseSensitive, scope: page.scope.scope),
            readerTransport: readerTransport, search: search, outline: outline, document: document)
    }

    func openMember(_ member: AtlasSavedMember, from identity: AtlasSavedIdentity, readerTransport: AtlasReaderTransport,
        search: AtlasReaderSearchTransport? = nil, outline: AtlasReaderOutlineTransport? = nil,
        document: AtlasReaderDocumentTransport? = nil) async throws -> AtlasSavedReaderCapture {
        guard info?.identity == identity,
              selectedMember?.matches(member) == true || members?.items.contains(where: { $0.matches(member) }) == true,
              member.captured else { throw AtlasSavedError.invalidInput }
        return try await openReader(saved: identity, ordinal: member.id, expected: member, origin: .member,
            readerTransport: readerTransport, search: search, outline: outline, document: document)
    }
    /// An opened archive supplies this capability, never a saved path label.
    /// Closing/replacing it disables onward navigation without closing readers.
    func canFollowDocumentLinks(from source: AtlasSavedReaderCapture) -> Bool {
        canOperate && ownsDocumentSource(source)
    }
    /// Selection/caret queries retain the reader's captured identity. They can
    /// only search the archive which supplied that reader, with its current
    /// explicit scope and counting policy; no working-tree path is reopened.
    func canSearchFromReader(_ source: AtlasSavedReaderCapture) -> Bool {
        canOperate && ownsDocumentSource(source)
    }

    @discardableResult
    func searchFromReader(_ query: AtlasReaderSelectionQuery, source: AtlasSavedReaderCapture) -> Bool {
        guard canSearchFromReader(source),
              source.reader.page?.identity.matches(query.identity) == true,
              query.originalStart < query.originalEnd,
              query.originalEnd <= source.member.observedBytes,
              AtlasSavedSearchWire.validNeedle(query.text) else { return false }
        let mode: AtlasSavedSearchMode
        switch query.mode {
        case .text:
            guard indexStateKnown else { return false }
            mode = .literal
        case .symbols: mode = .symbols
        case .occurrences: mode = .occurrences
        default: return false
        }
        searchInput = query.text
        searchMode = mode
        searchNameMode = .exact
        searchCaseSensitive = true
        search()
        return busy
    }

    private func ownsDocumentSource(_ source: AtlasSavedReaderCapture) -> Bool {
        guard !closed, source.supplementalTrailSource == nil, let archive = source.archiveIdentity, let info, let session,
              info.identity == archive, session.handle == archive.owner, source.owner == archive.owner,
              let domain = readerDomain, source.reader.retainedRegistryDomain == domain,
              source.member.captured, let digest = source.member.digest,
              source.reader.retainedCaptureSHA256 == digest,
              let identity = source.reader.page?.identity,
              identity.pathBytes == source.member.path.bytes,
              identity.capturedBytes == source.member.observedBytes else { return false }
        return true
    }
    private func ownsDocumentLink(_ target: AtlasReaderDocumentLinkTarget, from source: AtlasSavedReaderCapture) -> Bool {
        ownsDocumentSource(source) && target.link.kind == .local
            && source.reader.page?.identity.matches(target.inventory.identity) == true
            && source.reader.documentPreview.allows(target)
            && target.link.evidence.start == 0 && target.link.evidence.end == source.member.observedBytes
    }

    /// Follow a verified preview occurrence through the existing saved-manifest
    /// relationship resolver. No member label is opened as a working-tree path.
    /// The bounded relationship inventory is prepared once on this deliberate
    /// action, if needed; later actions page retained metadata without parsing.
    func openDocumentLink(_ target: AtlasReaderDocumentLinkTarget, from source: AtlasSavedReaderCapture,
        readerTransport: AtlasReaderTransport, search: AtlasReaderSearchTransport? = nil,
        outline: AtlasReaderOutlineTransport? = nil, document: AtlasReaderDocumentTransport? = nil) async throws -> AtlasSavedReaderCapture {
        guard canFollowDocumentLinks(from: source), ownsDocumentLink(target, from: source),
              let archive = source.archiveIdentity,
              readerTransport.comparison?.domain == readerDomain else { throw AtlasSavedError.staleDocumentLink }
        try Task.checkCancellation()
        do {
            let (generation, link) = try await resolveDocumentLink(target, from: source)
            try Task.checkCancellation()
            guard canFollowDocumentLinks(from: source), ownsDocumentLink(target, from: source),
                  relationshipGeneration == generation, let targetMember = link.targetMember else {
                throw AtlasSavedError.staleDocumentLink
            }
            let opened = try await openReader(saved: archive, ordinal: targetMember, expected: nil,
                origin: .relationship(generation: generation, link: link, side: .target),
                readerTransport: readerTransport, search: search, outline: outline, document: document)
            guard !Task.isCancelled, ownsDocumentLink(target, from: source),
                  relationshipGeneration == generation else {
                opened.reader.close()
                throw AtlasSavedError.staleDocumentLink
            }
            notice = "Opened the linked captured member. Back returns to the original saved reader; no current-project file was read."
            return opened
        } catch {
            notice = Self.message(error)
            throw error
        }
    }

    private func resolveDocumentLink(_ target: AtlasReaderDocumentLinkTarget, from source: AtlasSavedReaderCapture)
        async throws -> (UInt64, AtlasSavedLink) {
        guard canOperate, ownsDocumentLink(target, from: source), let lease = session,
              let archive = source.archiveIdentity else { throw AtlasSavedError.staleDocumentLink }
        let flag = AtlasSearchCancellation()
        cancellation = flag; busy = true
        defer { finish() }
        return try await withTaskCancellationHandler(operation: {
            if relationshipGeneration == nil {
                let generation = try nextRelationshipGeneration()
                notice = "Preparing bounded documentation links from the saved archive…"
                do {
                    let page = try AtlasSavedRelationships.decode(await run(lease,
                        .prepareRelationships(generation: generation, links: 4096, bytes: AtlasSavedWire.relationshipBytes), flag: flag),
                        identity: archive, generation: generation, direction: .all, member: nil, start: 0, limit: 64, preparing: true)
                    guard session === lease, !flag.isCanceled, ownsDocumentLink(target, from: source) else {
                        throw AtlasSavedError.staleDocumentLink
                    }
                    relationshipGeneration = generation; relationships = page; direction = .all
                } catch {
                    // A missing/canceled reply may follow publication. Recover
                    // metadata once; never replay the build or a source open.
                    _ = await reconcileRelationships(lease)
                    throw error
                }
            }
            guard let generation = relationshipGeneration else { throw AtlasSavedError.unavailable }
            var first: UInt64 = 0
            var previous: AtlasSavedRelationships?
            var lastOccurrence: UInt64 = 0
            while true {
                try Task.checkCancellation()
                guard session === lease, !flag.isCanceled, ownsDocumentLink(target, from: source),
                      relationshipGeneration == generation else { throw AtlasSavedError.staleDocumentLink }
                let page = try AtlasSavedRelationships.decode(await run(lease,
                    .relationships(generation: generation, direction: .outgoing, member: source.member.id, start: first, limit: 64),
                    flag: flag), identity: archive, generation: generation, direction: .outgoing,
                    member: source.member.id, start: first, limit: 64)
                guard session === lease, !flag.isCanceled, ownsDocumentLink(target, from: source),
                      relationshipGeneration == generation,
                      previous.map({ page.matchesInventory($0) }) != false else { throw AtlasSavedError.staleDocumentLink }
                for link in page.links {
                    guard link.sourceOccurrence > lastOccurrence, link.sourceMember == source.member.id,
                          link.sourceDigest == source.member.digest, link.sourcePath.bytes == source.member.path.bytes,
                          link.evidenceEnd == source.member.observedBytes else { throw AtlasSavedError.invalidResponse }
                    lastOccurrence = link.sourceOccurrence
                    if link.sourceOccurrence == target.link.id {
                        guard link.matchesDocumentOccurrence(target, source: source.member) else {
                            throw AtlasSavedError.invalidResponse
                        }
                        guard link.canOpenTarget, link.targetMember != nil else { throw AtlasSavedError.unavailableDocumentTarget }
                        return (generation, link)
                    }
                }
                guard let next = page.next else { throw AtlasSavedError.unindexedDocumentLink }
                // Wire decoding already proves monotonic, <=4096 pagination.
                first = next; previous = page
            }
        }, onCancel: { flag.cancel(); lease.cancel() })
    }

    func openLink(_ link: AtlasSavedLink, from page: AtlasSavedRelationships, side: AtlasSavedLinkSide, readerTransport: AtlasReaderTransport,
        search: AtlasReaderSearchTransport? = nil, outline: AtlasReaderOutlineTransport? = nil,
        document: AtlasReaderDocumentTransport? = nil) async throws -> AtlasSavedReaderCapture {
        guard relationshipsAreCurrent, let relationships, relationships.id == page.id,
              info?.identity == page.identity, relationships.identity == page.identity,
              relationshipGeneration == page.generation, relationships.generation == page.generation,
              relationships.start == page.start, relationships.direction == page.direction, relationships.member == page.member,
              page.links.contains(where: { $0.matches(link) }),
              relationships.links.contains(where: { $0.matches(link) }) else { throw AtlasSavedError.invalidInput }
        let member: UInt64
        if side == .evidence { member = link.sourceMember }
        else {
            guard link.canOpenTarget, let target = link.targetMember else { throw AtlasSavedError.invalidInput }
            member = target
        }
        return try await openReader(saved: page.identity, ordinal: member, expected: nil,
            origin: .relationship(generation: page.generation, link: link, side: side),
            readerTransport: readerTransport, search: search, outline: outline, document: document)
    }
    private func openReader(saved: AtlasSavedIdentity, ordinal: UInt64, expected: AtlasSavedMember?, origin: AtlasSavedReaderOrigin,
        readerTransport: AtlasReaderTransport, search: AtlasReaderSearchTransport?,
        outline: AtlasReaderOutlineTransport?, document: AtlasReaderDocumentTransport?) async throws -> AtlasSavedReaderCapture {
        guard canOperate, let lease = session, let info, info.identity == saved, let domain = readerDomain,
              readerTransport.comparison?.domain == domain else { throw AtlasSavedError.unavailable }
        try Task.checkCancellation()
        let imageDocument = try lease.documentTransport(document, archive: info.identity, sourceMember: ordinal)
        let trailTransport = trails
        let flag = AtlasSearchCancellation()
        cancellation = flag; busy = true
        let reader = AtlasPagedReaderModel(transport: readerTransport, search: search, outline: outline, document: imageDocument)
        defer { finish() }
        do {
            return try await withTaskCancellationHandler(operation: {
                // Metadata is obtained before empty-reader admission, and it
                // cannot read a source payload. Payload I/O starts only inside
                // the admitted native reader handoff.
                let page = try AtlasSavedMembers.decode(await run(lease, .members(start: ordinal, limit: 1), flag: flag),
                    identity: info.identity, start: ordinal, limit: 1)
                guard let member = page.items.first, member.captured,
                      expected == nil || expected!.matches(member), !flag.isCanceled else { throw AtlasSavedError.invalidResponse }
                if case .relationship(_, let link, let side) = origin {
                    if side == .evidence {
                        guard member.id == link.sourceMember, member.path.bytes == link.sourcePath.bytes,
                              member.digest == link.sourceDigest, member.observedBytes == link.evidenceEnd else {
                            throw AtlasSavedError.invalidResponse
                        }
                    } else {
                        guard member.id == link.targetMember, member.path.bytes == link.targetPath?.bytes else {
                            throw AtlasSavedError.invalidResponse
                        }
                    }
                }
                if case .importLink(_, let link, let side) = origin {
                    guard link.matches(member, side: side) else { throw AtlasSavedError.invalidResponse }
                }
                if case .trail(_, _, let entry) = origin {
                    try entry.validate(in: info.identity)
                    guard entry.matches(member) else { throw AtlasSavedError.invalidResponse }
                }
                let contextStart: UInt64
                if case .regexHit(_, let hit) = origin {
                    guard member.id == hit.member, member.file == hit.file, member.file == hit.revision,
                          member.path.bytes == hit.path.bytes, member.observedBytes == hit.byteLength,
                          member.digest == hit.digest, hit.start < hit.end, hit.end <= hit.byteLength else {
                        throw AtlasSavedError.invalidResponse
                    }
                    contextStart = hit.start
                } else if let hit = origin.searchHit {
                    guard member.id == hit.member, member.file == hit.file, member.file == hit.revision,
                          member.path.bytes == hit.path.bytes, member.digest == hit.digest,
                          hit.start < hit.end, hit.end <= member.observedBytes else { throw AtlasSavedError.invalidResponse }
                    contextStart = hit.start > 132 ? hit.start - 132 : 0
                } else if case .relationship(_, let link, .target) = origin, let range = link.targetRange {
                    guard range.end <= member.observedBytes else { throw AtlasSavedError.invalidResponse }
                    contextStart = range.contextStart
                } else if case .importLink(_, let link, .evidence) = origin {
                    contextStart = link.evidence.contextStart
                } else if case .trail(_, _, let entry) = origin {
                    contextStart = entry.range.contextStart
                } else { contextStart = 0 }
                let receipt = AtlasSavedReaderReceiptBox()
                try await reader.openRetained(pathBytes: member.path.bytes, offset: contextStart, registryDomain: domain) { destination in
                    guard !flag.isCanceled else { throw AtlasSavedError.canceled }
                    let response: String?
                    if case .trail(let generation, _, let entry) = origin {
                        guard let trailTransport else { throw AtlasSavedError.unavailable }
                        response = trailTransport.run(lease.handle,
                            .openReader(reader: destination, generation: generation, item: entry.id))
                    } else {
                        let request: AtlasSavedRequest
                        switch origin {
                        case .trail: throw AtlasSavedError.invalidResponse
                        case .member, .regexHit: request = .openMember(reader: destination, member: member.id)
                        case .pathHit(let generation, let hit):
                            request = .openPathHit(reader: destination, generation: generation, hit: hit.id)
                        case .relationship(let generation, let link, let side):
                            request = .openRelationship(reader: destination, generation: generation, link: link.id, side: side)
                        case .importLink(let generation, let link, let side):
                            request = .openImport(reader: destination, generation: generation, importID: link.id, side: side)
                        case .hit(let generation, _, let hit, _, _), .rawHit(let generation, _, let hit, _, _, _):
                            request = .openHit(reader: destination, generation: generation, hit: hit.id)
                        case .expressionHit(let generation, _, _, let hit, _, _, _):
                            request = .openExpressionHit(reader: destination, generation: generation, hit: hit.id)
                        case .structureHit(let generation, _, _, _, let item, _):
                            request = .openStructureHit(reader: destination, generation: generation, hit: item.id)
                        }
                        response = lease.transport.run(lease.handle, request)
                    }
                    return try withExtendedLifetime(lease) {
                        let accepted = try AtlasSavedReaderReceipt.decode(response,
                            saved: info.identity, member: member, origin: origin, destination: destination)
                        try receipt.set(accepted)
                        return accepted.readerJSON
                    }
                }
                try Task.checkCancellation()
                guard !closed, !flag.isCanceled, session === lease, self.info?.identity == info.identity else {
                    throw AtlasSavedError.canceled
                }
                let accepted = try receipt.accepted()
                if case .regexHit(_, let hit) = origin {
                    // The member handoff verifies its header and initial window. The
                    // independent reader pages directly to the match in that same capture.
                    try accepted.validateRegexPage(reader.page, hit: hit)
                    guard reader.retainedCaptureSHA256 == hit.digest,
                          reader.selectOriginalBytes(start: hit.start, end: hit.end) else {
                        throw AtlasSavedError.invalidResponse
                    }
                } else { try accepted.validateInitialPage(reader.page) }
                notice = "Opened the exact verified saved member. The independent reader remains usable after this archive is closed."
                return AtlasSavedReaderCapture(reader: reader, owner: info.identity.owner, member: member, origin: origin,
                    match: accepted.match, archiveIdentity: info.identity)
            }, onCancel: { flag.cancel(); lease.cancel() })
        } catch {
            // A lost/canceled receipt may have initialized the destination. It
            // is always retired; this operation never creates a second reader.
            reader.close()
            notice = Self.message(error)
            throw error
        }
    }

    func cancel() {
        importPathPending = false
        documentationPathPending = false
        guard busy else { return }
        cancellation?.cancel(); session?.cancel(); pending?.cancel()
        if catalogWriteInProgress {
            catalogWriteCancellationRequested = true
            catalogWriteNotice = "Cancellation requested. Waiting for the catalog writer to drain and report its destination effect."
            notice = catalogWriteNotice
        } else if indexBuildInProgress {
            indexBuildCancellationRequested = true
            indexBuildNotice = "Cancellation requested. Waiting for the writer to drain and report whether the destination was created."
            notice = indexBuildNotice
        } else if trailWriteInProgress {
            trailWriteCancellationRequested = true
            trailWriteNotice = "Cancellation requested. Waiting for the writer to drain and report whether the new trail was created."
            notice = trailWriteNotice
        } else if trailContextPreparing {
            trailContextNotice = "Cancellation requested. Waiting for contextual extraction to drain and reconciling its accepted plan."
            notice = trailContextNotice
        } else if trailExportInProgress {
            trailExportNotice = "Cancellation requested. Waiting for the source-pack writer to drain and report its actual destination effect."
            notice = trailExportNotice
        } else { notice = "Cancel requested. Waiting for entered saved-archive work to drain." }
    }
    func closeArchive() {
        guard canOperate else { return }
        session?.revokeDocumentImages(); session = nil; clearMetadata()
        notice = "Closed the archive. Independent readers and already loaded images keep their captured bytes; new saved-image loads require the opened archive."
    }
    func close() {
        guard !closed else { return }
        session?.revokeDocumentImages(); pending?.revokeDocumentImages()
        closed = true; cancel(); task?.cancel(); clearMetadata()
        if !busy { session = nil; pending = nil }
    }
    private func clearMetadata() {
        info = nil; members = nil; selectedMember = nil; relationships = nil; relationshipGeneration = nil
        direction = .all; lastRelationshipAttempt = 0; memberOffsetInput = "0"
        imports = nil; importGeneration = nil; importDirection = .all; lastImportAttempt = 0
        pathPage = nil; pathGeneration = nil; pathInput = ""; lastPathAttempt = 0
        trailPage = nil; trailGeneration = nil; selectedTrailItem = nil; lastTrailAttempt = 0; trailStateKnown = true
        trailContextRequest = nil; trailContextPlan = nil; trailContextRowsAuthorized = false
        trailContextPreparing = false; lastTrailContextAttempt = 0
        trailContextNotice = "Review nearby declarations and Markdown headings beside your exact selection."
        clearTrailWrite()
        clearTrailExport()
        searchPage = nil; queryGeneration = nil; lastQueryAttempt = 0; searchInput = ""
        regexPage = nil; lastRegexAttempt = 0; requiresRegexIndexReceipt = false
        expressionPage = nil; expressionGeneration = nil; lastExpressionAttempt = 0; requiresExpressionIndexReceipt = false
        structurePage = nil; structureGeneration = nil; lastStructureAttempt = 0
        indexPath = nil; indexStateKnown = true; lastIndexAttempt = 0; indexPinInput = ""
        clearIndexBuild()
        clearCatalogWrite()
    }
    private func clearCatalogWrite() {
        catalogWriteRequest = nil; catalogWriteReceipt = nil; catalogWriteOutcomeKnown = true
        catalogWriteInProgress = false; catalogWriteCancellationRequested = false; lastCatalogWriteAttempt = 0
        catalogWriteNotice = "Save an opening catalog after a full archive validation."
    }
    private func clearIndexBuild() {
        indexBuildRequest = nil; indexBuildReceipt = nil; indexBuildAccess = nil
        indexBuildOutcomeKnown = true; indexBuildInProgress = false; indexBuildCancellationRequested = false
        lastIndexBuildAttempt = 0
        indexBuildNotice = "Build an index from this opened archive and save it to a new file."
    }
    private func clearTrailWrite() {
        trailWriteRequest = nil; trailWriteReceipt = nil; trailEditRequest = nil; trailEditReceipt = nil
        trailContextWriteRequest = nil; trailContextWriteReceipt = nil
        trailWriteOutcomeKnown = true
        trailWriteInProgress = false; trailWriteCancellationRequested = false; lastTrailWriteAttempt = 0
        trailWriteNotice = "Save a new reading trail from an exact saved source range."
    }
    private func clearTrailExport() {
        trailExportRequest = nil; trailExportReceipt = nil; trailExportOutcomeKnown = true
        trailExportInProgress = false; lastTrailExportAttempt = 0
        trailExportNotice = "Export the attached trail’s notes and exact saved-source selections."
    }
    private func run(_ lease: AtlasSavedSession, _ request: AtlasSavedRequest,
        flag: AtlasSearchCancellation) async throws -> String? {
        try await io.perform(cancellation: flag, keepingAlive: [lease]) { lease.transport.run(lease.handle, request) }
    }
    private func runDocumentGraph(_ lease: AtlasSavedSession, _ request: AtlasSavedDocumentGraphRequest,
        flag: AtlasSearchCancellation) async throws -> String? {
        guard let graph = lease.transport.documentationGraph else { throw AtlasSavedError.unavailable }
        return try await io.perform(cancellation: flag, keepingAlive: [lease]) { graph(lease.handle, request) }
    }
    private func runTrail(_ lease: AtlasSavedSession, _ request: AtlasSavedTrailRequest,
        flag: AtlasSearchCancellation, access: AnyObject? = nil) async throws -> String? {
        guard let trails else { throw AtlasSavedError.unavailable }
        let retained: [AnyObject] = [lease] + (access.map { [$0] } ?? [])
        return try await io.perform(cancellation: flag, keepingAlive: retained) { trails.run(lease.handle, request) }
    }
    private func perform(_ work: @escaping @MainActor (AtlasSavedRepositoryModel, AtlasSearchCancellation) async throws -> Void) {
        guard canOperate else { return }
        let flag = AtlasSearchCancellation()
        cancellation = flag; busy = true
        task = Task {
            do { try await work(self, flag) }
            catch { notice = Self.message(error) }
            finish()
        }
    }
    private func finish() {
        busy = false; cancellation = nil; task = nil; pending = nil
        if closed { session = nil }
    }
    private func nextRelationshipGeneration() throws -> UInt64 {
        let previous = max(lastRelationshipAttempt, relationshipGeneration ?? 0)
        guard previous < UInt64.max else { throw AtlasSavedError.unavailable }
        lastRelationshipAttempt = previous + 1; return lastRelationshipAttempt
    }
    private func nextQueryGeneration() throws -> UInt64 {
        let previous = max(lastQueryAttempt, queryGeneration ?? 0)
        guard previous < UInt64.max else { throw AtlasSavedError.unavailable }
        lastQueryAttempt = previous + 1; return lastQueryAttempt
    }
    private func nextImportGeneration() throws -> UInt64 {
        let previous = max(lastImportAttempt, max(importGeneration ?? 0, info?.lastImportAttempt ?? 0))
        guard previous < UInt64.max else { throw AtlasSavedError.unavailable }
        lastImportAttempt = previous + 1; return lastImportAttempt
    }
    private func nextPathGeneration() throws -> UInt64 {
        let previous = max(lastPathAttempt, max(pathGeneration ?? 0, info?.lastPathAttempt ?? 0))
        guard previous < UInt64.max else { throw AtlasSavedError.unavailable }
        lastPathAttempt = previous + 1; return lastPathAttempt
    }
    private func nextTrailGeneration() throws -> UInt64 {
        let previous = max(lastTrailAttempt, max(trailGeneration ?? 0, info?.lastTrailAttempt ?? 0))
        guard previous < UInt64.max else { throw AtlasSavedError.unavailable }
        lastTrailAttempt = previous + 1; return lastTrailAttempt
    }
    private func nextTrailWriteOperation() throws -> UInt64 {
        let previous = max(lastTrailWriteAttempt, info?.lastTrailWriteAttempt ?? 0)
        guard previous < UInt64.max else { throw AtlasSavedError.unavailable }
        lastTrailWriteAttempt = previous + 1; return lastTrailWriteAttempt
    }
    private func nextExpressionGeneration() throws -> UInt64 {
        let previous = max(lastExpressionAttempt, max(expressionGeneration ?? 0, info?.lastExpressionAttempt ?? 0))
        guard previous < UInt64.max else { throw AtlasSavedError.unavailable }
        lastExpressionAttempt = previous + 1; return lastExpressionAttempt
    }
    private func nextStructureGeneration() throws -> UInt64 {
        let previous = max(lastStructureAttempt, max(structureGeneration ?? 0, info?.lastStructureAttempt ?? 0))
        guard previous < UInt64.max else { throw AtlasSavedError.unavailable }
        lastStructureAttempt = previous + 1; return lastStructureAttempt
    }
    private func nextIndexGeneration() throws -> UInt64 {
        let previous = max(lastIndexAttempt, info?.lastIndexAttempt ?? 0)
        guard previous < UInt64.max else { throw AtlasSavedError.unavailable }
        lastIndexAttempt = previous + 1; return lastIndexAttempt
    }
    private func nextIndexBuildOperation() throws -> UInt64 {
        let previous = max(lastIndexBuildAttempt, info?.lastIndexBuildAttempt ?? 0)
        guard previous < UInt64.max else { throw AtlasSavedError.unavailable }
        lastIndexBuildAttempt = previous + 1; return lastIndexBuildAttempt
    }
    private func nextCatalogWriteOperation() throws -> UInt64 {
        let previous = max(lastCatalogWriteAttempt, info?.lastCatalogWriteAttempt ?? 0)
        guard previous < UInt64.max else { throw AtlasSavedError.unavailable }
        lastCatalogWriteAttempt = previous + 1; return lastCatalogWriteAttempt
    }
    private static func message(_ error: Error) -> String {
        if let error = error as? AtlasSavedError { return error.message }
        if let error = error as? AtlasReaderError { return error.message }
        if error is CancellationError { return AtlasSavedError.canceled.message }
        if let error = error as? AtlasProjectIOError, case .canceled = error { return AtlasSavedError.canceled.message }
        return AtlasSavedError.invalidResponse.message
    }
}
