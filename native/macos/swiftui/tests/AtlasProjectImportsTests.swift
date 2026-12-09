import Foundation

@main private enum AtlasProjectImportsTests {
    @MainActor private static func settled(_ model: AtlasProjectLinksModel) async {
        let deadline = ProcessInfo.processInfo.systemUptime + 10
        while model.busy && ProcessInfo.processInfo.systemUptime < deadline { await Task.yield() }
        precondition(!model.busy, "Relationship work did not drain")
    }
    private static func prepared(_ fixture: ProjectLinksFixture) async throws -> AtlasPreparedIndex {
        let worker = AtlasIndexedSearch(transport: fixture.index.transport)
        return try await Task.detached {
            try worker.prepare(root: "/project", cancellation: AtlasSearchCancellation(),
                access: AtlasSearchAccessLease(nil), progress: { _ in })
        }.value
    }
    private static func decode(_ value: [String: Any], index: AtlasPreparedIndex,
        direction: AtlasProjectLinkDirection = .all, path: [UInt8]? = nil) throws -> AtlasProjectLinksPage {
        try AtlasProjectLinksPage.decode(ProjectLinksFixture.json(value), index: index, generation: 1,
            command: "imports-page", direction: direction, path: path, projection: .imports)
    }
    private static func refuse(_ value: [String: Any], index: AtlasPreparedIndex) {
        do { _ = try decode(value, index: index); preconditionFailure("Malformed import authority admitted") }
        catch {}
    }
    private static func wire(_ index: AtlasPreparedIndex) throws {
        let valid = ProjectLinksFixture.importPage(owner: index.basis.owner, generation: 1, command: "imports-page")
        let page = try decode(valid, index: index)
        precondition(page.projection == .imports && page.complete && page.total == 70 && page.next == 64)
        let link = page.links[0]
        precondition(link.source.id == 3 && link.target?.id == 4 && link.block == nil
            && link.evidenceRange.start == 11 && link.evidenceRange.end == 21
            && link.evidenceLabel.contains("not compiler resolved") && link.canOpenTarget)
        precondition(page.summary.contains("does not establish compiler"), "Lexical completeness must stay qualified")
        let incoming = ProjectLinksFixture.importPage(owner: index.basis.owner, generation: 1,
            command: "imports-page", direction: .incoming, path: "src/child.rs")
        let incomingPage = try decode(incoming, index: index, direction: .incoming, path: Array("src/child.rs".utf8))
        precondition(incomingPage.total == 70 && incomingPage.filterFile == 4)

        for (key, value) in [
            ("schema", "fcb.atlas-links/1"), ("command", "links-page"), ("relationship_generation", "2"),
            ("projection", "compiler-imports"), ("relationship_kind", "parsed-markdown-link"),
            ("evidence_precision", "whole-captured-markdown-document"), ("extractor", "unknown"),
            ("resolver", "compiler"), ("extraction_policy", "all-languages"),
            ("extractor", "franken-markdown-d6fbd1d5/import-statements-v9"),
            ("extraction_policy", "rust-file-includes-use-tree-js-literal-loads-python-cpp-go-java-v9"),
            ("resolver", "fcb-closed-catalog-imports-v11"),
            ("source_bytes_read", "1"), ("read_calls", "1"), ("max_source_bytes", "131072"),
            ("max_source_bytes", "262144"),
            ("pending_source_files", "1"), ("retained_links", "71")
        ] {
            var bad = valid; bad[key] = value; refuse(bad, index: index)
        }
        for key in ["compiler_resolved", "semantic_complete"] {
            var bad = valid; bad[key] = true; refuse(bad, index: index)
            bad = valid; bad.removeValue(forKey: key); refuse(bad, index: index)
        }
        for (key, value) in [
            ("language", "python"), ("lexical_import_kind", "javascript-import"), ("resolution_basis", "external-specifier"),
            ("source_bytes", "1048577"), ("source_file_id", "5"), ("source_link_id", "0"), ("destination", "")
        ] {
            var bad = valid, rows = valid["links"] as! [[String: Any]]
            rows[0][key] = value; bad["links"] = rows; refuse(bad, index: index)
        }
        for range in [["start": "21", "end": "11"], ["start": "11", "end": "11"], ["start": "11", "end": "4097"]] {
            var bad = valid, rows = valid["links"] as! [[String: Any]]
            rows[0]["evidence_range"] = range; bad["links"] = rows; refuse(bad, index: index)
        }
        for range in [["start": "10", "end": "15"], ["start": "17", "end": "17"], ["start": "19", "end": "22"]] {
            var bad = valid, rows = valid["links"] as! [[String: Any]]
            rows[0]["specifier_range"] = range; bad["links"] = rows; refuse(bad, index: index)
        }
        var markdown = valid, rows = valid["links"] as! [[String: Any]]
        rows[0]["block_index"] = "0"; markdown["links"] = rows; refuse(markdown, index: index)

        for (resolution, basis) in [
            ("unresolved", "unresolved-rust-use"), ("external", "external-specifier"),
            ("missing", "no-catalog-target"), ("ambiguous", "ambiguous-catalog-target")
        ] {
            var value = valid, rows = valid["links"] as! [[String: Any]]
            for i in rows.indices {
                rows[i]["resolution"] = resolution; rows[i]["resolution_basis"] = basis
                for key in ["target_file_id", "target_path", "target_revision", "target_sha256", "target_bytes"] { rows[i][key] = NSNull() }
            }
            value["links"] = rows
            let admitted = try decode(value, index: index).links[0]
            precondition(!admitted.canOpenTarget && !admitted.evidenceLabel.isEmpty,
                "Unresolved imports retain exact readable evidence without manufacturing a target")
        }

        for side in [AtlasProjectLinkSide.evidence, .target] {
            let value = ProjectLinksFixture.importReceipt(owner: index.basis.owner, reader: 77,
                generation: 1, link: 1, side: side)
            func admit(_ value: [String: Any]) throws -> AtlasProjectLinkReaderReceipt {
                try AtlasProjectLinkReaderReceipt.decode(ProjectLinksFixture.json(value), index: index,
                    generation: 1, link: link, side: side, destination: 77)
            }
            func reject(_ value: [String: Any]) {
                do { _ = try admit(value); preconditionFailure("Changed import source evidence admitted") } catch {}
            }
            let receipt = try admit(value)
            precondition(receipt.initialOriginalOffset == (side == .evidence ? 11 : 0) && receipt.fragment == nil)
            precondition(receipt.info.identity.pathBytes == (side == .evidence ? link.source.path.bytes : link.target!.path.bytes))
            for (key, changed) in [
                ("initial_original_offset", "12"), ("source_sha256", String(repeating: "f", count: 64)),
                ("source_revision", "2"), ("reader_owner", "78"), ("additional_source_bytes_read", "1"),
                ("side", side == .evidence ? "target" : "evidence")
            ] {
                var bad = value; bad[key] = changed; reject(bad)
            }
            var bad = value; bad["source_reopened"] = true; reject(bad)
            bad = value; bad["compiler_resolved"] = true; reject(bad)
            bad = value; bad["evidence_range"] = ["start": "12", "end": "21"]; reject(bad)
            bad = value; bad["fragment_status"] = "resolved"; reject(bad)
            for key in ["destination", "source_link_id", "source_sha256", "resolution_basis"] {
                bad = value; var row = value["relationship"] as! [String: Any]
                row[key] = key == "source_link_id" ? "2" : "changed"
                bad["relationship"] = row; reject(bad)
            }
        }

        // Inline-module context is resolved by the engine and has no new wire
        // authority. Nested targets retain the exact source identity and range.
        for (destination, kind, basis) in [
            ("child", "rust-module", "rust-module-file-candidate"),
            ("self::child::Thing", "rust-use", "rust-use-module-prefix-candidate"),
            ("super::child::Thing", "rust-use", "rust-use-module-prefix-candidate")
        ] {
            var nested = valid, nestedRows = valid["links"] as! [[String: Any]]
            for i in nestedRows.indices {
                nestedRows[i]["destination"] = destination; nestedRows[i]["lexical_import_kind"] = kind
                nestedRows[i]["resolution_basis"] = basis
                nestedRows[i]["target_path"] = ProjectLinksFixture.path("src/outer/child.rs")
            }
            nested["links"] = nestedRows
            let candidate = try decode(nested, index: index).links[0]
            precondition(candidate.canOpenTarget && candidate.importEvidence?.kind == kind)
            precondition(candidate.target?.path.bytes == Array("src/outer/child.rs".utf8))
            precondition(candidate.source == link.source && candidate.evidenceRange == link.evidenceRange,
                "Nested module resolution must not replace retained source evidence")
        }

        // The other projection's envelope cannot be decoded by changing a command.
        var substituted = ProjectLinksFixture.page(owner: index.basis.owner, generation: 1, command: "imports-page")
        substituted["schema"] = "fcb.atlas-imports/1"; refuse(substituted, index: index)
    }


    /// Language support is accepted only with its declared evidence policy.
    /// Scripted envelopes exercise the native consumer; real-source extraction
    /// and original-byte navigation are covered by the Rust host/ABI fixtures.
    private static func pythonWire(_ index: AtlasPreparedIndex) throws {
        var value = ProjectLinksFixture.importPage(owner: index.basis.owner,
            generation: 1, command: "imports-page")
        var rows = value["links"] as! [[String: Any]]
        for i in rows.indices {
            rows[i]["language"] = "python"
            rows[i]["lexical_import_kind"] = "python-from"
            rows[i]["destination"] = ".worker"
            rows[i]["resolution_basis"] = "python-relative-module-candidate"
            rows[i]["source_path"] = ProjectLinksFixture.path("pkg/main.py")
            rows[i]["target_path"] = ProjectLinksFixture.path("pkg/worker.py")
        }
        value["links"] = rows
        let page = try decode(value, index: index), link = page.links[0]
        precondition(link.canOpenTarget && link.importEvidence?.language == "python")
        precondition(link.importEvidence?.kind == "python-from"
            && link.evidenceLabel.contains("Python from-import statement")
            && link.evidenceLabel.contains("not compiler resolved"))
        precondition(link.source.path.bytes == Array("pkg/main.py".utf8)
            && link.target?.path.bytes == Array("pkg/worker.py".utf8))

        for (key, wrong) in [
            ("language", "rust"), ("language", "swift"),
            ("lexical_import_kind", "python-import"),
            ("lexical_import_kind", "javascript-import"),
            ("resolution_basis", "rust-module-file-candidate"),
            ("resolution_basis", "unique-relative-module-candidate"),
            ("resolution_basis", "external-specifier")
        ] {
            var bad = value, changed = rows
            changed[0][key] = wrong; bad["links"] = changed
            refuse(bad, index: index)
        }
        for (key, oldPolicy) in [
            ("extractor", "franken-markdown-d6fbd1d5/import-statements-v1"),
            ("resolver", "fcb-closed-catalog-imports-v1"),
            ("extraction_policy", "rust-mod-use-and-js-static-import-export-v1")
        ] {
            var bad = value; bad[key] = oldPolicy
            refuse(bad, index: index)
        }

        for kind in ["python-import", "python-from"] {
            var candidate = value, candidateRows = rows
            for i in candidateRows.indices {
                candidateRows[i]["lexical_import_kind"] = kind
                candidateRows[i]["destination"] = "pkg.worker"
                candidateRows[i]["resolution_basis"] = "python-absolute-module-candidate"
                candidateRows[i]["target_path"] = ProjectLinksFixture.path("src/pkg/worker.py")
            }
            candidate["links"] = candidateRows
            let admitted = try decode(candidate, index: index).links[0]
            precondition(admitted.canOpenTarget && admitted.importEvidence?.kind == kind)
            precondition(admitted.target?.path.bytes == Array("src/pkg/worker.py".utf8)
                && admitted.label.contains("runtime import binding is not resolved"))
            for (key, wrong) in [("language", "rust"), ("lexical_import_kind", "rust-use"),
                ("destination", ".worker"), ("resolution_basis", "external-specifier")] {
                var bad = candidate, changed = candidateRows
                changed[0][key] = wrong; bad["links"] = changed; refuse(bad, index: index)
            }
            for resolution in ["external", "missing", "ambiguous", "unresolved"] {
                var bad = candidate, changed = candidateRows
                changed[0]["resolution"] = resolution
                for key in ["target_file_id", "target_path", "target_revision", "target_sha256", "target_bytes"] {
                    changed[0][key] = NSNull()
                }
                bad["links"] = changed; refuse(bad, index: index)
            }
            var old = candidate; old["resolver"] = "fcb-closed-catalog-imports-v7"
            refuse(old, index: index)
        }

        // Absolute names without a declared catalog candidate retain readable
        // evidence without granting runtime package or sys.path authority.
        var external = value, externalRows = rows
        for i in externalRows.indices {
            externalRows[i]["lexical_import_kind"] = "python-import"
            externalRows[i]["destination"] = "external.library"
            externalRows[i]["resolution"] = "external"
            externalRows[i]["resolution_basis"] = "external-specifier"
            for key in ["target_file_id", "target_path", "target_revision", "target_sha256", "target_bytes"] {
                externalRows[i][key] = NSNull()
            }
        }
        external["links"] = externalRows
        let absolute = try decode(external, index: index).links[0]
        precondition(!absolute.canOpenTarget && absolute.importEvidence?.kind == "python-import"
            && absolute.evidenceLabel.contains("Python import statement"))
        for (resolution, basis) in [("missing", "no-catalog-target"),
            ("ambiguous", "ambiguous-catalog-target"), ("unresolved", "unsupported-specifier")] {
            var unavailable = external, unavailableRows = externalRows
            for i in unavailableRows.indices {
                unavailableRows[i]["lexical_import_kind"] = "python-from"
                unavailableRows[i]["destination"] = ".worker"
                unavailableRows[i]["resolution"] = resolution
                unavailableRows[i]["resolution_basis"] = basis
            }
            unavailable["links"] = unavailableRows
            let unavailablePage = try decode(unavailable, index: index)
            precondition(unavailablePage.links.allSatisfy { !$0.canOpenTarget })
        }
    }

    private static func javaWire(_ index: AtlasPreparedIndex) throws {
        let original = ProjectLinksFixture.importPage(owner: index.basis.owner,
            generation: 1, command: "imports-page")
        for (kind, destination, basis) in [
            ("java-import", "example.Tool", "java-source-file-candidate"),
            ("java-import", "example.Tool.Nested", "java-enclosing-type-candidate"),
            ("java-static-import", "example.Tool.VALUE", "java-source-file-candidate"),
            ("java-static-import", "example.Tool.*", "java-source-file-candidate")
        ] {
            var value = original, rows = original["links"] as! [[String: Any]]
            for i in rows.indices {
                rows[i]["language"] = "java"; rows[i]["lexical_import_kind"] = kind
                rows[i]["destination"] = destination; rows[i]["resolution_basis"] = basis
                rows[i]["source_path"] = ProjectLinksFixture.path("src/main/java/app/Main.java")
                rows[i]["target_path"] = ProjectLinksFixture.path("src/main/java/example/Tool.java")
            }
            value["links"] = rows
            let link = try decode(value, index: index).links[0]
            precondition(link.canOpenTarget && link.importEvidence?.language == "java"
                && link.evidenceLabel.contains("not compiler resolved")
                && link.label.contains("classpath are not resolved"))
            precondition(link.evidenceLabel.contains(kind == "java-import" ? "Java type import" : "Java static member import"))
            if basis == "java-enclosing-type-candidate" { precondition(link.label.contains("enclosing Java type candidate")) }
            for (key, wrong) in [("language", "csharp"), ("lexical_import_kind", "go-import"),
                ("resolution_basis", "go-module-package-file-candidate"), ("resolution_basis", "external-specifier"),
                ("resolution_basis", "unresolved-java-wildcard"), ("resolution_basis", "ambiguous-catalog-target")] {
                var bad = value, changed = rows
                changed[0][key] = wrong; bad["links"] = changed; refuse(bad, index: index)
            }
            var wrongLanguage = value, changed = rows
            changed[0]["language"] = "rust"; changed[0]["lexical_import_kind"] = "rust-use"
            wrongLanguage["links"] = changed; refuse(wrongLanguage, index: index)
            for (key, old) in [("extractor", "franken-markdown-d6fbd1d5/import-statements-v6"),
                ("resolver", "fcb-closed-catalog-imports-v6"),
                ("extraction_policy", "rust-use-tree-js-literal-loads-python-cpp-go-v6")] {
                var bad = value; bad[key] = old; refuse(bad, index: index)
            }
            for state in ["unavailable", "uncaptured", "outside-capture-scope"] {
                var unavailable = value, changed = rows
                for i in changed.indices {
                    changed[i]["resolution"] = state
                    for key in ["target_revision", "target_sha256", "target_bytes"] { changed[i][key] = NSNull() }
                }
                unavailable["links"] = changed
                let unavailablePage = try decode(unavailable, index: index)
                precondition(unavailablePage.links.allSatisfy { !$0.canOpenTarget && $0.targetFile == 4 })
            }
        }
        for (resolution, basis) in [("unresolved", "unresolved-java-wildcard"),
            ("missing", "no-catalog-target"), ("ambiguous", "ambiguous-catalog-target")] {
            var value = original, rows = original["links"] as! [[String: Any]]
            for i in rows.indices {
                rows[i]["language"] = "java"; rows[i]["lexical_import_kind"] = "java-import"
                rows[i]["destination"] = resolution == "unresolved" ? "example.*" : "example.Tool"
                rows[i]["resolution"] = resolution; rows[i]["resolution_basis"] = basis
                for key in ["target_file_id", "target_path", "target_revision", "target_sha256", "target_bytes"] { rows[i][key] = NSNull() }
            }
            value["links"] = rows
            let edge = try decode(value, index: index).links[0]
            precondition(!edge.canOpenTarget && edge.targetFile == nil)
            if resolution == "unresolved" {
                precondition(edge.label.contains("on-demand import"))
                var staticWildcard = value, changed = rows
                changed[0]["lexical_import_kind"] = "java-static-import"
                staticWildcard["links"] = changed; refuse(staticWildcard, index: index)
            }
            rows[0]["target_file_id"] = "4"; rows[0]["target_path"] = ProjectLinksFixture.path("src/main/java/example/Tool.java")
            value["links"] = rows; refuse(value, index: index)
        }
    }

    private static func cargoDependencyWire(_ index: AtlasPreparedIndex) throws {
        for basis in ["rust-path-dependency-file-candidate", "rust-path-dependency-prefix-candidate"] {
            var value = ProjectLinksFixture.importPage(owner: index.basis.owner,
                generation: 1, command: "imports-page")
            // Repeated captured target manifests count toward the aggregate
            // parse budget, beyond the former one-manifest-per-source bound.
            value["parsed_module_bytes"] = "196608"
            var rows = value["links"] as! [[String: Any]]
            for i in rows.indices {
                rows[i]["language"] = "rust"; rows[i]["lexical_import_kind"] = "rust-use"
                rows[i]["destination"] = "dep_alias::model::Thing"
                rows[i]["resolution_basis"] = basis
                rows[i]["source_path"] = ProjectLinksFixture.path("app/src/main.rs")
                rows[i]["target_path"] = ProjectLinksFixture.path("dep/src/model.rs")
            }
            value["links"] = rows
            let page = try decode(value, index: index)
            precondition(page.links[0].canOpenTarget
                && page.links[0].label.contains("Cargo path dependency")
                && page.links[0].label.contains("compiler resolution is not evaluated"))
            for (key, wrong) in [("language", "go"), ("lexical_import_kind", "rust-module"),
                ("resolution", "external"), ("resolution_basis", "rust-dependency-context-unavailable")] {
                var bad = value, changed = rows
                changed[0][key] = wrong; bad["links"] = changed; refuse(bad, index: index)
            }
            var old = value; old["resolver"] = "fcb-closed-catalog-imports-v12"; refuse(old, index: index)
            for resolution in ["unavailable", "uncaptured", "outside-capture-scope"] {
                var withheld = value, changed = rows
                for i in changed.indices {
                    changed[i]["resolution"] = resolution
                    for key in ["target_revision", "target_sha256", "target_bytes"] { changed[i][key] = NSNull() }
                }
                withheld["links"] = changed
                let unavailable = try decode(withheld, index: index)
                precondition(!unavailable.links[0].canOpenTarget)
            }
            var unresolved = value, changed = rows
            for i in changed.indices {
                changed[i]["resolution"] = "unresolved"
                changed[i]["resolution_basis"] = "rust-dependency-context-unavailable"
                for key in ["target_file_id", "target_path", "target_revision", "target_sha256", "target_bytes"] {
                    changed[i][key] = NSNull()
                }
            }
            unresolved["links"] = changed
            let edge = try decode(unresolved, index: index).links[0]
            precondition(!edge.canOpenTarget && edge.label.contains("Cargo path dependency context"))
            changed[0]["target_file_id"] = "4"; changed[0]["target_path"] = ProjectLinksFixture.path("dep/src/model.rs")
            unresolved["links"] = changed; refuse(unresolved, index: index)
        }
    }

    private static func cargoWorkspaceMetadataWire(_ index: AtlasPreparedIndex) throws {
        var legacy = ProjectLinksFixture.importPage(owner: index.basis.owner,
            generation: 1, command: "imports-page")
        // Two scanned sources and 70 retained uses admit 72 manifests in v13.
        // Workspace inheritance adds at most one root manifest per source.
        legacy["parsed_module_bytes"] = String(72 * 65_536)
        let oldPage = try decode(legacy, index: index)
        precondition(oldPage.coverage.scanned == 2 && oldPage.coverage.linksSeen == 70
            && oldPage.coverage.moduleBytes == 72 * 65_536)
        var excessLegacy = legacy
        excessLegacy["parsed_module_bytes"] = String(72 * 65_536 + 1)
        refuse(excessLegacy, index: index)

        var workspace = excessLegacy
        workspace["resolver"] = "fcb-closed-catalog-imports-v14"
        var rows = workspace["links"] as! [[String: Any]]
        for i in rows.indices {
            rows[i]["language"] = "rust"; rows[i]["lexical_import_kind"] = "rust-use"
            rows[i]["destination"] = "dep_alias::Thing"
            rows[i]["resolution_basis"] = "rust-path-dependency-prefix-candidate"
            rows[i]["source_path"] = ProjectLinksFixture.path("crates/app/src/main.rs")
            rows[i]["target_path"] = ProjectLinksFixture.path("crates/dep/src/lib.rs")
        }
        workspace["links"] = rows
        let inherited = try decode(workspace, index: index)
        precondition(inherited.links[0].canOpenTarget
            && inherited.links[0].label.contains("Cargo path dependency"))
        workspace["parsed_module_bytes"] = String(74 * 65_536)
        let fullAllowance = try decode(workspace, index: index)
        precondition(fullAllowance.coverage.moduleBytes == 74 * 65_536)
        var excess = workspace
        excess["parsed_module_bytes"] = String(74 * 65_536 + 1)
        refuse(excess, index: index)
        var v15 = workspace; v15["resolver"] = "fcb-closed-catalog-imports-v15"
        v15["cpp_angle_include_policy"] = "project-root-and-include-exact-candidates-v1"
        let continuedAllowance = try decode(v15, index: index)
        precondition(continuedAllowance.coverage.moduleBytes == fullAllowance.coverage.moduleBytes)
        var v16 = v15; v16["resolver"] = "fcb-closed-catalog-imports-v16"
        let configAllowance = try decode(v16, index: index)
        precondition(configAllowance.coverage.moduleBytes == fullAllowance.coverage.moduleBytes)
        var inheritedConfig = v16; inheritedConfig["resolver"] = "fcb-closed-catalog-imports-v17"
        inheritedConfig["parsed_module_bytes"] = String(78 * 65_536)
        let ancestryAllowance = try decode(inheritedConfig, index: index)
        precondition(ancestryAllowance.coverage.moduleBytes == 78 * 65_536)
        inheritedConfig["parsed_module_bytes"] = String(78 * 65_536 + 1)
        refuse(inheritedConfig, index: index)
        var packages = inheritedConfig
        packages["resolver"] = "fcb-closed-catalog-imports-v18"
        packages["parsed_module_bytes"] = String(80 * 65_536)
        let packageAllowance = try decode(packages, index: index)
        precondition(packageAllowance.coverage.moduleBytes == 80 * 65_536)
        packages["parsed_module_bytes"] = String(80 * 65_536 + 1)
        refuse(packages, index: index)
        var unknown = workspace; unknown["resolver"] = "fcb-closed-catalog-imports-v23"
        refuse(unknown, index: index)

        // Enough retained uses make the per-manifest allowance exceed 32 MiB;
        // source and manifest parsing must still share the original total cap.
        var aggregate = workspace
        for key in ["links_seen", "retained_links", "matching_links"] { aggregate[key] = "4096" }
        let parseBytes = UInt64(aggregate["parsed_source_bytes"] as! String)!
        aggregate["parsed_module_bytes"] = String(33_554_432 - parseBytes)
        let bounded = try decode(aggregate, index: index)
        precondition(bounded.coverage.parseBytes + bounded.coverage.moduleBytes == 33_554_432)
        aggregate["parsed_module_bytes"] = String(33_554_433 - parseBytes)
        refuse(aggregate, index: index)
    }

    private static func goWire(_ index: AtlasPreparedIndex) throws {
        var value = ProjectLinksFixture.importPage(owner: index.basis.owner,
            generation: 1, command: "imports-page")
        value["parsed_module_bytes"] = "128"
        var rows = value["links"] as! [[String: Any]]
        for i in rows.indices {
            rows[i]["language"] = "go"; rows[i]["lexical_import_kind"] = "go-import"
            rows[i]["destination"] = "example.local/project/pkg"
            rows[i]["resolution_basis"] = "go-module-package-file-candidate"
            rows[i]["source_path"] = ProjectLinksFixture.path("main.go")
            rows[i]["target_path"] = ProjectLinksFixture.path("pkg/a.go")
        }
        value["links"] = rows
        let page = try decode(value, index: index)
        precondition(page.links[0].canOpenTarget && page.links[0].evidenceLabel.contains("Go package import")
            && page.links[0].label.contains("representative Go package file")
            && page.links[0].label.contains("build constraints are not evaluated"))
        var replacement = value, replacementRows = rows
        for i in replacementRows.indices {
            replacementRows[i]["resolution_basis"] = "go-local-replacement-package-candidate"
        }
        replacement["links"] = replacementRows
        replacement["resolver"] = "fcb-closed-catalog-imports-v21"
        replacement["cpp_angle_include_policy"] = "project-root-and-include-exact-candidates-v1"
        let replaced = try decode(replacement, index: index).links[0]
        precondition(replaced.canOpenTarget && replaced.label.contains("local go.mod replacement"))
        replacement["resolver"] = "fcb-closed-catalog-imports-v22"
        _ = try decode(replacement, index: index)
        replacement["resolver"] = "fcb-closed-catalog-imports-v20"
        refuse(replacement, index: index)
        for (key, wrong) in [("language", "rust"), ("lexical_import_kind", "rust-use"),
            ("resolution_basis", "python-relative-module-candidate"), ("resolution_basis", "ambiguous-catalog-target")] {
            var bad = value, changed = rows
            changed[0][key] = wrong; bad["links"] = changed; refuse(bad, index: index)
        }
        for bytes in ["4718593", "33554432", "18446744073709551615"] {
            var bad = value; bad["parsed_module_bytes"] = bytes; refuse(bad, index: index)
        }
        for (basis, label) in [("go-module-context-unavailable", "go.mod context"),
            ("go-nested-module-boundary", "nested Go module")] {
            var unresolved = value, changed = rows
            for i in changed.indices {
                changed[i]["resolution"] = "unresolved"; changed[i]["resolution_basis"] = basis
                for key in ["target_file_id", "target_path", "target_revision", "target_sha256", "target_bytes"] {
                    changed[i][key] = NSNull()
                }
            }
            unresolved["links"] = changed
            let edge = try decode(unresolved, index: index).links[0]
            precondition(!edge.canOpenTarget && edge.label.contains(label))
            changed[0]["target_file_id"] = "4"; changed[0]["target_path"] = ProjectLinksFixture.path("pkg/a.go")
            unresolved["links"] = changed; refuse(unresolved, index: index)
        }
    }

    /// Legacy quoted, angle and computed headers keep distinct evidence.
    private static func cppWire(_ index: AtlasPreparedIndex) throws {
        var value = ProjectLinksFixture.importPage(owner: index.basis.owner,
            generation: 1, command: "imports-page")
        var rows = value["links"] as! [[String: Any]]
        for i in rows.indices {
            rows[i]["language"] = "cpp"; rows[i]["lexical_import_kind"] = "cpp-quoted-include"
            rows[i]["destination"] = "detail/value.h"
            rows[i]["resolution_basis"] = "cpp-source-relative-include-candidate"
            rows[i]["source_path"] = ProjectLinksFixture.path("src/main.cpp")
            rows[i]["target_path"] = ProjectLinksFixture.path("src/detail/value.h")
        }
        value["links"] = rows
        let link = try decode(value, index: index).links[0]
        precondition(link.canOpenTarget && link.importEvidence?.language == "cpp"
            && link.evidenceLabel.contains("Quoted C/C++ include")
            && link.evidenceLabel.contains("not compiler resolved"))
        for (key, wrong) in [("language", "rust"), ("lexical_import_kind", "cpp-angle-include"),
            ("lexical_import_kind", "cpp-computed-include"), ("resolution_basis", "unique-relative-module-candidate"),
            ("resolution_basis", "python-relative-module-candidate"), ("resolution_basis", "ambiguous-catalog-target")] {
            var bad = value, changed = rows
            changed[0][key] = wrong; bad["links"] = changed; refuse(bad, index: index)
        }
        var compiler = value; compiler["compiler_resolved"] = true; refuse(compiler, index: index)
        var oldPolicy = value; oldPolicy["resolver"] = "fcb-closed-catalog-imports-v3"
        refuse(oldPolicy, index: index)
        for resolution in ["unavailable", "uncaptured", "outside-capture-scope"] {
            var unavailable = value, changed = rows
            for i in changed.indices {
                changed[i]["resolution"] = resolution
                for key in ["target_revision", "target_sha256", "target_bytes"] { changed[i][key] = NSNull() }
            }
            unavailable["links"] = changed
            let unavailablePage = try decode(unavailable, index: index)
            precondition(unavailablePage.links.allSatisfy { !$0.canOpenTarget && $0.targetFile == 4 })
        }
        for (kind, destination, resolution, basis, label) in [
            ("cpp-angle-include", "vector", "external", "external-specifier", "Angle C/C++ include"),
            ("cpp-computed-include", "HEADER_NAME", "unresolved", "unresolved-cpp-include", "Unresolved computed C/C++ include"),
            ("cpp-quoted-include", "missing.h", "missing", "no-catalog-target", "Quoted C/C++ include"),
            ("cpp-quoted-include", "../escape.h", "unresolved", "unsupported-specifier", "Quoted C/C++ include")
        ] {
            var other = value, changed = rows
            for i in changed.indices {
                changed[i]["lexical_import_kind"] = kind; changed[i]["destination"] = destination
                changed[i]["resolution"] = resolution; changed[i]["resolution_basis"] = basis
                for key in ["target_file_id", "target_path", "target_revision", "target_sha256", "target_bytes"] { changed[i][key] = NSNull() }
            }
            other["links"] = changed
            let edge = try decode(other, index: index).links[0]
            precondition(!edge.canOpenTarget && edge.targetFile == nil && edge.evidenceLabel.contains(label))
            changed[0]["target_file_id"] = "4"; changed[0]["target_path"] = ProjectLinksFixture.path("src/detail/value.h")
            other["links"] = changed; refuse(other, index: index)
        }
        var partial = value
        partial["scanned_source_files"] = "1"; partial["unsupported_source_files"] = "1"
        partial["relationships_complete"] = false
        let page = try decode(partial, index: index)
        precondition(!page.complete && page.summary.contains("1 unsupported") && page.links[0].canOpenTarget)
        partial["relationships_complete"] = true; refuse(partial, index: index)
    }

    /// The new resolver permits one exact project header candidate. Wire
    /// admission preserves its declared roots, source witness and uncertainty.
    private static func cppProjectIncludeWire(_ index: AtlasPreparedIndex) throws {
        let policy = "project-root-and-include-exact-candidates-v1"
        let targetFields = ["target_file_id", "target_path", "target_revision", "target_sha256", "target_bytes"]
        func vector(_ destination: String = "project/widget.hpp", prefix: String = "include/") -> [String: Any] {
            var value = ProjectLinksFixture.importPage(owner: index.basis.owner, generation: 1, command: "imports-page")
            var row = ProjectLinksFixture.importRow(1)
            row["language"] = "cpp"; row["lexical_import_kind"] = "cpp-angle-include"
            row["destination"] = destination; row["resolution_basis"] = "cpp-project-include-candidate"
            row["source_path"] = ProjectLinksFixture.path("src/main.cpp")
            row["target_path"] = ProjectLinksFixture.path(prefix + destination)
            value["resolver"] = "fcb-closed-catalog-imports-v15"; value["cpp_angle_include_policy"] = policy
            value["links"] = [row]; value["next_offset"] = NSNull()
            for key in ["links_seen", "retained_links", "matching_links"] { value[key] = "1" }
            return value
        }
        for destination in ["project/header", "project/Value.HPP", "value.h", "value.HH", "value.hpp", "value.hxx",
            "value.h++", "value.inl", "value.inc", "value.ipp", "value.tpp"] {
            for prefix in ["", "include/"] {
                let link = try decode(vector(destination, prefix: prefix), index: index).links[0]
                precondition(link.canOpenTarget && link.target?.path.bytes == Array((prefix + destination).utf8))
                precondition(link.evidenceLabel.contains("Angle C/C++ include")
                    && link.evidenceLabel.contains("not compiler resolved")
                    && link.label.contains("compiler search paths are not resolved"))
                precondition(link.source.id == 3 && link.sourceLink == 1
                    && link.evidenceRange.start == 11 && link.evidenceRange.end == 21)
            }
        }
        let valid = vector(), row = (valid["links"] as! [[String: Any]])[0]
        for resolution in ["unavailable", "uncaptured", "outside-capture-scope"] {
            var value = valid, changed = row
            changed["resolution"] = resolution
            for key in ["target_revision", "target_sha256", "target_bytes"] { changed[key] = NSNull() }
            value["links"] = [changed]
            let link = try decode(value, index: index).links[0]
            precondition(!link.canOpenTarget && link.targetFile == 4
                && link.targetPath?.bytes == Array("include/project/widget.hpp".utf8))
        }
        for (resolution, basis, destination) in [("ambiguous", "ambiguous-catalog-target", "project/widget.hpp"),
            ("external", "external-specifier", "vector"), ("external", "external-specifier", "absent/header.h"),
            ("unresolved", "unsupported-specifier", "../escape.h")] {
            var value = valid, changed = row
            changed["resolution"] = resolution; changed["resolution_basis"] = basis; changed["destination"] = destination
            for key in targetFields { changed[key] = NSNull() }
            value["links"] = [changed]
            let link = try decode(value, index: index).links[0]
            precondition(!link.canOpenTarget && link.targetFile == nil && link.evidenceLabel.contains("Angle C/C++ include"))
            if resolution == "ambiguous" {
                for version in ["v13", "v14"] {
                    var old = value; old["resolver"] = "fcb-closed-catalog-imports-" + version
                    old.removeValue(forKey: "cpp_angle_include_policy"); refuse(old, index: index)
                }
            }
            changed["target_file_id"] = "4"; changed["target_path"] = ProjectLinksFixture.path("include/project/widget.hpp")
            value["links"] = [changed]; refuse(value, index: index)
        }
        for (field, wrong) in [("language", "rust"), ("lexical_import_kind", "cpp-quoted-include"),
            ("lexical_import_kind", "cpp-computed-include"), ("resolution_basis", "cpp-source-relative-include-candidate")] {
            var bad = valid, changed = row; changed[field] = wrong; bad["links"] = [changed]; refuse(bad, index: index)
        }
        for resolution in ["external", "missing", "ambiguous", "unresolved"] {
            var bad = valid, changed = row; changed["resolution"] = resolution
            for key in targetFields { changed[key] = NSNull() }
            bad["links"] = [changed]; refuse(bad, index: index)
        }
        for destination in ["vector", "value.cpp", "", "/absolute.h", "./value.h", "../value.h", "a//b.h", "a/../b.h",
            "a/", "C:value.h", "a\\value.h", "a\"value.h", "a<value.h", "a>value.h", "a\nvalue.h", "a\u{0085}value.h"] {
            refuse(vector(destination, prefix: ""), index: index)
        }
        for target in ["src/project/widget.hpp", "include/project/WIDGET.hpp", "elsewhere/widget.hpp"] {
            var bad = valid, changed = row
            var path = ProjectLinksFixture.path(target); path["display"] = "include/project/widget.hpp"
            changed["target_path"] = path; bad["links"] = [changed]; refuse(bad, index: index)
        }
        var v16 = valid; v16["resolver"] = "fcb-closed-catalog-imports-v16"
        let continuedHeader = try decode(v16, index: index).links[0]
        precondition(continuedHeader.canOpenTarget && continuedHeader.importEvidence?.resolutionBasis == "cpp-project-include-candidate")
        for version in ["v13", "v14", "v17"] {
            var bad = valid; bad["resolver"] = "fcb-closed-catalog-imports-" + version
            refuse(bad, index: index)
            bad.removeValue(forKey: "cpp_angle_include_policy"); refuse(bad, index: index)
        }
        for key in ["compiler_resolved", "semantic_complete"] {
            var bad = valid; bad[key] = true; refuse(bad, index: index)
        }
        for wrong in ["compiler-search-paths", NSNull()] as [Any] {
            var bad = valid; bad["cpp_angle_include_policy"] = wrong; refuse(bad, index: index)
        }
        var missing = valid; missing.removeValue(forKey: "cpp_angle_include_policy"); refuse(missing, index: index)

        // Reader imports repeat one row instead of a links page. The same
        // contract gate must reject a downgrade of that navigation evidence.
        var repeated = valid; repeated.removeValue(forKey: "links"); repeated["relationship"] = row
        try AtlasProjectImportEvidence.validateRoot(AtlasIndexWire.decode(ProjectLinksFixture.json(repeated)))
        for version in ["v13", "v14"] {
            var old = repeated; old["resolver"] = "fcb-closed-catalog-imports-" + version
            old.removeValue(forKey: "cpp_angle_include_policy")
            do {
                try AtlasProjectImportEvidence.validateRoot(AtlasIndexWire.decode(ProjectLinksFixture.json(old)))
                preconditionFailure("Old reader resolver acquired project include authority")
            } catch {}
        }
    }

    /// A proven inline ancestor targets this exact source capture, with no
    /// separate module-byte location or permission to substitute another file.
    private static func inlineRustUseWire(_ index: AtlasPreparedIndex) throws {
        var value = ProjectLinksFixture.importPage(owner: index.basis.owner, generation: 1, command: "imports-page")
        var rows = value["links"] as! [[String: Any]]
        for i in rows.indices {
            rows[i]["lexical_import_kind"] = "rust-use"; rows[i]["destination"] = "self::*"
            rows[i]["resolution_basis"] = "rust-use-inline-module-candidate"
            for (target, source) in [("target_file_id", "source_file_id"), ("target_path", "source_path"),
                ("target_revision", "source_revision"), ("target_sha256", "source_sha256"), ("target_bytes", "source_bytes")] {
                rows[i][target] = rows[i][source]
            }
        }
        value["links"] = rows
        let link = try decode(value, index: index).links[0]
        precondition(link.canOpenTarget && link.target == link.source && link.label.contains("inline module"))
        for (field, changed) in [
            ("target_file_id", "4" as Any), ("target_path", ProjectLinksFixture.path("src/other.rs")),
            ("target_revision", "2"), ("target_sha256", String(repeating: "f", count: 64)),
            ("target_bytes", "1"), ("lexical_import_kind", "rust-module")
        ] {
            var bad = value, changedRows = rows
            changedRows[0][field] = changed; bad["links"] = changedRows; refuse(bad, index: index)
        }
        for state in ["unavailable", "uncaptured", "outside-capture-scope"] {
            var bad = value, changedRows = rows
            changedRows[0]["resolution"] = state
            for field in ["target_revision", "target_sha256", "target_bytes"] { changedRows[0][field] = NSNull() }
            bad["links"] = changedRows; refuse(bad, index: index)
        }
        for side in [AtlasProjectLinkSide.evidence, .target] {
            var receipt = ProjectLinksFixture.importReceipt(owner: index.basis.owner, reader: 77,
                generation: 1, link: 1, side: .evidence)
            receipt["side"] = side.rawValue; receipt["relationship"] = rows[0]
            receipt["initial_original_offset"] = side == .evidence ? "11" : "0"
            let admitted = try AtlasProjectLinkReaderReceipt.decode(ProjectLinksFixture.json(receipt), index: index,
                generation: 1, link: link, side: side, destination: 77)
            precondition(admitted.info.identity.pathBytes == link.source.path.bytes)
            precondition(admitted.initialOriginalOffset == (side == .evidence ? 11 : 0))
            if side == .target { precondition(admitted.navigationDescription.contains("inline module")) }
        }
    }

    /// A use leaf may identify a conventional module file or only the module
    /// containing a possible item. Both remain lexical navigation candidates.
    private static func rustUseWire(_ index: AtlasPreparedIndex) throws {
        let original = ProjectLinksFixture.importPage(owner: index.basis.owner,
            generation: 1, command: "imports-page")
        let captureFields = ["target_revision", "target_sha256", "target_bytes"]
        let targetFields = ["target_file_id", "target_path"] + captureFields
        let localBases = ["rust-use-module-file-candidate", "rust-use-module-prefix-candidate"]
        for basis in localBases {
            var value = original, rows = original["links"] as! [[String: Any]]
            for i in rows.indices {
                rows[i]["lexical_import_kind"] = "rust-use"
                rows[i]["destination"] = basis == localBases[0] ? "crate::child" : "crate::child::Child"
                rows[i]["resolution_basis"] = basis
            }
            value["links"] = rows
            let page = try decode(value, index: index), link = page.links[0]
            precondition(link.canOpenTarget && link.target?.id == 4
                && link.importEvidence?.kind == "rust-use"
                && link.evidenceLabel.contains("not compiler resolved"))
            precondition(link.label.contains("containing-module candidate") == (basis == localBases[1]))

            for resolution in ["unavailable", "uncaptured", "outside-capture-scope"] {
                var unavailable = value, unavailableRows = rows
                for i in unavailableRows.indices {
                    unavailableRows[i]["resolution"] = resolution
                    for field in captureFields { unavailableRows[i][field] = NSNull() }
                }
                unavailable["links"] = unavailableRows
                let candidate = try decode(unavailable, index: index).links[0]
                precondition(!candidate.canOpenTarget && candidate.targetFile == 4 && candidate.target == nil)
                precondition(candidate.label.lowercased().contains("containing-module candidate") == (basis == localBases[1]))
            }
            for (language, kind) in [("rust", "rust-module"), ("python", "python-from"),
                ("javascript", "javascript-import"), ("typescript", "javascript-export"),
                ("jsx", "javascript-import"), ("tsx", "javascript-export")] {
                var bad = value, changed = rows
                changed[0]["language"] = language; changed[0]["lexical_import_kind"] = kind
                bad["links"] = changed; refuse(bad, index: index)
            }
            for resolution in ["missing", "ambiguous", "external", "unresolved"] {
                var bad = value, changed = rows
                for i in changed.indices {
                    changed[i]["resolution"] = resolution
                    for field in targetFields { changed[i][field] = NSNull() }
                }
                bad["links"] = changed; refuse(bad, index: index)
            }
            var old = value; old["resolver"] = "fcb-closed-catalog-imports-v2"
            refuse(old, index: index)
            for side in [AtlasProjectLinkSide.evidence, .target] {
                var receipt = ProjectLinksFixture.importReceipt(owner: index.basis.owner, reader: 77,
                    generation: 1, link: 1, side: side)
                receipt["relationship"] = rows[0]
                func admit(_ wire: [String: Any]) throws -> AtlasProjectLinkReaderReceipt {
                    try AtlasProjectLinkReaderReceipt.decode(ProjectLinksFixture.json(wire), index: index,
                        generation: 1, link: link, side: side, destination: 77)
                }
                let admitted = try admit(receipt)
                precondition(admitted.initialOriginalOffset == (side == .evidence ? 11 : 0))
                if side == .target {
                    precondition(admitted.navigationDescription.contains("containing-module candidate") == (basis == localBases[1]))
                    if basis == localBases[1] {
                        precondition(admitted.navigationDescription.contains("imported item location and compiler resolution are not established"))
                    }
                } else {
                    precondition(admitted.navigationDescription.contains("exact import evidence"))
                }
                var bad = receipt, changed = rows[0]
                changed["resolution_basis"] = basis == localBases[0] ? localBases[1] : localBases[0]
                bad["relationship"] = changed
                do { _ = try admit(bad); preconditionFailure("Changed Rust candidate provenance admitted") } catch {}
            }
        }

        var ambiguous = original, rows = original["links"] as! [[String: Any]]
        for i in rows.indices {
            rows[i]["lexical_import_kind"] = "rust-use"; rows[i]["destination"] = "crate::child"
            rows[i]["resolution"] = "ambiguous"; rows[i]["resolution_basis"] = "ambiguous-rust-crate-root"
            for field in targetFields { rows[i][field] = NSNull() }
        }
        ambiguous["links"] = rows
        let refusedRoot = try decode(ambiguous, index: index).links[0]
        precondition(!refusedRoot.canOpenTarget && refusedRoot.targetFile == nil && refusedRoot.targetPath == nil
            && refusedRoot.label.contains("crate roots") && refusedRoot.label.contains("no target was selected"))
        for (language, kind) in [("rust", "rust-module"), ("python", "python-from"), ("javascript", "javascript-import")] {
            var bad = ambiguous, changed = rows
            changed[0]["language"] = language; changed[0]["lexical_import_kind"] = kind
            bad["links"] = changed; refuse(bad, index: index)
        }
        for resolution in ["missing", "external", "unresolved"] {
            var bad = ambiguous, changed = rows
            changed[0]["resolution"] = resolution; bad["links"] = changed
            refuse(bad, index: index)
        }
        var forgedTarget = original, targetRows = original["links"] as! [[String: Any]]
        targetRows[0]["lexical_import_kind"] = "rust-use"
        targetRows[0]["resolution_basis"] = "ambiguous-rust-crate-root"
        forgedTarget["links"] = targetRows; refuse(forgedTarget, index: index)
    }


    private static func javascriptLoadWire(_ index: AtlasPreparedIndex) throws {
        let original = ProjectLinksFixture.importPage(owner: index.basis.owner,
            generation: 1, command: "imports-page")
        for (kind, label) in [
            ("javascript-require", "binding not resolved"),
            ("javascript-dynamic-import", "Literal import() expression")
        ] {
            var value = original, rows = original["links"] as! [[String: Any]]
            for i in rows.indices {
                rows[i]["language"] = "javascript"; rows[i]["lexical_import_kind"] = kind
                rows[i]["destination"] = "./child"
                rows[i]["resolution_basis"] = "unique-relative-module-candidate"
                rows[i]["source_path"] = ProjectLinksFixture.path("src/main.cjs")
                rows[i]["target_path"] = ProjectLinksFixture.path("src/child.cjs")
            }
            value["links"] = rows
            let page = try decode(value, index: index), link = page.links[0]
            precondition(link.canOpenTarget && link.importEvidence?.kind == kind)
            precondition(link.evidenceLabel.contains(label) && link.evidenceLabel.contains("not compiler resolved"))
            for (key, wrong) in [("language", "rust"), ("language", "python"),
                ("resolution_basis", "rust-module-file-candidate"),
                ("resolution_basis", "python-relative-module-candidate"),
                ("resolution_basis", "cpp-source-relative-include-candidate")] {
                var bad = value, changed = rows
                changed[0][key] = wrong; bad["links"] = changed; refuse(bad, index: index)
            }
            for (key, old) in [("extractor", "franken-markdown-d6fbd1d5/import-statements-v4"),
                ("resolver", "fcb-closed-catalog-imports-v4"),
                ("extraction_policy", "rust-use-tree-js-python-and-cpp-literal-include-v4")] {
                var bad = value; bad[key] = old; refuse(bad, index: index)
            }
            // A readable external literal is still not target-opening authority.
            for i in rows.indices {
                rows[i]["resolution"] = "external"; rows[i]["resolution_basis"] = "external-specifier"
                rows[i]["destination"] = "node:fs"
                for key in ["target_file_id", "target_path", "target_revision", "target_sha256", "target_bytes"] {
                    rows[i][key] = NSNull()
                }
            }
            value["links"] = rows
            let external = try decode(value, index: index).links[0]
            precondition(!external.canOpenTarget && external.importEvidence?.kind == kind)
        }
    }

    private static func typescriptSourceWire(_ index: AtlasPreparedIndex) throws {
        let original = ProjectLinksFixture.importPage(owner: index.basis.owner,
            generation: 1, command: "imports-page")
        for language in ["typescript", "tsx"] {
            for kind in ["javascript-import", "javascript-export", "javascript-require", "javascript-dynamic-import"] {
                var value = original, rows = original["links"] as! [[String: Any]]
                for i in rows.indices {
                    rows[i]["language"] = language; rows[i]["lexical_import_kind"] = kind
                    rows[i]["destination"] = "./child.js"
                    rows[i]["resolution_basis"] = "typescript-source-extension-candidate"
                    rows[i]["source_path"] = ProjectLinksFixture.path(language == "tsx" ? "src/main.tsx" : "src/main.ts")
                    rows[i]["target_path"] = ProjectLinksFixture.path("src/child.ts")
                }
                value["links"] = rows
                let admitted = try decode(value, index: index).links[0]
                precondition(admitted.canOpenTarget && admitted.importEvidence?.language == language
                    && admitted.importEvidence?.kind == kind
                    && admitted.target?.path.bytes == Array("src/child.ts".utf8)
                    && admitted.evidenceLabel.contains("not compiler resolved"))

                for resolution in ["unavailable", "uncaptured", "outside-capture-scope"] {
                    var unavailable = value, changed = rows
                    for i in changed.indices {
                        changed[i]["resolution"] = resolution
                        for key in ["target_revision", "target_sha256", "target_bytes"] { changed[i][key] = NSNull() }
                    }
                    unavailable["links"] = changed
                    let retained = try decode(unavailable, index: index).links[0]
                    precondition(!retained.canOpenTarget && retained.targetFile == 4
                        && retained.targetPath?.bytes == Array("src/child.ts".utf8)
                        && retained.importEvidence?.resolutionBasis == "typescript-source-extension-candidate",
                        "Typed catalog candidates remain visible without inventing an available source capture")
                }
                for (wrongLanguage, wrongKind) in [("javascript", kind), ("jsx", kind), ("rust", "rust-use")] {
                    var bad = value, changed = rows
                    changed[0]["language"] = wrongLanguage; changed[0]["lexical_import_kind"] = wrongKind
                    bad["links"] = changed; refuse(bad, index: index)
                }
                for wrongKind in ["rust-module", "python-from"] {
                    var bad = value, changed = rows
                    changed[0]["lexical_import_kind"] = wrongKind; bad["links"] = changed
                    refuse(bad, index: index)
                }
                for resolution in ["missing", "ambiguous", "external", "unresolved"] {
                    var bad = value, changed = rows
                    changed[0]["resolution"] = resolution
                    for key in ["target_file_id", "target_path", "target_revision", "target_sha256", "target_bytes"] {
                        changed[0][key] = NSNull()
                    }
                    bad["links"] = changed; refuse(bad, index: index)
                }
                var old = value; old["resolver"] = "fcb-closed-catalog-imports-v8"
                refuse(old, index: index)
            }
        }
    }

    /// Scripted host receipts validate navigation authority; Rust owns config parsing.
    private static func typescriptConfigWire(_ index: AtlasPreparedIndex) throws {
        let targetFields = ["target_file_id", "target_path", "target_revision", "target_sha256", "target_bytes"]
        let localBases = ["typescript-config-path-candidate", "typescript-base-url-candidate"]
        func vector(_ basis: String = "typescript-config-path-candidate",
            language: String = "typescript", kind: String = "javascript-import",
            destination: String = "@app/widget") -> [String: Any] {
            var value = ProjectLinksFixture.importPage(owner: index.basis.owner, generation: 1, command: "imports-page")
            var row = ProjectLinksFixture.importRow(1)
            row["language"] = language; row["lexical_import_kind"] = kind
            row["destination"] = destination; row["resolution_basis"] = basis
            row["source_path"] = ProjectLinksFixture.path(language == "tsx" ? "app/main.tsx" : "app/main.ts")
            row["target_path"] = ProjectLinksFixture.path("shared/widget.ts")
            value["resolver"] = "fcb-closed-catalog-imports-v17"
            value["cpp_angle_include_policy"] = "project-root-and-include-exact-candidates-v1"
            value["links"] = [row]; value["next_offset"] = NSNull()
            for key in ["links_seen", "retained_links", "matching_links"] { value[key] = "1" }
            return value
        }
        let reference = try decode(ProjectLinksFixture.importPage(owner: index.basis.owner,
            generation: 1, command: "imports-page"), index: index).links[0]
        for basis in localBases {
            for language in ["typescript", "tsx"] {
                for kind in ["javascript-import", "javascript-export", "javascript-require", "javascript-dynamic-import"] {
                    let value = vector(basis, language: language, kind: kind)
                    let link = try decode(value, index: index).links[0]
                    precondition(link.canOpenTarget && link.importEvidence?.language == language
                        && link.importEvidence?.kind == kind && link.target?.path.bytes == Array("shared/widget.ts".utf8))
                    precondition(link.source.id == reference.source.id && link.source.revision == reference.source.revision
                        && link.source.digest == reference.source.digest && link.source.capturedBytes == reference.source.capturedBytes
                        && link.evidenceRange == reference.evidenceRange && link.specifierRange == reference.specifierRange)
                    precondition(link.evidenceLabel.contains("not compiler resolved")
                        && link.label.contains(basis == localBases[0] ? "captured tsconfig paths" : "explicit legacy baseUrl")
                        && link.label.contains("compiler binding is not resolved"))
                }
            }
            for resolution in ["unavailable", "uncaptured", "outside-capture-scope"] {
                var value = vector(basis), row = (value["links"] as! [[String: Any]])[0]
                row["resolution"] = resolution
                for key in ["target_revision", "target_sha256", "target_bytes"] { row[key] = NSNull() }
                value["links"] = [row]
                let retained = try decode(value, index: index).links[0]
                precondition(!retained.canOpenTarget && retained.targetFile == 4
                    && retained.targetPath?.bytes == Array("shared/widget.ts".utf8))
            }
            for resolution in ["missing", "ambiguous", "external", "unresolved"] {
                var value = vector(basis), row = (value["links"] as! [[String: Any]])[0]
                row["resolution"] = resolution
                for key in targetFields { row[key] = NSNull() }
                value["links"] = [row]; refuse(value, index: index)
            }
        }
        let valid = vector()
        for (resolution, basis) in [("unresolved", "typescript-config-context-unavailable"),
            ("ambiguous", "typescript-config-pattern-ambiguous"), ("ambiguous", "ambiguous-catalog-target"),
            ("missing", "no-catalog-target"), ("external", "external-specifier")] {
            var value = valid, row = (valid["links"] as! [[String: Any]])[0]
            row["resolution"] = resolution; row["resolution_basis"] = basis
            for key in targetFields { row[key] = NSNull() }
            value["links"] = [row]
            let retained = try decode(value, index: index).links[0]
            precondition(!retained.canOpenTarget && retained.targetFile == nil
                && retained.evidenceRange == reference.evidenceRange && retained.specifierRange == reference.specifierRange)
            if basis == "typescript-config-context-unavailable" { precondition(retained.label.contains("context is unavailable")) }
            if basis == "typescript-config-pattern-ambiguous" { precondition(retained.label.contains("alias patterns")) }
            row["target_file_id"] = "4"; row["target_path"] = ProjectLinksFixture.path("shared/widget.ts")
            value["links"] = [row]; refuse(value, index: index)
        }
        for basis in AtlasProjectImportEvidence.typeScriptConfigBases {
            var value = vector(basis), row = (value["links"] as! [[String: Any]])[0]
            if !localBases.contains(basis) {
                row["resolution"] = basis == "typescript-config-pattern-ambiguous" ? "ambiguous" : "unresolved"
                for key in targetFields { row[key] = NSNull() }
                value["links"] = [row]
            }
            _ = try decode(value, index: index)
            for language in ["javascript", "jsx", "rust"] {
                var bad = value, changed = row; changed["language"] = language
                bad["links"] = [changed]; refuse(bad, index: index)
            }
            for destination in ["./widget", "../widget", "/widget", "a//b", "a/../b", "a/",
                "node:fs", "a*b", "a?b", "a#b", "a%b", "a\\b", "a\nb", "a\u{0085}b"] {
                var bad = value, changed = row; changed["destination"] = destination
                bad["links"] = [changed]; refuse(bad, index: index)
            }
            var repeated = value; repeated.removeValue(forKey: "links"); repeated["relationship"] = row
            try AtlasProjectImportEvidence.validateRoot(AtlasIndexWire.decode(ProjectLinksFixture.json(repeated)))
            var previous = value, previousReader = repeated
            previous["resolver"] = "fcb-closed-catalog-imports-v16"
            previousReader["resolver"] = "fcb-closed-catalog-imports-v16"
            _ = try decode(previous, index: index)
            try AtlasProjectImportEvidence.validateRoot(AtlasIndexWire.decode(ProjectLinksFixture.json(previousReader)))
            for version in ["v13", "v14", "v15", "v23"] {
                var old = value, oldReader = repeated
                old["resolver"] = "fcb-closed-catalog-imports-" + version
                oldReader["resolver"] = "fcb-closed-catalog-imports-" + version
                if ["v13", "v14"].contains(version) {
                    old.removeValue(forKey: "cpp_angle_include_policy")
                    oldReader.removeValue(forKey: "cpp_angle_include_policy")
                }
                refuse(old, index: index)
                do {
                    try AtlasProjectImportEvidence.validateRoot(AtlasIndexWire.decode(ProjectLinksFixture.json(oldReader)))
                    preconditionFailure("Reader resolver acquired TypeScript config authority across a version boundary")
                } catch {}
            }
        }
        for key in ["compiler_resolved", "semantic_complete"] {
            var bad = valid; bad[key] = true; refuse(bad, index: index)
        }
        var missingPolicy = valid; missingPolicy.removeValue(forKey: "cpp_angle_include_policy")
        refuse(missingPolicy, index: index)
    }

    private static func rustPathModuleWire(_ index: AtlasPreparedIndex) throws {
        var value = ProjectLinksFixture.importPage(owner: index.basis.owner,
            generation: 1, command: "imports-page")
        let declaration = "#[path = \"platform/custom.rs\"]\npub mod child;"
        let span = UInt64(declaration.utf8.count)
        var rows = value["links"] as! [[String: Any]]
        for i in rows.indices {
            rows[i]["language"] = "rust"; rows[i]["lexical_import_kind"] = "rust-path-module"
            rows[i]["destination"] = "platform/custom.rs"
            rows[i]["resolution_basis"] = "rust-path-attribute-candidate"
            rows[i]["source_path"] = ProjectLinksFixture.path("src/lib.rs")
            rows[i]["target_path"] = ProjectLinksFixture.path("src/platform/custom.rs")
            let start = UInt64(11) + UInt64(i) * span
            rows[i]["evidence_range"] = ["start": String(start), "end": String(start + span)]
            rows[i]["specifier_range"] = ["start": String(start + 10), "end": String(start + 28)]
        }
        value["links"] = rows
        let link = try decode(value, index: index).links[0]
        precondition(link.canOpenTarget && link.importEvidence?.kind == "rust-path-module"
            && link.importEvidence?.resolutionBasis == "rust-path-attribute-candidate"
            && link.destination == "platform/custom.rs"
            && link.target?.path.bytes == Array("src/platform/custom.rs".utf8)
            && link.evidenceRange.start == 11 && link.evidenceRange.end == 11 + span
            && link.evidenceLabel.contains("Rust path module declaration")
            && link.evidenceLabel.contains("not compiler resolved"),
            "Path attributes retain their exact declaration span and named catalog target")

        for resolution in ["unavailable", "uncaptured", "outside-capture-scope"] {
            var unavailable = value, changed = rows
            for i in changed.indices {
                changed[i]["resolution"] = resolution
                for key in ["target_revision", "target_sha256", "target_bytes"] { changed[i][key] = NSNull() }
            }
            unavailable["links"] = changed
            let retained = try decode(unavailable, index: index).links[0]
            precondition(!retained.canOpenTarget && retained.targetFile == 4
                && retained.targetPath?.bytes == Array("src/platform/custom.rs".utf8)
                && retained.importEvidence?.resolutionBasis == "rust-path-attribute-candidate")
        }
        for (kind, label) in [("rust-include", "Rust include! file candidate"),
            ("rust-include-str", "Rust include_str! text candidate"), ("rust-include-bytes", "Rust include_bytes! data candidate")] {
            var includes = value, includedRows = rows
            for i in includedRows.indices {
                includedRows[i]["lexical_import_kind"] = kind
                includedRows[i]["resolution_basis"] = "rust-include-file-candidate"
            }
            includes["links"] = includedRows
            let included = try decode(includes, index: index).links[0]
            precondition(included.canOpenTarget && included.evidenceLabel.contains(label))
            includedRows[0]["resolution_basis"] = "rust-path-attribute-candidate"
            includes["links"] = includedRows
            refuse(includes, index: index)
            includedRows[0]["lexical_import_kind"] = "rust-module"
            includedRows[0]["resolution_basis"] = "rust-include-file-candidate"
            includes["links"] = includedRows
            refuse(includes, index: index)
        }
        for (language, kind) in [("rust", "rust-module"), ("rust", "rust-use"),
            ("python", "python-from"), ("javascript", "javascript-import"), ("typescript", "rust-path-module")] {
            var bad = value, changed = rows
            changed[0]["language"] = language; changed[0]["lexical_import_kind"] = kind
            bad["links"] = changed; refuse(bad, index: index)
        }
        for basis in ["rust-module-file-candidate", "rust-use-module-file-candidate",
            "exact-relative-path", "unique-relative-module-candidate"] {
            var bad = value, changed = rows
            changed[0]["resolution_basis"] = basis; bad["links"] = changed
            refuse(bad, index: index)
        }
        for resolution in ["missing", "ambiguous", "external", "unresolved"] {
            var bad = value, changed = rows
            changed[0]["resolution"] = resolution
            for key in ["target_file_id", "target_path", "target_revision", "target_sha256", "target_bytes"] {
                changed[0][key] = NSNull()
            }
            bad["links"] = changed; refuse(bad, index: index)
        }
        for (key, old) in [("extractor", "franken-markdown-d6fbd1d5/import-statements-v7"),
            ("extraction_policy", "rust-use-tree-js-literal-loads-python-cpp-go-java-v7"),
            ("resolver", "fcb-closed-catalog-imports-v9")] {
            var bad = value; bad[key] = old; refuse(bad, index: index)
        }
    }

    @MainActor private static func largeSourceReaders() async throws {
        precondition(AtlasProjectImportEvidence.sourceLimit == 1_048_576)
        for encoding in ["utf8", "utf16le", "utf16be"] {
            let fixture = ProjectLinksFixture(includesImports: true, largeImportEncoding: encoding)
            let model = AtlasProjectLinksModel(root: "/project", projection: .imports, transport: fixture.transport)
            model.prepare(); await settled(model)
            let page = model.page!, link = page.links[0]
            let unit: UInt64 = encoding == "utf8" ? 1 : 2
            let first: UInt64 = 1_048_576 - 70 * 11 * unit
            precondition(link.source.capturedBytes == 1_048_576 && link.evidenceRange.start == first
                && link.evidenceRange.end == first + 10 * unit && link.canOpenTarget)
            let source = try await model.open(link, from: page, side: .evidence, readerTransport: fixture.readerTransport)
            let target = try await model.open(link, from: page, side: .target, readerTransport: fixture.readerTransport)
            let raw = ProjectLinksFixture.largeImportSource(encoding)
            let statementHex = ProjectLinksFixture.hex(raw[Int(first)..<Int(first + 10 * unit)])
            precondition(source.reader.page?.start == first
                && source.reader.page?.identity.capturedBytes == 1_048_576
                && source.reader.page?.identity.encoding == encoding
                && source.reader.page?.text.hasPrefix("mod child;\n") == true
                && source.reader.page?.originalHex.hasPrefix(statementHex) == true
                && !source.reader.canRefresh,
                "Large import evidence must use the retained original-byte reader")
            precondition(target.reader.page?.start == 0 && target.reader.page?.identity.encoding == "utf8"
                && target.reader.page?.text.hasPrefix("pub struct Child;") == true)
            model.close()
            precondition(source.reader.canPin && target.reader.canPin)
            let last = first + 69 * 11 * unit
            source.reader.offsetInput = String(last); source.reader.goToByte()
            let deadline = ProcessInfo.processInfo.systemUptime + 10
            while source.reader.busy && ProcessInfo.processInfo.systemUptime < deadline { await Task.yield() }
            precondition(!source.reader.busy && source.reader.page?.start == last
                && source.reader.page?.text == "mod child;\n"
                && source.reader.page?.originalHex == ProjectLinksFixture.hex(raw[Int(last)...]),
                "Closing the inventory must preserve independent reading and lossless copy bytes near EOF")
            precondition(fixture.index.count("create:") == 1
                && fixture.log.filter { $0 == "imports-begin" }.count == 1
                && fixture.log.filter { $0 == "imports-step" }.count == 2)
            source.reader.close(); target.reader.close()
        }
    }

    @MainActor private static func selectedImport(encoding: String?) async throws {
        let fixture = ProjectLinksFixture(includesImports: true, largeImportEncoding: encoding)
        let model = AtlasProjectLinksModel(root: "/project", projection: .imports, transport: fixture.transport)
        model.prepare(); await settled(model)
        let visible = model.page!
        let capture = try await model.open(visible.links[0], from: visible, side: .evidence,
            readerTransport: fixture.readerTransport)
        let reader = capture.reader
        let text = reader.page!.text as NSString
        let lastName = text.range(of: "child", options: .backwards)
        precondition(lastName.location != NSNotFound)
        reader.updateTextSelection(source: reader.source!, navigation: reader.navigation, range: lastName)
        var deadline = ProcessInfo.processInfo.systemUptime + 10
        while reader.resolvingTextSelection && ProcessInfo.processInfo.systemUptime < deadline { await Task.yield() }
        guard let selection = model.importSelection(from: capture) else { preconditionFailure(reader.textSelectionNotice) }
        let destination = try await model.openSelectedImport(id: selection.id, from: capture, readerTransport: fixture.readerTransport)
        precondition(destination.link.id == 70 && destination.file.path.bytes == Array("src/child.rs".utf8)
            && destination.link.specifierRange?.start == selection.originalStart
            && destination.link.specifierRange?.end == selection.originalEnd
            && model.page?.id == visible.id && model.importSelection(from: capture)?.id == selection.id,
            "The last repeated spelling follows its own later-page evidence and preserves the Inspector and reader")
        destination.reader.close()

        if encoding == nil {
            let start = selection.originalStart, end = selection.originalEnd
            fixture.patch { phase, value in
                var value = value
                guard phase == "imports-page", var rows = value["links"] as? [[String: Any]],
                      rows.last?["link_id"] as? String == "70" else { return value }
                let earlier = rows.count - 2
                rows[earlier]["evidence_range"] = rows[earlier + 1]["evidence_range"]
                rows[earlier]["specifier_range"] = ["start": String(start), "end": String(end)]
                value["links"] = rows
                return value
            }
            do {
                _ = try await model.openSelectedImport(id: selection.id, from: capture, readerTransport: fixture.readerTransport)
                preconditionFailure("Two retained occurrences claimed the same selection")
            } catch AtlasProjectLinksError.ambiguousImportSelection {}
            fixture.patch { _, value in value }
            fixture.pause("imports-page")
            let pending = Task { try await model.openSelectedImport(id: selection.id, from: capture,
                readerTransport: fixture.readerTransport) }
            deadline = ProcessInfo.processInfo.systemUptime + 10
            while !fixture.isBlocked && ProcessInfo.processInfo.systemUptime < deadline { await Task.yield() }
            precondition(fixture.isBlocked)
            reader.updateTextSelection(source: reader.source!, navigation: reader.navigation, range: nil)
            fixture.gate.signal()
            do {
                _ = try await pending.value
                preconditionFailure("A retired native selection opened a target")
            } catch AtlasProjectLinksError.staleImportSelection {}
            precondition(model.page?.id == visible.id && !model.busy)
        }
        reader.close(); model.close()
    }

    private static func graphWire(_ index: AtlasPreparedIndex) throws {
        let root = Array("src/lib.rs".utf8)
        let valid = ProjectLinksFixture.importPage(owner: index.basis.owner, generation: 1,
            command: "imports-page", direction: .dependencies, path: "src/lib.rs")
        func admit(_ value: [String: Any]) throws -> AtlasProjectLinksPage {
            try decode(value, index: index, direction: .dependencies, path: root)
        }
        func reject(_ value: [String: Any]) {
            do { _ = try admit(value); preconditionFailure("Malformed captured import graph admitted") } catch {}
        }
        let page = try admit(valid)
        precondition(page.graph?.nodes == 2 && page.graph?.edges == 1 && page.graph?.omitted == 0
            && page.graph?.reachable == 1 && page.links.first?.graphDepth == 0 && page.neighborhood == nil)
        precondition(page.summary.contains("0 import occurrences excluded") && page.summary.contains("retained lexical candidates"))
        let direct = try decode(ProjectLinksFixture.importPage(owner: index.basis.owner, generation: 1,
            command: "imports-page", direction: .outgoing, path: "src/lib.rs"), index: index, direction: .outgoing, path: root)
        precondition(page.links[0] == direct.links[0], "Graph depth must not change exact occurrence identity")
        for side in [AtlasProjectLinkSide.evidence, .target] {
            _ = try AtlasProjectLinkReaderReceipt.decode(ProjectLinksFixture.json(ProjectLinksFixture.importReceipt(
                owner: index.basis.owner, reader: 77, generation: 1, link: 1, side: side)),
                index: index, generation: 1, link: page.links[0], side: side, destination: 77)
        }
        for key in ["graph_projection", "graph_nodes", "graph_edges", "graph_omitted_links", "graph_reachable_files", "graph_has_cycle"] {
            var bad = valid; bad.removeValue(forKey: key); reject(bad)
        }
        for (key, value) in [("graph_projection", "compiler-dependencies"), ("graph_nodes", "0"),
            ("graph_nodes", "8194"), ("graph_edges", "0"), ("graph_edges", "4097"),
            ("graph_omitted_links", "71"), ("graph_reachable_files", "0"), ("graph_reachable_files", "2"),
            ("filter_file_id", "2")] {
            var bad = valid; bad[key] = value; reject(bad)
        }
        for value in [NSNull() as Any, "1", "2"] {
            var bad = valid, rows = bad["links"] as! [[String: Any]]
            rows[0]["graph_depth"] = value; bad["links"] = rows; reject(bad)
        }
        var unavailable = valid, unavailableRows = valid["links"] as! [[String: Any]]
        for i in unavailableRows.indices {
            unavailableRows[i]["resolution"] = "unavailable"
            for key in ["target_revision", "target_sha256", "target_bytes"] { unavailableRows[i][key] = NSNull() }
        }
        unavailable["links"] = unavailableRows; reject(unavailable)
        var emptyCycle = valid; emptyCycle["graph_has_cycle"] = true; emptyCycle["graph_reachable_files"] = "0"
        emptyCycle["matching_links"] = "0"; emptyCycle["links"] = [[String: Any]](); emptyCycle["next_offset"] = NSNull()
        reject(emptyCycle)
        var building = valid
        building["relationships_in_progress"] = true; building["relationships_complete"] = false; building["stop_reason"] = NSNull()
        reject(building)
        do { _ = try decode(valid, index: index, direction: .dependencies); preconditionFailure("Graph without selected path admitted") }
        catch {}
        do {
            _ = try AtlasProjectLinksPage.decode(ProjectLinksFixture.json(valid), index: index, generation: 1,
                command: "links-page", direction: .dependencies, path: root)
            preconditionFailure("Documentation acquired an import traversal")
        } catch {}

        // A fixed two-hop receipt includes an occurrence which is not adjacent
        // to the selected file. Native validation checks proofs, not traversal.
        var chain = valid, first = ProjectLinksFixture.importRow(1), second = ProjectLinksFixture.importRow(2)
        first["graph_depth"] = "0"
        second["source_file_id"] = "4"; second["source_path"] = ProjectLinksFixture.path("src/child.rs")
        second["source_sha256"] = ProjectLinksFixture.digest(2); second["source_bytes"] = "100"; second["source_link_id"] = "1"
        second["target_file_id"] = "1"; second["target_path"] = ProjectLinksFixture.path("docs.md")
        second["target_sha256"] = ProjectLinksFixture.digest(1); second["target_bytes"] = "4096"
        second["evidence_range"] = ["start": "0", "end": "26"]; second["specifier_range"] = ["start": "13", "end": "23"]
        second["destination"] = "../docs.md"; second["lexical_import_kind"] = "rust-include-str"
        second["resolution_basis"] = "rust-include-file-candidate"; second["graph_depth"] = "1"
        chain["links"] = [first, second]; chain["matching_links"] = "2"; chain["retained_links"] = "2"; chain["links_seen"] = "2"
        chain["next_offset"] = NSNull(); chain["graph_nodes"] = "3"; chain["graph_edges"] = "2"; chain["graph_reachable_files"] = "2"
        let multiHop = try admit(chain)
        precondition(multiHop.links[1].source.id == 4 && multiHop.links[1].target?.id == 1 && multiHop.links[1].graphDepth == 1)
        var reverse = chain; reverse["direction"] = "dependents"; reverse["filter_file_id"] = "1"
        reverse["filter_path"] = ProjectLinksFixture.path("docs.md")
        var reverseRows = [first, second]; reverseRows[0]["graph_depth"] = "2"; reverseRows[1]["graph_depth"] = "1"
        reverse["links"] = reverseRows
        let dependents = try decode(reverse, index: index, direction: .dependents, path: Array("docs.md".utf8))
        precondition(dependents.graph?.reachable == 2 && dependents.links.first?.graphDepth == 2)

        // Retained atlas positions can still be verified, but a transitive
        // page is never presented as the existing direct-neighborhood map.
        func parcel(_ file: UInt64) -> [String: String] { ["x": String(file * 10), "y": "0", "w": "8", "h": "8"] }
        var positioned = valid
        positioned["geometry_projection"] = "retained-atlas-parcels-v1"
        positioned["world"] = ["x": "0", "y": "0", "w": "4096", "h": "4096"]
        positioned["filter_parcel"] = parcel(3)
        positioned["links"] = (positioned["links"] as! [[String: Any]]).map { row in
            var row = row; row["source_parcel"] = parcel(3); row["target_parcel"] = parcel(4); return row
        }
        let located = try admit(positioned)
        precondition(located.geometry != nil && located.neighborhood == nil)

        let cycle = ProjectLinksFixture.importPage(owner: index.basis.owner, generation: 1,
            command: "imports-page", direction: .cycle, path: "src/lib.rs")
        let empty = try decode(cycle, index: index, direction: .cycle, path: root)
        precondition(empty.total == 0 && empty.graph?.hasCycle == false
            && empty.summary.contains("captured candidate projection"))
        for (key, value) in [("graph_has_cycle", true as Any), ("graph_reachable_files", "1" as Any)] {
            var bad = cycle; bad[key] = value
            do { _ = try decode(bad, index: index, direction: .cycle, path: root); preconditionFailure("Unsupported cycle claim admitted") }
            catch {}
        }
        var selfCycle = cycle, selfEdge = ProjectLinksFixture.importRow(1)
        selfCycle["graph_nodes"] = "1"; selfCycle["graph_has_cycle"] = true
        selfCycle["retained_links"] = "1"; selfCycle["links_seen"] = "1"; selfCycle["matching_links"] = "1"
        selfEdge["target_file_id"] = "3"; selfEdge["target_path"] = ProjectLinksFixture.path("src/lib.rs")
        selfEdge["target_sha256"] = ProjectLinksFixture.digest(1); selfEdge["target_bytes"] = "4096"; selfEdge["graph_depth"] = "0"
        selfCycle["links"] = [selfEdge]
        let oneFileCycle = try decode(selfCycle, index: index, direction: .cycle, path: root)
        precondition(oneFileCycle.graph?.hasCycle == true && oneFileCycle.graph?.reachable == 0
            && oneFileCycle.links[0].target == oneFileCycle.links[0].source)
    }

    @MainActor private static func graphNavigation() async throws {
        let fixture = ProjectLinksFixture(includesImports: true)
        let lib = Array("src/lib.rs".utf8), child = Array("src/child.rs".utf8)
        let model = AtlasProjectLinksModel(root: "/project", initialPath: lib, direction: .dependencies,
            projection: .imports, transport: fixture.transport)
        precondition(model.availableDirections == AtlasProjectLinkDirection.allCases)
        model.prepare(); await settled(model)
        let first = model.page!
        precondition(model.direction == .dependencies && first.graph?.reachable == 1 && first.total == 70)
        let reader = try await model.open(first.links[0], from: first, side: .evidence, readerTransport: fixture.readerTransport)
        precondition(reader.reader.page?.start == 11 && reader.reader.page?.text.hasPrefix("mod child;") == true)
        fixture.patch { phase, value in
            var changed = value
            if phase == "imports-page" { changed["graph_edges"] = "2" }
            return changed
        }
        model.loadPage(start: 64); await settled(model)
        precondition(model.page?.id == first.id, "A changed graph summary cannot replace the next page of one immutable scope")
        model.filter(direction: .dependencies); await settled(model)
        precondition(model.page?.id == first.id, "Repeating the same filter must retain its accepted graph summary")
        fixture.patch { _, value in value }
        model.loadPage(start: 64); await settled(model)
        precondition(model.page?.start == 64 && model.page?.links.first?.id == 65 && model.previousPageStart == 0)
        model.filter(direction: .cycle); await settled(model)
        precondition(model.page?.total == 0 && model.page?.graph?.hasCycle == false)
        model.goBack(); await settled(model)
        precondition(model.direction == .dependencies && model.page?.start == 64 && model.page?.graph?.reachable == 1)
        model.selectPath(child, direction: .dependents); await settled(model)
        precondition(model.direction == .dependents && model.page?.links.first?.graphDepth == 1)
        model.selectProjection(.documentation); await settled(model)
        precondition(model.projection == .documentation && model.direction == .all && model.selectedPath == child
            && model.availableDirections == [.all, .outgoing, .incoming] && model.page?.graph == nil)
        let accepted = model.page!.id, calls = fixture.log.count
        model.filter(direction: .dependencies)
        precondition(model.page?.id == accepted && fixture.log.count == calls && model.direction == .all,
            "Documentation controls cannot send an import traversal")
        model.goBack(); await settled(model)
        precondition(model.projection == .imports && model.direction == .dependents && model.page?.graph?.reachable == 1)
        fixture.pause("imports-page"); model.filter(direction: .cycle)
        let deadline = ProcessInfo.processInfo.systemUptime + 10
        while !fixture.isBlocked && ProcessInfo.processInfo.systemUptime < deadline { await Task.yield() }
        precondition(fixture.isBlocked)
        model.cancel(); fixture.gate.signal(); await settled(model)
        precondition(model.direction == .dependents && model.page?.graph?.reachable == 1)
        precondition(fixture.index.count("create:") == 1 && fixture.log.filter { $0 == "imports-begin" }.count == 1
            && fixture.log.filter { $0 == "begin" }.count == 1, "Graph browsing reuses both accepted inventories")
        model.close(); precondition(reader.reader.page?.start == 11); reader.reader.close()
        let normalized = AtlasProjectLinksModel(root: "/project", initialPath: lib, direction: .cycle, transport: fixture.transport)
        precondition(normalized.direction == .all); normalized.close()
    }


    private static func pathWire(_ index: AtlasPreparedIndex) throws {
        let parent = try decode(ProjectLinksFixture.importPage(owner: index.basis.owner,
            generation: 1, command: "imports-page"), index: index)
        let row = parent.links[0]
        let source = AtlasProjectImportPathEndpoint(file: row.source.id, path: row.source.path, proof: row.source)
        let target = AtlasProjectImportPathEndpoint(file: row.target!.id, path: row.target!.path, proof: row.target!)
        let valid = ProjectLinksFixture.importPath(owner: index.basis.owner, generation: 1,
            source: "src/lib.rs", target: "src/child.rs")
        func admit(_ value: [String: Any], from: AtlasProjectImportPathEndpoint? = nil,
            to: AtlasProjectImportPathEndpoint? = nil, start: UInt64 = 0) throws -> AtlasProjectImportPath {
            try AtlasProjectImportPath.decode(ProjectLinksFixture.json(value), index: index, parent: parent,
                source: from ?? source, target: to ?? target, start: start)
        }
        func reject(_ value: [String: Any]) {
            do { _ = try admit(value); preconditionFailure("Malformed import-path receipt admitted") } catch {}
        }
        let path = try admit(valid)
        precondition(path.hops == 1 && path.links.map(\.id) == [1] && path.found && path.next == nil)
        precondition(path.summary.contains("first retained occurrence") && path.summary.contains("0 import occurrences excluded"))
        for side in [AtlasProjectLinkSide.evidence, .target] {
            _ = try AtlasProjectLinkReaderReceipt.decode(ProjectLinksFixture.json(ProjectLinksFixture.importReceipt(
                owner: index.basis.owner, reader: 77, generation: 1, link: 1, side: side)),
                index: index, generation: 1, link: path.links[0], side: side, destination: 77)
        }
        for key in ["path_policy", "path_source_file_id", "path_target_file_id", "path_source_path",
            "path_target_path", "path_found", "path_hops", "graph_projection", "graph_nodes", "graph_edges", "graph_omitted_links"] {
            var bad = valid; bad.removeValue(forKey: key); reject(bad)
        }
        for (key, value) in [("command", "imports-page"), ("direction", "dependencies"), ("relationship_generation", "2"),
            ("index_generation", "2"), ("path_policy", "weighted-cost"), ("path_hops", "01"), ("path_hops", "0"),
            ("path_source_file_id", "4"), ("path_target_file_id", "3"), ("graph_nodes", "1"),
            ("graph_edges", "0"), ("graph_edges", "4097"), ("graph_omitted_links", "71"),
            ("graph_projection", "compiler-dependencies"), ("next_offset", "1")] {
            var bad = valid; bad[key] = value; reject(bad)
        }
        for (key, value) in [("path_found", false as Any), ("path_hops", NSNull() as Any),
            ("graph_has_cycle", false as Any), ("graph_reachable_files", "1" as Any)] {
            var bad = valid; bad[key] = value; reject(bad)
        }
        for (key, value) in [("target_sha256", String(repeating: "c", count: 64)),
            ("source_sha256", String(repeating: "c", count: 64)), ("graph_depth", "0"), ("source_revision", "2")] {
            var bad = valid, badRow = ProjectLinksFixture.importRow(1)
            badRow[key] = value; bad["links"] = [badRow]; reject(bad)
        }

        let sameValue = ProjectLinksFixture.importPath(owner: index.basis.owner, generation: 1,
            source: "src/lib.rs", target: "src/lib.rs")
        let same = try admit(sameValue, to: source)
        precondition(same.found && same.hops == 0 && same.links.isEmpty && same.summary.contains("not evidence of a cycle"))
        let conflicting = AtlasProjectLinkFile(id: source.file, revision: row.source.revision, path: source.path,
            capturedBytes: row.source.capturedBytes + 1, digest: row.source.digest)
        do {
            _ = try admit(sameValue, to: .init(file: source.file, path: source.path, proof: conflicting))
            preconditionFailure("Zero-hop endpoints with conflicting captures admitted")
        } catch {}
        let missing = try admit(ProjectLinksFixture.importPath(owner: index.basis.owner, generation: 1,
            source: "src/child.rs", target: "src/lib.rs"), from: target, to: source)
        precondition(!missing.found && missing.hops == nil && missing.links.isEmpty)
        let doc = AtlasProjectLinkFile(id: 1, revision: index.basis.index, path: try .init(bytes: Array("docs.md".utf8)),
            capturedBytes: 4096, digest: ProjectLinksFixture.digest(1))
        let destination = AtlasProjectImportPathEndpoint(file: doc.id, path: doc.path, proof: doc)
        var chain = ProjectLinksFixture.importPathChain("imports-path", ProjectLinksFixture.importPath(
            owner: index.basis.owner, generation: 1, source: "src/lib.rs", target: "docs.md"))
        chain["links"] = ProjectLinksFixture.importPathChainRows(); chain["next_offset"] = NSNull()
        let full = try admit(chain, to: destination)
        precondition(full.hops == 2 && full.links.map(\.id) == [5, 1], "Hop order must preserve decreasing occurrence IDs")
        for mutation in ["join", "repeat", "endpoint", "loop"] {
            var bad = chain, rows = ProjectLinksFixture.importPathChainRows()
            switch mutation {
            case "join": rows[1]["source_sha256"] = String(repeating: "c", count: 64)
            case "repeat": rows[1]["link_id"] = "5"
            case "endpoint": rows[1]["target_file_id"] = "2"
            default:
                for (to, from) in [("target_file_id", "source_file_id"), ("target_path", "source_path"),
                    ("target_sha256", "source_sha256"), ("target_bytes", "source_bytes")] { rows[1][to] = rows[0][from] }
            }
            bad["links"] = rows
            do { _ = try admit(bad, to: destination); preconditionFailure("Malformed path chain admitted") } catch {}
        }
        var firstValue = chain; firstValue["links"] = [ProjectLinksFixture.importPathChainRows()[0]]; firstValue["next_offset"] = "1"
        var lastValue = chain; lastValue["offset"] = "1"; lastValue["links"] = [ProjectLinksFixture.importPathChainRows()[1]]
        let first = try admit(firstValue, to: destination), last = try admit(lastValue, to: destination, start: 1)
        try first.validateContinuation(last)
        precondition(first.next == 1 && last.start == 1 && first.matchesRoute(last))
        var badJoinValue = lastValue, badJoin = ProjectLinksFixture.importPathChainRows()[1]
        badJoin["source_sha256"] = String(repeating: "c", count: 64); badJoinValue["links"] = [badJoin]
        let independentPage = try admit(badJoinValue, to: destination, start: 1)
        do { try first.validateContinuation(independentPage); preconditionFailure("Changed proof at page boundary admitted") } catch {}
        var changedValue = lastValue; changedValue["graph_omitted_links"] = "1"
        let changed = try admit(changedValue, to: destination, start: 1)
        precondition(!first.matchesRoute(changed))
    }

    @MainActor private static func pathNavigation() async throws {
        let fixture = ProjectLinksFixture(includesImports: true)
        fixture.patch(ProjectLinksFixture.importPathChain)
        let model = AtlasProjectLinksModel(root: "/project", initialPath: Array("src/lib.rs".utf8),
            direction: .dependencies, projection: .imports, transport: fixture.transport)
        model.prepare(); await settled(model)
        let parent = model.page!, endpoint = parent.links[0]
        precondition(endpoint.targetFile == 1 && endpoint.id == 1)
        model.explainDependency(endpoint, from: parent); await settled(model)
        let first = model.importPath!
        precondition(first.links.map(\.id) == [5] && first.hops == 2 && first.next == 1
            && model.page?.id == parent.id && model.importPathIsCurrent)
        let evidence = try await model.openImportPathStep(first.links[0], from: first, side: .evidence,
            readerTransport: fixture.readerTransport)
        let target = try await model.openImportPathStep(first.links[0], from: first, side: .target,
            readerTransport: fixture.readerTransport)
        precondition(evidence.reader.page?.start == 55 && target.reader.page?.start == 0)

        fixture.patch { phase, value in
            var changed = ProjectLinksFixture.importPathChain(phase, value)
            if phase == "imports-path" { changed["graph_edges"] = "3" }
            return changed
        }
        model.loadImportPathPage(start: 1); await settled(model)
        precondition(model.importPath?.id == first.id && model.previousImportPathStart == nil && model.page?.id == parent.id,
            "A rejected page must preserve the accepted explanation and its pager")
        fixture.patch(ProjectLinksFixture.importPathChain)
        fixture.pause("imports-path"); model.loadImportPathPage(start: 1)
        let deadline = ProcessInfo.processInfo.systemUptime + 10
        while !fixture.isBlocked && ProcessInfo.processInfo.systemUptime < deadline { await Task.yield() }
        precondition(fixture.isBlocked); model.cancel(); fixture.gate.signal(); await settled(model)
        precondition(model.importPath?.id == first.id && model.previousImportPathStart == nil
            && evidence.reader.canPin && target.reader.canPin)
        model.loadImportPathPage(start: 1); await settled(model)
        let last = model.importPath!
        precondition(last.start == 1 && last.links.map(\.id) == [1] && model.previousImportPathStart == 0 && last.next == nil)
        do {
            _ = try await model.openImportPathStep(first.links[0], from: first, side: .evidence, readerTransport: fixture.readerTransport)
            preconditionFailure("A previous path pane authorized a reader handoff")
        } catch {}
        model.loadImportPathPage(start: model.previousImportPathStart!); await settled(model)
        precondition(model.importPath?.start == 0 && model.importPath?.links.first?.id == 5 && model.previousImportPathStart == nil)
        let restored = model.importPath!
        fixture.patch { phase, value in
            var changed = ProjectLinksFixture.importPathChain(phase, value)
            if phase == "imports-path" { changed["relationship_generation"] = "2" }
            return changed
        }
        model.explainDependency(endpoint, from: parent); await settled(model)
        precondition(model.importPath?.id == restored.id, "A stale replacement must not erase an accepted explanation")
        fixture.patch(ProjectLinksFixture.importPathChain)
        model.dismissImportPath()
        precondition(model.importPath == nil && model.page?.id == parent.id && evidence.reader.canPin)
        do {
            _ = try await model.openImportPathStep(restored.links[0], from: restored, side: .evidence,
                readerTransport: fixture.readerTransport)
            preconditionFailure("A dismissed path authorized a reader handoff")
        } catch {}
        model.explainDependency(endpoint, from: parent); await settled(model)
        model.selectProjection(.documentation); await settled(model)
        precondition(model.importPath == nil && model.projection == .documentation && evidence.reader.canPin)
        model.close(); precondition(evidence.reader.canPin && target.reader.canPin)
        evidence.reader.close(); target.reader.close()

        // Reverse impact explains source -> selected root using the same outgoing path operation.
        let incomingFixture = ProjectLinksFixture(includesImports: true)
        let incoming = AtlasProjectLinksModel(root: "/project", initialPath: Array("src/child.rs".utf8),
            direction: .dependents, projection: .imports, transport: incomingFixture.transport)
        incoming.prepare(); await settled(incoming)
        let incomingParent = incoming.page!
        incoming.explainDependency(incomingParent.links[0], from: incomingParent); await settled(incoming)
        precondition(incoming.importPath?.source.file == 3 && incoming.importPath?.target.file == 4
            && incoming.importPath?.links.first?.id == 1 && incoming.importPath?.hops == 1)
        incoming.close()
    }


    @MainActor private static func scopedCaptureNavigation() async throws {
        let fixture = ScopedProjectLinksFixture()
        let folderBytes = Array("late-".utf8) + [UInt8(0xff), 92]
        let sourceBytes = folderBytes + Array("/src/lib.rs".utf8)
        let targetBytes = folderBytes + Array("/src/child.rs".utf8)
        let folder = try AtlasProjectLinksScope(catalogScope: .init(directory: folderBytes),
            discoveryPolicy: .includeExcluded)
        let file = try AtlasProjectLinksScope(catalogScope: .init(file: sourceBytes),
            discoveryPolicy: .includeExcluded)
        let model = AtlasProjectLinksModel(root: "/project", projection: .imports, transport: fixture.transport)
        model.prepare(); await settled(model)
        let capped = model.page!
        precondition(!capped.complete && !capped.basis.discoveryComplete && capped.basis.files == 4)
        model.selectPath(sourceBytes, direction: .outgoing); await settled(model)
        precondition(model.page?.id == capped.id && model.selectedPath == nil
            && fixture.index.count("create:") == 1,
            "A path beyond the global fixture cap cannot be invented by filtering the old catalog")

        fixture.configureNext(folder)
        model.changeCaptureScope(folder, selectedPath: sourceBytes); await settled(model)
        let local = model.page!
        precondition(local.basis.owner != capped.basis.owner && local.total == 70 && local.complete
            && model.scope == folder && model.pendingScope == nil
            && local.basis.catalogReceipt.scope == folder.catalog
            && local.basis.captureScope.fileScope.isAll
            && local.basis.captureScope.pathScope == folder.capture
            && local.basis.discoveryPolicyReceipt == AtlasDiscoveryPolicy.includeExcluded.wireName)
        precondition(local.links.allSatisfy { $0.source.path.bytes == sourceBytes && $0.targetPath?.bytes == targetBytes }
            && local.coverage.discoveryComplete && local.summary.contains("captured")
            && local.summary.contains("not establish compiler")
            && model.scope.summary.contains("Folder") && model.scope.summary.contains("bounded within this location"),
            "A complete local import inventory still describes only the selected capture and lexical evidence")
        precondition(fixture.index.trace.contains("discovery-directory:\(folder.catalog.pathHex)")
            && fixture.index.trace.contains("capture-path:directory:\(folder.catalog.pathHex):")
            && fixture.index.count("discovery-policy:1") == 1
            && fixture.index.count("query-begin:") == 0,
            "Local relationships require direct raw-folder discovery and capture, not a search of the old global index")
        let reader = try await model.open(local.links[0], from: local, side: .evidence,
            readerTransport: fixture.readerTransport)
        let owner = local.basis.owner, creates = fixture.index.count("create:")
        model.selectProjection(.documentation); await settled(model)
        precondition(model.page?.projection == .documentation && model.page?.total == 0
            && model.page?.basis.owner == owner && model.scope == folder
            && model.selectedPath == sourceBytes)
        let docsBytes = folderBytes + Array("/docs.md".utf8)
        model.selectPath(docsBytes, direction: .outgoing); await settled(model)
        precondition(model.page?.total == 0 && model.page?.complete == false
            && model.page?.coverage.unsupported == 1 && model.selectedPath == docsBytes
            && model.page?.basis.catalogReceipt.scope == folder.catalog,
            "Raw Markdown origins retain the host's explicit unsupported coverage; a scope does not invent parsed links")
        model.selectProjection(.imports); await settled(model)
        model.selectPath(sourceBytes, direction: .outgoing); await settled(model)
        precondition(model.page?.total == 70 && model.page?.basis.owner == owner
            && fixture.index.count("create:") == creates && fixture.index.count("discovery-policy:1") == 1,
            "Projection and direction switches retain the same local owner, raw path scope and discovery policy")

        // Exact-file discovery creates its own compact catalog. The source is
        // useful even though neighboring candidates are outside that catalog.
        fixture.configureNext(file)
        model.changeCaptureScope(file, selectedPath: sourceBytes); await settled(model)
        let exact = model.page!
        precondition(model.scope == file && exact.basis.owner != owner && exact.basis.files == 1
            && exact.basis.capturedFiles == 1 && exact.basis.sourceBytes == 4096
            && exact.basis.catalogReceipt.scope == file.catalog
            && exact.basis.captureScope.pathScope == file.capture && exact.complete && exact.total == 70
            && model.scope.summary.contains("Exact file") && model.scope.neighborhoodExplanation.contains("neighboring targets")
            && exact.links.allSatisfy { $0.source.id == 1 && $0.source.path.bytes == sourceBytes
                && $0.resolution == "missing" && !$0.canOpenTarget && $0.targetFile == nil })
        precondition(fixture.index.trace.contains("discovery-file:\(file.catalog.pathHex)")
            && fixture.index.trace.contains("capture-path:file:\(file.catalog.pathHex):")
            && fixture.index.count("discovery-policy:1") == 2)
        let exactReader = try await model.open(exact.links[0], from: exact, side: .evidence,
            readerTransport: fixture.readerTransport)
        precondition(exactReader.reader.page?.start == 11 && exactReader.reader.page?.text.hasPrefix("mod child;") == true)
        let beforeTarget = fixture.engine.log.filter { $0 == "create-reader" }.count
        do {
            _ = try await model.open(exact.links[0], from: exact, side: .target, readerTransport: fixture.readerTransport)
            preconditionFailure("A missing target in an exact-file catalog authorized a reader")
        } catch {}
        precondition(fixture.engine.log.filter { $0 == "create-reader" }.count == beforeTarget)
        let fileCreates = fixture.index.count("create:")
        model.prepare(refresh: true); await settled(model)
        precondition(model.scope == file && model.page?.basis.catalogReceipt.scope == file.catalog
            && model.page?.basis.captureScope.pathScope == file.capture
            && model.page?.basis.discoveryPolicyReceipt == AtlasDiscoveryPolicy.includeExcluded.wireName
            && fixture.index.count("create:") == fileCreates + 1)
        model.close()
        reader.reader.offsetInput = "0"; reader.reader.goToByte()
        exactReader.reader.offsetInput = "0"; exactReader.reader.goToByte()
        let deadline = ProcessInfo.processInfo.systemUptime + 10
        while (reader.reader.busy || exactReader.reader.busy) && ProcessInfo.processInfo.systemUptime < deadline {
            await Task.yield()
        }
        precondition(!reader.reader.busy && !exactReader.reader.busy
            && reader.reader.page?.text == ProjectLinksFixture.source(1, projection: .imports)
            && exactReader.reader.page?.text == ProjectLinksFixture.source(1, projection: .imports),
            "Independent retained readers keep their old capture and raw path after scope replacement and owner close")
        reader.reader.close(); exactReader.reader.close()
    }

    @MainActor private static func scopedCaptureRefusals() async throws {
        let rawFolder = Array("later".utf8) + [UInt8(0xff)]
        let rawFile = rawFolder + Array("/src/lib.rs".utf8)
        let scope = try AtlasProjectLinksScope(catalogScope: .init(directory: rawFolder),
            discoveryPolicy: .includeExcluded)
        let replacement = try AtlasProjectLinksScope(catalogScope: .init(file: rawFile),
            discoveryPolicy: .includeExcluded)
        // Missing capabilities must be discovered before creating an owner or
        // opening anything through a broader legacy discovery entry point.
        for missing in ["directory", "file", "capture", "policy"] {
            let fixture = ScopedProjectLinksFixture()
            let requested: AtlasProjectLinksScope
            if missing == "file" { requested = replacement }
            else if missing == "policy" { requested = try .init(discoveryPolicy: .includeExcluded) }
            else { requested = scope }
            fixture.configureNext(requested)
            var transport = fixture.index.catalogAwareTransport
            switch missing {
            case "directory": transport.openDirectoryWithPolicy = nil
            case "file": transport.openFileWithPolicy = nil
            case "capture": transport.scopedIndexBegin = nil
            default:
                transport.openWithPolicy = nil; transport.openDirectoryWithPolicy = nil
                transport.openFileWithPolicy = nil
            }
            let model = AtlasProjectLinksModel(root: "/project", projection: .imports,
                scope: requested, transport: fixture.transport(index: transport))
            model.prepare(); await settled(model)
            precondition(model.page == nil && !model.hasPreparedSources && fixture.index.count("create:") == 0
                && fixture.index.count("open:") == 0 && fixture.index.count("build-begin:") == 0
                && fixture.engine.log.isEmpty,
                "A missing scoped capability must refuse before discovery, capture or relationship work")
            model.close()
        }
        let fixture = ScopedProjectLinksFixture()
        fixture.configureNext(scope)
        let model = AtlasProjectLinksModel(root: "/project", initialPath: rawFile,
            direction: .dependencies, projection: .imports, scope: scope, transport: fixture.transport)
        model.prepare(); await settled(model)
        let accepted = model.page!
        model.explainDependency(accepted.links[0], from: accepted); await settled(model)
        let path = model.importPath!
        let retained = try await model.openImportPathStep(path.links[0], from: path, side: .evidence,
            readerTransport: fixture.readerTransport)
        precondition(path.found && path.hops == 1 && retained.reader.canPin)
        for damaged in ["discovery", "capture", "policy", "count"] {
            fixture.configureNext(replacement)
            fixture.patch { phase, value in
                var value = value
                if phase == "imports-step", value["relationships_in_progress"] as? Bool == false {
                    switch damaged {
                    case "discovery":
                        value["discovery_file"] = ScopedProjectLinksFixture.path(Array("different.rs".utf8))
                    case "capture": value["capture_scope_path_hex"] = ProjectLinksFixture.hex("different.rs".utf8)
                    case "policy": value["discovery_policy"] = AtlasDiscoveryPolicy.repositoryRules.wireName
                    default: value["catalogued_files"] = "2"
                    }
                }
                return value
            }
            model.changeCaptureScope(replacement, selectedPath: rawFile); await settled(model)
            precondition(model.scope == scope && model.pendingScope == nil && model.page?.id == accepted.id
                && model.importPath?.id == path.id && model.importPathIsCurrent
                && model.direction == .dependencies && model.selectedPath == rawFile && retained.reader.canPin,
                "A malformed scope/capture receipt must preserve the exact accepted inventory, explanation and readers")
        }
        fixture.patch { _, value in value }
        fixture.configureNext(replacement)
        fixture.engine.pause("imports-step")
        model.changeCaptureScope(replacement, selectedPath: rawFile)
        let deadline = ProcessInfo.processInfo.systemUptime + 10
        while !fixture.engine.isBlocked && ProcessInfo.processInfo.systemUptime < deadline { await Task.yield() }
        precondition(fixture.engine.isBlocked && model.pendingScope == replacement && model.scope == scope
            && model.page?.id == accepted.id && model.importPath?.id == path.id)
        model.cancel(); fixture.engine.gate.signal(); await settled(model)
        precondition(model.pendingScope == nil && model.scope == scope && model.page?.id == accepted.id
            && model.importPath?.id == path.id && model.importPathIsCurrent && retained.reader.canPin)
        let afterCancel = try await model.openImportPathStep(path.links[0], from: path, side: .target,
            readerTransport: fixture.readerTransport)
        precondition(afterCancel.reader.page?.text.hasPrefix("pub struct Child;") == true,
            "A rejected or canceled scope does not revoke the old captured path's exact target authority")
        fixture.patch { phase, value in
            var value = value
            if phase == "imports-reader" { value["discovery_policy"] = AtlasDiscoveryPolicy.repositoryRules.wireName }
            return value
        }
        let closes = fixture.engine.log.filter { $0 == "close-reader" }.count
        do {
            _ = try await model.openImportPathStep(path.links[0], from: path, side: .evidence,
                readerTransport: fixture.readerTransport)
            preconditionFailure("A reader with a different discovery policy was admitted")
        } catch {}
        precondition(fixture.engine.log.filter { $0 == "close-reader" }.count == closes + 1
            && model.importPath?.id == path.id && retained.reader.canPin && afterCancel.reader.canPin)
        fixture.patch { _, value in value }
        model.close()
        precondition(retained.reader.canPin && afterCancel.reader.canPin)
        retained.reader.close(); afterCancel.reader.close()
    }


    private static func workspacePackageWire(_ index: AtlasPreparedIndex) throws {
        let targets = ["target_file_id", "target_path", "target_revision", "target_sha256", "target_bytes"]
        func vector(_ basis: String, resolution: String = "captured", language: String = "typescript",
            kind: String = "javascript-import", destination: String = "@local/core/feature") -> [String: Any] {
            var value = ProjectLinksFixture.importPage(owner: index.basis.owner, generation: 1, command: "imports-page")
            var row = ProjectLinksFixture.importRow(1)
            row["language"] = language; row["lexical_import_kind"] = kind
            row["destination"] = destination; row["resolution_basis"] = basis; row["resolution"] = resolution
            row["source_path"] = ProjectLinksFixture.path("app/main.ts")
            row["target_path"] = ProjectLinksFixture.path("packages/core/feature.ts")
            if resolution != "captured" {
                let absent = ["missing", "ambiguous", "unresolved", "external"].contains(resolution)
                for key in absent ? targets : ["target_revision", "target_sha256", "target_bytes"] { row[key] = NSNull() }
            }
            value["resolver"] = "fcb-closed-catalog-imports-v22"
            value["cpp_angle_include_policy"] = "project-root-and-include-exact-candidates-v1"
            value["links"] = [row]; value["next_offset"] = NSNull()
            for key in ["links_seen", "retained_links", "matching_links"] { value[key] = "1" }
            return value
        }
        for basis in AtlasProjectImportEvidence.workspaceBases {
            let candidate = AtlasProjectImportEvidence.workspaceCandidateBases.contains(basis)
            let resolution = candidate ? "captured" : basis.hasSuffix("-missing") ? "missing"
                : basis.hasSuffix("-ambiguous") ? "ambiguous" : "unresolved"
            let value = vector(basis, resolution: resolution), link = try decode(value, index: index).links[0]
            let row = (value["links"] as! [[String: Any]])[0]
            precondition(link.canOpenTarget == candidate && link.label.lowercased().contains("workspace")
                && link.importEvidence?.resolutionBasis == basis && link.evidenceRange.start == 11)
            for language in ["javascript", "jsx", "typescript", "tsx"] {
                for kind in ["javascript-import", "javascript-export", "javascript-require", "javascript-dynamic-import"] {
                    _ = try decode(vector(basis, resolution: resolution, language: language, kind: kind), index: index)
                }
            }
            for (language, kind) in [("rust", "rust-use"), ("python", "python-import"), ("go", "go-import")] {
                refuse(vector(basis, resolution: resolution, language: language, kind: kind), index: index)
            }
            for destination in ["#private", "#private/sub", "../core", "@local", "pkg//entry", "node:fs", "pkg/../entry"] {
                refuse(vector(basis, resolution: resolution, destination: destination), index: index)
            }
            for status in ["captured", "unavailable", "uncaptured", "outside-capture-scope", "missing", "ambiguous", "unresolved", "external"] {
                let valid = candidate ? !["unresolved", "external"].contains(status) : status == resolution
                let changed = vector(basis, resolution: status)
                if valid { _ = try decode(changed, index: index) }
                else { refuse(changed, index: index) }
            }
            // Independent source readers repeat the same relationship and
            // resolver contract, including unresolved workspace evidence.
            for side in candidate ? [AtlasProjectLinkSide.evidence, .target] : [.evidence] {
                var receipt = ProjectLinksFixture.importReceipt(owner: index.basis.owner, reader: 77,
                    generation: 1, link: 1, side: side)
                receipt["resolver"] = value["resolver"]
                receipt["cpp_angle_include_policy"] = value["cpp_angle_include_policy"]
                receipt["relationship"] = row
                let path = row[side == .evidence ? "source_path" : "target_path"]!
                receipt["path"] = path
                var reader = receipt["reader"] as! [String: Any]; reader["path"] = path; receipt["reader"] = reader
                func admit(_ receipt: [String: Any]) throws -> AtlasProjectLinkReaderReceipt {
                    try .decode(ProjectLinksFixture.json(receipt), index: index, generation: 1,
                        link: link, side: side, destination: 77)
                }
                let opened = try admit(receipt)
                precondition(opened.initialOriginalOffset == (side == .evidence ? 11 : 0))
                for version in ["v20", "v21"] {
                    var old = receipt; old["resolver"] = "fcb-closed-catalog-imports-" + version
                    do { _ = try admit(old); preconditionFailure("Earlier reader resolver acquired workspace authority") } catch {}
                }
                var changed = receipt, claim = row; claim["destination"] = "#private"
                changed["relationship"] = claim
                do { _ = try admit(changed); preconditionFailure("Reader accepted private workspace alias") } catch {}
            }
            for version in ["v13", "v14", "v15", "v16", "v17", "v18", "v19", "v20", "v21", "v23"] {
                var old = value; old["resolver"] = "fcb-closed-catalog-imports-" + version
                if ["v13", "v14"].contains(version) { old.removeValue(forKey: "cpp_angle_include_policy") }
                refuse(old, index: index)
            }
        }
        // v22 expands only the per-link manifest allowance. Older resolver
        // bounds and the shared 32 MiB source/metadata budget remain exact.
        var budget = vector("javascript-package-target")
        let scanned = UInt64(budget["scanned_source_files"] as! String)!
        budget["parsed_module_bytes"] = String((5 * scanned + 16) * 65_536)
        _ = try decode(budget, index: index)
        budget["parsed_module_bytes"] = String((5 * scanned + 16) * 65_536 + 1)
        refuse(budget, index: index)
        budget["resolver"] = "fcb-closed-catalog-imports-v21"
        budget["parsed_module_bytes"] = String((5 * scanned + 1) * 65_536)
        _ = try decode(budget, index: index)
        budget["parsed_module_bytes"] = String((5 * scanned + 1) * 65_536 + 1)
        refuse(budget, index: index)
        var aggregate = ProjectLinksFixture.importPage(owner: index.basis.owner, generation: 1, command: "imports-page")
        aggregate["resolver"] = "fcb-closed-catalog-imports-v22"
        aggregate["cpp_angle_include_policy"] = "project-root-and-include-exact-candidates-v1"
        for key in ["links_seen", "retained_links", "matching_links"] { aggregate[key] = "4096" }
        let parsed = UInt64(aggregate["parsed_source_bytes"] as! String)!
        aggregate["parsed_module_bytes"] = String(33_554_432 - parsed)
        _ = try decode(aggregate, index: index)
        aggregate["parsed_module_bytes"] = String(33_554_433 - parsed)
        refuse(aggregate, index: index)
    }

    private static func packageWire(_ index: AtlasPreparedIndex) throws {
        let atComponentLimit = Array(repeating: "a", count: 128).joined(separator: "/")
        let overComponentLimit = Array(repeating: "a", count: 129).joined(separator: "/")
        let targetFields = ["target_file_id", "target_path", "target_revision", "target_sha256", "target_bytes"]
        func vector(_ basis: String = "javascript-package-target",
            language: String = "typescript", kind: String = "javascript-import",
            destination: String = "@local/core") -> [String: Any] {
            var value = ProjectLinksFixture.importPage(owner: index.basis.owner, generation: 1, command: "imports-page")
            var row = ProjectLinksFixture.importRow(1)
            row["language"] = language; row["lexical_import_kind"] = kind
            row["destination"] = destination; row["resolution_basis"] = basis
            row["source_path"] = ProjectLinksFixture.path("app/main.ts")
            row["target_path"] = ProjectLinksFixture.path("core/index.ts")
            value["resolver"] = "fcb-closed-catalog-imports-v19"
            value["cpp_angle_include_policy"] = "project-root-and-include-exact-candidates-v1"
            value["links"] = [row]; value["next_offset"] = NSNull()
            for key in ["links_seen", "retained_links", "matching_links"] { value[key] = "1" }
            return value
        }
        let valid = vector(), reference = try decode(valid, index: index).links[0]
        for basis in AtlasProjectImportEvidence.cargoLibraryBases {
            var cargo = vector(basis, language: "rust", kind: "rust-use", destination: "cargo_api::Token")
            var row = (cargo["links"] as! [[String: Any]])[0]
            row["source_path"] = ProjectLinksFixture.path("tests/use_api.rs")
            row["target_path"] = ProjectLinksFixture.path("src/lib.rs")
            cargo["links"] = [row]
            cargo["resolver"] = "fcb-closed-catalog-imports-v20"
            let candidate = try decode(cargo, index: index).links[0]
            precondition(candidate.canOpenTarget)
            cargo["resolver"] = "fcb-closed-catalog-imports-v19"
            refuse(cargo, index: index)
        }
        var previous = valid
        previous["resolver"] = "fcb-closed-catalog-imports-v18"
        _ = try decode(previous, index: index)
        for basis in AtlasProjectImportEvidence.packageCandidateBases {
            for language in ["javascript", "jsx", "typescript", "tsx"] {
                for kind in ["javascript-import", "javascript-export", "javascript-require", "javascript-dynamic-import"] {
                    let link = try decode(vector(basis, language: language, kind: kind), index: index).links[0]
                    precondition(link.canOpenTarget && link.importEvidence?.resolutionBasis == basis
                        && link.importEvidence?.language == language && link.importEvidence?.kind == kind)
                    precondition(link.source == reference.source && link.evidenceRange == reference.evidenceRange
                        && link.specifierRange == reference.specifierRange && link.target == reference.target)
                    precondition(link.label.contains("runtime binding is not resolved")
                        && link.evidenceLabel.contains("not compiler resolved"))
                }
            }
            for resolution in ["unavailable", "uncaptured", "outside-capture-scope", "missing", "ambiguous"] {
                var value = vector(basis), row = (value["links"] as! [[String: Any]])[0]
                row["resolution"] = resolution
                let absentTarget = ["missing", "ambiguous"].contains(resolution)
                for key in absentTarget ? targetFields : ["target_revision", "target_sha256", "target_bytes"] {
                    row[key] = NSNull()
                }
                value["links"] = [row]
                let link = try decode(value, index: index).links[0]
                precondition(!link.canOpenTarget && link.evidenceRange == reference.evidenceRange)
                precondition(absentTarget ? link.targetFile == nil : link.targetFile == 4)
                if resolution == "missing" { precondition(link.label.contains("absent from the captured catalog")) }
                if resolution == "ambiguous" { precondition(link.label.contains("Several package source candidates")) }
            }
            for resolution in ["external", "unresolved"] {
                var value = vector(basis), row = (value["links"] as! [[String: Any]])[0]
                row["resolution"] = resolution
                for key in targetFields { row[key] = NSNull() }
                value["links"] = [row]; refuse(value, index: index)
            }
        }
        for destination in ["plain-name", "pkg/sub", "@scope/pkg", "@scope/pkg/sub", "#internal", "#internal/sub", "@scope/.hidden", "#.hidden", atComponentLimit] {
            _ = try decode(vector(destination: destination), index: index)
        }
        for basis in AtlasProjectImportEvidence.packageBases {
            var value = vector(basis), row = (value["links"] as! [[String: Any]])[0]
            if AtlasProjectImportEvidence.packageUnresolvedBases.contains(basis) {
                row["resolution"] = "unresolved"
                for key in targetFields { row[key] = NSNull() }
                value["links"] = [row]
                let unresolved = try decode(value, index: index).links[0]
                precondition(!unresolved.canOpenTarget && unresolved.targetFile == nil)
                var forged = value, changed = row
                changed["target_file_id"] = "4"; changed["target_path"] = ProjectLinksFixture.path("core/index.ts")
                forged["links"] = [changed]; refuse(forged, index: index)
            }
            _ = try decode(value, index: index)
            for (language, kind) in [("rust", "rust-use"), ("python", "python-import"), ("java", "java-import")] {
                var bad = value, changed = row
                changed["language"] = language; changed["lexical_import_kind"] = kind
                bad["links"] = [changed]; refuse(bad, index: index)
            }
            for destination in ["", "./pkg", "../pkg", ".hidden", "/pkg", "@scope", "#", "#/pkg", "a//b", "a/../b",
                "a/./b", "a/", "node:fs", "a*b", "a?b", "a#b", "a%b", "a\\b", "a\nb", "a~b", "é", overComponentLimit] {
                var bad = value, changed = row; changed["destination"] = destination
                bad["links"] = [changed]; refuse(bad, index: index)
            }
            var repeated = value; repeated.removeValue(forKey: "links"); repeated["relationship"] = row
            try AtlasProjectImportEvidence.validateRoot(AtlasIndexWire.decode(ProjectLinksFixture.json(repeated)))
            for version in ["v13", "v14", "v15", "v16", "v17", "v23"] {
                var old = value, oldReader = repeated
                old["resolver"] = "fcb-closed-catalog-imports-" + version
                oldReader["resolver"] = "fcb-closed-catalog-imports-" + version
                if ["v13", "v14"].contains(version) {
                    old.removeValue(forKey: "cpp_angle_include_policy")
                    oldReader.removeValue(forKey: "cpp_angle_include_policy")
                }
                refuse(old, index: index)
                do {
                    try AtlasProjectImportEvidence.validateRoot(AtlasIndexWire.decode(ProjectLinksFixture.json(oldReader)))
                    preconditionFailure("Earlier resolver acquired package target authority")
                } catch {}
            }
        }
        for key in ["compiler_resolved", "semantic_complete"] {
            var bad = valid; bad[key] = true; refuse(bad, index: index)
        }
        var missingPolicy = valid; missingPolicy.removeValue(forKey: "cpp_angle_include_policy")
        refuse(missingPolicy, index: index)
    }

    @MainActor static func main() async throws {
        try await scopedCaptureNavigation()
        try await scopedCaptureRefusals()
        try await graphNavigation()
        try await pathNavigation()
        for encoding in [nil, "utf16le", "utf16be"] as [String?] {
            try await selectedImport(encoding: encoding)
        }
        try await largeSourceReaders()
        let fixture = ProjectLinksFixture(includesImports: true), index = try await prepared(fixture)
        try ProjectLinksGeometryTests.run(index, projection: .imports)
        try wire(index)
        try graphWire(index)
        try pathWire(index)
        try pythonWire(index)
        try cppWire(index)
        try cppProjectIncludeWire(index)
        try goWire(index)
        try cargoDependencyWire(index)
        try cargoWorkspaceMetadataWire(index)
        try javaWire(index)
        try javascriptLoadWire(index)
        try typescriptSourceWire(index)
        try typescriptConfigWire(index)
        try packageWire(index)
        try workspacePackageWire(index)
        try rustUseWire(index)
        try inlineRustUseWire(index)
        try rustPathModuleWire(index)
        let live = ProjectLinksFixture(includesImports: true)
        let model = AtlasProjectLinksModel(root: "/project", transport: live.transport)
        precondition(model.availableProjections == [.documentation, .imports])
        model.prepare(); await settled(model)
        let documentation = model.page!
        let documentReader = try await model.open(documentation.links[0], from: documentation,
            side: .evidence, readerTransport: live.readerTransport)
        model.selectProjection(.imports); await settled(model)
        let imports = model.page!
        precondition(imports.projection == .imports && imports.generation == 1 && live.index.count("create:") == 1,
            "Imports must reuse the frozen capture without replacing the Markdown inventory")
        let evidence = try await model.open(imports.links[0], from: imports, side: .evidence, readerTransport: live.readerTransport)
        let target = try await model.open(imports.links[0], from: imports, side: .target, readerTransport: live.readerTransport)
        precondition(evidence.reader.page?.start == 11 && evidence.reader.page?.text.hasPrefix("mod child;") == true
            && evidence.evidenceLabel.contains("11..<21") && !evidence.reader.canRefresh)
        precondition(target.reader.page?.start == 0 && target.reader.page?.text.hasPrefix("pub struct Child;") == true
            && target.evidenceLabel.contains("candidate") && target.evidenceLabel.contains("Compiler resolution"))
        let creates = live.log.filter { $0 == "create-reader" }.count
        do {
            _ = try await model.open(documentation.links[0], from: documentation, side: .evidence, readerTransport: live.readerTransport)
            preconditionFailure("Equal generation in another projection authorized an old row")
        } catch {}
        precondition(live.log.filter { $0 == "create-reader" }.count == creates)
        model.selectPath(Array("src/child.rs".utf8), direction: .incoming); await settled(model)
        precondition(model.page?.total == 70 && model.page?.filterFile == 4)
        model.loadPage(start: 64); await settled(model)
        precondition(model.page?.links.count == 6 && model.page?.links.first?.id == 65)
        model.selectProjection(.documentation); await settled(model)
        precondition(model.page?.projection == .documentation && model.page?.total == 0
            && model.page?.generation == 1 && model.selectedPath == Array("src/child.rs".utf8)
            && live.log.filter { $0 == "begin" }.count == 1,
            "Projection switching preserves the exact file filter and previously built inventory")
        model.selectProjection(.imports); await settled(model)
        precondition(model.page?.total == 70 && model.page?.generation == 1
            && live.log.filter { $0 == "imports-begin" }.count == 1)
        model.prepare(); await settled(model)
        precondition(model.page?.generation == 1 && live.index.count("create:") == 1
            && live.log.filter { $0 == "imports-begin" }.count == 1,
            "Reloading imports retains its accepted backend generation without recapture or extraction")
        model.selectProjection(.documentation); await settled(model)
        precondition(model.page?.generation == 1, "Reloading imports preserves the Markdown inventory")

        model.selectProjection(.imports); await settled(model)
        let accepted = model.page!
        live.patch { phase, value in
            var value = value
            if phase == "imports-reader" { value["initial_original_offset"] = "12" }
            return value
        }
        let closedBefore = live.log.filter { $0 == "close-reader" }.count
        do {
            _ = try await model.open(accepted.links[0], from: accepted, side: .evidence, readerTransport: live.readerTransport)
            preconditionFailure("Changed evidence offset published a reader")
        } catch {}
        precondition(live.log.filter { $0 == "close-reader" }.count == closedBefore + 1 && evidence.reader.page?.start == 11)
        live.patch { _, value in value }

        live.patch { phase, value in
            var value = value
            if phase == "imports-step", value["examined_source_files"] as? String == "2" {
                value["relationship_generation"] = "999"
            }
            return value
        }
        for _ in 0..<2 {
            model.prepare(refresh: true); await settled(model)
            precondition(model.page?.id == accepted.id && model.page?.basis == accepted.basis
                && model.projection == .imports && model.direction == .incoming
                && model.selectedPath == Array("src/child.rs".utf8)
                && model.canFollowDocumentLinks(from: documentReader),
                "Repeated rejected import replacements preserve both accepted projection inventories")
        }
        live.patch { _, value in value }
        live.pause("imports-step"); model.prepare(refresh: true)
        let refreshDeadline = ProcessInfo.processInfo.systemUptime + 10
        while !live.isBlocked && ProcessInfo.processInfo.systemUptime < refreshDeadline { await Task.yield() }
        precondition(live.isBlocked && model.page?.id == accepted.id
            && model.relationshipProgress?.projection == .imports,
            "Import refresh progress must not replace accepted rows")
        model.cancel(); live.gate.signal(); await settled(model)
        precondition(model.page?.id == accepted.id && model.projection == .imports
            && model.relationshipProgress == nil && model.canFollowDocumentLinks(from: documentReader))
        let retainedTarget = try await model.open(accepted.links[0], from: accepted, side: .target,
            readerTransport: live.readerTransport)
        precondition(retainedTarget.reader.page?.start == 0,
            "Failed and canceled import refreshes leave original catalog targets openable")
        retainedTarget.reader.close()
        let createsBeforeRefresh = live.index.count("create:")
        model.prepare(refresh: true); await settled(model)
        precondition(model.page?.generation == 1 && model.page?.basis != accepted.basis
            && live.index.count("create:") == createsBeforeRefresh + 1
            && !model.canFollowDocumentLinks(from: documentReader))
        model.selectProjection(.documentation); await settled(model)
        precondition(model.page?.generation == 1 && live.log.filter { $0 == "begin" }.count == 2,
            "A new capture invalidates both projection inventories")
        model.close()
        precondition(documentReader.reader.page != nil && evidence.reader.page?.start == 11 && target.reader.page?.start == 0,
            "Opened captures survive closing the relationship owner")
        documentReader.reader.close(); evidence.reader.close(); target.reader.close()

        let canceled = ProjectLinksFixture(includesImports: true)
        let canceledModel = AtlasProjectLinksModel(root: "/project", transport: canceled.transport)
        canceledModel.prepare(); await settled(canceledModel)
        let retainedDocumentation = canceledModel.page!
        canceled.pause("imports-step"); canceledModel.selectProjection(.imports)
        let deadline = ProcessInfo.processInfo.systemUptime + 10
        while !canceled.isBlocked && ProcessInfo.processInfo.systemUptime < deadline { await Task.yield() }
        precondition(canceled.isBlocked && canceledModel.page?.id == retainedDocumentation.id
            && canceledModel.projection == .documentation && canceledModel.relationshipProgress?.projection == .imports)
        canceledModel.cancel(); canceled.gate.signal(); await settled(canceledModel)
        precondition(canceledModel.page?.id == retainedDocumentation.id && canceledModel.hasPreparedSources
            && canceledModel.projection == .documentation && canceledModel.relationshipProgress == nil,
            "Canceling an unbuilt projection preserves the accepted projection and rows")
        canceledModel.selectProjection(.documentation); await settled(canceledModel)
        precondition(canceledModel.page?.generation == 1 && canceled.log.filter { $0 == "begin" }.count == 1)
        canceledModel.selectProjection(.imports); await settled(canceledModel)
        precondition(canceledModel.page?.generation == 2, "Canceled import attempts consume only their own namespace")
        canceledModel.close()

        let retiring = ProjectLinksFixture(includesImports: true)
        let retiringModel = AtlasProjectLinksModel(root: "/project", projection: .imports, transport: retiring.transport)
        retiring.pause("imports-begin"); retiringModel.prepare()
        let closeDeadline = ProcessInfo.processInfo.systemUptime + 10
        while !retiring.isBlocked && ProcessInfo.processInfo.systemUptime < closeDeadline { await Task.yield() }
        precondition(retiring.isBlocked)
        retiringModel.close(); retiring.gate.signal(); await settled(retiringModel)
        precondition(retiringModel.page == nil && !retiringModel.hasPreparedSources)
        print("AtlasProjectImportsTests: projection reuse, exact evidence, target candidates and cancellation passed")
    }
}
