// Production native graph/path admission and lifecycle; scripted envelopes do
// not qualify Markdown extraction, Rust traversal or physical-Mac rendering.
import Foundation

@main private enum AtlasProjectDocumentGraphTests {
    @MainActor private static func settled(_ model: AtlasProjectLinksModel) async {
        let deadline = ProcessInfo.processInfo.systemUptime + 10
        while model.busy && ProcessInfo.processInfo.systemUptime < deadline { await Task.yield() }
        precondition(!model.busy, "Document graph work did not drain")
    }
    private static func prepared(_ fixture: ProjectLinksFixture) async throws -> AtlasPreparedIndex {
        let worker = AtlasIndexedSearch(transport: fixture.index.transport)
        return try await Task.detached {
            try worker.prepare(root: "/project", cancellation: AtlasSearchCancellation(),
                access: AtlasSearchAccessLease(nil), progress: { _ in })
        }.value
    }
    private static func wire(_ index: AtlasPreparedIndex) throws {
        let valid = ProjectLinksFixture.page(owner: index.basis.owner, generation: 1, command: "links-page",
            direction: .dependencies, path: "docs.md")
        func admit(_ value: [String: Any]) throws -> AtlasProjectLinksPage {
            try AtlasProjectLinksPage.decode(ProjectLinksFixture.json(value), index: index, generation: 1,
                command: "links-page", direction: .dependencies, path: Array("docs.md".utf8))
        }
        func reject(_ value: [String: Any]) {
            do { _ = try admit(value); preconditionFailure("Malformed document graph was accepted") } catch {}
        }
        let page = try admit(valid)
        precondition(page.projection == .documentation && page.graph?.reachable == 1 && page.total == 70)
        precondition(page.links.count == 64 && page.links.allSatisfy { $0.graphDepth == 0 && $0.importEvidence == nil })
        precondition(page.summary.contains("parsed links") && page.neighborhood == nil)
        for key in ["graph_projection", "graph_nodes", "graph_edges", "graph_omitted_links", "graph_reachable_files", "graph_has_cycle"] {
            var bad = valid; bad.removeValue(forKey: key); reject(bad)
        }
        for (key, value) in [("graph_projection", "captured-import-candidates-v1"), ("graph_nodes", "0"),
            ("graph_edges", "4097"), ("graph_omitted_links", "71"), ("graph_reachable_files", "0"),
            ("source_bytes_read", "1")] {
            var bad = valid; bad[key] = value; reject(bad)
        }
        for depth in ["1", "2", "18446744073709551615"] {
            var bad = valid, rows = bad["links"] as! [[String: Any]]
            rows[0]["graph_depth"] = depth; bad["links"] = rows; reject(bad)
        }
        let source = AtlasProjectImportPathEndpoint(file: 1, path: page.links[0].source.path, proof: page.links[0].source)
        let target = AtlasProjectImportPathEndpoint(file: 2, path: page.links[0].target!.path, proof: page.links[0].target)
        let route = ProjectLinksFixture.documentPath(owner: index.basis.owner, generation: 1, source: "docs.md", target: "guide.md")
        func path(_ value: [String: Any]) throws -> AtlasProjectImportPath {
            try AtlasProjectImportPath.decode(ProjectLinksFixture.json(value), index: index, parent: page,
                source: source, target: target)
        }
        let accepted = try path(route)
        precondition(accepted.projection == .documentation && accepted.found && accepted.hops == 1)
        precondition(accepted.links[0].graphDepth == nil && accepted.links[0].evidenceRange.start == 0
            && accepted.links[0].evidenceRange.end == 4096 && accepted.summary.contains("parsed Markdown"))
        for (key, value) in [("command", "imports-path"), ("graph_projection", "captured-import-candidates-v1"),
            ("path_policy", "arbitrary-path"), ("path_source_file_id", "2"), ("path_hops", "2")] {
            var bad = route; bad[key] = value
            do { _ = try path(bad); preconditionFailure("Foreign path authority was accepted") } catch {}
        }
        var bad = route, rows = bad["links"] as! [[String: Any]]
        rows[0]["graph_depth"] = "0"; bad["links"] = rows
        do { _ = try path(bad); preconditionFailure("Graph ordering was substituted for path ordering") } catch {}
    }

    @MainActor private static func navigation() async throws {
        let fixture = ProjectLinksFixture(includesImports: true)
        let legacy = AtlasProjectLinksModel(root: "/project", transport: fixture.transport)
        precondition(!legacy.canExplainImports && legacy.availableDirections == [.all, .outgoing, .incoming])
        legacy.close()
        let model = AtlasProjectLinksModel(root: "/project", initialPath: Array("docs.md".utf8),
            direction: .dependencies, transport: fixture.documentGraphTransport)
        precondition(model.availableDirections.contains(.dependencies) && model.canExplainImports)
        model.prepare(); await settled(model)
        let parent = model.page!
        precondition(parent.projection == .documentation && parent.graph?.reachable == 1)
        model.explainDependency(parent.links[0], from: parent); await settled(model)
        let route = model.importPath!
        precondition(model.importPathIsCurrent && route.hops == 1 && model.page?.id == parent.id)
        let retained = try await model.openImportPathStep(route.links[0], from: route, side: .evidence,
            readerTransport: fixture.readerTransport)
        precondition(retained.reader.canPin)
        fixture.patch { phase, value in
            var changed = value
            if phase == "links-path" { changed["graph_projection"] = "captured-import-candidates-v1" }
            return changed
        }
        model.explainDependency(parent.links[0], from: parent); await settled(model)
        precondition(model.importPath?.id == route.id && model.page?.id == parent.id,
            "A refused explanation preserves the accepted route and relationship page")
        fixture.patch { _, value in value }
        fixture.pause("links-path")
        model.explainDependency(parent.links[0], from: parent)
        let deadline = ProcessInfo.processInfo.systemUptime + 10
        while !fixture.isBlocked && ProcessInfo.processInfo.systemUptime < deadline { await Task.yield() }
        precondition(fixture.isBlocked)
        model.cancel(); fixture.gate.signal(); await settled(model)
        precondition(model.importPath?.id == route.id && retained.reader.canPin)
        model.dismissImportPath()
        model.filter(direction: .cycle); await settled(model)
        precondition(model.page?.total == 0 && model.page?.graph?.hasCycle == false)
        model.selectPath(Array("guide.md".utf8), direction: .dependents); await settled(model)
        precondition(model.page?.links.first?.graphDepth == 1)
        let reverse = model.page!
        model.explainDependency(reverse.links[0], from: reverse); await settled(model)
        precondition(model.importPath?.source.file == 1 && model.importPath?.target.file == 2)
        model.prepare(refresh: true); await settled(model)
        do {
            _ = try await model.openImportPathStep(route.links[0], from: route, side: .target,
                readerTransport: fixture.readerTransport)
            preconditionFailure("Retired graph path retained activation authority")
        } catch AtlasProjectLinksError.invalidInput {}
        model.close(); precondition(retained.reader.canPin); retained.reader.close()
    }
    @MainActor static func main() async throws {
        let fixture = ProjectLinksFixture(), index = try await prepared(fixture)
        try wire(index)
        try await navigation()
        print("AtlasProjectDocumentGraphTests: projection, graph/path evidence, cancellation and reader lifetimes passed")
    }
}
