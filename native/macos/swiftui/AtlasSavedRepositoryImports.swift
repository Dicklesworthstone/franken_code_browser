import Foundation

/// Saved imports are lexical statements in verified archive members. The
/// parser and closed-catalog resolver remain in the host; Swift verifies their
/// bounded receipts and never treats a displayed specifier as a pathname.
enum AtlasSavedImportWire {
    static let maximumLinks: UInt64 = 4096
    static let maximumSourceBytes: UInt64 = 32 * 1024 * 1024
    static let maximumMemberBytes: UInt64 = 1024 * 1024
    // Verified snapshot reads count interrupted attempts as well as bytes.
    static let maximumMemberReadCalls: UInt64 = 1_048_576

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

    /// These are declared package names or exact private aliases, never paths
    /// supplied to a live file opener. Resolution remains in the captured host.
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

    static func validateContract(_ data: Data) throws {
        struct ResolverClaim: Decodable {
            let lexical_import_kind, resolution_basis: String
            var requiresTypeScriptConfigResolver: Bool {
                AtlasSavedImportWire.typeScriptConfigBases.contains(resolution_basis)
            }
            var requiresPackageResolver: Bool {
                AtlasSavedImportWire.packageBases.contains(resolution_basis)
            }
            var requiresProjectIncludeResolver: Bool {
                resolution_basis == "cpp-project-include-candidate"
                    || (lexical_import_kind == "cpp-angle-include" && resolution_basis == "ambiguous-catalog-target")
            }
        }
        struct Contract: Decodable {
            let projection, relationship_kind, evidence_precision, resolution_domain: String
            let extractor, extraction_policy, resolver: String
            let compiler_resolved, semantic_complete: Bool
            let links: [ResolverClaim]?
            let relationship: ResolverClaim?
            let cpp_angle_include_policy: String?
            let hasAngleIncludePolicy: Bool
            enum CodingKeys: CodingKey {
                case projection, relationship_kind, evidence_precision, resolution_domain,
                     extractor, extraction_policy, resolver, compiler_resolved, semantic_complete,
                     links, relationship, cpp_angle_include_policy
            }
            init(from decoder: Decoder) throws {
                let c = try decoder.container(keyedBy: CodingKeys.self)
                projection = try c.decode(String.self, forKey: .projection)
                relationship_kind = try c.decode(String.self, forKey: .relationship_kind)
                evidence_precision = try c.decode(String.self, forKey: .evidence_precision)
                resolution_domain = try c.decode(String.self, forKey: .resolution_domain)
                extractor = try c.decode(String.self, forKey: .extractor)
                extraction_policy = try c.decode(String.self, forKey: .extraction_policy)
                resolver = try c.decode(String.self, forKey: .resolver)
                compiler_resolved = try c.decode(Bool.self, forKey: .compiler_resolved)
                semantic_complete = try c.decode(Bool.self, forKey: .semantic_complete)
                links = try c.decodeIfPresent([ResolverClaim].self, forKey: .links)
                relationship = try c.decodeIfPresent(ResolverClaim.self, forKey: .relationship)
                hasAngleIncludePolicy = c.contains(.cpp_angle_include_policy)
                cpp_angle_include_policy = try c.decodeIfPresent(String.self, forKey: .cpp_angle_include_policy)
            }
        }
        let w = try JSONDecoder().decode(Contract.self, from: data)
        guard w.projection == "lexical-source-imports", w.relationship_kind == "lexical-import",
              w.evidence_precision == "exact-import-source-range",
              w.resolution_domain == "declared-catalog-candidates",
              w.extractor == "franken-markdown-d6fbd1d5/import-statements-v10",
              w.extraction_policy == "rust-inline-modules-file-includes-use-tree-js-literal-loads-python-cpp-go-java-v10",
              ["fcb-closed-catalog-imports-v13", "fcb-closed-catalog-imports-v14",
               "fcb-closed-catalog-imports-v15", "fcb-closed-catalog-imports-v16", "fcb-closed-catalog-imports-v17",
               "fcb-closed-catalog-imports-v18", "fcb-closed-catalog-imports-v19", "fcb-closed-catalog-imports-v20", "fcb-closed-catalog-imports-v21", "fcb-closed-catalog-imports-v22"].contains(w.resolver),
              !w.compiler_resolved, !w.semantic_complete else { throw AtlasSavedError.invalidResponse }
        if ["fcb-closed-catalog-imports-v15", "fcb-closed-catalog-imports-v16", "fcb-closed-catalog-imports-v17",
            "fcb-closed-catalog-imports-v18", "fcb-closed-catalog-imports-v19", "fcb-closed-catalog-imports-v20", "fcb-closed-catalog-imports-v21", "fcb-closed-catalog-imports-v22"].contains(w.resolver) {
            guard w.cpp_angle_include_policy == "project-root-and-include-exact-candidates-v1" else {
                throw AtlasSavedError.invalidResponse
            }
        } else {
            guard !w.hasAngleIncludePolicy else { throw AtlasSavedError.invalidResponse }
            guard w.links?.contains(where: \.requiresProjectIncludeResolver) != true,
                  w.relationship?.requiresProjectIncludeResolver != true else { throw AtlasSavedError.invalidResponse }
        }
        // Both inventory rows and independent reader receipts require the
        // configuration-aware resolver before accepting these new claims.
        if !["fcb-closed-catalog-imports-v16", "fcb-closed-catalog-imports-v17", "fcb-closed-catalog-imports-v18", "fcb-closed-catalog-imports-v19", "fcb-closed-catalog-imports-v20", "fcb-closed-catalog-imports-v21", "fcb-closed-catalog-imports-v22"].contains(w.resolver) {
            guard w.links?.contains(where: \.requiresTypeScriptConfigResolver) != true,
                  w.relationship?.requiresTypeScriptConfigResolver != true else { throw AtlasSavedError.invalidResponse }
        }
        if !["fcb-closed-catalog-imports-v21", "fcb-closed-catalog-imports-v22"].contains(w.resolver) {
            guard w.links?.contains(where: { $0.resolution_basis == "go-local-replacement-package-candidate" }) != true,
                  w.relationship?.resolution_basis != "go-local-replacement-package-candidate" else {
                throw AtlasSavedError.invalidResponse
            }
        }
        if w.resolver != "fcb-closed-catalog-imports-v22" {
            guard w.links?.contains(where: { workspaceBases.contains($0.resolution_basis) }) != true,
                  w.relationship.map({ workspaceBases.contains($0.resolution_basis) }) != true else {
                throw AtlasSavedError.invalidResponse
            }
        }
        if !["fcb-closed-catalog-imports-v20", "fcb-closed-catalog-imports-v21", "fcb-closed-catalog-imports-v22"].contains(w.resolver) {
            guard w.links?.contains(where: { cargoLibraryBases.contains($0.resolution_basis) }) != true,
                  w.relationship.map({ cargoLibraryBases.contains($0.resolution_basis) }) != true else {
                throw AtlasSavedError.invalidResponse
            }
        }
        if !["fcb-closed-catalog-imports-v18", "fcb-closed-catalog-imports-v19", "fcb-closed-catalog-imports-v20", "fcb-closed-catalog-imports-v21", "fcb-closed-catalog-imports-v22"].contains(w.resolver) {
            guard w.links?.contains(where: \.requiresPackageResolver) != true,
                  w.relationship?.requiresPackageResolver != true else { throw AtlasSavedError.invalidResponse }
        }
    }

    /// Check the declared v15 spelling; the host alone looks up catalog targets.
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

    static func clear(_ json: String?, identity: AtlasSavedIdentity, generation: UInt64) throws {
        let data = try AtlasSavedWire.admit(json, handle: identity.owner, command: "imports-clear", identity: identity)
        guard generation > 0,
              let object = try JSONSerialization.jsonObject(with: data) as? [String: Any],
              object["accepted_import_generation"] is NSNull,
              (object["last_import_attempt"] as? String).flatMap(AtlasReaderWire.integer) == generation,
              object["retained_links"] as? String == "0" else { throw AtlasSavedError.invalidResponse }
    }
}

struct AtlasSavedImportRange: Decodable, Sendable, Equatable {
    let start, end: UInt64
    var contextStart: UInt64 { start > 128 ? start - 128 : 0 }
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        start = try c.decode(AtlasSavedNumber.self, forKey: .start).value
        end = try c.decode(AtlasSavedNumber.self, forKey: .end).value
        guard start < end, end <= AtlasSavedImportWire.maximumMemberBytes else { throw AtlasSavedError.invalidResponse }
    }
    enum CodingKeys: CodingKey { case start, end }
}

enum AtlasSavedImportDirection: String, CaseIterable, Identifiable, Sendable {
    case all, outgoing, incoming, dependencies, dependents, cycle
    var id: String { rawValue }
    var code: UInt64 {
        switch self {
        case .all: return 0; case .outgoing: return 1; case .incoming: return 2
        case .dependencies: return 3; case .dependents: return 4; case .cycle: return 5
        }
    }
    var isGraph: Bool { self == .dependencies || self == .dependents || self == .cycle }
    var label: String {
        switch self {
        case .all: return "All imports"; case .outgoing: return "Outgoing"; case .incoming: return "Imported by"
        case .dependencies: return "Dependencies"; case .dependents: return "Dependents"; case .cycle: return "Import cycle"
        }
    }
    var selectionLabel: String {
        switch self {
        case .all: return "All imports"; case .outgoing: return "Imports declared in"; case .incoming: return "Imports targeting"
        case .dependencies: return "Dependencies reachable from"; case .dependents: return "Dependents reaching"
        case .cycle: return "Import cycle containing"
        }
    }
}

struct AtlasSavedImportGraph: Sendable, Equatable {
    let nodes, edges, omitted, reachable: UInt64
    let hasCycle: Bool
}

struct AtlasSavedImport: Decodable, Sendable, Identifiable {
    let id, sourceMember, sourceFile, sourceRevision, sourceBytes, sourceOccurrence: UInt64
    let sourceDigest: String
    let sourcePath: AtlasSavedPath
    let evidence, specifier: AtlasSavedImportRange
    let language, kind, destination, resolution, resolutionBasis: String
    let targetMember, targetFile, targetRevision, targetBytes: UInt64?
    let targetDigest: String?
    let targetPath: AtlasSavedPath?
    let graphDepth: UInt64?

    var canOpenTarget: Bool { resolution == "captured" }
    var label: String {
        switch kind {
        case "rust-module": return "Rust module declaration"
        case "rust-include": return "Rust include! file candidate"
        case "rust-include-str": return "Rust include_str! text candidate"
        case "rust-include-bytes": return "Rust include_bytes! data candidate"
        case "rust-path-module": return "Rust path module declaration"
        case "rust-use": return "Rust use statement"
        case "python-import": return "Python import statement"
        case "python-from": return "Python from-import statement"
        case "go-import": return "Go package import"
        case "java-import": return "Java type import"
        case "java-static-import": return "Java static member import"
        case "cpp-quoted-include": return "Quoted C/C++ include"
        case "cpp-angle-include": return "Angle C/C++ include"
        case "cpp-computed-include": return "Unresolved computed C/C++ include"
        case "javascript-export": return "Re-export statement"
        case "javascript-require": return "Bare require() candidate (binding not resolved)"
        case "javascript-dynamic-import": return "Literal import() expression"
        default: return "Import statement"
        }
    }
    var resolutionLabel: String {
        if let label = AtlasSavedImportWire.workspaceLabel(basis: resolutionBasis, resolution: resolution) { return label }
        if resolutionBasis == "javascript-package-context-unavailable" { return "Captured package.json context is unavailable or unsupported" }
        if resolutionBasis == "javascript-package-unmodeled" { return "Package mapping requires configuration outside the captured resolver's scope" }
        if resolutionBasis == "javascript-package-export-blocked" { return "Captured package exports do not expose this entry" }
        if AtlasSavedImportWire.packageCandidateBases.contains(resolutionBasis) {
            let context: String
            switch resolutionBasis {
            case "javascript-package-target": context = "captured package exports or private import mapping"
            case "javascript-package-field-candidate": context = "declared package entry fields"
            default: context = "explicit package subpath"
            }
            let outcome: String
            switch resolution {
            case "captured": outcome = "Captured package source candidate"
            case "unavailable": outcome = "Package source candidate recorded without source bytes"
            case "missing": outcome = "Declared package target is absent from the captured catalog"
            default: outcome = "Several package source candidates remain; no target selected"
            }
            return outcome + "; " + context + "; runtime binding is not resolved"
        }
        if resolutionBasis == "rust-dependency-context-unavailable" { return "Captured Cargo path dependency context is unavailable or unsupported" }
        if resolutionBasis == "go-module-context-unavailable" { return "Captured go.mod context is unavailable or unsupported" }
        if resolutionBasis == "typescript-config-context-unavailable" { return "Captured tsconfig.json context is unavailable or unsupported" }
        if resolutionBasis == "typescript-config-pattern-ambiguous" { return "Several TypeScript alias patterns match; no target selected" }
        if ["typescript-config-path-candidate", "typescript-base-url-candidate"].contains(resolutionBasis) {
            let context = resolutionBasis == "typescript-base-url-candidate" ? "explicit legacy baseUrl" : "captured tsconfig paths"
            return (canOpenTarget ? "Captured TypeScript source candidate" : "TypeScript source candidate recorded without source bytes")
                + "; " + context + "; compiler binding is not resolved"
        }
        if resolutionBasis == "go-nested-module-boundary" { return "Import crosses a nested Go module; no target selected" }
        if resolutionBasis == "unresolved-java-wildcard" { return "Java on-demand import; no individual source target selected" }
        if resolutionBasis == "rust-use-inline-module-candidate" { return "Captured source containing the inline module; module position is not identified" }
        if resolutionBasis == "java-source-file-candidate" || resolutionBasis == "java-enclosing-type-candidate" {
            let type = resolutionBasis == "java-enclosing-type-candidate" ? "Enclosing Java type candidate" : "Java source-file candidate"
            return type + (canOpenTarget ? " captured" : " recorded without source bytes")
                + "; declarations and classpath are not resolved"
        }
        if resolutionBasis == "python-absolute-module-candidate" {
            return (canOpenTarget ? "Captured Python source-file candidate" : "Python source-file candidate recorded without source bytes")
                + "; runtime import binding is not resolved"
        }
        if resolutionBasis == "cpp-project-include-candidate" {
            return (canOpenTarget ? "Captured project header candidate" : "Project header candidate recorded without source bytes")
                + "; project root or include/ path; compiler search paths are not resolved"
        }
        if resolutionBasis == "go-local-replacement-package-candidate" {
            return canOpenTarget ? "Captured Go package file in a local go.mod replacement"
                : "Go package file in a local go.mod replacement recorded without source bytes"
        }
        if resolutionBasis == "go-module-package-file-candidate" {
            let availability = canOpenTarget ? "Captured representative Go package file" : "Representative Go package file has no captured bytes"
            return availability + "; build constraints are not evaluated"
        }
        if AtlasSavedImportWire.cargoLibraryBases.contains(resolutionBasis) {
            let location = resolutionBasis == "rust-package-library-prefix-candidate"
                ? "Containing module in this target’s Cargo library" : "This target’s Cargo library source"
            return location + (canOpenTarget ? " captured" : " recorded without source bytes")
        }
        if ["rust-path-dependency-file-candidate", "rust-path-dependency-prefix-candidate"].contains(resolutionBasis) {
            let candidate = resolutionBasis == "rust-path-dependency-prefix-candidate"
                ? "Containing module in Cargo path dependency" : "Cargo path dependency source candidate"
            return candidate + (canOpenTarget ? " captured" : " recorded without source bytes")
                + "; compiler resolution is not evaluated"
        }
        let modulePrefix = resolutionBasis == "rust-use-module-prefix-candidate"
        switch resolution {
        case "captured": return modulePrefix ? "Captured containing-module candidate" : "Captured catalog target candidate"
        case "unavailable": return modulePrefix ? "Containing-module candidate recorded without source bytes"
            : "Target recorded without source bytes"
        case "missing": return "No target in the saved manifest"
        case "ambiguous": return resolutionBasis == "ambiguous-rust-crate-root"
            ? "Several crate roots are possible; no target was selected" : "Several catalog targets are possible"
        case "external": return "External specifier"
        default: return "No supported catalog target established"
        }
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        func number(_ key: CodingKeys) throws -> UInt64 { try c.decode(AtlasSavedNumber.self, forKey: key).value }
        func optionalNumber(_ key: CodingKeys) throws -> UInt64? {
            guard c.contains(key) else { throw AtlasSavedError.invalidResponse }
            return try c.decodeIfPresent(AtlasSavedNumber.self, forKey: key)?.value
        }
        id = try number(.link_id); sourceMember = try number(.source_member)
        sourceFile = try number(.source_file_id); sourceRevision = try number(.source_revision)
        sourceBytes = try number(.source_bytes); sourceOccurrence = try number(.source_link_id)
        sourceDigest = try c.decode(String.self, forKey: .source_digest)
        sourcePath = try c.decode(AtlasSavedPath.self, forKey: .source_path)
        evidence = try c.decode(AtlasSavedImportRange.self, forKey: .evidence_range)
        specifier = try c.decode(AtlasSavedImportRange.self, forKey: .specifier_range)
        language = try c.decode(String.self, forKey: .language)
        kind = try c.decode(String.self, forKey: .lexical_import_kind)
        destination = try c.decode(String.self, forKey: .destination)
        resolution = try c.decode(String.self, forKey: .resolution)
        resolutionBasis = try c.decode(String.self, forKey: .resolution_basis)
        targetMember = try optionalNumber(.target_member); targetFile = try optionalNumber(.target_file_id)
        targetRevision = try optionalNumber(.target_revision); targetBytes = try optionalNumber(.target_bytes)
        guard c.contains(.target_digest), c.contains(.target_path) else { throw AtlasSavedError.invalidResponse }
        targetDigest = try c.decodeIfPresent(String.self, forKey: .target_digest)
        targetPath = try c.decodeIfPresent(AtlasSavedPath.self, forKey: .target_path)
        graphDepth = try c.decodeIfPresent(AtlasSavedNumber.self, forKey: .graph_depth)?.value
        let kinds: [String]
        switch language {
        case "rust": kinds = ["rust-module", "rust-use", "rust-path-module", "rust-include", "rust-include-str", "rust-include-bytes"]
        case "python": kinds = ["python-import", "python-from"]
        case "go": kinds = ["go-import"]
        case "java": kinds = ["java-import", "java-static-import"]
        case "cpp": kinds = ["cpp-quoted-include", "cpp-angle-include", "cpp-computed-include"]
        case "javascript", "typescript", "jsx", "tsx":
            kinds = ["javascript-import", "javascript-export", "javascript-require", "javascript-dynamic-import"]
        default: throw AtlasSavedError.invalidResponse
        }
        guard id > 0, id <= AtlasSavedImportWire.maximumLinks, sourceMember < 65_536,
              sourceFile == sourceMember + 1, sourceRevision == sourceFile, sourceOccurrence > 0,
              sourcePath.isMember, AtlasSavedWire.digest(sourceDigest),
              sourceBytes <= AtlasSavedImportWire.maximumMemberBytes, evidence.end <= sourceBytes,
              specifier.start >= evidence.start, specifier.end <= evidence.end,
              !destination.isEmpty, destination.utf8.count <= 1024, kinds.contains(kind),
              ["captured", "unavailable", "missing", "ambiguous", "external", "unresolved"].contains(resolution),
              (["exact-relative-path", "unique-relative-module-candidate", "typescript-source-extension-candidate",
               "typescript-config-path-candidate", "typescript-base-url-candidate", "typescript-config-context-unavailable",
               "typescript-config-pattern-ambiguous", "rust-path-attribute-candidate", "rust-include-file-candidate", "rust-module-file-candidate",
               "rust-use-module-file-candidate", "rust-use-module-prefix-candidate", "rust-use-inline-module-candidate", "ambiguous-rust-crate-root",
               "rust-path-dependency-file-candidate", "rust-path-dependency-prefix-candidate", "rust-dependency-context-unavailable",
               "python-relative-module-candidate", "python-absolute-module-candidate", "cpp-source-relative-include-candidate", "cpp-project-include-candidate",
               "go-module-package-file-candidate", "go-local-replacement-package-candidate", "go-module-context-unavailable", "go-nested-module-boundary",
               "java-source-file-candidate", "java-enclosing-type-candidate", "unresolved-java-wildcard",
               "unresolved-cpp-include", "unresolved-rust-use", "external-specifier",
               "unsupported-specifier", "no-catalog-target", "ambiguous-catalog-target"] + AtlasSavedImportWire.packageBases
                    + AtlasSavedImportWire.workspaceBases + AtlasSavedImportWire.cargoLibraryBases).contains(resolutionBasis) else {
            throw AtlasSavedError.invalidResponse
        }
        let fileInclude = ["rust-include", "rust-include-str", "rust-include-bytes"].contains(kind)
        if (resolutionBasis == "rust-include-file-candidate" && !fileInclude)
            || (fileInclude && !["rust-include-file-candidate", "no-catalog-target", "unsupported-specifier"].contains(resolutionBasis)) {
            throw AtlasSavedError.invalidResponse
        }
        if resolutionBasis == "rust-path-attribute-candidate" && (language != "rust" || kind != "rust-path-module") {
            throw AtlasSavedError.invalidResponse
        }
        if kind == "rust-path-module" && !["rust-path-attribute-candidate", "no-catalog-target", "unsupported-specifier"].contains(resolutionBasis) {
            throw AtlasSavedError.invalidResponse
        }
        if ["rust-use-module-file-candidate", "rust-use-module-prefix-candidate", "rust-use-inline-module-candidate", "ambiguous-rust-crate-root",
            "rust-path-dependency-file-candidate", "rust-path-dependency-prefix-candidate", "rust-dependency-context-unavailable",
            "rust-package-library-file-candidate", "rust-package-library-prefix-candidate"]
            .contains(resolutionBasis) && (language != "rust" || kind != "rust-use") {
            throw AtlasSavedError.invalidResponse
        }
        if resolutionBasis == "python-relative-module-candidate" && (language != "python" || kind != "python-from") {
            throw AtlasSavedError.invalidResponse
        }
        if resolutionBasis == "python-absolute-module-candidate" && (language != "python" || destination.hasPrefix(".")) {
            throw AtlasSavedError.invalidResponse
        }
        if (resolutionBasis == "typescript-source-extension-candidate" || AtlasSavedImportWire.typeScriptConfigBases.contains(resolutionBasis))
            && !["typescript", "tsx"].contains(language) {
            throw AtlasSavedError.invalidResponse
        }
        if (AtlasSavedImportWire.packageBases + AtlasSavedImportWire.workspaceBases).contains(resolutionBasis)
            && !["javascript", "typescript", "jsx", "tsx"].contains(language) {
            throw AtlasSavedError.invalidResponse
        }
        if ["javascript", "typescript", "jsx", "tsx"].contains(language)
            && !(["exact-relative-path", "unique-relative-module-candidate", "typescript-source-extension-candidate", "external-specifier",
                "unsupported-specifier", "no-catalog-target", "ambiguous-catalog-target"] + AtlasSavedImportWire.typeScriptConfigBases
                    + AtlasSavedImportWire.packageBases + AtlasSavedImportWire.workspaceBases).contains(resolutionBasis) {
            throw AtlasSavedError.invalidResponse
        }
        if language == "python" && !["python-relative-module-candidate", "python-absolute-module-candidate", "external-specifier",
            "unsupported-specifier", "no-catalog-target", "ambiguous-catalog-target"].contains(resolutionBasis) {
            throw AtlasSavedError.invalidResponse
        }
        if ["cpp-source-relative-include-candidate", "cpp-project-include-candidate", "unresolved-cpp-include"].contains(resolutionBasis)
            && language != "cpp" { throw AtlasSavedError.invalidResponse }
        if language == "cpp" {
            let allowed: [String]
            switch kind {
            case "cpp-quoted-include": allowed = ["cpp-source-relative-include-candidate", "no-catalog-target", "unsupported-specifier"]
            case "cpp-angle-include": allowed = ["cpp-project-include-candidate", "ambiguous-catalog-target", "external-specifier", "unsupported-specifier"]
            default: allowed = ["unresolved-cpp-include"]
            }
            guard allowed.contains(resolutionBasis) else { throw AtlasSavedError.invalidResponse }
        }
        let goBases = ["go-module-package-file-candidate", "go-local-replacement-package-candidate", "go-module-context-unavailable", "go-nested-module-boundary"]
        if (goBases.contains(resolutionBasis) && language != "go")
            || (language == "go" && !(goBases + ["external-specifier", "unsupported-specifier", "no-catalog-target"]).contains(resolutionBasis)) {
            throw AtlasSavedError.invalidResponse
        }
        let javaBases = ["java-source-file-candidate", "java-enclosing-type-candidate", "unresolved-java-wildcard"]
        if (javaBases.contains(resolutionBasis) && language != "java")
            || (language == "java" && !(javaBases + ["unsupported-specifier", "no-catalog-target", "ambiguous-catalog-target"]).contains(resolutionBasis))
            || (resolutionBasis == "unresolved-java-wildcard" && kind != "java-import") {
            throw AtlasSavedError.invalidResponse
        }
        let acceptedBases: [String]
        switch resolution {
        case "captured", "unavailable": acceptedBases = ["exact-relative-path", "unique-relative-module-candidate", "typescript-source-extension-candidate",
            "typescript-config-path-candidate", "typescript-base-url-candidate",
            "rust-path-attribute-candidate", "rust-include-file-candidate", "rust-module-file-candidate", "rust-use-module-file-candidate", "rust-use-module-prefix-candidate", "rust-use-inline-module-candidate",
            "rust-path-dependency-file-candidate", "rust-path-dependency-prefix-candidate",
            "python-relative-module-candidate", "python-absolute-module-candidate",
            "cpp-source-relative-include-candidate", "cpp-project-include-candidate", "go-module-package-file-candidate", "go-local-replacement-package-candidate",
            "java-source-file-candidate", "java-enclosing-type-candidate"] + AtlasSavedImportWire.packageCandidateBases
            + AtlasSavedImportWire.workspaceCandidateBases + AtlasSavedImportWire.cargoLibraryBases
        case "missing": acceptedBases = ["no-catalog-target", "javascript-workspace-package-missing"]
            + AtlasSavedImportWire.packageCandidateBases + AtlasSavedImportWire.workspaceCandidateBases
        case "ambiguous": acceptedBases = ["ambiguous-catalog-target", "ambiguous-rust-crate-root", "typescript-config-pattern-ambiguous"]
            + AtlasSavedImportWire.packageCandidateBases + AtlasSavedImportWire.workspaceCandidateBases
            + ["javascript-workspace-package-ambiguous"]
        case "external": acceptedBases = ["external-specifier"]
        default: acceptedBases = ["unsupported-specifier", "unresolved-rust-use", "unresolved-cpp-include", "rust-dependency-context-unavailable",
            "go-module-context-unavailable", "go-nested-module-boundary", "unresolved-java-wildcard", "typescript-config-context-unavailable"]
            + AtlasSavedImportWire.packageUnresolvedBases + AtlasSavedImportWire.workspaceUnresolvedBases
        }
        guard acceptedBases.contains(resolutionBasis) else { throw AtlasSavedError.invalidResponse }
        if AtlasSavedImportWire.typeScriptConfigBases.contains(resolutionBasis) {
            guard AtlasSavedImportWire.acceptsTypeScriptConfigDestination(destination) else { throw AtlasSavedError.invalidResponse }
        }
        if AtlasSavedImportWire.packageBases.contains(resolutionBasis) {
            guard AtlasSavedImportWire.acceptsPackageDestination(destination) else { throw AtlasSavedError.invalidResponse }
        }
        if AtlasSavedImportWire.workspaceBases.contains(resolutionBasis) {
            guard !destination.hasPrefix("#"), AtlasSavedImportWire.acceptsPackageDestination(destination) else {
                throw AtlasSavedError.invalidResponse
            }
        }
        if resolution == "captured" || resolution == "unavailable" {
            guard let targetMember, targetMember < 65_536, targetFile == targetMember + 1,
                  targetPath?.isMember == true else { throw AtlasSavedError.invalidResponse }
        } else {
            guard targetMember == nil, targetFile == nil, targetPath == nil else { throw AtlasSavedError.invalidResponse }
        }
        if resolution == "captured" {
            guard targetRevision == targetFile, let targetDigest, AtlasSavedWire.digest(targetDigest),
                  let targetBytes, targetBytes <= AtlasSavedWire.memberBytes else { throw AtlasSavedError.invalidResponse }
        } else {
            guard targetRevision == nil, targetDigest == nil, targetBytes == nil else { throw AtlasSavedError.invalidResponse }
        }
        if kind == "cpp-angle-include"
            && ["cpp-project-include-candidate", "ambiguous-catalog-target"].contains(resolutionBasis) {
            guard AtlasSavedImportWire.acceptsProjectIncludeDestination(destination) else {
                throw AtlasSavedError.invalidResponse
            }
            if resolutionBasis == "cpp-project-include-candidate" {
                let spelling = Array(destination.utf8)
                guard let targetPath,
                      targetPath.bytes == spelling || targetPath.bytes == Array("include/".utf8) + spelling else {
                    throw AtlasSavedError.invalidResponse
                }
            }
        }
        if resolutionBasis == "rust-use-inline-module-candidate" {
            guard resolution == "captured", targetMember == sourceMember, targetFile == sourceFile,
                  targetRevision == sourceRevision, targetDigest == sourceDigest, targetBytes == sourceBytes,
                  targetPath?.bytes == sourcePath.bytes else { throw AtlasSavedError.invalidResponse }
        }
    }
    func matches(_ other: Self) -> Bool {
        id == other.id && sourceMember == other.sourceMember && sourceFile == other.sourceFile
            && sourceRevision == other.sourceRevision && sourceDigest == other.sourceDigest
            && sourcePath.bytes == other.sourcePath.bytes && sourceBytes == other.sourceBytes
            && sourceOccurrence == other.sourceOccurrence && evidence == other.evidence && specifier == other.specifier
            && language == other.language && kind == other.kind && destination.utf8.elementsEqual(other.destination.utf8)
            && resolution == other.resolution && resolutionBasis == other.resolutionBasis
            && targetMember == other.targetMember && targetFile == other.targetFile
            && targetPath?.bytes == other.targetPath?.bytes && targetRevision == other.targetRevision
            && targetDigest == other.targetDigest && targetBytes == other.targetBytes
    }
    func matches(_ member: AtlasSavedMember, side: AtlasSavedLinkSide) -> Bool {
        guard member.captured else { return false }
        if side == .evidence {
            return member.id == sourceMember && member.file == sourceFile && member.digest == sourceDigest
                && member.path.bytes == sourcePath.bytes && member.observedBytes == sourceBytes
        }
        return canOpenTarget && member.id == targetMember && member.file == targetFile
            && member.digest == targetDigest && member.path.bytes == targetPath?.bytes && member.observedBytes == targetBytes
    }
    enum CodingKeys: CodingKey {
        case link_id, source_member, source_file_id, source_revision, source_digest, source_path, source_bytes,
             source_link_id, evidence_range, specifier_range, language, lexical_import_kind, destination,
             resolution, resolution_basis, target_member, target_file_id, target_revision, target_digest, target_path, target_bytes,
             graph_depth
    }
}

struct AtlasSavedImports: Sendable {
    let id = UUID()
    let resolver: String
    let identity: AtlasSavedIdentity
    let generation: UInt64
    let direction: AtlasSavedImportDirection
    let graph: AtlasSavedImportGraph?
    let member: UInt64?
    let start, limit, matching: UInt64
    let links: [AtlasSavedImport]
    let next: UInt64?
    let complete, truncated: Bool
    let sources, scanned, unavailable, unsupported, sourceLimited, diagnosticSources, diagnostics, retained, seen: UInt64
    let sourceBytes, readCalls, peakSourceBytes, maxLinks, maxSourceBytes: UInt64

    func matchesInventory(_ other: Self) -> Bool {
        resolver == other.resolver && identity == other.identity && generation == other.generation && direction == other.direction && member == other.member
            && graph == other.graph
            && complete == other.complete && truncated == other.truncated && matching == other.matching
            && sources == other.sources && scanned == other.scanned && unavailable == other.unavailable
            && unsupported == other.unsupported && sourceLimited == other.sourceLimited
            && diagnosticSources == other.diagnosticSources && diagnostics == other.diagnostics
            && retained == other.retained && seen == other.seen && sourceBytes == other.sourceBytes
            && readCalls == other.readCalls && peakSourceBytes == other.peakSourceBytes
            && maxLinks == other.maxLinks && maxSourceBytes == other.maxSourceBytes
    }
    static func decode(_ json: String?, identity: AtlasSavedIdentity, generation: UInt64,
        direction: AtlasSavedImportDirection, member: UInt64?, start: UInt64, limit: UInt64, preparing: Bool = false) throws -> Self {
        let data = try AtlasSavedWire.admit(json, handle: identity.owner,
            command: preparing ? "imports-prepare" : "imports", identity: identity)
        do {
            try AtlasSavedImportWire.validateContract(data)
            let w = try JSONDecoder().decode(Wire.self, from: data)
            let sources = w.source_members.value, scanned = w.scanned_source_members.value
            let unavailable = w.unavailable_source_members.value, unsupported = w.unsupported_source_members.value
            let limited = w.source_limited_members.value, diagnostic = w.diagnostic_source_members.value
            let readsPerSource: UInt64 = w.resolver == "fcb-closed-catalog-imports-v22" ? 10
                : (w.resolver == "fcb-closed-catalog-imports-v17" ? 9
                    : (w.resolver == "fcb-closed-catalog-imports-v13" ? 2 : 3))
            let readsPerLink: UInt64 = w.resolver == "fcb-closed-catalog-imports-v22" ? 265 : 1
            guard generation > 0, w.import_generation.value == generation, w.direction == direction.rawValue,
                  w.completeness_scope == "parsed-source-imports-in-saved-manifest",
                  w.source_observation == "verified-saved-members",
                  w.filter_member?.value == member, (direction == .all) == (member == nil),
                  member == nil || member! < identity.members, (1...128).contains(limit),
                  w.offset.value == start, w.limit.value == limit,
                  sources <= identity.members, scanned <= min(sources, identity.captured),
                  unavailable <= sources, unsupported <= sources, limited <= sources, diagnostic <= scanned,
                  scanned + unavailable + unsupported + limited == sources,
                  w.parser_diagnostics.value >= diagnostic, (w.parser_diagnostics.value == 0) == (diagnostic == 0),
                  (1...AtlasSavedImportWire.maximumLinks).contains(w.max_links.value),
                  w.max_source_bytes.value <= AtlasSavedImportWire.maximumSourceBytes,
                  w.max_member_source_bytes.value == AtlasSavedImportWire.maximumMemberBytes,
                  w.retained_links.value <= w.max_links.value, w.links_seen.value >= w.retained_links.value,
                  w.matching_links.value <= w.retained_links.value, w.retained_source_payload_bytes.value == 0,
                  w.member_bytes_read.value <= w.max_source_bytes.value,
                  w.peak_source_bytes.value <= min(w.member_bytes_read.value, AtlasSavedImportWire.maximumMemberBytes),
                  // v14+ also admits one captured workspace manifest per source.
                  // v17 additionally admits up to eight captured TypeScript configs.
                  // v22 admits source + eight configs + importer, and each link
                  // can inspect eight ancestors, 256 members and a selected reload.
                  // Interrupted calls count even when no source bytes were read.
                  // Earlier resolvers keep their original read-count envelopes.
                  w.member_read_calls.value <= (readsPerSource * scanned + readsPerLink * w.retained_links.value + unsupported)
                    * AtlasSavedImportWire.maximumMemberReadCalls,
                  w.imports_complete == (identity.discoveryComplete && scanned == sources && diagnostic == 0 && !w.truncated),
                  start <= w.matching_links.value,
                  UInt64(w.links.count) <= min(limit, w.matching_links.value - start),
                  !w.links.isEmpty || start == w.matching_links.value else { throw AtlasSavedError.invalidResponse }
            let graph: AtlasSavedImportGraph?
            if direction.isGraph {
                guard w.graph_projection == "captured-import-candidates-v1",
                      let nodes = w.graph_nodes?.value, let edges = w.graph_edges?.value,
                      let omitted = w.graph_omitted_links?.value, let reachable = w.graph_reachable_files?.value,
                      let hasCycle = w.graph_has_cycle,
                      nodes > 0, nodes <= min(identity.members, 8193), edges <= 4096,
                      omitted <= w.retained_links.value, edges <= w.retained_links.value - omitted,
                      (edges == 0) == (w.retained_links.value == omitted),
                      nodes <= edges * 2 + 1, reachable < nodes, reachable <= edges,
                      w.matching_links.value <= w.retained_links.value - omitted,
                      !hasCycle || edges > 0,
                      (w.matching_links.value == 0) == (reachable == 0 && !hasCycle),
                      direction != .cycle || hasCycle == (w.matching_links.value > 0),
                      direction != .cycle || hasCycle || reachable == 0 else {
                    throw AtlasSavedError.invalidResponse
                }
                graph = AtlasSavedImportGraph(nodes: nodes, edges: edges, omitted: omitted,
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
                      link.targetMember == nil || link.targetMember! < identity.members,
                      direction != .all || link.id == start + UInt64(position) + 1,
                      direction != .outgoing || link.sourceMember == member,
                      direction != .incoming || link.targetMember == member else { throw AtlasSavedError.invalidResponse }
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
            let next = end < w.matching_links.value ? end : nil
            guard w.next_offset?.value == next else { throw AtlasSavedError.invalidResponse }
            return Self(resolver: w.resolver, identity: identity, generation: generation, direction: direction, graph: graph, member: member,
                start: start, limit: limit, matching: w.matching_links.value, links: w.links, next: next,
                complete: w.imports_complete, truncated: w.truncated, sources: sources, scanned: scanned,
                unavailable: unavailable, unsupported: unsupported, sourceLimited: limited, diagnosticSources: diagnostic,
                diagnostics: w.parser_diagnostics.value, retained: w.retained_links.value, seen: w.links_seen.value,
                sourceBytes: w.member_bytes_read.value, readCalls: w.member_read_calls.value,
                peakSourceBytes: w.peak_source_bytes.value, maxLinks: w.max_links.value, maxSourceBytes: w.max_source_bytes.value)
        } catch let error as AtlasSavedError { throw error }
        catch { throw AtlasSavedError.invalidResponse }
    }
    /// A path receipt must describe this exact accepted extraction inventory.
    func matchesCoverage(_ w: Wire) -> Bool {
        generation == w.import_generation.value && resolver == w.resolver
            && w.completeness_scope == "parsed-source-imports-in-saved-manifest"
            && w.source_observation == "verified-saved-members"
            && complete == w.imports_complete && truncated == w.truncated
            && sources == w.source_members.value && scanned == w.scanned_source_members.value
            && unavailable == w.unavailable_source_members.value && unsupported == w.unsupported_source_members.value
            && sourceLimited == w.source_limited_members.value && diagnosticSources == w.diagnostic_source_members.value
            && diagnostics == w.parser_diagnostics.value && retained == w.retained_links.value && seen == w.links_seen.value
            && sourceBytes == w.member_bytes_read.value && readCalls == w.member_read_calls.value
            && peakSourceBytes == w.peak_source_bytes.value && maxLinks == w.max_links.value
            && maxSourceBytes == w.max_source_bytes.value && w.retained_source_payload_bytes.value == 0
            && w.max_member_source_bytes.value == AtlasSavedImportWire.maximumMemberBytes
    }
    struct Wire: Decodable {
        let import_generation, offset, limit, matching_links: AtlasSavedNumber
        let direction, completeness_scope, source_observation, resolver: String
        let filter_member, next_offset: AtlasSavedNumber?
        let imports_complete, truncated: Bool
        let source_members, scanned_source_members, unavailable_source_members, unsupported_source_members: AtlasSavedNumber
        let source_limited_members, diagnostic_source_members, parser_diagnostics, retained_links, links_seen: AtlasSavedNumber
        let member_bytes_read, member_read_calls, peak_source_bytes, retained_source_payload_bytes: AtlasSavedNumber
        let max_links, max_source_bytes, max_member_source_bytes: AtlasSavedNumber
        let graph_projection: String?
        let graph_nodes, graph_edges, graph_omitted_links, graph_reachable_files: AtlasSavedNumber?
        let graph_has_cycle: Bool?
        let links: [AtlasSavedImport]
    }
}


/// Exact captured file identity used at the ends and joins of an import route.
struct AtlasSavedImportPathFile: Sendable, Equatable {
    let member: UInt64
    let path: AtlasSavedPath
    let bytes: UInt64
    let digest: String
    var file: UInt64 { member + 1 }

    init(_ member: AtlasSavedMember) throws {
        guard member.captured, let digest = member.digest else { throw AtlasSavedError.invalidInput }
        self.member = member.id; path = member.path; bytes = member.observedBytes; self.digest = digest
    }
    init(_ link: AtlasSavedImport, side: AtlasSavedLinkSide) throws {
        if side == .evidence {
            member = link.sourceMember; path = link.sourcePath; bytes = link.sourceBytes; digest = link.sourceDigest
        } else {
            guard link.canOpenTarget, let member = link.targetMember, let path = link.targetPath,
                  let bytes = link.targetBytes, let digest = link.targetDigest else { throw AtlasSavedError.invalidResponse }
            self.member = member; self.path = path; self.bytes = bytes; self.digest = digest
        }
    }
    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.member == rhs.member && lhs.path.bytes == rhs.path.bytes && lhs.bytes == rhs.bytes && lhs.digest == rhs.digest
    }
}

/// Hop-ordered evidence is separate from the sorted ordinary imports page.
struct AtlasSavedImportPath: Sendable, Identifiable {
    let id = UUID()
    let parent: AtlasSavedImports
    let source, target: AtlasSavedImportPathFile
    let nodes, edges, omitted: UInt64
    let found: Bool
    let hops: UInt64?
    let start, limit: UInt64
    let links: [AtlasSavedImport]
    let next: UInt64?
    var identity: AtlasSavedIdentity { parent.identity }
    var generation: UInt64 { parent.generation }

    var summary: String {
        let result: String
        if source.member == target.member {
            result = "The endpoints are the same captured file: zero hops. This is not evidence of a cycle."
        } else if let hops {
            result = "Shortest captured candidate path: \(hops) import \(hops == 1 ? "hop" : "hops")."
        } else {
            result = "No path was found between these files in the captured candidate projection."
        }
        return result + " Each import costs one hop; ties follow ascending file IDs and the first retained occurrence of each edge. "
            + "\(edges) distinct candidate edges in inventory; \(omitted) import occurrences excluded because they have no captured target. "
            + "Omitted or unparsed imports can change the result; compiler dependencies are not established."
    }
    func matchesRoute(_ other: Self) -> Bool {
        parent.id == other.parent.id && parent.matchesInventory(other.parent) && source == other.source && target == other.target
            && nodes == other.nodes && edges == other.edges && omitted == other.omitted && found == other.found && hops == other.hops
    }
    func validateContinuation(_ nextPage: Self) throws {
        guard matchesRoute(nextPage), next == nextPage.start, let last = links.last, let first = nextPage.links.first,
              try AtlasSavedImportPathFile(last, side: .target) == AtlasSavedImportPathFile(first, side: .evidence),
              Set(links.map(\.id)).isDisjoint(with: nextPage.links.map(\.id)),
              Set(links.map(\.sourceMember)).isDisjoint(with: nextPage.links.flatMap { [$0.sourceMember, $0.targetMember!] }) else {
            throw AtlasSavedError.invalidResponse
        }
    }
    static func decode(_ json: String?, parent: AtlasSavedImports, source: AtlasSavedImportPathFile,
        target: AtlasSavedImportPathFile, start: UInt64 = 0, limit: UInt64 = 64) throws -> Self {
        guard parent.generation > 0, source.member < parent.identity.members, target.member < parent.identity.members,
              (source.member == target.member) == (source.path.bytes == target.path.bytes),
              source.member != target.member || source == target,
              (1...128).contains(limit) else { throw AtlasSavedError.invalidInput }
        let data = try AtlasSavedWire.admit(json, handle: parent.identity.owner, command: "imports-path", identity: parent.identity)
        do {
            try AtlasSavedImportWire.validateContract(data)
            let w = try JSONDecoder().decode(AtlasSavedImports.Wire.self, from: data)
            let route = try JSONDecoder().decode(Wire.self, from: data)
            guard parent.matchesCoverage(w), w.direction == "path", w.filter_member == nil,
                  w.offset.value == start, w.limit.value == limit,
                  route.path_policy == "unit-hop-bfs-ascending-file-id-first-occurrence-v1",
                  w.graph_projection == "captured-import-candidates-v1",
                  w.graph_reachable_files == nil, w.graph_has_cycle == nil,
                  route.path_source_member.value == source.member, route.path_target_member.value == target.member,
                  route.path_source_file_id.value == source.file, route.path_target_file_id.value == target.file,
                  route.path_source_path.isMember, route.path_target_path.isMember,
                  route.path_source_path.bytes == source.path.bytes, route.path_target_path.bytes == target.path.bytes,
                  let nodes = w.graph_nodes?.value, let edges = w.graph_edges?.value, let omitted = w.graph_omitted_links?.value,
                  nodes > 0, nodes <= min(parent.identity.members, 8193), edges <= 4096,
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
            var ids = Set<UInt64>(), visited = Set<UInt64>(), files: [UInt64: AtlasSavedImportPathFile] = [:]
            var paths: [[UInt8]: UInt64] = [:], previous: AtlasSavedImportPathFile?
            for (position, link) in w.links.enumerated() {
                guard link.graphDepth == nil, link.canOpenTarget, link.id <= parent.retained,
                      ids.insert(link.id).inserted, link.sourceMember < parent.identity.members,
                      let targetMember = link.targetMember, targetMember < parent.identity.members else { throw AtlasSavedError.invalidResponse }
                let from = try AtlasSavedImportPathFile(link, side: .evidence)
                let to = try AtlasSavedImportPathFile(link, side: .target)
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
