import Foundation

enum AtlasProjectLinksError: Error, Sendable {
    case unavailable, invalidInput, invalidResponse, outsideDiscoveryScope, canceled, engine(String)
    case staleDocumentLink, unindexedDocumentLink, unavailableDocumentTarget
    case staleImportSelection, missingImportSelection, ambiguousImportSelection, unavailableImportTarget
    var message: String {
        switch self {
        case .unavailable: return "Project relationships are unavailable. Capture the project again."
        case .invalidInput: return "Choose a current relationship or an exact relative project path."
        case .invalidResponse: return "The relationship response could not be verified. It is not an empty result."
        case .outsideDiscoveryScope: return "That path is outside this relationship capture. Choose its folder or exact file in Capture scope, then capture again. The accepted view remains available."
        case .canceled: return "Relationship work was canceled."
        case .staleImportSelection:
            return "Select an import in a reader from the current project capture and build the Imports inventory."
        case .missingImportSelection:
            return "The selection does not identify an import specifier in the retained evidence. Select a module name or path."
        case .ambiguousImportSelection:
            return "The selection touches multiple import candidates. Select one module name or path."
        case .unavailableImportTarget:
            return "This import has no captured target candidate. Its source is still available."
        case .staleDocumentLink:
            return "This document link no longer belongs to the current project capture. The retained reader and its history remain available."
        case .unindexedDocumentLink:
            return "This occurrence is outside the retained documentation-link inventory. Your reading position is unchanged."
        case .unavailableDocumentTarget:
            return "This link has no available target in the retained project capture. Your reading position is unchanged."
        case .engine(let code):
            if ["ATLAS_LINKS_PATH_NOT_FOUND", "ATLAS_IMPORTS_PATH_NOT_FOUND"].contains(code) {
                return "That exact path was not admitted to this captured catalog. Choose its folder or exact file in Capture scope, or review Include excluded files. The previous results remain available."
            }
            return "Relationship work was refused (\(code))."
        }
    }
}


/// Discovery starts at this explicit location before any file allowance is
/// spent. Capture admits all file types there so metadata and targets are not
/// accidentally excluded by the atlas's display or search-type filters.
struct AtlasProjectLinksScope: Equatable, Sendable {
    static let workspace = Self(catalog: .workspace, capture: .workspace, policy: .repositoryRules)
    let catalog: AtlasSearchCatalogScope
    let capture: AtlasSearchPathScope
    let policy: AtlasDiscoveryPolicy

    init(catalogScope: AtlasSearchCatalogScope = .workspace,
         discoveryPolicy: AtlasDiscoveryPolicy = .repositoryRules) throws {
        let kind: AtlasSearchPathScope.Kind
        switch catalogScope.kind {
        case .workspace: kind = .workspace
        case .directory: kind = .directory
        case .file: kind = .file
        }
        catalog = catalogScope
        capture = try AtlasSearchPathScope(kind: kind, rawPath: catalogScope.rawPath)
        policy = discoveryPolicy
    }
    private init(catalog: AtlasSearchCatalogScope, capture: AtlasSearchPathScope, policy: AtlasDiscoveryPolicy) {
        self.catalog = catalog; self.capture = capture; self.policy = policy
    }
    var locationDescription: String {
        if catalog.isWorkspace { return "Workspace" }
        let label = catalog.kind == .directory ? "Folder" : "Exact file"
        let path = String(bytes: catalog.rawPath, encoding: .utf8).map { String(reflecting: $0) }
            ?? "raw path hex " + catalog.pathHex
        return "\(label) \(path)"
    }
    var summary: String {
        let policy = self.policy.includesExcluded ? "Include excluded files" : "Repository exclusions respected"
        return "\(locationDescription); all file types; \(policy). Discovery and capture are bounded within this location."
    }
    var neighborhoodExplanation: String {
        switch catalog.kind {
        case .workspace:
            return "Relationships describe this accepted catalog and retained captures; file and byte limits can omit sources or targets."
        case .directory:
            return "Only this folder is discovered and captured. Sources and targets outside it are absent; choose Workspace or a wider folder for their relationships."
        case .file:
            return "Only this exact file is discovered and captured. Choose its folder or Workspace to include neighboring targets, backlinks, dependencies or dependents."
        }
    }
    func validate(_ basis: AtlasIndexedBasis) throws {
        guard basis.catalogReceipt.scope == catalog, basis.captureScope.fileScope.isAll,
              basis.captureScope.pathScope == capture,
              basis.discoveryPolicyReceipt.map({ policy.admitsAtlasReceipt($0) })
                ?? (policy == .repositoryRules && catalog.isWorkspace && !basis.catalogReceipt.hasEcho) else {
            throw AtlasProjectLinksError.invalidResponse
        }
    }
}

/// These are separate retained inventories with independent generations.
/// A lexical import candidate never acquires Markdown or compiler evidence.
enum AtlasProjectRelationshipProjection: String, CaseIterable, Identifiable, Sendable {
    case documentation, imports
    var id: String { rawValue }
    var label: String { self == .documentation ? "Documentation" : "Imports" }
    var noun: String { self == .documentation ? "documentation links" : "import candidates" }
    var schema: String { self == .documentation ? "fcb.atlas-links/1" : "fcb.atlas-imports/1" }
    func command(_ operation: String) -> String { "\(self == .documentation ? "links" : "imports")-\(operation)" }
    func directionLabel(_ direction: AtlasProjectLinkDirection) -> String {
        if self == .documentation {
            switch direction {
            case .dependencies: return "Linked descendants"
            case .dependents: return "Link ancestors"
            case .cycle: return "Link cycle"
            default: return direction.label
            }
        }
        return direction == .incoming ? "Imported by" : direction.label
    }
    var directions: [AtlasProjectLinkDirection] {
        AtlasProjectLinkDirection.allCases
    }
    func normalizedDirection(_ direction: AtlasProjectLinkDirection, supportsDocumentationGraph: Bool = false) -> AtlasProjectLinkDirection {
        self == .documentation && direction.isGraph && !supportsDocumentationGraph ? .all : direction
    }
    var graphProjection: String {
        self == .imports ? "captured-import-candidates-v1" : "captured-document-links-v1"
    }
    var explanation: String {
        switch self {
        case .documentation:
            "Parsed Markdown destinations identify the whole source document. Link-token positions and compiler relationships are not established."
        case .imports:
            "Lexical import statements carry exact captured evidence. Catalog targets are navigation candidates; compiler resolution, build configuration and runtime dependencies are not established."
        }
    }
}

struct AtlasProjectLinkOperations: Sendable {
    let begin: @Sendable (UInt64, UInt64, UInt64, AtlasSearchCancellation) throws -> String?
    let step: @Sendable (UInt64, UInt64, AtlasSearchCancellation) throws -> String?
    let page: @Sendable (UInt64, UInt64, AtlasProjectLinkDirection, String?, UInt64, UInt64) throws -> String?
    let openReader: @Sendable (UInt64, UInt64, UInt64, UInt64, AtlasProjectLinkSide) throws -> String?
    var path: (@Sendable (UInt64, UInt64, String, String, UInt64, UInt64, AtlasSearchCancellation) throws -> String?)? = nil
}

enum AtlasProjectLinkDirection: String, CaseIterable, Identifiable, Sendable {
    case all, outgoing, incoming, dependencies, dependents, cycle
    var id: String { rawValue }
    var isGraph: Bool { self == .dependencies || self == .dependents || self == .cycle }
    var label: String {
        switch self {
        case .all: "All"; case .outgoing: "Outgoing"; case .incoming: "Backlinks"
        case .dependencies: "Dependencies"; case .dependents: "Dependents"; case .cycle: "Import cycle"
        }
    }
    var code: UInt64 {
        switch self {
        case .all: 0; case .outgoing: 1; case .incoming: 2
        case .dependencies: 3; case .dependents: 4; case .cycle: 5
        }
    }
}
enum AtlasProjectLinkSide: String, Sendable {
    case evidence, target
    var code: UInt64 { self == .evidence ? 0 : 1 }
}

/// These functions operate only on the private prepared-index owner. The
/// existing index builder owns discovery and bounded original-source capture.
struct AtlasProjectLinksTransport: Sendable {
    let index: AtlasIndexedSearchTransport
    let readerDomain: UUID?
    let begin: @Sendable (UInt64, UInt64, UInt64, AtlasSearchCancellation) throws -> String?
    let step: @Sendable (UInt64, UInt64, AtlasSearchCancellation) throws -> String?
    let page: @Sendable (UInt64, UInt64, AtlasProjectLinkDirection, String?, UInt64, UInt64) throws -> String?
    let openReader: @Sendable (UInt64, UInt64, UInt64, UInt64, AtlasProjectLinkSide) throws -> String?
    var imports: AtlasProjectLinkOperations? = nil
    var documentationPath: (@Sendable (UInt64, UInt64, String, String, UInt64, UInt64, AtlasSearchCancellation) throws -> String?)? = nil

    func operations(for projection: AtlasProjectRelationshipProjection) throws -> AtlasProjectLinkOperations {
        if projection == .imports {
            guard let imports else { throw AtlasProjectLinksError.unavailable }
            return imports
        }
        return AtlasProjectLinkOperations(begin: begin, step: step, page: page, openReader: openReader, path: documentationPath)
    }
}

struct AtlasProjectLinkPath: Sendable, Equatable {
    let bytes: [UInt8]
    let display: String
    var hex: String { bytes.map { String(format: "%02x", $0) }.joined() }
    init(bytes: [UInt8], display: String? = nil) throws {
        guard Self.valid(bytes) else { throw AtlasProjectLinksError.invalidInput }
        self.bytes = bytes
        self.display = display ?? String(bytes: bytes, encoding: .utf8) ?? bytes.map { String(format: "\\x%02x", $0) }.joined()
    }
    init(_ wire: AtlasIndexWire) throws {
        let hex = try wire.text("hex"), display = try wire.text("display")
        guard try wire.text("encoding") == "unix-bytes", display.utf8.count <= 16_384, !hex.isEmpty, hex.utf8.count <= 8192,
              hex.utf8.count.isMultiple(of: 2) else { throw AtlasProjectLinksError.invalidResponse }
        let characters = Array(hex.utf8)
        func nibble(_ value: UInt8) throws -> UInt8 {
            switch value { case 48...57: value - 48; case 97...102: value - 87; default: throw AtlasProjectLinksError.invalidResponse }
        }
        var bytes: [UInt8] = []; bytes.reserveCapacity(characters.count / 2)
        for i in stride(from: 0, to: characters.count, by: 2) { bytes.append(try nibble(characters[i]) * 16 + nibble(characters[i + 1])) }
        guard Self.valid(bytes) else { throw AtlasProjectLinksError.invalidResponse }
        self.bytes = bytes; self.display = display
    }
    static func valid(_ bytes: [UInt8]) -> Bool {
        !bytes.isEmpty && bytes.count <= 4096 && bytes.first != 47 && !bytes.contains(0)
            && !bytes.split(separator: 47, omittingEmptySubsequences: false).contains {
                $0.isEmpty || $0.elementsEqual([46]) || $0.elementsEqual([46, 46])
            }
    }
    static func == (a: Self, b: Self) -> Bool { a.bytes == b.bytes && a.display.utf8.elementsEqual(b.display.utf8) }
}

struct AtlasProjectLinkFile: Identifiable, Sendable, Equatable {
    let id: UInt64
    var file: UInt64 { id }
    let revision: UInt64
    let path: AtlasProjectLinkPath
    let capturedBytes: UInt64
    let digest: String
}

struct AtlasProjectLinkRange: Equatable, Sendable {
    let start, end: UInt64
    init(_ w: AtlasIndexWire) throws {
        start = try w.number("start"); end = try w.number("end")
        guard start <= end else { throw AtlasProjectLinksError.invalidResponse }
    }
}

/// Native validation of engine evidence, never native source parsing or resolution.
struct AtlasProjectImportEvidence: Equatable, Sendable {
    static let sourceLimit: UInt64 = 1024 * 1024
    let language, kind, resolutionBasis: String

    static let typeScriptConfigBases = ["typescript-config-path-candidate", "typescript-base-url-candidate",
        "typescript-config-context-unavailable", "typescript-config-pattern-ambiguous"]
    static let packageCandidateBases = ["javascript-package-target", "javascript-package-field-candidate",
        "javascript-package-subpath-candidate"]
    static let packageUnresolvedBases = ["javascript-package-context-unavailable", "javascript-package-unmodeled",
        "javascript-package-export-blocked"]
    static let packageBases = packageCandidateBases + packageUnresolvedBases
    static let workspaceCandidateBases = ["javascript-workspace-export-candidate", "javascript-workspace-field-candidate",
        "javascript-workspace-subpath-candidate"]
    static let workspaceUnresolvedBases = ["javascript-workspace-export-blocked", "javascript-workspace-unmodeled",
        "javascript-workspace-context-unavailable"]
    static let workspaceBases = workspaceCandidateBases + workspaceUnresolvedBases
        + ["javascript-workspace-package-missing", "javascript-workspace-package-ambiguous"]
    static let cargoLibraryBases = ["rust-package-library-file-candidate", "rust-package-library-prefix-candidate"]

    static func workspaceLabel(basis: String, resolution: String) -> String? {
        switch basis {
        case "javascript-workspace-context-unavailable":
            return "Captured workspace package manifests are unavailable or unsupported"
        case "javascript-workspace-unmodeled":
            return "Workspace package mapping requires configuration outside the captured resolver's scope"
        case "javascript-workspace-export-blocked":
            return "Captured workspace package exports do not expose this entry"
        case "javascript-workspace-package-missing":
            return "Declared workspace package is absent from the captured workspace members"
        case "javascript-workspace-package-ambiguous":
            return "Several captured workspace packages declare this name; no target selected"
        default: break
        }
        guard workspaceCandidateBases.contains(basis) else { return nil }
        let context: String
        switch basis {
        case "javascript-workspace-export-candidate": context = "captured workspace package exports"
        case "javascript-workspace-field-candidate": context = "declared workspace package entry fields"
        default: context = "explicit workspace package subpath"
        }
        let outcome: String
        switch resolution {
        case "captured": outcome = "Captured workspace package source candidate"
        case "unavailable": outcome = "Workspace package source candidate recorded without source bytes"
        case "uncaptured": outcome = "Workspace package source candidate is catalogued but was not captured"
        case "outside-capture-scope": outcome = "Workspace package source candidate is outside the retained capture scope"
        case "missing": outcome = "Declared workspace package target is absent from the captured catalog"
        default: outcome = "Several workspace package source candidates remain; no target selected"
        }
        return outcome + "; " + context + "; runtime binding is not resolved"
    }

    /// Validate declared package names and private aliases only. A native
    /// receipt never resolves its displayed specifier against live files.
    static func acceptsPackageDestination(_ destination: String) -> Bool {
        guard !destination.isEmpty, destination.utf8.count <= 1024 else { return false }
        let bytes = Array(destination.utf8)
        guard bytes.first != 46, bytes.first != 47 else { return false }
        let scoped = bytes.first == 64
        let privateAlias = bytes.first == 35
        let body = scoped || privateAlias ? bytes.dropFirst() : bytes[...]
        let components = body.split(separator: 47, omittingEmptySubsequences: false)
        guard components.count <= 128, !scoped || components.count >= 2 else { return false }
        return components.allSatisfy { component in
            !component.isEmpty && !component.elementsEqual([46]) && !component.elementsEqual([46, 46])
                && component.allSatisfy { byte in
                    (48...57).contains(byte) || (65...90).contains(byte) || (97...122).contains(byte)
                        || [45, 46, 95].contains(byte)
                }
        }
    }

    /// Validate the wire spelling only; captured Rust configuration resolves
    /// the target. Relative, escaped and runtime-specific names cannot acquire
    /// configuration-candidate authority in a native receipt.
    static func acceptsTypeScriptConfigDestination(_ destination: String) -> Bool {
        let bytes = Array(destination.utf8)
        return !bytes.isEmpty && bytes.count <= 1024 && bytes.first != 47
            && !bytes.contains(where: { [42, 58, 63, 35, 37, 92].contains($0) })
            && !destination.unicodeScalars.contains(where: { $0.value < 32 || (127...159).contains($0.value) })
            && !bytes.split(separator: 47, omittingEmptySubsequences: false).contains(where: {
                $0.isEmpty || $0.elementsEqual([46]) || $0.elementsEqual([46, 46])
            })
    }

    private struct ResolverClaim: Decodable {
        let lexical_import_kind, resolution_basis: String
        var requiresTypeScriptConfigResolver: Bool {
            AtlasProjectImportEvidence.typeScriptConfigBases.contains(resolution_basis)
        }
        var requiresPackageResolver: Bool {
            AtlasProjectImportEvidence.packageBases.contains(resolution_basis)
        }
        var requiresProjectIncludeResolver: Bool {
            resolution_basis == "cpp-project-include-candidate"
                || (lexical_import_kind == "cpp-angle-include" && resolution_basis == "ambiguous-catalog-target")
        }
    }

    static func validateRoot(_ w: AtlasIndexWire) throws {
        let resolver = try w.text("resolver")
        guard try w.text("projection") == "lexical-source-imports",
              try w.text("relationship_kind") == "lexical-import",
              try w.text("evidence_precision") == "exact-import-source-range",
              try w.text("extractor") == "franken-markdown-d6fbd1d5/import-statements-v10",
              ["fcb-closed-catalog-imports-v13", "fcb-closed-catalog-imports-v14",
               "fcb-closed-catalog-imports-v15", "fcb-closed-catalog-imports-v16", "fcb-closed-catalog-imports-v17",
               "fcb-closed-catalog-imports-v18", "fcb-closed-catalog-imports-v19", "fcb-closed-catalog-imports-v20", "fcb-closed-catalog-imports-v21", "fcb-closed-catalog-imports-v22"].contains(resolver),
              try w.text("extraction_policy") == "rust-inline-modules-file-includes-use-tree-js-literal-loads-python-cpp-go-java-v10",
              try !w.flag("compiler_resolved"), try !w.flag("semantic_complete") else {
            throw AtlasProjectLinksError.invalidResponse
        }
        let projectIncludes = ["fcb-closed-catalog-imports-v15", "fcb-closed-catalog-imports-v16", "fcb-closed-catalog-imports-v17",
            "fcb-closed-catalog-imports-v18", "fcb-closed-catalog-imports-v19", "fcb-closed-catalog-imports-v20", "fcb-closed-catalog-imports-v21", "fcb-closed-catalog-imports-v22"].contains(resolver)
        let typeScriptConfig = ["fcb-closed-catalog-imports-v16", "fcb-closed-catalog-imports-v17", "fcb-closed-catalog-imports-v18", "fcb-closed-catalog-imports-v19", "fcb-closed-catalog-imports-v20", "fcb-closed-catalog-imports-v21", "fcb-closed-catalog-imports-v22"].contains(resolver)
        let packages = ["fcb-closed-catalog-imports-v18", "fcb-closed-catalog-imports-v19", "fcb-closed-catalog-imports-v20", "fcb-closed-catalog-imports-v21", "fcb-closed-catalog-imports-v22"].contains(resolver)
        if projectIncludes {
            guard try w.text("cpp_angle_include_policy") == "project-root-and-include-exact-candidates-v1" else {
                throw AtlasProjectLinksError.invalidResponse
            }
        } else if w.fields.contains(AtlasIndexWire.Key("cpp_angle_include_policy")) {
            throw AtlasProjectLinksError.invalidResponse
        }
        // Inventory and repeated reader evidence use the same version boundary.
        // Earlier receipts cannot acquire newly introduced candidate authority.
        let cargoLibrary = ["fcb-closed-catalog-imports-v20", "fcb-closed-catalog-imports-v21", "fcb-closed-catalog-imports-v22"].contains(resolver)
        let localGoReplacement = ["fcb-closed-catalog-imports-v21", "fcb-closed-catalog-imports-v22"].contains(resolver)
        let workspacePackages = resolver == "fcb-closed-catalog-imports-v22"
        if !projectIncludes || !typeScriptConfig || !packages || !cargoLibrary || !localGoReplacement || !workspacePackages {
            if w.fields.contains(AtlasIndexWire.Key("links")) {
                let claims: [ResolverClaim] = try w.rows("links", limit: 128)
                guard !claims.contains(where: {
                    (!projectIncludes && $0.requiresProjectIncludeResolver)
                        || (!typeScriptConfig && $0.requiresTypeScriptConfigResolver)
                        || (!packages && $0.requiresPackageResolver)
                        || (!cargoLibrary && cargoLibraryBases.contains($0.resolution_basis))
                        || (!localGoReplacement && $0.resolution_basis == "go-local-replacement-package-candidate")
                        || (!workspacePackages && workspaceBases.contains($0.resolution_basis))
                }) else { throw AtlasProjectLinksError.invalidResponse }
            }
            if w.fields.contains(AtlasIndexWire.Key("relationship")) {
                let row = try w.object("relationship")
                let kind = try row.text("lexical_import_kind"), basis = try row.text("resolution_basis")
                guard projectIncludes || (basis != "cpp-project-include-candidate"
                    && !(kind == "cpp-angle-include" && basis == "ambiguous-catalog-target")),
                    typeScriptConfig || !typeScriptConfigBases.contains(basis),
                    packages || !packageBases.contains(basis),
                    cargoLibrary || !cargoLibraryBases.contains(basis),
                    localGoReplacement || basis != "go-local-replacement-package-candidate",
                    workspacePackages || !workspaceBases.contains(basis) else {
                    throw AtlasProjectLinksError.invalidResponse
                }
            }
        }
    }

    /// Validate the v15 claim's spelling without performing source resolution.
    static func acceptsProjectIncludeDestination(_ destination: String) -> Bool {
        let bytes = Array(destination.utf8)
        guard !bytes.isEmpty, bytes.count <= 1024, bytes.first != 47,
              !bytes.contains(where: { [34, 58, 60, 62, 92].contains($0) }),
              !destination.unicodeScalars.contains(where: { $0.value < 32 || (127...159).contains($0.value) }),
              !bytes.split(separator: 47, omittingEmptySubsequences: false).contains(where: {
                  $0.isEmpty || $0.elementsEqual([46]) || $0.elementsEqual([46, 46])
              }) else { return false }
        if bytes.contains(47) { return true }
        guard let dot = bytes.lastIndex(of: 46) else { return false }
        let suffix = bytes[(dot + 1)...].map { (65...90).contains($0) ? $0 + 32 : $0 }
        return ["h", "hh", "hpp", "hxx", "h++", "inl", "inc", "ipp", "tpp"]
            .contains(String(decoding: suffix, as: UTF8.self))
    }
    init(_ w: AtlasIndexWire) throws {
        language = try w.text("language"); kind = try w.text("lexical_import_kind")
        resolutionBasis = try w.text("resolution_basis")
        let kinds: [String]
        switch language {
        case "rust": kinds = ["rust-module", "rust-use", "rust-path-module", "rust-include", "rust-include-str", "rust-include-bytes"]
        case "python": kinds = ["python-import", "python-from"]
        case "go": kinds = ["go-import"]
        case "java": kinds = ["java-import", "java-static-import"]
        case "cpp": kinds = ["cpp-quoted-include", "cpp-angle-include", "cpp-computed-include"]
        case "javascript", "typescript", "jsx", "tsx":
            kinds = ["javascript-import", "javascript-export", "javascript-require", "javascript-dynamic-import"]
        default: throw AtlasProjectLinksError.invalidResponse
        }
        guard kinds.contains(kind),
              (["exact-relative-path", "unique-relative-module-candidate", "typescript-source-extension-candidate",
               "typescript-config-path-candidate", "typescript-base-url-candidate", "typescript-config-context-unavailable",
               "typescript-config-pattern-ambiguous", "rust-path-attribute-candidate", "rust-include-file-candidate", "rust-module-file-candidate",
               "rust-use-module-file-candidate", "rust-use-module-prefix-candidate", "rust-use-inline-module-candidate", "ambiguous-rust-crate-root",
               "rust-path-dependency-file-candidate", "rust-path-dependency-prefix-candidate", "rust-dependency-context-unavailable",
               "python-relative-module-candidate", "python-absolute-module-candidate", "cpp-source-relative-include-candidate", "cpp-project-include-candidate",
               "go-module-package-file-candidate", "go-local-replacement-package-candidate", "go-module-context-unavailable", "go-nested-module-boundary",
               "java-source-file-candidate", "java-enclosing-type-candidate", "unresolved-java-wildcard",
               "unresolved-cpp-include", "unresolved-rust-use", "external-specifier",
               "unsupported-specifier", "no-catalog-target", "ambiguous-catalog-target"] + Self.packageBases + Self.workspaceBases
                    + AtlasProjectImportEvidence.cargoLibraryBases).contains(resolutionBasis) else {
            throw AtlasProjectLinksError.invalidResponse
        }
        let fileInclude = ["rust-include", "rust-include-str", "rust-include-bytes"].contains(kind)
        if (resolutionBasis == "rust-include-file-candidate" && !fileInclude)
            || (fileInclude && !["rust-include-file-candidate", "no-catalog-target", "unsupported-specifier"].contains(resolutionBasis)) {
            throw AtlasProjectLinksError.invalidResponse
        }
        if resolutionBasis == "rust-path-attribute-candidate" && (language != "rust" || kind != "rust-path-module") {
            throw AtlasProjectLinksError.invalidResponse
        }
        if kind == "rust-path-module" && !["rust-path-attribute-candidate", "no-catalog-target", "unsupported-specifier"].contains(resolutionBasis) {
            throw AtlasProjectLinksError.invalidResponse
        }
        if ["rust-use-module-file-candidate", "rust-use-module-prefix-candidate", "rust-use-inline-module-candidate", "ambiguous-rust-crate-root",
            "rust-path-dependency-file-candidate", "rust-path-dependency-prefix-candidate", "rust-dependency-context-unavailable",
            "rust-package-library-file-candidate", "rust-package-library-prefix-candidate"]
            .contains(resolutionBasis) && (language != "rust" || kind != "rust-use") {
            throw AtlasProjectLinksError.invalidResponse
        }
        if resolutionBasis == "python-relative-module-candidate" && (language != "python" || kind != "python-from") {
            throw AtlasProjectLinksError.invalidResponse
        }
        if resolutionBasis == "python-absolute-module-candidate" && (language != "python") {
            throw AtlasProjectLinksError.invalidResponse
        }
        if (resolutionBasis == "typescript-source-extension-candidate" || Self.typeScriptConfigBases.contains(resolutionBasis))
            && !["typescript", "tsx"].contains(language) {
            throw AtlasProjectLinksError.invalidResponse
        }
        if (Self.packageBases + Self.workspaceBases).contains(resolutionBasis)
            && !["javascript", "typescript", "jsx", "tsx"].contains(language) {
            throw AtlasProjectLinksError.invalidResponse
        }
        if ["javascript", "typescript", "jsx", "tsx"].contains(language)
            && !(["exact-relative-path", "unique-relative-module-candidate", "typescript-source-extension-candidate", "external-specifier",
                "unsupported-specifier", "no-catalog-target", "ambiguous-catalog-target"] + Self.typeScriptConfigBases
                    + Self.packageBases + Self.workspaceBases).contains(resolutionBasis) {
            throw AtlasProjectLinksError.invalidResponse
        }
        if language == "python" && !["python-relative-module-candidate", "python-absolute-module-candidate", "external-specifier",
            "unsupported-specifier", "no-catalog-target", "ambiguous-catalog-target"].contains(resolutionBasis) {
            throw AtlasProjectLinksError.invalidResponse
        }
        if ["cpp-source-relative-include-candidate", "cpp-project-include-candidate", "unresolved-cpp-include"].contains(resolutionBasis)
            && language != "cpp" { throw AtlasProjectLinksError.invalidResponse }
        if language == "cpp" {
            let allowed: [String]
            switch kind {
            case "cpp-quoted-include": allowed = ["cpp-source-relative-include-candidate", "no-catalog-target", "unsupported-specifier"]
            case "cpp-angle-include": allowed = ["cpp-project-include-candidate", "ambiguous-catalog-target", "external-specifier", "unsupported-specifier"]
            default: allowed = ["unresolved-cpp-include"]
            }
            guard allowed.contains(resolutionBasis) else { throw AtlasProjectLinksError.invalidResponse }
        }
        let goBases = ["go-module-package-file-candidate", "go-local-replacement-package-candidate", "go-module-context-unavailable", "go-nested-module-boundary"]
        if (goBases.contains(resolutionBasis) && language != "go")
            || (language == "go" && !(goBases + ["external-specifier", "unsupported-specifier", "no-catalog-target"]).contains(resolutionBasis)) {
            throw AtlasProjectLinksError.invalidResponse
        }
        let javaBases = ["java-source-file-candidate", "java-enclosing-type-candidate", "unresolved-java-wildcard"]
        if (javaBases.contains(resolutionBasis) && language != "java")
            || (language == "java" && !(javaBases + ["unsupported-specifier", "no-catalog-target", "ambiguous-catalog-target"]).contains(resolutionBasis))
            || (resolutionBasis == "unresolved-java-wildcard" && kind != "java-import") {
            throw AtlasProjectLinksError.invalidResponse
        }
    }
    var label: String {
        let statement: String
        switch kind {
        case "rust-module": statement = "Rust module declaration"
        case "rust-include": statement = "Rust include! file candidate"
        case "rust-include-str": statement = "Rust include_str! text candidate"
        case "rust-include-bytes": statement = "Rust include_bytes! data candidate"
        case "rust-path-module": statement = "Rust path module declaration"
        case "rust-use": statement = "Rust use statement"
        case "python-import": statement = "Python import statement"
        case "python-from": statement = "Python from-import statement"
        case "go-import": statement = "Go package import"
        case "java-import": statement = "Java type import"
        case "java-static-import": statement = "Java static member import"
        case "cpp-quoted-include": statement = "Quoted C/C++ include"
        case "cpp-angle-include": statement = "Angle C/C++ include"
        case "cpp-computed-include": statement = "Unresolved computed C/C++ include"
        case "javascript-export": statement = "Re-export statement"
        case "javascript-require": statement = "Bare require() candidate (binding not resolved)"
        case "javascript-dynamic-import": statement = "Literal import() expression"
        default: statement = "Import statement"
        }
        return "\(statement) · \(language) · lexical evidence"
    }
}

struct AtlasProjectLink: Identifiable, Sendable, Equatable, Decodable {
    let id: UInt64
    let projection: AtlasProjectRelationshipProjection
    let source: AtlasProjectLinkFile
    let target: AtlasProjectLinkFile?
    let targetPath: AtlasProjectLinkPath?
    let targetFile: UInt64?
    let sourceLink: UInt64
    let block: UInt64?
    let evidenceRange: AtlasProjectLinkRange
    let specifierRange: AtlasProjectLinkRange?
    let importEvidence: AtlasProjectImportEvidence?
    let geometry: AtlasProjectLinkGeometry?
    let graphDepth: UInt64?
    let destination, resolution, destinationSuffix, fragmentResolution: String
    var label: String {
        let status: String
        if let basis = importEvidence?.resolutionBasis {
            if let label = AtlasProjectImportEvidence.workspaceLabel(basis: basis, resolution: resolution) { return label }
            if basis == "javascript-package-context-unavailable" { return "Captured package.json context is unavailable or unsupported" }
            if basis == "javascript-package-unmodeled" { return "Package mapping requires configuration outside the captured resolver's scope" }
            if basis == "javascript-package-export-blocked" { return "Captured package exports do not expose this entry" }
            if AtlasProjectImportEvidence.packageCandidateBases.contains(basis) {
                let context: String
                switch basis {
                case "javascript-package-target": context = "captured package exports or private import mapping"
                case "javascript-package-field-candidate": context = "declared package entry fields"
                default: context = "explicit package subpath"
                }
                let outcome: String
                switch resolution {
                case "captured": outcome = "Captured package source candidate"
                case "unavailable": outcome = "Package source candidate recorded without source bytes"
                case "uncaptured": outcome = "Package source candidate is catalogued but was not captured"
                case "outside-capture-scope": outcome = "Package source candidate is outside the retained capture scope"
                case "missing": outcome = "Declared package target is absent from the captured catalog"
                default: outcome = "Several package source candidates remain; no target selected"
                }
                return outcome + "; " + context + "; runtime binding is not resolved"
            }
            if basis == "rust-dependency-context-unavailable" { return "Captured Cargo path dependency context is unavailable or unsupported" }
            if basis == "go-module-context-unavailable" { return "Captured go.mod context is unavailable or unsupported" }
            if basis == "typescript-config-context-unavailable" { return "Captured tsconfig.json context is unavailable or unsupported" }
            if basis == "typescript-config-pattern-ambiguous" { return "Several TypeScript alias patterns match; no target selected" }
            if basis == "go-nested-module-boundary" { return "Import crosses a nested Go module; no target selected" }
            if basis == "unresolved-java-wildcard" { return "Java on-demand import; no individual source target selected" }
            if basis == "rust-use-inline-module-candidate" { return "Captured source containing the inline module; module position is not identified" }
        }
        let modulePrefix = importEvidence?.resolutionBasis == "rust-use-module-prefix-candidate"
            || importEvidence?.resolutionBasis == "rust-path-dependency-prefix-candidate"
            || importEvidence?.resolutionBasis == "rust-package-library-prefix-candidate"
        switch resolution {
        case "captured": status = modulePrefix ? "Captured containing-module candidate"
            : (projection == .imports ? "Captured catalog target candidate" : "Exact target capture available")
        case "unavailable": status = modulePrefix ? "Containing-module candidate capture unavailable" : "Target capture unavailable"
        case "uncaptured": status = modulePrefix ? "Containing-module candidate is catalogued but was not captured"
            : "Target is catalogued but was not captured"
        case "outside-capture-scope": status = modulePrefix ? "Containing-module candidate is outside the retained capture scope"
            : "Target is outside the retained capture scope"
        case "missing": status = "Target is absent from this captured catalog"
        case "ambiguous": status = importEvidence?.resolutionBasis == "ambiguous-rust-crate-root"
            ? "Several crate roots are possible; no target was selected"
            : "Several catalog targets are possible; no target was selected"
        case "external": status = projection == .imports ? "External specifier; no package resolution or network content" : "External destination; no network content was fetched"
        default: status = projection == .imports ? "No supported catalog target was established" : "Destination could not be resolved within the project"
        }
        if let basis = importEvidence?.resolutionBasis, AtlasProjectImportEvidence.cargoLibraryBases.contains(basis) {
            return status + " · executable target’s own Cargo library"
        }
        if let basis = importEvidence?.resolutionBasis,
           ["rust-path-dependency-file-candidate", "rust-path-dependency-prefix-candidate"].contains(basis) {
            return status + " · captured Cargo path dependency; compiler resolution is not evaluated"
        }
        if let basis = importEvidence?.resolutionBasis,
           ["typescript-config-path-candidate", "typescript-base-url-candidate"].contains(basis) {
            let context = basis == "typescript-base-url-candidate" ? "explicit legacy baseUrl" : "captured tsconfig paths"
            return status + " · " + context + "; compiler binding is not resolved"
        }
        if importEvidence?.resolutionBasis == "go-local-replacement-package-candidate" {
            return status + " · representative Go package file in a local go.mod replacement"
        }
        if importEvidence?.resolutionBasis == "go-module-package-file-candidate" {
            return status + " · representative Go package file; build constraints are not evaluated"
        }
        if importEvidence?.resolutionBasis == "python-absolute-module-candidate" {
            return status + " · conventional Python source path; runtime import binding is not resolved"
        }
        if importEvidence?.resolutionBasis == "cpp-project-include-candidate" {
            return status + " · project root or include/ header candidate; compiler search paths are not resolved"
        }
        if importEvidence?.language == "java" {
            return status + (importEvidence?.resolutionBasis == "java-enclosing-type-candidate"
                ? " · enclosing Java type candidate; nested declarations and classpath are not resolved"
                : " · conventional Java source path; declarations and classpath are not resolved")
        }
        return status + (projection == .documentation && destinationSuffix.contains("#")
            ? " · fragment is checked when the target opens" : "")
    }
    var canOpenTarget: Bool { resolution == "captured" && target != nil }
    var evidenceLabel: String {
        guard let importEvidence else {
            return "Parsed Markdown link · whole captured document evidence; no exact link-token span"
        }
        return "\(importEvidence.label) · original bytes \(evidenceRange.start)..<\(evidenceRange.end) · not compiler resolved"
    }

    init(from decoder: Decoder) throws {
        try self.init(AtlasIndexWire(from: decoder), projection: .documentation)
    }

    init(_ w: AtlasIndexWire, projection: AtlasProjectRelationshipProjection) throws {
        self.projection = projection
        id = try w.number("link_id")
        let file = try w.number("source_file_id"), revision = try w.number("source_revision")
        let bytes = try w.number("source_bytes"), digest = try w.text("source_sha256")
        let path = try AtlasProjectLinkPath(w.object("source_path"))
        evidenceRange = try AtlasProjectLinkRange(w.object("evidence_range"))
        sourceLink = try w.number("source_link_id")
        destination = try w.text("destination"); resolution = try w.text("resolution")
        if w.fields.contains(.init("graph_depth")) { graphDepth = try w.optionalNumber("graph_depth") }
        else { graphDepth = nil }
        if projection == .documentation {
            block = try w.number("block_index")
            destinationSuffix = try w.text("destination_suffix"); fragmentResolution = try w.text("fragment_resolution")
            importEvidence = nil; specifierRange = nil
            guard bytes <= 262_144, evidenceRange.start == 0, evidenceRange.end == bytes,
                  destinationSuffix.utf8.count <= 4096,
                  fragmentResolution == (destinationSuffix.isEmpty ? "none" : "unqualified"),
                  try w.absent(["language", "lexical_import_kind", "resolution_basis"]),
                  resolution != "ambiguous" else { throw AtlasProjectLinksError.invalidResponse }
        } else {
            block = nil; destinationSuffix = ""; fragmentResolution = "none"
            importEvidence = try AtlasProjectImportEvidence(w)
            if w.fields.contains(.init("specifier_range")) {
                let range = try AtlasProjectLinkRange(w.object("specifier_range"))
                guard evidenceRange.start <= range.start, range.start < range.end,
                      range.end <= evidenceRange.end else { throw AtlasProjectLinksError.invalidResponse }
                specifierRange = range
            } else {
                // Older receipts can open their row, but cannot identify a
                // selected module name inside the enclosing statement.
                specifierRange = nil
            }
            guard bytes <= AtlasProjectImportEvidence.sourceLimit, evidenceRange.start < evidenceRange.end, evidenceRange.end <= bytes,
                  !destination.isEmpty,
                  importEvidence?.resolutionBasis != "python-absolute-module-candidate" || !destination.hasPrefix("."),
                  try w.absent(["block_index", "destination_suffix", "fragment_resolution"]) else {
                throw AtlasProjectLinksError.invalidResponse
            }
        }
        guard id > 0, id <= 4096, file > 0, revision > 0, sourceLink > 0,
              AtlasProjectLinksWire.digest(digest), destination.utf8.count <= 4096,
              ["captured", "unavailable", "uncaptured", "outside-capture-scope", "missing", "ambiguous", "external", "unresolved"].contains(resolution) else {
            throw AtlasProjectLinksError.invalidResponse
        }
        source = AtlasProjectLinkFile(id: file, revision: revision, path: path, capturedBytes: bytes, digest: digest)
        targetFile = try w.optionalNumber("target_file_id")
        if let targetFile {
            guard targetFile > 0 else { throw AtlasProjectLinksError.invalidResponse }
            targetPath = try AtlasProjectLinkPath(w.object("target_path"))
        } else {
            guard try w.absent(["target_path"]) else { throw AtlasProjectLinksError.invalidResponse }
            targetPath = nil
        }
        if resolution == "captured" {
            guard let targetFile, let targetPath,
                  let revision = try w.optionalNumber("target_revision"), revision > 0,
                  let digest = try w.optionalText("target_sha256"), AtlasProjectLinksWire.digest(digest),
                  let bytes = try w.optionalNumber("target_bytes"), bytes <= 1024 * 1024 else {
                throw AtlasProjectLinksError.invalidResponse
            }
            target = AtlasProjectLinkFile(id: targetFile, revision: revision, path: targetPath, capturedBytes: bytes, digest: digest)
        } else {
            guard try w.absent(["target_revision", "target_sha256", "target_bytes"]),
                  ["unavailable", "uncaptured", "outside-capture-scope"].contains(resolution) == (targetFile != nil) else {
                throw AtlasProjectLinksError.invalidResponse
            }
            target = nil
        }
        if let importEvidence {
            let allowed: [String]
            switch resolution {
            case "captured", "unavailable", "uncaptured", "outside-capture-scope":
                allowed = ["exact-relative-path", "unique-relative-module-candidate", "typescript-source-extension-candidate",
                    "typescript-config-path-candidate", "typescript-base-url-candidate",
                    "rust-path-attribute-candidate", "rust-include-file-candidate", "rust-module-file-candidate",
                    "rust-use-module-file-candidate", "rust-use-module-prefix-candidate", "rust-use-inline-module-candidate",
                    "rust-path-dependency-file-candidate", "rust-path-dependency-prefix-candidate", "python-relative-module-candidate",
                    "python-absolute-module-candidate",
                    "cpp-source-relative-include-candidate", "cpp-project-include-candidate", "go-module-package-file-candidate", "go-local-replacement-package-candidate",
                    "java-source-file-candidate", "java-enclosing-type-candidate"] + AtlasProjectImportEvidence.packageCandidateBases
                    + AtlasProjectImportEvidence.workspaceCandidateBases + AtlasProjectImportEvidence.cargoLibraryBases
            case "missing": allowed = ["no-catalog-target", "javascript-workspace-package-missing"]
                + AtlasProjectImportEvidence.packageCandidateBases + AtlasProjectImportEvidence.workspaceCandidateBases
            case "ambiguous": allowed = ["ambiguous-catalog-target", "ambiguous-rust-crate-root", "typescript-config-pattern-ambiguous"]
                + AtlasProjectImportEvidence.packageCandidateBases + AtlasProjectImportEvidence.workspaceCandidateBases
                + ["javascript-workspace-package-ambiguous"]
            case "external": allowed = ["external-specifier"]
            default: allowed = ["unresolved-rust-use", "unresolved-cpp-include", "unsupported-specifier", "rust-dependency-context-unavailable",
                "go-module-context-unavailable", "go-nested-module-boundary", "unresolved-java-wildcard", "typescript-config-context-unavailable"]
                + AtlasProjectImportEvidence.packageUnresolvedBases + AtlasProjectImportEvidence.workspaceUnresolvedBases
            }
            guard allowed.contains(importEvidence.resolutionBasis) else { throw AtlasProjectLinksError.invalidResponse }
            if AtlasProjectImportEvidence.typeScriptConfigBases.contains(importEvidence.resolutionBasis) {
                guard AtlasProjectImportEvidence.acceptsTypeScriptConfigDestination(destination) else {
                    throw AtlasProjectLinksError.invalidResponse
                }
            }
            if AtlasProjectImportEvidence.packageBases.contains(importEvidence.resolutionBasis) {
                guard AtlasProjectImportEvidence.acceptsPackageDestination(destination) else {
                    throw AtlasProjectLinksError.invalidResponse
                }
            }
            if AtlasProjectImportEvidence.workspaceBases.contains(importEvidence.resolutionBasis) {
                guard !destination.hasPrefix("#"), AtlasProjectImportEvidence.acceptsPackageDestination(destination) else {
                    throw AtlasProjectLinksError.invalidResponse
                }
            }
            if importEvidence.kind == "cpp-angle-include"
                && ["cpp-project-include-candidate", "ambiguous-catalog-target"].contains(importEvidence.resolutionBasis) {
                guard AtlasProjectImportEvidence.acceptsProjectIncludeDestination(destination) else {
                    throw AtlasProjectLinksError.invalidResponse
                }
                if importEvidence.resolutionBasis == "cpp-project-include-candidate" {
                    let spelling = Array(destination.utf8)
                    guard let targetPath,
                          targetPath.bytes == spelling || targetPath.bytes == Array("include/".utf8) + spelling else {
                        throw AtlasProjectLinksError.invalidResponse
                    }
                }
            }
        }
        if importEvidence?.resolutionBasis == "rust-use-inline-module-candidate" {
            guard resolution == "captured", target == source else { throw AtlasProjectLinksError.invalidResponse }
        }
        geometry = try AtlasProjectLinkGeometry(w, hasTarget: targetFile != nil)
    }
    static func == (a: Self, b: Self) -> Bool {
        // Traversal depth describes a page, not its source occurrence. Reader
        // receipts repeat the exact evidence proof without a graph filter.
        a.id == b.id && a.projection == b.projection && a.source == b.source && a.target == b.target
            && a.targetPath == b.targetPath && a.targetFile == b.targetFile && a.sourceLink == b.sourceLink
            && a.block == b.block && a.evidenceRange == b.evidenceRange && a.importEvidence == b.importEvidence
            && a.specifierRange == b.specifierRange && a.geometry == b.geometry
            && a.destination.utf8.elementsEqual(b.destination.utf8) && a.resolution == b.resolution
            && a.destinationSuffix.utf8.elementsEqual(b.destinationSuffix.utf8) && a.fragmentResolution == b.fragmentResolution
    }
}

private struct AtlasProjectImportRow: Decodable {
    let link: AtlasProjectLink
    init(from decoder: Decoder) throws {
        link = try AtlasProjectLink(AtlasIndexWire(from: decoder), projection: .imports)
    }
}

struct AtlasProjectLinksCoverage: Equatable, Sendable {
    let projection: AtlasProjectRelationshipProjection
    let resolver: String?
    let files, captured, captureUnavailable, outsideScope, uncaptured: Int
    let examined, pending, scanned, unsupported, sourceLimited: Int
    let diagnostics, linksSeen, retained, steps, lastStepFiles: UInt64
    let parseBytes, moduleBytes, metadataBytes, hashedBytes: UInt64
    let building, complete, discoveryComplete, captureRegionComplete, truncated: Bool
    let stop: String?

    init(_ w: AtlasIndexWire, basis: AtlasIndexedBasis,
         projection: AtlasProjectRelationshipProjection = .documentation) throws {
        self.projection = projection
        try basis.captureScope.validate(w, files: basis.files)
        resolver = projection == .imports ? try w.text("resolver") : nil
        let population = projection == .documentation ? "markdown" : "source"
        let terminal = projection == .documentation ? "all-markdown-examined" : "all-source-files-examined"
        files = try w.count("\(population)_files", upTo: basis.files)
        captured = try w.count("captured_\(population)_files", upTo: basis.capturedFiles)
        captureUnavailable = try w.count("capture_unavailable_\(population)_files", upTo: basis.unavailable)
        outsideScope = try w.count("outside_capture_scope_\(population)_files", upTo: basis.files)
        uncaptured = try w.count("uncaptured_\(population)_files", upTo: basis.files)
        examined = try w.count("examined_\(population)_files", upTo: captured)
        pending = try w.count("pending_\(population)_files", upTo: captured)
        scanned = try w.count("scanned_\(population)_files", upTo: examined)
        unsupported = try w.count("unsupported_\(population)_files", upTo: examined)
        sourceLimited = try w.count("source_limited_\(population)_files", upTo: examined)
        diagnostics = try w.number("parser_diagnostics"); linksSeen = try w.number("links_seen")
        retained = try w.number("retained_links"); steps = try w.number("steps")
        lastStepFiles = try w.number("last_step_files"); parseBytes = try w.number("parsed_source_bytes")
        if projection == .imports { moduleBytes = try w.number("parsed_module_bytes") }
        else { moduleBytes = 0 }
        metadataBytes = try w.number("metadata_bytes"); hashedBytes = try w.number("hashed_source_bytes")
        building = try w.flag("relationships_in_progress"); complete = try w.flag("relationships_complete")
        captureRegionComplete = try w.flag("capture_region_complete")
        discoveryComplete = try w.flag("discovery_complete"); truncated = try w.flag("truncated")
        stop = try w.optionalText("stop_reason")
        var metadataManifestsPerSource: UInt64 = 1
        var metadataManifestsPerLink: UInt64 = 1
        if projection == .documentation {
            guard try w.text("evidence_precision") == "whole-captured-markdown-document",
                  try w.text("relationship_kind") == "parsed-markdown-link",
                  try w.text("resolution_domain") == "exact-catalog-relative-path",
                  try w.number("max_markdown_source_bytes") == 262_144 else { throw AtlasProjectLinksError.invalidResponse }
        } else {
            try AtlasProjectImportEvidence.validateRoot(w)
            if resolver == "fcb-closed-catalog-imports-v22" { metadataManifestsPerLink = 16 }
            if ["fcb-closed-catalog-imports-v18", "fcb-closed-catalog-imports-v19", "fcb-closed-catalog-imports-v20", "fcb-closed-catalog-imports-v21", "fcb-closed-catalog-imports-v22"].contains(try w.text("resolver")) {
                metadataManifestsPerSource = 5
            } else if try w.text("resolver") == "fcb-closed-catalog-imports-v17" {
                metadataManifestsPerSource = 4
            } else if try ["fcb-closed-catalog-imports-v14", "fcb-closed-catalog-imports-v15", "fcb-closed-catalog-imports-v16"].contains(w.text("resolver")) {
                metadataManifestsPerSource = 2
            }
            guard try w.number("max_source_bytes") == AtlasProjectImportEvidence.sourceLimit else { throw AtlasProjectLinksError.invalidResponse }
        }
        guard try w.text("source_observation") == "retained-index-captures",
              try w.number("max_links") == 4096, try w.number("max_parse_bytes") == 32 * 1024 * 1024,
              try w.number("max_metadata_bytes") == 8 * 1024 * 1024, metadataBytes <= 8 * 1024 * 1024,
              try w.number("source_bytes_read") == 0, try w.number("read_calls") == 0,
              files == captured + captureUnavailable + outsideScope + uncaptured,
              examined == scanned + unsupported + sourceLimited, captured == examined + pending,
              retained <= 4096, retained <= linksSeen, steps <= 4097, lastStepFiles <= 1,
              moduleBytes <= 32 * 1024 * 1024, parseBytes <= 32 * 1024 * 1024 - moduleBytes,
              // v14+ may additionally inspect one workspace manifest per source.
              // v17 TypeScript ancestry admits 256 KiB of metadata per source.
              // v18 may retain a further 64 KiB package manifest per source.
              // v22 also admits up to 1 MiB of workspace metadata work per link.
              // Keep earlier resolver bounds and the independent global byte cap.
              moduleBytes <= (metadataManifestsPerSource * UInt64(scanned)
                + metadataManifestsPerLink * min(linksSeen, 4096)) * 65_536,
              parseBytes <= basis.sourceBytes, hashedBytes <= basis.sourceBytes,
              captureRegionComplete == (basis.captureScope.visibleMissingFiles == 0),
              discoveryComplete == basis.discoveryComplete, building == (stop == nil),
              stop == nil || [terminal, "parse-byte-limit"].contains(stop!) else { throw AtlasProjectLinksError.invalidResponse }
        if complete {
            guard !building, stop == terminal, pending == 0, discoveryComplete, captureRegionComplete,
                  basis.captureScope.visibleMissingFiles == 0, captureUnavailable == 0, outsideScope == 0,
                  uncaptured == 0, unsupported == 0, sourceLimited == 0, diagnostics == 0,
                  !truncated, retained == linksSeen else { throw AtlasProjectLinksError.invalidResponse }
        }
    }
    func validateSuccessor(_ next: Self) throws {
        guard building, next.projection == projection, next.resolver == resolver, next.steps == steps + 1,
              next.files == files, next.captured == captured, next.captureUnavailable == captureUnavailable,
              next.outsideScope == outsideScope, next.uncaptured == uncaptured,
              next.examined >= examined, next.examined <= examined + 1,
              next.lastStepFiles == UInt64(next.examined - examined),
              next.scanned >= scanned, next.unsupported >= unsupported, next.sourceLimited >= sourceLimited,
              next.diagnostics >= diagnostics, next.linksSeen >= linksSeen, next.retained >= retained,
              next.parseBytes >= parseBytes, next.moduleBytes >= moduleBytes, next.metadataBytes >= metadataBytes,
              next.hashedBytes >= hashedBytes, next.captureRegionComplete == captureRegionComplete,
              !truncated || next.truncated else { throw AtlasProjectLinksError.invalidResponse }
    }
    var summary: String {
        let sourceName = projection == .documentation ? "Markdown" : "eligible source"
        if building { return "Building \(projection.noun): \(examined) of \(captured) captured \(sourceName) files examined; \(retained) retained." }
        let status = complete ? "Complete within the captured \(sourceName) inventory" : "Partial \(projection.label.lowercased()) coverage"
        var parts = ["\(status): \(retained) \(projection.noun) from \(scanned) files."]
        if captureUnavailable + uncaptured + outsideScope > 0 {
            parts.append("\(captureUnavailable) unavailable, \(uncaptured) uncaptured and \(outsideScope) outside the capture scope.")
        }
        if unsupported + sourceLimited + pending > 0 {
            parts.append("\(unsupported) unsupported, \(sourceLimited) beyond the source limit and \(pending) pending.")
        }
        if diagnostics > 0 { parts.append("\(diagnostics) extraction diagnostics.") }
        if truncated { parts.append("Relationship metadata limits were reached; additional records were omitted.") }
        if !discoveryComplete { parts.append("Project discovery was incomplete.") }
        if projection == .imports { parts.append("Lexical coverage does not establish compiler or semantic completeness.") }
        return parts.joined(separator: " ")
    }
}

/// Counts describe the accepted captured-candidate projection. They never
/// establish complete compiler dependencies or erase extraction omissions.
struct AtlasProjectImportGraph: Equatable, Sendable {
    let nodes, edges, omitted, reachable: UInt64
    let hasCycle: Bool
    init?(_ w: AtlasIndexWire, basis: AtlasIndexedBasis, coverage: AtlasProjectLinksCoverage,
        direction: AtlasProjectLinkDirection, total: UInt64) throws {
        let keys = ["graph_projection", "graph_nodes", "graph_edges", "graph_omitted_links",
            "graph_reachable_files", "graph_has_cycle"]
        guard direction.isGraph else {
            guard !keys.contains(where: { w.fields.contains(.init($0)) }) else { throw AtlasProjectLinksError.invalidResponse }
            return nil
        }
        guard !coverage.building,
              try w.text("graph_projection") == coverage.projection.graphProjection else {
            throw AtlasProjectLinksError.invalidResponse
        }
        nodes = try w.number("graph_nodes"); edges = try w.number("graph_edges")
        omitted = try w.number("graph_omitted_links"); reachable = try w.number("graph_reachable_files")
        hasCycle = try w.flag("graph_has_cycle")
        guard nodes > 0, nodes <= min(UInt64(basis.files), 8193), edges <= 4096,
              omitted <= coverage.retained, edges <= coverage.retained - omitted,
              (edges == 0) == (coverage.retained == omitted), nodes <= edges * 2 + 1,
              reachable < nodes, reachable <= edges, total <= coverage.retained - omitted,
              !hasCycle || edges > 0,
              (total == 0) == (reachable == 0 && !hasCycle),
              direction != .cycle || hasCycle == (total > 0),
              direction != .cycle || hasCycle || reachable == 0 else { throw AtlasProjectLinksError.invalidResponse }
    }
}

struct AtlasProjectLinksPage: Identifiable, Sendable {
    let id = UUID()
    let basis: AtlasIndexedBasis
    let generation: UInt64
    let coverage: AtlasProjectLinksCoverage
    let direction: AtlasProjectLinkDirection
    let path: AtlasProjectLinkPath?
    let filterFile: UInt64?
    let start, limit, total: UInt64
    let links: [AtlasProjectLink]
    let next: UInt64?
    let geometry: AtlasProjectLinksGeometry?
    let neighborhood: AtlasProjectLinksNeighborhood?
    let graph: AtlasProjectImportGraph?
    var summary: String {
        guard let graph else { return coverage.summary }
        let documentation = projection == .documentation
        var summary = coverage.summary + " \(graph.reachable) reachable captured files; \(graph.edges) distinct edges in inventory. "
            + "\(graph.omitted) \(documentation ? "document-link" : "import") occurrences excluded because they have no captured target. "
            + (documentation ? "Traversal follows parsed links between captured files; omitted or unparsed documents can change reachability and cycles."
                : "Traversal describes retained lexical candidates; omitted or unparsed imports can change dependency and cycle results.")
        if direction == .cycle {
            summary += graph.hasCycle ? " The selected file belongs to this captured candidate cycle."
                : " No cycle containing the selected file was found in this captured candidate projection."
        }
        return summary
    }
    var complete: Bool { coverage.complete }
    var building: Bool { coverage.building }
    var projection: AtlasProjectRelationshipProjection { coverage.projection }

    static func decode(_ json: String?, index: AtlasPreparedIndex, generation: UInt64,
        command: String, direction: AtlasProjectLinkDirection = .all, path: [UInt8]? = nil,
        start: UInt64 = 0, limit: UInt64 = 64,
        projection: AtlasProjectRelationshipProjection = .documentation) throws -> Self {
        guard generation > 0, limit > 0, limit <= 128, direction == .all || path != nil,
              !direction.isGraph || command == projection.command("page"),
              path == nil || (AtlasProjectLinkPath.valid(path!) && index.basis.catalogReceipt.scope.containsFile(path!)) else {
            throw AtlasProjectLinksError.invalidInput
        }
        let w = try AtlasProjectLinksWire.decode(json, projection: projection)
        try AtlasProjectLinksWire.identity(w, basis: index.basis, generation: generation, command: command, projection: projection)
        let coverage = try AtlasProjectLinksCoverage(w, basis: index.basis, projection: projection)
        guard try w.text("direction") == direction.rawValue, try w.number("offset") == start,
              try w.number("limit") == limit else { throw AtlasProjectLinksError.invalidResponse }
        let filterFile = try w.optionalNumber("filter_file_id")
        let selected: AtlasProjectLinkPath?
        if let path {
            selected = try AtlasProjectLinkPath(w.object("filter_path"))
            guard selected?.bytes == path, let filterFile, filterFile > 0, filterFile <= UInt64(index.basis.files) else {
                throw AtlasProjectLinksError.invalidResponse
            }
        } else {
            guard filterFile == nil, try w.absent(["filter_path"]) else { throw AtlasProjectLinksError.invalidResponse }
            selected = nil
        }
        let total = try w.number("matching_links"), next = try w.optionalNumber("next_offset")
        guard total <= coverage.retained, start <= total,
              path != nil || total == coverage.retained else { throw AtlasProjectLinksError.invalidResponse }
        let graph = try AtlasProjectImportGraph(w, basis: index.basis, coverage: coverage, direction: direction, total: total)
        let links: [AtlasProjectLink]
        if projection == .documentation {
            links = try w.rows("links", limit: Int(limit))
        } else {
            let rows: [AtlasProjectImportRow] = try w.rows("links", limit: Int(limit))
            links = rows.map(\.link)
        }
        let end = start + UInt64(links.count)
        guard UInt64(links.count) <= min(limit, total - start),
              start == total ? links.isEmpty : !links.isEmpty,
              next == (end < total ? end : nil) else { throw AtlasProjectLinksError.invalidResponse }
        var previous: UInt64 = 0
        var files: [UInt64: AtlasProjectLinkFile] = [:]
        var paths: [UInt64: [UInt8]] = [:]
        var resolutions: [UInt64: String] = [:]
        var observedReachable = Set<UInt64>()
        for (offset, link) in links.enumerated() {
            guard link.projection == projection, link.id > previous, link.id <= coverage.retained,
                  path != nil || link.id == start + UInt64(offset) + 1,
                  link.source.id <= UInt64(index.basis.files), link.source.revision == index.basis.index,
                  link.targetFile.map({ $0 <= UInt64(index.basis.files) }) != false,
                  link.target.map({ $0.revision == index.basis.index }) != false else { throw AtlasProjectLinksError.invalidResponse }
            try AtlasProjectLinksWire.validateLocation(link, basis: index.basis)
            previous = link.id
            for (file, rawPath, status) in [(link.source.id, link.source.path.bytes, "captured")]
                + (link.targetFile.map { [($0, link.targetPath!.bytes, link.resolution)] } ?? []) {
                if let old = paths[file], old != rawPath { throw AtlasProjectLinksError.invalidResponse }
                if let old = resolutions[file], old != status { throw AtlasProjectLinksError.invalidResponse }
                paths[file] = rawPath; resolutions[file] = status
            }
            if let path {
                let source = link.source.path.bytes == path, target = link.targetPath?.bytes == path
                guard direction.isGraph || (direction == .outgoing ? source : (direction == .incoming ? target : source || target)) else {
                    throw AtlasProjectLinksError.invalidResponse
                }
                if source, link.source.id != filterFile { throw AtlasProjectLinksError.invalidResponse }
                if target, link.targetFile != filterFile { throw AtlasProjectLinksError.invalidResponse }
                if direction.isGraph {
                    guard source == (link.source.id == filterFile), target == (link.targetFile == filterFile) else {
                        throw AtlasProjectLinksError.invalidResponse
                    }
                }
            }
            if let graph {
                guard link.canOpenTarget, let target = link.target, let depth = link.graphDepth,
                      depth < graph.nodes, depth <= graph.reachable,
                      (depth == 0) == (link.source.id == filterFile) else { throw AtlasProjectLinksError.invalidResponse }
                if link.source.id != filterFile { observedReachable.insert(link.source.id) }
                if target.id != filterFile { observedReachable.insert(target.id) }
            } else if link.graphDepth != nil { throw AtlasProjectLinksError.invalidResponse }
            for file in [link.source, link.target].compactMap({ $0 }) {
                if let old = files[file.id], old != file { throw AtlasProjectLinksError.invalidResponse }
                files[file.id] = file
            }
        }
        if let graph, UInt64(observedReachable.count) > graph.reachable { throw AtlasProjectLinksError.invalidResponse }
        let geometry = try AtlasProjectLinksGeometry(w, filterFile: filterFile, links: links)
        let neighborhood = direction.isGraph ? nil : AtlasProjectLinksNeighborhood.make(geometry: geometry, filterFile: filterFile,
            path: selected, links: links, total: total)
        return Self(basis: index.basis, generation: generation, coverage: coverage, direction: direction,
            path: selected, filterFile: filterFile, start: start, limit: limit, total: total, links: links, next: next,
            geometry: geometry, neighborhood: neighborhood, graph: graph)
    }
}

/// A path has its own receipt and hop order. It never borrows a relationship
/// page's sorted-occurrence invariant or turns a pathname into reader authority.
struct AtlasProjectImportPathEndpoint: Equatable, Sendable {
    let file: UInt64
    let path: AtlasProjectLinkPath
    let proof: AtlasProjectLinkFile?
}

struct AtlasProjectImportPath: Identifiable, Sendable {
    let id = UUID()
    let origin: UUID
    let basis: AtlasIndexedBasis
    let generation: UInt64
    let coverage: AtlasProjectLinksCoverage
    let source, target: AtlasProjectImportPathEndpoint
    let nodes, edges, omitted: UInt64
    let found: Bool
    let hops: UInt64?
    let start, limit: UInt64
    let links: [AtlasProjectLink]
    let next: UInt64?

    var projection: AtlasProjectRelationshipProjection { coverage.projection }
    var summary: String {
        let documentation = projection == .documentation
        let result: String
        if source.file == target.file {
            result = "The endpoints are the same captured file: zero hops. This is not evidence of a cycle."
        } else if let hops {
            result = "Shortest captured path: \(hops) \(documentation ? "document-link" : "import") \(hops == 1 ? "hop" : "hops")."
        } else {
            result = "No path was found between these files in the captured candidate projection."
        }
        return result + " Each \(documentation ? "document link" : "import") costs one hop; ties follow ascending file IDs and the first retained occurrence of each edge. "
            + "\(edges) distinct edges in inventory; \(omitted) \(documentation ? "document-link" : "import") occurrences excluded because they have no captured target. "
            + (documentation ? "This explains parsed Markdown destinations between retained files; omitted or unparsed documents can change the result."
                : "This explains retained lexical candidates; omitted or unparsed imports can change the result.")
    }
    func matchesRoute(_ other: Self) -> Bool {
        origin == other.origin && basis == other.basis && generation == other.generation && coverage == other.coverage
            && source == other.source && target == other.target && nodes == other.nodes && edges == other.edges
            && omitted == other.omitted && found == other.found && hops == other.hops
    }
    /// Consecutive pages must join at the same complete captured-file proof.
    func validateContinuation(_ nextPage: Self) throws {
        guard matchesRoute(nextPage), next == nextPage.start,
              let last = links.last?.target, let first = nextPage.links.first?.source,
              last == first else { throw AtlasProjectLinksError.invalidResponse }
        let oldNodes = Set(links.map { $0.source.id })
        guard nextPage.links.allSatisfy({ !oldNodes.contains($0.source.id) && !oldNodes.contains($0.target!.id) }),
              Set(links.map(\.id)).isDisjoint(with: nextPage.links.map(\.id)) else {
            throw AtlasProjectLinksError.invalidResponse
        }
    }
    static func decode(_ json: String?, index: AtlasPreparedIndex, parent: AtlasProjectLinksPage,
        source: AtlasProjectImportPathEndpoint, target: AtlasProjectImportPathEndpoint,
        start: UInt64 = 0, limit: UInt64 = 64) throws -> Self {
        guard !parent.building, parent.basis == index.basis,
              (1...128).contains(limit), source.file > 0, target.file > 0,
              source.file <= UInt64(index.basis.files), target.file <= UInt64(index.basis.files),
              (source.file == target.file) == (source.path.bytes == target.path.bytes) else {
            throw AtlasProjectLinksError.invalidInput
        }
        for endpoint in [source, target] {
            guard AtlasProjectLinksWire.admitsCapture(endpoint.path.bytes, basis: index.basis) else {
                throw AtlasProjectLinksError.invalidInput
            }
            if let proof = endpoint.proof {
                guard proof.id == endpoint.file, proof.path.bytes == endpoint.path.bytes,
                      proof.revision == index.basis.index else { throw AtlasProjectLinksError.invalidInput }
            }
        }
        if source.file == target.file, let a = source.proof, let b = target.proof, a != b {
            throw AtlasProjectLinksError.invalidInput
        }
        let projection = parent.projection
        let w = try AtlasProjectLinksWire.decode(json, projection: projection)
        try AtlasProjectLinksWire.identity(w, basis: index.basis, generation: parent.generation,
            command: projection.command("path"), projection: projection)
        let coverage = try AtlasProjectLinksCoverage(w, basis: index.basis, projection: projection)
        guard coverage == parent.coverage,
              try w.text("direction") == "path",
              try w.text("path_policy") == "unit-hop-bfs-ascending-file-id-first-occurrence-v1",
              try w.text("graph_projection") == projection.graphProjection,
              try w.absent(["graph_reachable_files", "graph_has_cycle", "filter_file_id", "filter_path"]),
              try w.number("path_source_file_id") == source.file,
              try w.number("path_target_file_id") == target.file,
              try AtlasProjectLinkPath(w.object("path_source_path")).bytes == source.path.bytes,
              try AtlasProjectLinkPath(w.object("path_target_path")).bytes == target.path.bytes,
              try w.number("offset") == start, try w.number("limit") == limit,
              w.fields.contains(.init("path_hops")) else { throw AtlasProjectLinksError.invalidResponse }
        let nodes = try w.number("graph_nodes"), edges = try w.number("graph_edges")
        let omitted = try w.number("graph_omitted_links"), found = try w.flag("path_found")
        let hops = try w.optionalNumber("path_hops"), total = try w.number("matching_links")
        let next = try w.optionalNumber("next_offset")
        guard nodes > 0, nodes <= min(UInt64(index.basis.files), 8193), edges <= 4096,
              omitted <= coverage.retained, edges <= coverage.retained - omitted,
              (edges == 0) == (coverage.retained == omitted), nodes <= edges * 2 + 1,
              total == (hops ?? 0), found == (hops != nil), total <= edges,
              !found || total < nodes, source.file != target.file || (found && total == 0),
              !found || (total == 0) == (source.file == target.file),
              start <= total else { throw AtlasProjectLinksError.invalidResponse }
        if let graph = parent.graph {
            guard nodes == graph.nodes, edges == graph.edges, omitted == graph.omitted else {
                throw AtlasProjectLinksError.invalidResponse
            }
        }
        let links: [AtlasProjectLink]
        if projection == .documentation {
            links = try w.rows("links", limit: Int(limit))
        } else {
            let rows: [AtlasProjectImportRow] = try w.rows("links", limit: Int(limit))
            links = rows.map(\.link)
        }
        let end = start + UInt64(links.count)
        guard UInt64(links.count) <= min(limit, total - start),
              start == total ? links.isEmpty : !links.isEmpty,
              next == (end < total ? end : nil) else { throw AtlasProjectLinksError.invalidResponse }
        var ids = Set<UInt64>(), files: [UInt64: AtlasProjectLinkFile] = [:]
        var pathFiles: [[UInt8]: UInt64] = [:], visited = Set<UInt64>()
        var previous: AtlasProjectLinkFile?
        for (position, link) in links.enumerated() {
            guard link.projection == projection, link.graphDepth == nil, link.canOpenTarget, let destination = link.target,
                  link.id <= coverage.retained, ids.insert(link.id).inserted,
                  link.source.id <= UInt64(index.basis.files), destination.id <= UInt64(index.basis.files),
                  link.source.revision == index.basis.index, destination.revision == index.basis.index,
                  previous == nil || previous == link.source else { throw AtlasProjectLinksError.invalidResponse }
            try AtlasProjectLinksWire.validateLocation(link, basis: index.basis)
            if position == 0 { visited.insert(link.source.id) }
            guard visited.insert(destination.id).inserted else { throw AtlasProjectLinksError.invalidResponse }
            for file in [link.source, destination] {
                if let old = files[file.id], old != file { throw AtlasProjectLinksError.invalidResponse }
                if let old = pathFiles[file.path.bytes], old != file.id { throw AtlasProjectLinksError.invalidResponse }
                for endpoint in [source, target] {
                    guard (file.id == endpoint.file) == (file.path.bytes == endpoint.path.bytes),
                          file.id != endpoint.file || endpoint.proof == nil || file == endpoint.proof else {
                        throw AtlasProjectLinksError.invalidResponse
                    }
                }
                files[file.id] = file; pathFiles[file.path.bytes] = file.id
            }
            // A simple shortest route visits its endpoints only at its ends.
            guard link.source.id != target.file, destination.id != source.file,
                  link.source.id != source.file || start + UInt64(position) == 0,
                  destination.id != target.file || start + UInt64(position) + 1 == total else {
                throw AtlasProjectLinksError.invalidResponse
            }
            previous = destination
        }
        guard UInt64(visited.count) <= nodes,
              start != 0 || links.first == nil || links.first?.source.id == source.file,
              end != total || links.last == nil || links.last?.target?.id == target.file else {
            throw AtlasProjectLinksError.invalidResponse
        }
        return Self(origin: parent.id, basis: index.basis, generation: parent.generation, coverage: coverage,
            source: source, target: target, nodes: nodes, edges: edges, omitted: omitted,
            found: found, hops: hops, start: start, limit: limit, links: links, next: next)
    }
}

enum AtlasProjectLinksWire {
    static func admitsCapture(_ path: [UInt8], basis: AtlasIndexedBasis) -> Bool {
        basis.catalogReceipt.scope.containsFile(path) && basis.captureScope.pathScope.admitsRawPath(path)
            && basis.captureScope.fileScope.admitsRawPath(path)
    }
    static func validateLocation(_ link: AtlasProjectLink, basis: AtlasIndexedBasis) throws {
        guard admitsCapture(link.source.path.bytes, basis: basis),
              link.targetPath.map({ basis.catalogReceipt.scope.containsFile($0.bytes) }) != false,
              link.target.map({ admitsCapture($0.path.bytes, basis: basis) }) != false else {
            throw AtlasProjectLinksError.invalidResponse
        }
    }
    static func digest(_ text: String) -> Bool {
        text.utf8.count == 64 && text.utf8.allSatisfy { (48...57).contains($0) || (97...102).contains($0) }
    }
    static func decode(_ json: String?, projection: AtlasProjectRelationshipProjection = .documentation) throws -> AtlasIndexWire {
        guard let json else { throw AtlasProjectLinksError.unavailable }
        do {
            let w = try AtlasIndexWire.decode(json)
            if try w.text("status") == "error" {
                let schema = try w.text("schema"), code = try w.object("error").text("code")
                guard [projection.schema, "fcb.atlas-session/1"].contains(schema), !code.isEmpty,
                      code.utf8.count <= 128, code.utf8.allSatisfy({ (65...90).contains($0) || (48...57).contains($0) || $0 == 95 }) else {
                    throw AtlasProjectLinksError.invalidResponse
                }
                throw AtlasProjectLinksError.engine(code)
            }
            return w
        } catch let error as AtlasProjectLinksError { throw error }
        catch { throw AtlasProjectLinksError.invalidResponse }
    }
    static func identity(_ w: AtlasIndexWire, basis: AtlasIndexedBasis, generation: UInt64, command: String,
        projection: AtlasProjectRelationshipProjection = .documentation) throws {
        try w.header(schema: projection.schema, command: command, owner: basis.owner)
        try w.validateDiscoveryPolicyReceipt(basis.discoveryPolicyReceipt)
        try w.validateCatalogReceipt(basis.catalogReceipt)
        if basis.catalogReceipt.hasEcho || w.fields.contains(.init("catalogued_files")) {
            guard try w.number("catalogued_files") == UInt64(basis.files) else { throw AtlasProjectLinksError.invalidResponse }
        }
        guard try w.number("source_manifest") == basis.manifest, try w.number("layout_revision") == basis.layout,
              try w.number("index_generation") == basis.index, try w.number("capture_manifest") == basis.captureManifest,
              try w.number("relationship_generation") == generation else { throw AtlasProjectLinksError.invalidResponse }
    }
}
