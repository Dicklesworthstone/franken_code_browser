// Tests the real Swift marshaling against header-checked C callbacks. These
// inert index/reader transports supply only dependencies of .native creation;
// no Rust graph, actual capture, native window or hardware result is implied.
import Foundation

extension AtlasIndexedSearchTransport {
    static let native = ProjectLinksFixture().index.transport
}
extension AtlasReaderTransport {
    static let native = ProjectLinksFixture().readerTransport
}
@_silgen_name("fixture_links_mode") private func mode(_ mode: Int32)
@_silgen_name("fixture_links_count") private func count(_ index: UInt64) -> UInt64

@main private enum AtlasProjectLinksBridgeTests {
    static func main() throws {
        let transport = AtlasProjectLinksTransport.native
        let owner = UInt64.max - 10, generation = UInt64.max - 9
        precondition(AtlasProjectLinkDirection.dependencies.code == 3 && AtlasProjectLinkDirection.dependents.code == 4
            && AtlasProjectLinkDirection.cycle.code == 5)
        for (projection, base) in [(AtlasProjectRelationshipProjection.documentation, UInt64(0)), (.imports, UInt64(5))] {
            let operations = try transport.operations(for: projection), flag = AtlasSearchCancellation()
            let released = count(4)
            mode(0)
            precondition(tryValue { try operations.begin(owner, generation, UInt64.max - 8, flag) } == "{}")
            precondition(tryValue { try operations.step(owner, generation, flag) } == "{}")
            precondition(tryValue { try operations.page(owner, generation, .all, nil, UInt64.max - 7, 64) } == "{}")
            precondition(tryValue { try operations.page(owner, generation, .incoming, "ff2e7273", UInt64.max - 7, 64) } == "{}")
            let graphCalls: UInt64 = 3
            do {
                for direction in [AtlasProjectLinkDirection.dependencies, .dependents, .cycle] {
                    precondition(tryValue { try operations.page(owner, generation, direction, "ff2e7273", UInt64.max - 7, 64) } == "{}")
                }
            }
            for side in [AtlasProjectLinkSide.evidence, .target] {
                precondition(tryValue { try operations.openReader(owner, UInt64.max - 6, generation, UInt64.max - 5, side) } == "{}")
            }
            precondition(count(base) == 1 && count(base + 1) == 1 && count(base + 2) == 2 + graphCalls
                && count(base + 3) == 2 && count(4) == released + 6 + graphCalls)
            mode(1)
            precondition(tryValue { try operations.step(owner, generation, flag) } == nil && count(4) == released + 6 + graphCalls)
            for invalid in [Int32(2), 3, 4] {
                mode(invalid)
                do { _ = try operations.step(owner, generation, flag); preconditionFailure("Malformed or oversized response was accepted") }
                catch AtlasProjectLinksError.invalidResponse {}
            }
            precondition(count(4) == released + 9 + graphCalls, "Each non-null rejected C buffer is released once")
            flag.cancel(); mode(5)
            _ = try operations.begin(owner, generation, UInt64.max - 8, flag)
            _ = try operations.step(owner, generation, flag)
            precondition(count(4) == released + 11 + graphCalls, "Cancellation callback observes the exact request flag")
        }
        for (projection, counter) in [(AtlasProjectRelationshipProjection.documentation, UInt64(10)), (.imports, UInt64(9))] {
            guard let path = try transport.operations(for: projection).path else {
                preconditionFailure("Native relationship path operation is unavailable")
            }
            let flag = AtlasSearchCancellation(), released = count(4), pathCalls = count(counter)
            func explain() throws -> String? {
                try path(owner, generation, "ff2e7273", "7461726765742e7273", UInt64.max - 7, 64, flag)
            }
            mode(0)
            precondition(tryValue { try explain() } == "{}")
            precondition(count(counter) == pathCalls + 1 && count(4) == released + 1)
            mode(1)
            precondition(tryValue { try explain() } == nil && count(4) == released + 1)
            for invalid in [Int32(2), 3, 4] {
                mode(invalid)
                do { _ = try explain(); preconditionFailure("Malformed path response was accepted") }
                catch AtlasProjectLinksError.invalidResponse {}
            }
            precondition(count(counter) == pathCalls + 5 && count(4) == released + 4,
                "Every non-null path response is released exactly once")
            flag.cancel(); mode(5)
            _ = try explain()
            precondition(count(counter) == pathCalls + 6 && count(4) == released + 5,
                "Path cancellation observes its exact flag while both raw path strings are borrowed")

        }

        print("AtlasProjectLinksBridgeTests: both projections, full-width IDs, callbacks and buffer ownership passed")
    }
    private static func tryValue(_ body: () throws -> String?) -> String? { try! body() }
}
