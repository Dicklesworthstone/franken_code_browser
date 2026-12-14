import Foundation

/// Production restore, history and pin ownership with injected accepted source
/// opens. Native source verification is exercised by the project-browser and
/// saved-reading-place suites; these cases do not claim native Mac execution.
@MainActor private final class ArrangementCapture {
    let place: AtlasSavedReadingPlace
    var closes = 0
    var ready = true
    init(_ place: AtlasSavedReadingPlace) { self.place = place }
}

@MainActor private final class ArrangementFixture {
    enum Failure: Error { case changed }
    var calls: [AtlasSavedReadingPlace] = []
    var waiting: [(AtlasSavedReadingPlace, CheckedContinuation<ArrangementCapture, Error>)] = []
    var created: [ArrangementCapture] = []

    func model() -> AtlasReaderArrangementRestoration<ArrangementCapture> {
        AtlasReaderArrangementRestoration(retire: { $0.closes += 1 }, failureMessage: { _ in "Capture changed" })
    }
    func history() -> AtlasDocumentLinkHistory<ArrangementCapture> {
        AtlasDocumentLinkHistory(retire: { $0.closes += 1 }, failureMessage: { _ in "Open refused" })
    }
    func pins() -> AtlasPinnedReaders<ArrangementCapture> {
        AtlasPinnedReaders(canFork: { $0.ready && $0.closes == 0 },
            fork: { _ in throw Failure.changed }, retire: { $0.closes += 1 })
    }
    func open(_ place: AtlasSavedReadingPlace) async throws -> ArrangementCapture {
        calls.append(place)
        return try await withCheckedThrowingContinuation { waiting.append((place, $0)) }
    }
    func finish(fail: Bool = false, reusing: ArrangementCapture? = nil) {
        let (place, reply) = waiting.removeFirst()
        if fail { reply.resume(throwing: Failure.changed) }
        else {
            let result = reusing ?? ArrangementCapture(place)
            if reusing == nil { created.append(result) }
            reply.resume(returning: result)
        }
    }
}

@main @MainActor private enum AtlasReaderArrangementTests {
    static var checks = 0
    static func check(_ value: @autoclosure () -> Bool, _ message: String) {
        precondition(value(), message); checks += 1
    }
    static func wait(_ condition: () -> Bool) async {
        for _ in 0..<3000 {
            if condition() { return }
            await Task.yield()
        }
        preconditionFailure("Timed out awaiting reader arrangement state")
    }
    static func place(_ name: String, _ offset: UInt64 = 0) throws -> AtlasSavedReadingPlace {
        try AtlasSavedReadingPlace(rawPath: Array(name.utf8), captureSHA256: String(repeating: "a", count: 64), offset: offset)
    }
    static func arrangement() throws -> AtlasSavedReaderArrangement {
        try AtlasSavedReaderArrangement(current: place("src/main.rs", 17),
            pins: [place("src/lib.rs", 31),
                AtlasSavedReadingPlace(rawPath: [0xff, 47, 0xfe], captureSHA256: String(repeating: "b", count: 64), offset: 93)],
            selectedPin: 1, showsCurrent: true)
    }

    static func boundedLocatorValidation() throws {
        let p = try place("src/main.rs")
        check((try? AtlasSavedReaderArrangement(current: nil, pins: [], selectedPin: nil, showsCurrent: false)) == nil,
            "an empty arrangement is absence, not a restorable record")
        check((try? AtlasSavedReaderArrangement(current: nil, pins: [p], selectedPin: 0, showsCurrent: true)) == nil,
            "a visible current pane requires a saved source")
        check((try? AtlasSavedReaderArrangement(current: p, pins: [], selectedPin: 0, showsCurrent: true)) == nil,
            "a pin selection cannot outlive its pin")
        check((try? AtlasSavedReaderArrangement(current: p, pins: [p], selectedPin: nil, showsCurrent: true)) == nil,
            "nonempty pins require an explicit selected slot")
        check((try? AtlasSavedReaderArrangement(current: p, pins: [p, p], selectedPin: 2, showsCurrent: true)) == nil,
            "a selected slot must be in the bounded pin array")
        check((try? AtlasSavedReaderArrangement(current: p, pins: [p, p, p], selectedPin: 0, showsCurrent: true)) == nil,
            "three pins cannot exceed the existing native admission")
        let duplicatePath = try AtlasSavedReaderArrangement(current: p, pins: [p, place("src/main.rs", 70)],
            selectedPin: 1, showsCurrent: false)
        check(duplicatePath.count == 3 && duplicatePath.places.last?.offset == 70,
            "independent views may intentionally read different pages of the same capture")
    }

    static func stagesAllSourcesBeforeAtomicPublication() async throws {
        let f = ArrangementFixture(), model = f.model(), history = f.history(), pins = f.pins()
        let saved = try arrangement(), old = ArrangementCapture(try place("old.rs"))
        let oldPin = ArrangementCapture(try place("old-pin.rs"))
        history.bind(root: "/repo", accessIdentity: nil); pins.bind(root: "/repo")
        check(history.replacePrepared(old, root: "/repo", accessIdentity: nil, alongside: { true }),
            "fixture current reader is independently accepted")
        check(pins.adopt(oldPin, root: "/repo", label: "old pin"), "fixture pin is accepted")
        check(!model.busy && f.calls.isEmpty, "constructing the restoration owner performs no I/O")
        model.bind(root: "/repo", accessIdentity: nil)
        let pinsRevision = pins.revision
        var publications = 0
        check(model.restore(saved, root: "/repo", accessIdentity: nil,
            isCurrent: { history.current === old && pins.revision == pinsRevision },
            open: { try await f.open($0) },
            publish: { prepared in
                publications += 1
                check(prepared.current?.place == saved.current && prepared.pins.map(\.place) == saved.pins,
                    "the prepared transaction preserves current, pin order and raw paths")
                return history.replacePrepared(prepared.current, root: "/repo", accessIdentity: nil, alongside: {
                    pins.replace(with: prepared.pins.map { (reader: $0, label: $0.place.file.display) },
                        selectedIndex: prepared.arrangement.selectedPin, root: "/repo", accessIdentity: nil)
                })
            }), "one arrangement restore is admitted")
        for count in 1...saved.count {
            await wait { f.waiting.count == 1 }
            check(f.calls.count == count && publications == 0 && history.current === old
                && pins.selected?.reader === oldPin && old.closes == 0 && oldPin.closes == 0,
                "source opens are sequential and no partial arrangement replaces an accepted pane")
            f.finish()
        }
        await wait { !model.busy }
        check(publications == 1 && f.calls == saved.places && f.created.count == 3,
            "all three verified candidates publish exactly once")
        check(history.current === f.created[0] && pins.entries.count == 2
            && pins.entries[0].reader === f.created[1] && pins.entries[1].reader === f.created[2],
            "the prepared current and pins are transferred into their production owners")
        check(pins.selected?.reader === f.created[2] && old.closes == 1 && oldPin.closes == 1,
            "selected pin is restored and each previous owner retires once")
        check(f.created.allSatisfy { $0.closes == 0 }, "the staging owner does not retire transferred captures")
        history.close(); pins.closeAll()
        check(f.created.allSatisfy { $0.closes == 1 }, "closing the replacement retires every transferred owner once")
    }

    static func failureAndRefusedPublicationPreserveReaders() async throws {
        for refusePublication in [false, true] {
            let f = ArrangementFixture(), model = f.model(), history = f.history(), pins = f.pins()
            let saved = try arrangement(), old = ArrangementCapture(try place("old.rs"))
            let oldPin = ArrangementCapture(try place("old-pin.rs"))
            history.bind(root: "/repo", accessIdentity: nil); pins.bind(root: "/repo")
            check(history.replacePrepared(old, root: "/repo", accessIdentity: nil, alongside: { true }), "old current")
            check(pins.adopt(oldPin, root: "/repo", label: "old pin"), "old pin")
            model.bind(root: "/repo", accessIdentity: nil)
            var publications = 0
            _ = model.restore(saved, root: "/repo", accessIdentity: nil, isCurrent: { true },
                open: { try await f.open($0) }, publish: { prepared in
                    publications += 1
                    return history.replacePrepared(prepared.current, root: "/repo", accessIdentity: nil, alongside: {
                        pins.replace(with: prepared.pins.map { (reader: $0, label: "candidate") },
                            selectedIndex: saved.selectedPin, root: "/different-root", accessIdentity: nil)
                    })
                })
            await wait { f.waiting.count == 1 }; f.finish()
            await wait { f.waiting.count == 1 }; f.finish(fail: !refusePublication)
            if refusePublication { await wait { f.waiting.count == 1 }; f.finish() }
            await wait { !model.busy }
            check(history.current === old && pins.selected?.reader === oldPin
                && old.closes == 0 && oldPin.closes == 0, "failed staging or companion publication preserves the entire arrangement")
            check(f.created.allSatisfy { $0.closes == 1 }
                && f.calls.count == (refusePublication ? 3 : 2) && publications == (refusePublication ? 1 : 0),
                "all staged captures retire; a source failure stops later opens")
            check(!model.notice.isEmpty, "failure remains visible and does not erase the saved locator")
            history.close(); pins.closeAll()
        }
    }

    static func cancellationKeepsOneEnteredAttempt() async throws {
        let f = ArrangementFixture(), model = f.model(), saved = try arrangement()
        model.bind(root: "/repo", accessIdentity: nil)
        var publications = 0
        let publish: @MainActor (AtlasReaderArrangementRestoration<ArrangementCapture>.Prepared) -> Bool = { _ in
            publications += 1; return true
        }
        _ = model.restore(saved, root: "/repo", accessIdentity: nil, isCurrent: { true },
            open: { try await f.open($0) }, publish: publish)
        await wait { f.waiting.count == 1 }; f.finish()
        await wait { f.waiting.count == 1 }
        model.cancel()
        for _ in 0..<64 {
            check(!model.restore(saved, root: "/repo", accessIdentity: nil, isCurrent: { true },
                open: { try await f.open($0) }, publish: publish), "a canceled foreign open retains its admission slot")
            model.cancel()
        }
        check(model.busy && model.canceling && f.calls.count == 2 && f.waiting.count == 1,
            "cancel/retry cannot accumulate source opens")
        f.finish()
        await wait { !model.busy }
        check(publications == 0 && f.created.count == 2 && f.created.allSatisfy { $0.closes == 1 },
            "a successful late reply is retired together with earlier staged candidates")

        let before = f.calls.count
        _ = model.restore(saved, root: "/repo", accessIdentity: nil, isCurrent: { true },
            open: { try await f.open($0) }, publish: publish)
        model.cancel()
        await wait { !model.busy }
        check(f.calls.count == before && publications == 0, "cancellation before task entry opens no source")
    }

    static func changedGrantOrReadingPositionCannotPublish() async throws {
        for replaceGrant in [false, true] {
            let f = ArrangementFixture(), model = f.model(), saved = try arrangement()
            let grant = NSObject(), replacement = NSObject()
            var revision = UUID()
            let origin = revision
            model.bind(root: "/repo", accessIdentity: ObjectIdentifier(grant))
            var publications = 0
            _ = model.restore(saved, root: "/repo", accessIdentity: ObjectIdentifier(grant),
                isCurrent: { revision == origin }, open: { try await f.open($0) },
                publish: { _ in publications += 1; return true })
            await wait { f.waiting.count == 1 }
            if replaceGrant { model.bind(root: "/repo", accessIdentity: ObjectIdentifier(replacement)) }
            else { revision = UUID() }
            f.finish()
            await wait { !model.busy }
            check(publications == 0 && f.calls.count == 1 && f.created[0].closes == 1,
                "grant replacement or newer navigation retires the candidate before opening the next source")
        }
        let f = ArrangementFixture(), model = f.model(), saved = try arrangement()
        model.bind(root: "/r\u{e9}po", accessIdentity: nil)
        check(!model.restore(saved, root: "/re\u{301}po", accessIdentity: nil, isCurrent: { true },
            open: { try await f.open($0) }, publish: { _ in true }) && f.calls.isEmpty,
            "canonically equal display names cannot borrow a different raw root authority")
    }

    static func duplicateAndUnreadyPinsCannotPartiallyReplace() async throws {
        let f = ArrangementFixture(), pins = f.pins()
        let old = ArrangementCapture(try place("old.rs")), first = ArrangementCapture(try place("a.rs"))
        let second = ArrangementCapture(try place("b.rs"))
        let grant = NSObject(), different = NSObject()
        pins.bind(root: "/repo", accessIdentity: ObjectIdentifier(grant))
        check(pins.adopt(old, root: "/repo", label: "old"), "old pin")
        let before = pins.revision
        for input in [[first, first], [first, second, old]] {
            check(!pins.replace(with: input.map { (reader: $0, label: "candidate") }, selectedIndex: 0,
                root: "/repo", accessIdentity: ObjectIdentifier(grant)), "duplicate and oversized owner arrays are refused")
        }
        check(!pins.replace(with: [(reader: first, label: "first")], selectedIndex: 0,
            root: "/repo", accessIdentity: ObjectIdentifier(different)), "a saved locator cannot reuse an old grant")
        second.ready = false
        check(!pins.replace(with: [(reader: first, label: "first"), (reader: second, label: "second")],
            selectedIndex: 1, root: "/repo", accessIdentity: ObjectIdentifier(grant)), "all replacement panes must be ready")
        check(pins.revision == before && pins.selected?.reader === old
            && [old, first, second].allSatisfy { $0.closes == 0 }, "refused replacement takes or retires no owner")
        pins.closeAll()

        let model = f.model(), saved = try arrangement()
        model.bind(root: "/repo", accessIdentity: nil)
        var publications = 0
        _ = model.restore(saved, root: "/repo", accessIdentity: nil, isCurrent: { true },
            open: { try await f.open($0) }, publish: { _ in publications += 1; return true })
        await wait { f.waiting.count == 1 }; f.finish()
        await wait { f.waiting.count == 1 }; f.finish(reusing: f.created[0])
        await wait { !model.busy }
        check(publications == 0 && f.calls.count == 2 && f.created[0].closes == 1,
            "an aliased candidate cannot acquire two retirement owners")
    }

    static func closedOwnerRetiresLateCandidate() async throws {
        let f = ArrangementFixture(), saved = try arrangement()
        var model: AtlasReaderArrangementRestoration<ArrangementCapture>? = f.model()
        model!.bind(root: "/repo", accessIdentity: nil)
        var publications = 0
        _ = model!.restore(saved, root: "/repo", accessIdentity: nil, isCurrent: { true },
            open: { try await f.open($0) }, publish: { _ in publications += 1; return true })
        await wait { f.waiting.count == 1 }
        weak var previous = model
        model = nil
        check(previous == nil, "pending source work does not retain its native restoration owner")
        f.finish()
        await wait { f.created.first?.closes == 1 }
        check(publications == 0 && f.calls.count == 1, "window teardown retires a late source and admits no later files")
    }

    static func main() async throws {
        try boundedLocatorValidation()
        try await stagesAllSourcesBeforeAtomicPublication()
        try await failureAndRefusedPublicationPreserveReaders()
        try await cancellationKeepsOneEnteredAttempt()
        try await changedGrantOrReadingPositionCannotPublish()
        try await duplicateAndUnreadyPinsCannotPartiallyReplace()
        try await closedOwnerRetiresLateCandidate()
        print("Reader arrangement ownership: \(checks) checks passed")
    }
}
