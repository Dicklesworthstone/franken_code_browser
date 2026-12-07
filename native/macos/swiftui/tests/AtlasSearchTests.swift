import Foundation

@main struct AtlasSearchTests {
    static var checks = 0
    static func check(_ condition: @autoclosure () -> Bool, _ message: String) {
        precondition(condition(), message)
        checks += 1
    }
    static func qualifiedStructureWitnesses() throws {
        func accepts(_ qualified: String?, basis: String? = AtlasSearchQualification.basis,
            name: String = "run", language: String = "typescript",
            evidence: String = AtlasSearchMode.symbols.evidence, slug: String? = nil, kind: String? = nil) -> Bool {
            AtlasSearchQualification.admits(name: name, qualifiedName: qualified, qualificationBasis: basis,
                language: language, evidence: evidence, headingSlug: slug, kind: kind)
        }
        let cpp = AtlasSearchQualification.Origin.cppDeclarator.rawValue
        check(accepts("net::Server::run", basis: cpp, language: "cpp", kind: "function"),
            "A written C++ declarator qualifies an out-of-line function")
        check(!accepts("Server::run", basis: cpp, language: "rust", kind: "function")
            && !accepts("Server::run", basis: cpp, language: "cpp", kind: "class")
            && !accepts("Box<T>::run", basis: cpp, language: "cpp", kind: "function")
            && !accepts("net::::run", basis: cpp, language: "cpp", kind: "function"),
            "Written C++ qualification requires the admitted callable and simple name path")
        let receiver = AtlasSearchQualification.goReceiver
        check(accepts("Service.run", basis: receiver, language: "go", kind: "method"), "Go receiver method admitted")
        check(!accepts("Service.run", basis: receiver, kind: "method")
            && !accepts("Service.run", basis: receiver, language: "go", kind: "function")
            && !accepts("pkg.Service.run", basis: receiver, language: "go", kind: "method"),
            "Receiver evidence does not authorize other languages, free functions or package bindings")
        check(accepts(nil, basis: nil), "Legacy leaf witnesses remain valid")
        check(accepts("Service.run") && accepts("outer::inner::run", language: "cpp"),
            "Lexical ancestor labels retain language-specific separators")
        check(accepts("Box<T>::run", language: "cpp") && accepts("outer :: inner::run", language: "cpp"),
            "Exact lexical namespace punctuation is not replaced with an identifier grammar")
        for invalid in ["run", ".run", "Service.", "Service.other", "Service::run", "Service..run", "S\0.run",
            String(repeating: "x", count: 4093) + ".run"] {
            check(!accepts(invalid), "Invalid qualified evidence is refused")
        }
        check(accepts(String(repeating: "x", count: 4092) + ".run"), "The 4096-byte qualification bound is inclusive")
        check(!accepts(nil) && !accepts("Service.run", basis: nil) && !accepts("Service.run", basis: "compiler-resolved"),
            "The qualified label and its exact lexical basis are inseparable")
        check(!accepts("Service.run", language: "text")
            && !accepts("Service.run", evidence: AtlasSearchMode.headings.evidence, slug: "run")
            && !accepts("Service.run", evidence: AtlasSearchMode.occurrences.evidence),
            "Headings and occurrences cannot acquire symbol qualification")
        check(!accepts("Service.e\u{301}", name: "é"), "Qualification must end in the exact leaf UTF-8 bytes")
        let leaf = AtlasSearchStructure(name: "run", kind: "method", language: "typescript",
            evidence: AtlasSearchMode.symbols.evidence, candidate: 3, headingSlug: nil,
            evidenceStart: 4, evidenceEnd: 40)
        var first = leaf; first.qualifiedName = "Café.run"
        var second = leaf; second.qualifiedName = "Cafe\u{301}.run"
        check(first.displayName == "Café.run" && leaf.displayName == "run"
            && first.name == leaf.name && first.evidenceStart == leaf.evidenceStart && first.evidenceEnd == leaf.evidenceEnd,
            "Presentation uses ancestry while source and selection witnesses keep the leaf")
        check(first != second && first != leaf && Set([leaf, first, second]).count == 3,
            "Qualification equality and hashing preserve canonical UTF-8 differences")
        var declarator = first
        declarator.qualificationOrigin = .cppDeclarator
        check(first != declarator && Set([first, declarator]).count == 2,
            "Lookup basis contributes to result identity even for the same display name")
        check(first.metadataBytes == leaf.metadataBytes + first.qualifiedName!.utf8.count,
            "Qualified label bytes are charged to retained metadata")
        for (query, mode, accepted) in [
            ("Service.run", AtlasSearchNameMode.exact, true), ("Service.ru", .prefix, true),
            ("Service.un", .contains, true), ("package.Service.run", .exact, true),
            ("Serv.run", .exact, false), ("service.run", .exact, false), ("Other.run", .exact, false),
            ("Service::run", .exact, false), ("Service.", .contains, false)
        ] {
            check(AtlasSearchQualification.matchesExactCase(name: "run", qualifiedName: "package.Service.run",
                language: "typescript", needle: query, mode: mode) == accepted,
                "Only the final leaf uses the supplied name predicate")
        }
        check(AtlasSearchQualification.matchesExactCase(name: "outer::inner", qualifiedName: nil,
            language: "cpp", needle: "outer::inner", mode: .exact), "Leaf spelling with punctuation remains searchable")
    }

    static func rawSearchLocations() throws {
        let raw: [UInt8] = [0xff, 47, 0xfe, 46, 114, 115]
        let file = try AtlasSearchPathScope(kind: .file, rawPath: raw)
        let directory = try AtlasSearchPathScope(kind: .directory, rawPath: [0xff])
        let replacement = try AtlasSearchPathScope(kind: .file, path: String(decoding: raw, as: UTF8.self))
        let displayAlias = try AtlasSearchPathScope(kind: .file, path: file.path)
        check(file != replacement && file != displayAlias && !file.admitsRawPath(displayAlias.rawPath),
            "A lossy UTF-8 spelling or hex display string cannot borrow a raw file's identity")
        check(file.admitsRawPath(raw) && !file.admitsRawPath(raw + [97])
            && directory.admitsRawPath(raw) && !directory.admitsRawPath([0xff, 97, 47, 98]),
            "Raw file equality and directory component boundaries are exact")
        let fileCatalog = try AtlasSearchCatalogScope(file: raw)
        let folderCatalog = try AtlasSearchCatalogScope(directory: [0xff])
        check(file.isContained(in: fileCatalog) && file.isContained(in: folderCatalog)
            && directory.isContained(in: folderCatalog) && !directory.isContained(in: fileCatalog)
            && !replacement.isContained(in: folderCatalog), "Discovery preserves independent raw scope bounds")
        file.withCString { kind, pointer in
            let bytes = UnsafeBufferPointer(start: pointer, count: raw.count + 1).map { UInt8(bitPattern: $0) }
            check(kind == 2 && bytes == raw + [0], "Native search receives the original bytes and one terminator")
        }
        try file.validateEcho(kind: "file", path: nil, hex: "ff2ffe2e7273")
        check(file.pathHex == "ff2ffe2e7273", "Non-UTF-8 query receipts use exact hex and JSON null text")
        for (label, hex) in [(file.path as String?, file.pathHex), (replacement.path, file.pathHex), (nil, "fe")] {
            do {
                try file.validateEcho(kind: "file", path: label, hex: hex)
                preconditionFailure("Unrelated raw scope echo accepted")
            } catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        do {
            try AtlasSearchCatalogReceipt.validateFieldPresence(in: Data(#"{"scope_path_kind":"file","scope_path_hex":"ff"}"#.utf8))
            preconditionFailure("Missing raw path echo accepted as an explicit JSON null")
        } catch AtlasSearchError.invalidResponse { checks += 1 }
        try AtlasSearchCatalogReceipt.validateFieldPresence(in: Data(#"{"scope_path_kind":"file","scope_path_hex":"ff","scope_path":null}"#.utf8))
        for invalid: [UInt8] in [[0xff, 0], [0xff, 47, 46, 46], [47, 0xff], [0xff, 47], [UInt8](repeating: 0xff, count: 4097)] {
            do { _ = try AtlasSearchPathScope(kind: .file, rawPath: invalid); preconditionFailure("Invalid native path accepted") }
            catch AtlasSearchError.invalidPathScope { checks += 1 }
        }
    }

    static func catalogScopes() throws {
        let folder = try AtlasSearchCatalogScope(directory: Array("zz-late".utf8))
        let query = try AtlasSearchPathScope(kind: .directory, path: "zz-late")
        let input = try AtlasSearchInput(root: "/repo", query: "needle", pathScope: query, catalogScope: folder)
        check(input.root == "/repo" && input.catalogScope == folder && input.pathScope == query,
            "Independent discovery preserves the original root and root-relative query")
        let legacy = try AtlasSearchInput(root: "/repo", query: "needle", pathScope: query)
        check(legacy.catalogScope.isWorkspace, "Standalone path-filter callers preserve their workspace catalog default")
        check(!folder.containsFile(Array("zz-later/a.rs".utf8)) && folder.containsFile(Array("zz-late/a.rs".utf8)),
            "Directory discovery contains only paths below the exact slash-delimited boundary")
        let raw = try AtlasSearchCatalogScope(directory: [122, 255, 92, 45])
        check(raw.directoryHex == "7aff5c2d" && raw.directory == [122, 255, 92, 45],
            "Non-UTF8 names and Unix backslashes survive discovery identity without normalization")
        let composed = try AtlasSearchCatalogScope(directory: Array("café".utf8))
        let decomposed = try AtlasSearchCatalogScope(directory: Array("cafe\u{301}".utf8))
        check(composed != decomposed, "Canonically equivalent display names remain distinct directories")
        for path in [Array("/a".utf8), Array("a/".utf8), Array("a//b".utf8), Array("a/../b".utf8),
                     Array("./a".utf8), [97, 0], Array(repeating: UInt8(97), count: 2049),
                     Array(Array(repeating: "a", count: 32).joined(separator: "/").utf8)] {
            do { _ = try AtlasSearchCatalogScope(directory: path); preconditionFailure("Invalid discovery directory accepted") }
            catch AtlasSearchError.invalidCatalogScope { checks += 1 }
        }
        let deepestDirectory = try AtlasSearchCatalogScope(directory: Array(Array(repeating: "a", count: 31).joined(separator: "/").utf8))
        check(deepestDirectory.directory.filter { $0 == 47 }.count == 30, "The full admitted directory depth remains available")
        let longestDirectory = try AtlasSearchCatalogScope(directory: Array(repeating: UInt8(97), count: 2048))
        check(longestDirectory.directory.count == 2048,
            "The exact directory ABI limit remains available")
        for scope in [AtlasSearchPathScope.workspace,
                      try AtlasSearchPathScope(kind: .directory, path: "other"),
                      try AtlasSearchPathScope(kind: .file, path: "zz-later/a.rs")] {
            do {
                _ = try AtlasSearchInput(root: "/repo", query: "needle", pathScope: scope, catalogScope: folder)
                preconditionFailure("A narrow discovery catalog admitted a wider query")
            } catch AtlasSearchError.invalidCatalogScope { checks += 1 }
        }
        let receipt = try AtlasSearchCatalogReceipt(scope: folder, kind: "directory",
            directory: .init(encoding: "unix-bytes", hex: folder.directoryHex, display: "zz-late"), pathBasis: "project-root")
        try receipt.validate(kind: "directory",
            directory: .init(encoding: "unix-bytes", hex: folder.directoryHex, display: "another display label"), pathBasis: "project-root")
        for (kind, hex, basis) in [("workspace", folder.directoryHex, "project-root"),
                                   ("directory", composed.directoryHex, "project-root"),
                                   ("directory", folder.directoryHex.uppercased(), "directory-root"),
                                   ("directory", folder.directoryHex, "directory-root")] {
            do {
                try receipt.validate(kind: kind, directory: .init(encoding: "unix-bytes", hex: hex, display: "zz-late"), pathBasis: basis)
                preconditionFailure("Changed discovery receipt accepted")
            } catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        do {
            _ = try AtlasSearchCatalogReceipt(scope: folder, kind: nil, directory: nil, pathBasis: nil)
            preconditionFailure("A directory request borrowed an unlabeled legacy workspace")
        } catch AtlasSearchError.invalidResponse { checks += 1 }
        do {
            try AtlasSearchCatalogReceipt.legacyWorkspace.validate(kind: "workspace", directory: nil, pathBasis: "project-root")
            preconditionFailure("A legacy owner introduced an unpinned discovery claim")
        } catch AtlasSearchError.invalidResponse { checks += 1 }
        let windowSource = AtlasSearchResultWindowSource(index: UUID(), input: input, countAllMatches: true)
        let request = AtlasSearchResultWindowRequest(source: windowSource, offset: 1000)
        let nextWindow = try AtlasSearchInput(root: "/repo", query: "needle", pathScope: query,
            catalogScope: folder, resultWindow: request)
        check(nextWindow.catalogScope == folder && windowSource.matches(nextWindow, countAllMatches: true),
            "A result-window capability retains its original discovery directory")
        do {
            _ = try AtlasSearchInput(root: "/repo", query: "needle", pathScope: query, resultWindow: request)
            preconditionFailure("A result window borrowed the same path filter under a different discovery catalog")
        } catch AtlasSearchError.invalidRequest { checks += 1 }
        var context = AtlasSearchContext(root: "/repo", query: "needle", loadGeneration: UUID(),
            atlasRevision: UUID(), scope: "All files", customExtensions: "")
        let wholeProject = context
        context.catalogKind = .directory; context.catalogPath = folder.directory
        check(!context.matches(wholeProject), "Stale actions cannot borrow another catalog's root-identical query")
    }

    static func exactFileCatalogScopes() throws {
        let raw = Array("zz-late/chosen.rs".utf8)
        let catalog = try AtlasSearchCatalogScope(file: raw)
        let sameNamedDirectory = try AtlasSearchCatalogScope(directory: raw)
        let path = try AtlasSearchPathScope(kind: .file, path: "zz-late/chosen.rs")
        let input = try AtlasSearchInput(root: "/repo", query: "needle", pathScope: path, catalogScope: catalog)
        check(catalog.kind == .file && catalog.file == raw && catalog.directory.isEmpty
            && catalog != sameNamedDirectory && !catalog.isWorkspace,
            "A file catalog cannot alias a workspace or directory with equal raw path bytes")
        check(catalog.containsFile(raw) && !catalog.containsFile(raw + Array("/child.rs".utf8))
            && !catalog.containsFile(Array("zz-late/chosen.rs2".utf8)),
            "Exact-file discovery admits precisely one member, never descendants or prefixes")
        for wider in [AtlasSearchPathScope.workspace,
                      try AtlasSearchPathScope(kind: .directory, path: "zz-late"),
                      try AtlasSearchPathScope(kind: .directory, path: "zz-late/chosen.rs"),
                      try AtlasSearchPathScope(kind: .file, path: "zz-late/other.rs")] {
            do {
                _ = try AtlasSearchInput(root: "/repo", query: "needle", pathScope: wider, catalogScope: catalog)
                preconditionFailure("A one-file catalog admitted another source universe")
            } catch AtlasSearchError.invalidCatalogScope { checks += 1 }
        }
        let opaque = try AtlasSearchCatalogScope(file: [122, 255, 92, 45, 47, 97])
        check(opaque.pathHex == "7aff5c2d2f61" && opaque.file == [122, 255, 92, 45, 47, 97],
            "Exact-file catalog identity preserves undecodable names and Unix backslashes")
        let longest = try AtlasSearchCatalogScope(file: Array(repeating: UInt8(97), count: 2048))
        let deepest = try AtlasSearchCatalogScope(file: Array(Array(repeating: "a", count: 32).joined(separator: "/").utf8))
        check(longest.file.count == 2048 && deepest.file.filter { $0 == 47 }.count == 31,
            "The admitted file boundary includes the filename below 31 parent components")
        for invalid in [[], [0], Array("/a".utf8), Array("a/".utf8), Array("a//b".utf8),
                        Array("a/../b".utf8), Array("./a".utf8), Array(repeating: UInt8(97), count: 2049),
                        Array(Array(repeating: "a", count: 33).joined(separator: "/").utf8)] {
            do { _ = try AtlasSearchCatalogScope(file: invalid); preconditionFailure("Invalid file discovery path accepted") }
            catch AtlasSearchError.invalidCatalogScope { checks += 1 }
        }
        let coverage = try AtlasSearchDiscoveryCoverage(excluded: "0", unavailable: "0", symlinks: "0", special: "0")
        let payload = AtlasSearchCatalogReceipt.Path(encoding: "unix-bytes", hex: catalog.pathHex, display: "chosen.rs")
        let receipt = try AtlasSearchCatalogReceipt(scope: catalog, kind: "file", directory: nil, file: payload,
            pathBasis: "project-root", hasFileEcho: true, discoveryCoverage: coverage)
        try receipt.validate(kind: "file", directory: nil, file: payload, pathBasis: "project-root",
            hasFileEcho: true, discoveryCoverage: coverage)
        for missing in ["file-presence", "coverage", "file-payload", "directory-null", "path-basis"] {
            do {
                _ = try AtlasSearchCatalogReceipt(scope: catalog, kind: "file",
                    directory: missing == "directory-null" ? payload : nil,
                    file: missing == "file-payload" ? nil : payload,
                    pathBasis: missing == "path-basis" ? "file-root" : "project-root",
                    hasFileEcho: missing != "file-presence",
                    discoveryCoverage: missing == "coverage" ? nil : coverage)
                preconditionFailure("Incomplete exact-file receipt accepted")
            } catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        let keys = ["discovery_excluded_entries", "discovery_unavailable_entries",
                    "discovery_symlinks_not_followed", "discovery_special_objects"]
        var modern: [String: Any] = ["discovery_scope": "file", "discovery_directory": NSNull(),
            "discovery_file": ["encoding": "unix-bytes", "hex": catalog.pathHex, "display": "chosen.rs"],
            "path_basis": "project-root"]
        for key in keys { modern[key] = "0" }
        let present = try AtlasSearchCatalogReceipt.validateFieldPresence(in: JSONSerialization.data(withJSONObject: modern))
        check(present.hasEcho && present.hasFileEcho && present.discoveryCoverage == coverage,
            "The exact-file wire pins both full field presence and discovery accounting")
        for missing in ["discovery_scope", "discovery_directory", "discovery_file", "path_basis"] + keys {
            var value = modern; value.removeValue(forKey: missing)
            do {
                _ = try AtlasSearchCatalogReceipt.validateFieldPresence(in: JSONSerialization.data(withJSONObject: value))
                preconditionFailure("A partial exact-file envelope was accepted")
            } catch { checks += 1 }
        }
        for bad in ["-1", "00", "+1", "18446744073709551616"] {
            do {
                _ = try AtlasSearchDiscoveryCoverage(excluded: bad, unavailable: "0", symlinks: "0", special: "0")
                preconditionFailure("Noncanonical discovery counter accepted")
            } catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        let excluded = try AtlasSearchDiscoveryCoverage(excluded: "1", unavailable: "0", symlinks: "0", special: "0")
        let skipped = AtlasSearchReport(hits: [], complete: true, truncated: false, unavailableFiles: 0,
            unsupportedFiles: 0, matchesSeen: 0, pathScope: path, catalogScope: catalog, discoveryCoverage: excluded)
        check(skipped.summary.contains("excluded from discovery") && !skipped.summary.hasPrefix("No ")
            && skipped.summary.contains("If a repository ignore rule"),
            "An ignored selected file is explained as excluded, with a conditional policy hint")
        var stillExcluded = skipped
        stillExcluded.discoveryPolicy = .includeExcluded
        check(stillExcluded.summary.contains("excluded from discovery")
            && !stillExcluded.summary.contains("try Include excluded files"),
            "Independent artifact exclusions never promise that an already enabled inclusion policy can bypass them")
        stillExcluded.visibleMissingFiles = 1
        check(!stillExcluded.summary.contains("requested visible"),
            "A missing exact file is not mislabeled as a visible-atlas request")
        let source = AtlasSearchResultWindowSource(index: UUID(), input: input, countAllMatches: true)
        let request = AtlasSearchResultWindowRequest(source: source, offset: 1000)
        let continuation = try AtlasSearchInput(root: "/repo", query: "needle", pathScope: path,
            catalogScope: catalog, resultWindow: request)
        check(source.matches(continuation, countAllMatches: true), "An exact-file window keeps its source catalog")
        do {
            _ = try AtlasSearchInput(root: "/repo", query: "needle", pathScope: path,
                catalogScope: AtlasSearchCatalogScope(directory: Array("zz-late".utf8)), resultWindow: request)
            preconditionFailure("A file result window borrowed a parent directory's captures")
        } catch AtlasSearchError.invalidRequest { checks += 1 }
        var context = AtlasSearchContext(root: "/repo", query: "needle", loadGeneration: UUID(),
            atlasRevision: UUID(), scope: "All files", customExtensions: "", catalogKind: .file, catalogPath: raw)
        let exact = context
        context.catalogKind = .directory
        check(!context.matches(exact), "Equal bytes under a different discovery kind cannot activate stale source")
    }

    static func main() throws {
        try qualifiedStructureWitnesses()
        try rawSearchLocations()
        try catalogScopes()
        try exactFileCatalogScopes()
        func envelope(_ hits: [[String: Any]] = []) -> [String: Any] {
            ["schema": "fcb.cli/1", "status": "ok", "command": "search", "scope": "workspace",
             "mode": "decoded-text-literal", "workspace_complete": true, "discovery_complete": true,
             "truncated": false, "matches_seen": String(hits.count), "hits": hits,
             "unavailable_files": [], "unsupported_text_files": []]
        }
        func hit(hex: String = "7372632f612e7273", display: String = "src/a.rs",
                 start: String = "2", end: String = "8") -> [String: Any] {
            ["path": ["encoding": "unix-bytes", "hex": hex, "display": display],
             "original_range": ["start": start, "end": end]]
        }
        func decode(_ fields: [String: Any]) throws -> AtlasSearchReport {
            let data = try JSONSerialization.data(withJSONObject: fields, options: [.sortedKeys])
            return try AtlasSearchReport.decode(String(decoding: data, as: UTF8.self))
        }
        func rejects(_ fields: [String: Any]) {
            do { _ = try decode(fields); preconditionFailure("malformed result accepted") }
            catch { checks += 1 }
        }
        let empty = try decode(envelope())
        check(empty.complete && empty.hits.isEmpty, "real empty search is complete")
        check(empty.summary.hasPrefix("No exact matches"), "complete empty copy")
        let positive = try decode(envelope([hit()]))
        check(positive.complete && positive.hits.count == 1, "ordinary exact result")
        let counted = AtlasSearchReport(hits: positive.hits, complete: true, truncated: true,
            unavailableFiles: 0, unsupportedFiles: 0, matchesSeen: 3,
            countAllMatches: true, matchCountComplete: true)
        check(counted.summary.contains("3 exact matches") && counted.summary.contains("first 1 retained")
            && !counted.summary.contains("Partial search"),
            "Total-count wording and pluralization are independent of the retained row count")
        let countedPartial = AtlasSearchReport(hits: positive.hits, complete: false, truncated: true,
            unavailableFiles: 1, unsupportedFiles: 0, matchesSeen: 3,
            countAllMatches: true, matchCountComplete: false)
        check(countedPartial.summary.contains("3 exact matches counted") && countedPartial.summary.contains("More matches may exist"),
            "An incomplete count is shown as a lower bound, never as an exact total")
        check(positive.hits[0].sourcePath == "src/a.rs", "native path decoded")
        check(positive.hits[0].start == 2 && positive.hits[0].end == 8, "exact offset domain")
        check(positive.hits[0].captureSHA256 == nil, "legacy results cannot claim exact capture identity")
        var identified = hit()
        identified["capture_sha256"] = String(repeating: "a", count: 64)
        identified["capture_byte_length"] = "12"
        let verified = try decode(envelope([identified])).hits[0]
        check(verified.captureSHA256 == String(repeating: "a", count: 64) && verified.captureByteLength == 12,
              "capture identity reaches native match resolver")
        for digest in ["", String(repeating: "a", count: 63), String(repeating: "G", count: 64)] {
            var malformed = identified; malformed["capture_sha256"] = digest; rejects(envelope([malformed]))
        }
        for length in ["7", "012", "-1", "18446744073709551616"] {
            var malformed = identified; malformed["capture_byte_length"] = length; rejects(envelope([malformed]))
        }
        for field in ["capture_sha256", "capture_byte_length"] {
            var incomplete = identified; incomplete.removeValue(forKey: field); rejects(envelope([incomplete]))
        }
        let maxOffset = try decode(envelope([hit(start: "18446744073709551614", end: "18446744073709551615")]))
        check(maxOffset.hits[0].end == UInt64.max, "full-width offsets never become zero")
        let escaped = try decode(envelope([hit(hex: "61200a2e7273", display: "a \\n.rs")]))
        check(escaped.hits[0].sourcePath == "a \n.rs", "display escaping must not choose filesystem path")
        check(escaped.hits[0].path == "a \\n.rs", "escaped presentation remains intact")
        let opaque = try decode(envelope([hit(hex: "ff2e7273", display: "\\xff.rs")]))
        check(opaque.hits.count == 1 && opaque.hits[0].sourcePath == nil, "retain non-UTF8 result without lossy activation")
        var limited = envelope()
        limited["truncated"] = true
        let truncated = try decode(limited)
        check(!truncated.complete && truncated.summary.contains("More matches may exist"), "truncation is not a complete negative")
        for flag in ["workspace_complete", "discovery_complete"] {
            var partial = envelope(); partial[flag] = false
            let result = try decode(partial)
            check(!result.complete && result.summary.hasPrefix("Partial search"), "partial discovery/capture")
        }
        for field in ["unavailable_files", "unsupported_text_files"] {
            var partial = envelope([hit()]); partial[field] = [["file_id": "3"]]
            let result = try decode(partial)
            check(!result.complete, "explicit missing coverage overrides contradictory complete flag")
        }
        var mismatch = envelope([hit()]); mismatch["matches_seen"] = "2"
        let mismatched = try decode(mismatch)
        check(!mismatched.complete, "omitted result cannot claim full delivery")
        for hex in ["0", "gg", "00", "2f61", "2e2e2f61", "612f2e2f62", "612f2f62"] {
            rejects(envelope([hit(hex: hex)]))
        }
        for offset in ["-1", "00", "+1", "18446744073709551616", "not-a-number"] {
            rejects(envelope([hit(start: offset)]))
        }
        rejects(envelope([hit(start: "9", end: "2")]))
        var missing = envelope(); missing.removeValue(forKey: "workspace_complete"); rejects(missing)
        var numericBool = envelope(); numericBool["workspace_complete"] = 1; rejects(numericBool)
        var foreign = envelope(); foreign["schema"] = "unknown/2"; rejects(foreign)
        let badPayloads: [String?] = [nil, "", "{}", "not json"]
        for payload in badPayloads {
            do { _ = try AtlasSearchReport.decode(payload); preconditionFailure("failure became empty results") }
            catch { checks += 1 }
        }
        precondition(AtlasFileScope.markdown.includes("docs/README.MD"))
        precondition(!AtlasFileScope.markdown.includes("docs/md/code.rs"))
        precondition(AtlasFileScope.python.includes("typing.pyi"))
        precondition(AtlasFileScope.rust.includes("nested/Cargo.toml"))
        precondition(AtlasFileScope.rust.includes("src/lib.rs"))
        precondition(!AtlasFileScope.rust.includes("src/lib.rs.bak"))
        precondition(AtlasFileScope.custom.includes("a.SWIFT", custom: ".md, .SWIFT"))
        precondition(!AtlasFileScope.custom.includes("README", custom: "... ,"))
        precondition(AtlasFileScope.all.includes("README"))
        let rustScope = try AtlasFileScope.rust.searchScope()
        check(rustScope.extensions == "rs"
            && rustScope.filenames == "cargo.lock,cargo.toml,rust-toolchain,rust-toolchain.toml", "Rust scope retains configuration filenames")
        let customScope = try AtlasFileScope.custom.searchScope(custom: " .MD, rs\t.swift, RS ")
        check(customScope.extensions == "md,rs,swift" && customScope.filenames == "", "File keys are bounded, sorted, deduplicated ASCII")
        let emptyScope = try AtlasFileScope.custom.searchScope(custom: " , \t")
        check(!emptyScope.isAll && emptyScope.extensions == "", "Empty scope does not widen to every file")
        AtlasSearchFileScope.all.withCStrings { ext, names in
            check(ext == nil && names == nil, "Legacy all-files pointers remain null")
        }
        emptyScope.withCStrings { ext, names in
            check(ext != nil && names != nil && ext!.pointee == 0 && names!.pointee == 0, "Empty filter crosses C as a non-null empty pair")
        }
        rustScope.withCStrings { ext, names in
            check(String(cString: ext!) == "rs" && String(cString: names!) == rustScope.filenames, "Borrowed C scope matches frozen keys")
        }
        let scopedInput = try AtlasSearchInput(root: "/project", query: "needle", fileScope: rustScope)
        check(scopedInput.fileScope == rustScope && scopedInput.query == "needle", "Scope is part of immutable admitted input")
        for path in ["src/LIB.RS", "nested/Cargo.toml", "rust-toolchain"] {
            check(rustScope.admitsRawPath(Array(path.utf8)), "Allowed raw filename admitted")
        }
        for path in ["lib.rs.bak", "src/rs/file.py", ".rs", "file.rs.", "Cargo.toml.backup"] {
            check(!rustScope.admitsRawPath(Array(path.utf8)), "Extension is the final native component suffix")
        }
        struct Row { let path: [UInt8] }
        let rows = [Row(path: [255, 46, 82, 83]), Row(path: [255, 47] + Array("Cargo.toml".utf8)),
                    Row(path: [255, 46, 112, 121])]
        let rustFiles = try AtlasFileScope.rust.searchScope()
        check(rustFiles.matchingFiles(rows, path: \.path).map(\.path) == [rows[0].path, rows[1].path],
              "Atlas and discovery select original bytes for non-UTF-8 basenames and parent folders")
        check(emptyScope.matchingFiles(rows, path: \.path).isEmpty, "Empty raw-path scope stays empty")
        check(!emptyScope.admitsRawPath(Array("lib.rs".utf8)), "Empty scope excludes real files")
        let displayCases: [(AtlasFileScope, String, String, Bool)] = [
            (.all, "", "README", true), (.markdown, "", "docs/README.MD", true),
            (.markdown, "", ".md", false), (.markdown, "", ".notes.MD", true),
            (.python, "", "typing.PYI", true), (.python, "", "src/py/file.rs", false),
            (.rust, "", "nested/CARGO.TOML", true), (.rust, "", "rust-toolchain", true),
            (.rust, "", "file.rs.", false), (.custom, "k", "file.K", true),
            (.custom, "k", "file.K", false), (.custom, "md, .SWIFT", "file.SWIFT", true),
            (.custom, "", "file.swift", false)
        ]
        for (selection, custom, path, included) in displayCases {
            let scope = try selection.searchScope(custom: custom)
            check(selection.includes(path, custom: custom) == included,
                  "Displayed file-type membership follows the native filename predicate")
            check(selection.includes(path, custom: custom) == scope.admitsRawPath(Array(path.utf8)),
                  "Atlas and query agree on the same raw filename bytes")
        }
        for custom in ["K", "k,?", ".", String(repeating: "k", count: 1025),
                       (0..<33).map { "k\($0)" }.joined(separator: ",")] {
            check(!AtlasFileScope.custom.includes("file.k", custom: custom),
                  "Invalid custom scope cannot grant display-only membership")
        }
        let thirtyTwo = try AtlasSearchFileScope(extensions: (0..<32).map { "e\($0)" })
        check(thirtyTwo.extensions?.split(separator: ",").count == 32, "Maximum token count admitted")
        let longest = try AtlasSearchFileScope(extensions: [String(repeating: "a", count: 64)])
        check(longest.extensions?.utf8.count == 64, "Maximum token length admitted")
        for values in [[""], [".rs"], ["a/b"], ["a\\b"], ["rs,py"], ["K"], ["a\0b"],
                       [String(repeating: "a", count: 65)], (0..<33).map { "e\($0)" },
                       (0..<16).map { String(repeating: "a", count: 62) + String(format: "%02d", $0) }] {
            do { _ = try AtlasSearchFileScope(extensions: values); preconditionFailure("Invalid scope admitted") }
            catch AtlasSearchError.invalidScope { checks += 1 }
        }
        for filename in [".", "..", "../Cargo.toml", "space name"] {
            do { _ = try AtlasSearchFileScope(extensions: [], filenames: [filename]); preconditionFailure("Invalid filename key admitted") }
            catch AtlasSearchError.invalidScope { checks += 1 }
        }
        let eligible = try rustScope.eligibleFiles(kind: "file-types", extensions: "rs", filenames: rustScope.filenames,
            eligible: "1", excluded: "4095", catalogued: 4096)
        check(eligible == 1, "Eligible denominator excludes other file types")
        let legacyEligible = try AtlasSearchFileScope.all.eligibleFiles(kind: nil, extensions: nil,
            filenames: nil, eligible: nil, excluded: nil, catalogued: 2)
        check(legacyEligible == 2, "Legacy response remains all files")
        for (kind, extensions, count, excluded) in [("all", "", "1", "1"), ("file-types", "py", "1", "1"),
            ("file-types", "rs", "01", "1"), ("file-types", "rs", "3", "0"), ("file-types", "rs", "1", "0")] {
            do {
                _ = try rustScope.eligibleFiles(kind: kind, extensions: extensions, filenames: rustScope.filenames,
                    eligible: count, excluded: excluded, catalogued: 2)
                preconditionFailure("Foreign or contradictory scope admitted")
            } catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        do {
            _ = try rustScope.eligibleFiles(kind: nil, extensions: nil, filenames: nil,
                eligible: nil, excluded: nil, catalogued: 2)
            preconditionFailure("Scoped query accepted a legacy all-files envelope")
        } catch AtlasSearchError.invalidResponse { checks += 1 }
        let scopedReport = AtlasSearchReport(hits: [], complete: true, truncated: false,
            unavailableFiles: 0, unsupportedFiles: 0, matchesSeen: 0, fileScope: rustScope, excludedFiles: 4)
        check(scopedReport.summary.contains("selected file types") && scopedReport.summary.contains("4 catalogued files outside"), "Scoped no-match cannot claim a project-wide negative")
        let folder = try AtlasSearchPathScope(kind: .directory, path: "src/core")
        let exactFile = try AtlasSearchPathScope(kind: .file, path: "src/core/lib.rs")
        check(folder.admitsRawPath(Array("src/core/lib.rs".utf8))
            && folder.admitsRawPath(Array("src/core/nested/a.py".utf8)), "Directory scope admits descendants")
        for path in ["src/core", "src/core.rs", "src/core2/lib.rs", "src/cores/lib.rs", "src/Core/lib.rs"] {
            check(!folder.admitsRawPath(Array(path.utf8)), "Directory scope stops at a native path-component boundary")
        }
        check(exactFile.admitsRawPath(Array("src/core/lib.rs".utf8)), "Exact file scope admits its native path")
        for path in ["src/core/lib.rs.bak", "src/core/lib.rs/child", "src/core/LIB.rs"] {
            check(!exactFile.admitsRawPath(Array(path.utf8)), "File scope is exact and case-sensitive")
        }
        check(folder.admitsRawPath(Array("src/core/".utf8) + [255, 46, 114, 115]),
            "A raw non-UTF8 child remains part of an explicitly named directory")
        let composed = try AtlasSearchPathScope(kind: .directory, path: "src/café")
        let decomposed = try AtlasSearchPathScope(kind: .directory, path: "src/cafe\u{301}")
        check(composed != decomposed && composed.pathHex != decomposed.pathHex, "Canonical Unicode equivalents name different source scopes")
        check(!composed.admitsRawPath(Array("src/cafe\u{301}/lib.rs".utf8)), "Path scope does not normalize native filenames")
        folder.withCString { kind, path in
            check(kind == 1 && String(cString: path!) == "src/core", "Directory kind and frozen path reach C intact")
        }
        exactFile.withCString { kind, path in
            check(kind == 2 && String(cString: path!) == "src/core/lib.rs", "Exact file kind reaches C intact")
        }
        AtlasSearchPathScope.workspace.withCString { kind, path in
            check(kind == 0 && path == nil, "Workspace keeps an explicit empty path")
        }
        for invalid in ["", "/src", "src/", "src//core", ".", "..", "src/./core", "src/../core", "src\0core", String(repeating: "a", count: 4097)] {
            for kind in [AtlasSearchPathScope.Kind.directory, .file] {
                do { _ = try AtlasSearchPathScope(kind: kind, path: invalid); preconditionFailure("Invalid relative scope admitted") }
                catch AtlasSearchError.invalidPathScope { checks += 1 }
            }
        }
        _ = try AtlasSearchPathScope(kind: .file, path: String(repeating: "a", count: 4096))
        do { _ = try AtlasSearchPathScope(kind: .workspace, path: "src"); preconditionFailure("Workspace accepted a hidden path restriction") }
        catch AtlasSearchError.invalidPathScope { checks += 1 }
        try folder.validateEcho(kind: "directory", path: folder.path, hex: folder.pathHex)
        try AtlasSearchPathScope.workspace.validateEcho(kind: nil, path: nil, hex: nil)
        let wrongEchoes: [(String?, String?, String?)] = [(nil, nil, nil), ("directory", "src/core2", folder.pathHex),
            ("file", folder.path, folder.pathHex), ("directory", folder.path, ""), ("directory", folder.path, nil)]
        for (kind, path, hex) in wrongEchoes {
            do { try folder.validateEcho(kind: kind, path: path, hex: hex); preconditionFailure("Wrong path-scope receipt accepted") }
            catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        do { try composed.validateEcho(kind: "directory", path: decomposed.path, hex: composed.pathHex)
            preconditionFailure("Unicode-equivalent receipt changed the native scope")
        } catch AtlasSearchError.invalidResponse { checks += 1 }
        let pathInput = try AtlasSearchInput(root: "/project", query: "needle", pathScope: exactFile)
        check(pathInput.pathScope == exactFile && !pathInput.isWorkspaceScope, "Location is frozen in the source query")
        do { try pathInput.requireLegacyScope(); preconditionFailure("Legacy search silently widened a path scope") }
        catch AtlasSearchError.invalidPathScope { checks += 1 }
        let pathReport = AtlasSearchReport(hits: [], complete: true, truncated: false,
            unavailableFiles: 0, unsupportedFiles: 0, matchesSeen: 0, pathScope: exactFile)
        check(pathReport.summary.contains("selected file") && pathReport.summary.contains("src/core/lib.rs"),
            "A file-scoped negative describes only that file")
        let legacyPolicy = try AtlasSearchInput(root: "/project", query: "x")
        check(legacyPolicy.discoveryPolicy == .repositoryRules, "Standalone requests keep repository-rules discovery")
        let expanded = try AtlasSearchInput(root: "/project", query: "x", discoveryPolicy: .includeExcluded)
        do { try expanded.requireLegacyScope(); preconditionFailure("Legacy search discarded expanded discovery") }
        catch AtlasSearchError.unsupportedDiscoveryPolicy { checks += 1 }
        let rules = AtlasDiscoveryPolicy.repositoryRules
        let fingerprint = String(repeating: "a", count: 64)
        check(rules.admitsAtlasReceipt(rules.wireName) && rules.admitsAtlasReceipt(rules.wireName + ":" + fingerprint),
            "Retained rule-aware discovery permits its exact snapshot fingerprint")
        for receipt in [rules.wireName + ":", rules.wireName + ":" + fingerprint + "0",
                        rules.wireName + ":" + String(repeating: "A", count: 64),
                        "all-regular-files/no-rule-files-v1", "product-defaults/no-rule-files-v1"] {
            check(!rules.admitsAtlasReceipt(receipt), "Retained catalog refuses malformed or different policy")
        }
        check(!AtlasDiscoveryPolicy.includeExcluded.admitsAtlasReceipt(rules.wireName)
            && !AtlasDiscoveryPolicy.includeExcluded.admitsAtlasReceipt(AtlasDiscoveryPolicy.includeExcluded.wireName + ":" + fingerprint),
            "Expanded discovery cannot borrow rule scope or its observation hash")
        check(legacyPolicy.countsLiveMatches && !legacyPolicy.countsIndexedMatches(supportsCounting: false)
            && legacyPolicy.countsIndexedMatches(supportsCounting: true),
            "Omitted count choice preserves exact counting for capable routes and bounded legacy transports")
        for enabled in [true, false] {
            let input = try AtlasSearchInput(root: "/project", query: "x", countAllMatches: enabled)
            check(input.countsLiveMatches == enabled && input.countsIndexedMatches(supportsCounting: true) == enabled,
                "Explicit count policy is frozen for either source mode")
            do { try input.requireLegacyScope(); preconditionFailure("Legacy adapter discarded count policy") }
            catch AtlasSearchError.unsupportedCounting { checks += 1 }
        }
        let countedExpression = try AtlasSearchInput(root: "/project", query: "x required",
            mode: .expression, caseSensitive: false, countAllMatches: true)
        check(countedExpression.countsLiveMatches && countedExpression.countsIndexedMatches(supportsCounting: true),
            "Expressions and Unicode lowercase text can request full counts")
        let structuralCount = try AtlasSearchInput(root: "/project", query: "name", mode: .symbols, countAllMatches: true)
        check(!structuralCount.countsLiveMatches && structuralCount.countsIndexedMatches(supportsCounting: true),
            "Captured structural windows can count exhaustively while live extraction stays bounded")
        let countedContext = AtlasSearchContext(root: "/project", query: "x", loadGeneration: UUID(),
            atlasRevision: UUID(), scope: "all", customExtensions: "", countAllMatches: true)
        var boundedContext = countedContext; boundedContext.countAllMatches = false
        check(!countedContext.matches(boundedContext), "Changing count policy revokes stale row and frame authority")
        var expandedContext = countedContext; expandedContext.discoveryPolicy = .includeExcluded
        check(!countedContext.matches(expandedContext), "Discovery policy changes revoke stale row and frame authority")
        let insensitive = try AtlasSearchInput(root: "/project", query: "İ", caseSensitive: false)
        check(!insensitive.caseSensitive && insensitive.query.utf8.elementsEqual("İ".utf8),
            "Match Case changes matching policy without transforming query bytes")
        check(scopedInput.caseSensitive, "Existing source requests remain case-sensitive")
        do { try insensitive.requireLegacyScope(); preconditionFailure("Legacy transport silently discarded Match Case") }
        catch AtlasSearchError.unsupportedMatching { checks += 1 }
        for mode in [AtlasSearchMode.symbols, .headings] {
            let input = try AtlasSearchInput(root: "/project", query: "x", mode: mode, caseSensitive: false)
            check(!input.caseSensitive && mode.supportsCaseMatching, "Structural modes preserve the submitted lowercase policy")
        }
        check(AtlasSearchText.accepts(actualText: nil, needle: "x", caseSensitive: true),
            "Legacy exact hits do not need an additive source-spelling field")
        check(!AtlasSearchText.accepts(actualText: nil, needle: "x", caseSensitive: false),
            "Insensitive hits require actual source spelling")
        for invalid in ["", "x\0y", String(repeating: "x", count: 4097)] {
            check(!AtlasSearchText.accepts(actualText: invalid, needle: "x", caseSensitive: false),
                "Source-spelling metadata is bounded before retained Find admission")
        }
        check(AtlasSearchText.validActualText(String(repeating: "x", count: 4096)), "Maximum source spelling is admitted")
        check(!AtlasSearchText.sameActualText("é", "e\u{301}"), "Source-spelling identity compares encoded bytes")
        // Excerpts are exact bounded context receipts, separate from the
        // original-byte occurrence used to activate a captured reader.
        func excerpt(_ text: String = "before needle after", start: String = "0", end: String = "19",
                     lower: String = "7", upper: String = "13", clippedStart: Bool = false,
                     clippedEnd: Bool = false) -> [String: Any] {
            ["text": text, "original_range": ["start": start, "end": end],
             "match_utf8_range": ["start": lower, "end": upper],
             "has_replacements": false, "clipped_start": clippedStart, "clipped_end": clippedEnd]
        }
        func excerptWire(_ fields: [String: Any]) throws -> AtlasSearchExcerptWire {
            try JSONDecoder().decode(AtlasSearchExcerptWire.self,
                from: JSONSerialization.data(withJSONObject: fields))
        }
        let context = try excerptWire(excerpt()).validated(hitStart: 7, hitEnd: 13,
            capturedBytes: 19, actualText: "needle")
        check(context.leading == "before " && context.matched == "needle" && context.trailing == " after",
            "Source context is segmented at the engine's exact decoded match range")
        let encodedContext = try excerptWire(excerpt("A🦀 needle", start: "2", end: "22",
            lower: "6", upper: "12")).validated(hitStart: 10, hitEnd: 22, capturedBytes: 22, actualText: "needle")
        check(encodedContext.originalStart == 2 && encodedContext.matchStart == 6 && encodedContext.matched == "needle",
            "UTF16 original bytes and preview UTF8 offsets remain separate domains; BOM is metadata")
        let multiline = try excerptWire(excerpt("intro\r\n\tNeedle\r\n🦀 tail", end: "25", lower: "8", upper: "20"))
            .validated(hitStart: 8, hitEnd: 20, capturedBytes: 25, actualText: "Needle\r\n🦀")
        check(multiline.leading == "…⇥" && multiline.matched == "Needle ↵ 🦀" && multiline.trailing == " tail",
            "Compact rows keep the highlighted multiline match visible and mark hidden context")
        check(multiline.text.utf8.elementsEqual("intro\r\n\tNeedle\r\n🦀 tail".utf8),
            "Compact presentation never rewrites retained source spelling")
        let decomposedContext = try excerptWire(excerpt("e\u{301}", end: "3", lower: "0", upper: "3"))
            .validated(hitStart: 0, hitEnd: 3, capturedBytes: 3, actualText: "e\u{301}")
        check(decomposedContext.matched.utf8.elementsEqual("e\u{301}".utf8), "Combining source spelling stays exact")
        do {
            _ = try excerptWire(excerpt("e\u{301}", end: "3", lower: "0", upper: "3"))
                .validated(hitStart: 0, hitEnd: 3, capturedBytes: 3, actualText: "é")
            preconditionFailure("Preview normalized the actual source spelling")
        } catch AtlasSearchError.invalidResponse { checks += 1 }
        var malformedContexts = [
            excerpt(start: "8"), excerpt(end: "20"), excerpt(lower: "13", upper: "7"),
            excerpt(lower: "7", upper: "7"), excerpt(lower: "07"), excerpt(upper: "18446744073709551616"),
            excerpt("before 🦀 after", end: "17", lower: "8", upper: "10"),
            excerpt(clippedStart: true), excerpt(clippedEnd: true),
            excerpt(String(repeating: "x", count: 8193), end: "8193", lower: "0", upper: "1")]
        var wrongSpelling = excerpt(); wrongSpelling["text"] = "before Needle after"; malformedContexts.append(wrongSpelling)
        var missingRange = excerpt(); missingRange.removeValue(forKey: "match_utf8_range"); malformedContexts.append(missingRange)
        for malformed in malformedContexts {
            do {
                _ = try excerptWire(malformed).validated(hitStart: 7, hitEnd: 13, capturedBytes: 19, actualText: "needle")
                preconditionFailure("Malformed or mismatched source excerpt admitted")
            } catch { checks += 1 }
        }
        var replacement = excerpt(); replacement["has_replacements"] = true
        let replacementContext = try excerptWire(replacement).validated(hitStart: 7, hitEnd: 13,
            capturedBytes: 19, actualText: "needle")
        check(replacementContext.hasReplacements, "Malformed context keeps the engine's replacement qualification")
        let longestContext = try excerptWire(excerpt(String(repeating: "x", count: 8192), end: "8192",
            lower: "0", upper: "1")).validated(hitStart: 0, hitEnd: 1, capturedBytes: 8192, actualText: "x")
        check(longestContext.text.utf8.count == 8192 && longestContext.matched == "x",
            "Maximum context is admitted while its compact presentation remains bounded")
        for (text, end) in [(String(repeating: "x", count: 8193), "8193"), ("x", "8193")] {
            do {
                _ = try excerptWire(excerpt(text, end: end, lower: "0", upper: "1"))
                    .validated(hitStart: 0, hitEnd: 1, capturedBytes: 8193, actualText: "x")
                preconditionFailure("Decoded or original excerpt allowance was widened")
            } catch AtlasSearchError.invalidResponse { checks += 1 }
        }
        let repeatedA = try excerptWire(excerpt("é x", lower: "3", upper: "4"))
        let repeatedB = try excerptWire(excerpt("e\u{301} x", lower: "3", upper: "4"))
        check(repeatedA != repeatedB, "Repeated-page identity compares source bytes even for canonically equivalent text")
        var wrongCase = envelope(); wrongCase["case_sensitive"] = false; rejects(wrongCase)
        var trueCase = envelope(); trueCase["case_sensitive"] = true
        let explicitSensitive = try decode(trueCase)
        check(explicitSensitive.caseSensitive, "Explicit sensitive metadata preserves the legacy decoder contract")
        print("AtlasSearch: \(checks) coverage, path and offset checks passed")
    }
}
