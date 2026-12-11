import Foundation

// Only registry-domain dependencies are stubbed. The desk's actual C adapter,
// bounded owned-string copy and public header definitions are linked below.
struct AtlasReaderTransport: Sendable {
    struct Comparison: Sendable { let domain = UUID() }
    let comparison: Comparison? = Comparison()
    static let native = Self()
}
enum AtlasObservedReaderTransport { static let nativeDomain = UUID() }
enum AtlasWorkspaceStreamTransport { static let nativeDomain = UUID() }

@_silgen_name("desk_observed_fixture_reset") private func reset()
@_silgen_name("desk_observed_fixture_mode") private func mode(_ value: UInt64)
@_silgen_name("desk_observed_fixture_argument") private func argument(_ index: UInt64) -> UInt64
@_silgen_name("desk_observed_fixture_calls") private func calls() -> UInt64
@_silgen_name("desk_observed_fixture_frees") private func frees() -> UInt64
@_silgen_name("desk_observed_fixture_body_length") private func bodyLength() -> UInt64
@_silgen_name("desk_observed_fixture_body_byte") private func bodyByte(_ index: UInt64) -> UInt64
@_silgen_name("desk_observed_fixture_label_byte") private func labelByte(_ index: UInt64) -> UInt64

@main enum AtlasDeskObservedBridgeTests {
    static func main() {
        let observed = AtlasReadingDeskTransport.native.observed!
        precondition(observed.domain == AtlasObservedReaderTransport.nativeDomain)
        let h: UInt64 = 0x8000000000000001, r = h + 1, a = h + 2, reader = h + 3, o = h + 4
        let start: UInt64 = (1 << 40) + 7, end = start + 256
        reset()
        precondition(observed.keep(h, r, a, reader, o, start, end) == "{}")
        for (index, value) in [h, r, a, reader, o, start, end].enumerated() {
            precondition(argument(UInt64(index)) == value)
        }
        precondition(calls() == 1 && frees() == 1)
        precondition(observed.read(h, r, o) == "{}")
        precondition(argument(0) == h && argument(1) == r && argument(2) == o && frees() == 2)
        let body = "x\0😀\r\ne\u{301}", label = "saved 😀"
        precondition(observed.edit(h, r, a, o, h + 5, label, body) == "{}")
        precondition(argument(4) == h + 5 && bodyLength() == UInt64(body.utf8.count))
        for (index, value) in body.utf8.enumerated() { precondition(bodyByte(UInt64(index)) == UInt64(value)) }
        for (index, value) in label.utf8.enumerated() { precondition(labelByte(UInt64(index)) == UInt64(value)) }
        precondition(observed.forget(h, r, a, o, h + 6) == "{}")
        precondition(argument(4) == h + 6 && calls() == 4 && frees() == 4)
        precondition(observed.edit(h, r, a, o, 1, "empty body", "") == "{}" && bodyLength() == 0)

        let before = calls()
        precondition(observed.keep(h, r, a, reader, o, end, start) == nil)
        precondition(observed.keep(h, r, a, reader, o, start, start) == nil)
        precondition(observed.keep(h, r, a, reader, o, start, start + 262_145) == nil)
        precondition(observed.edit(h, r, a, o, 1, "", body) == nil)
        precondition(observed.edit(h, r, a, o, 1, "nul\0label", body) == nil)
        precondition(observed.edit(h, r, a, o, 1, "label", String(repeating: "x", count: 16_385)) == nil)
        precondition(calls() == before, "Rejected inputs never cross the ABI")

        let keepBytes = observed.keepBytes!
        let reattach = observed.reattach!
        reset()
        precondition(reattach(h, r, a, o, h + 5, reader, h + 6, h + 7, 11, 18) == "{}")
        for (index, value) in [h, r, a, o, h + 5, reader, h + 6, h + 7, 11, 18].enumerated() {
            precondition(argument(UInt64(index)) == value)
        }
        precondition(calls() == 1 && frees() == 1)
        precondition(reattach(h, r, r, o, 1, reader, h + 6, h + 7, 11, 18) == nil)
        precondition(reattach(h, r, a, 0, 1, reader, h + 6, h + 7, 11, 18) == nil)
        precondition(reattach(h, r, a, o, UInt64.max, reader, h + 6, h + 7, 11, 18) == nil)
        precondition(reattach(h, r, a, o, 1, reader, 0, h + 7, 11, 18) == nil)
        precondition(reattach(h, r, a, o, 1, reader, h + 6, 0, 11, 18) == nil)
        precondition(reattach(h, r, a, o, 1, reader, h + 6, h + 7, 11, 11) == nil)
        precondition(reattach(h, r, a, o, 1, reader, h + 6, h + 7, 0, 262_145) == nil)
        precondition(reattach(h, r, a, o, 1, reader, h + 6, h + 7, 4 * 1024 * 1024, 4 * 1024 * 1024 + 1) == nil)
        precondition(calls() == 1 && frees() == 1)
        mode(1)
        precondition(reattach(h, r, a, o, 1, reader, h + 6, h + 7, 11, 18) == nil
            && calls() == 2 && frees() == 1, "A missing mutation reply is returned once without replay")
        let copies = observed.copies!
        reset()
        precondition(copies(h, r, o, h + 5, reader, 7, 8 * 1024 * 1024) == "{}")
        for (index, value) in [h, r, o, h + 5, reader, 7, 8 * 1024 * 1024].enumerated() {
            precondition(argument(UInt64(index)) == value)
        }
        precondition(calls() == 1 && frees() == 1, "Read-only lookup preserves full-width IDs and releases its reply")
        precondition(copies(h, r, o, h + 5, reader, 0, 0) == "{}")
        precondition(calls() == 2 && frees() == 2, "Zero work is an explicit partial-coverage request")
        precondition(copies(h, r, 0, 1, reader, 0, 1) == nil)
        precondition(copies(h, r, o, 0, reader, 0, 1) == nil)
        precondition(copies(h, r, o, 1, 0, 0, 1) == nil)
        precondition(copies(h, r, o, 1, reader, 4 * 1024 * 1024 + 1, 1) == nil)
        precondition(copies(h, r, o, 1, reader, 0, 64 * 1024 * 1024 + 1) == nil)
        precondition(calls() == 2 && frees() == 2)
        mode(1)
        precondition(copies(h, r, o, 1, reader, 0, 1) == nil && calls() == 3 && frees() == 2)
        mode(2)
        precondition(copies(h, r, o, 1, reader, 0, 1) == nil && frees() == 3)
        reset()
        precondition(keepBytes(h, r, a, reader, o, start, end) == "{}")
        for (index, value) in [h, r, a, reader, o, start, end].enumerated() {
            precondition(argument(UInt64(index)) == value)
        }
        precondition(argument(7) == 1 && calls() == 1 && frees() == 1,
            "Raw selections cross the additive byte import ABI, never the Unicode import")
        precondition(keepBytes(h, r, a, 0, o, start, end) == nil)
        precondition(keepBytes(h, r, a, reader, 0, start, end) == nil)
        precondition(keepBytes(h, r, a, reader, o, end, start) == nil)
        precondition(keepBytes(h, r, a, reader, o, start, start) == nil)
        precondition(keepBytes(h, r, a, reader, o, start, start + 262_145) == nil)
        precondition(keepBytes(h, r, a, reader, o, 0, UInt64.max) == nil)
        precondition(calls() == 1 && frees() == 1)
        mode(1)
        precondition(keepBytes(h, r, a, reader, o, start, end) == nil && calls() == 2 && frees() == 1,
            "A lost mutation reply remains uncertain and is not retried by the adapter")

        let stream = AtlasReadingDeskTransport.native.stream!
        precondition(stream.domain == AtlasWorkspaceStreamTransport.nativeDomain)
        reset()
        precondition(stream.keep(h, r, a, reader, 0, o, 0, 255) == "{}")
        for (index, value) in [h, r, a, reader, 0, o, 0, 255].enumerated() {
            precondition(argument(UInt64(index)) == value)
        }
        precondition(stream.keep(h, r, a, reader, 1, o, h + 5, 254) == "{}")
        precondition(argument(4) == 1 && argument(6) == h + 5 && argument(7) == 254)
        precondition(calls() == 2 && frees() == 2)
        for (family, revision) in [(UInt64(2), UInt64(1)), (0, 1), (1, 0)] {
            precondition(stream.keep(h, r, a, reader, family, o, revision, 0) == nil)
        }
        precondition(stream.keep(h, r, a, 0, 0, o, 0, 0) == nil)
        precondition(stream.keep(h, r, a, reader, 0, 0, 0, 0) == nil)
        precondition(stream.keep(h, r, a, reader, 0, o, 0, 256) == nil && calls() == 2)

        let keepStreamBytes = stream.keepBytes!
        reset()
        for (family, revision) in [(UInt64(0), UInt64(0)), (1, h + 5)] {
            precondition(keepStreamBytes(h, r, a, reader, family, o, revision, 255) == "{}")
            for (index, value) in [h, r, a, reader, family, o, revision, 255, 1].enumerated() {
                precondition(argument(UInt64(index)) == value)
            }
        }
        precondition(calls() == 2 && frees() == 2)
        for (family, revision) in [(UInt64(2), UInt64(1)), (0, 1), (1, 0)] {
            precondition(keepStreamBytes(h, r, a, reader, family, o, revision, 0) == nil)
        }
        precondition(keepStreamBytes(h, r, a, 0, 0, o, 0, 0) == nil)
        precondition(keepStreamBytes(h, r, a, reader, 0, 0, 0, 0) == nil)
        precondition(keepStreamBytes(h, r, a, reader, 0, o, 0, 256) == nil && calls() == 2)
        mode(1)
        precondition(keepStreamBytes(h, r, a, reader, 0, o, 0, 0) == nil && calls() == 3 && frees() == 2,
            "Raw stream import is attempted once; an absent reply never authorizes replay")

        let retained = AtlasReadingDeskTransport.native.retainedPassage!
        let passageSearch = AtlasReadingDeskTransport.native.passageSearch!
        reset()
        let textNeedle = Array("x\0😀".utf8), rawNeedle: [UInt8] = [0, 0xff, 0x80]
        precondition(passageSearch.begin(h, r, o, .text, false, textNeedle) == "{}")
        for (index, value) in [h, r, o, 1, 0, 64, 32 * 1024 * 1024, UInt64(textNeedle.count), 0].enumerated() {
            precondition(argument(UInt64(index)) == value)
        }
        for (index, byte) in textNeedle.enumerated() { precondition(bodyByte(UInt64(index)) == UInt64(byte)) }
        precondition(passageSearch.begin(h, r, o, .bytes, true, rawNeedle) == "{}")
        for (index, value) in [h, r, o, 0, 64, 32 * 1024 * 1024, 3, 1].enumerated() {
            precondition(argument(UInt64(index)) == value)
        }
        for (index, byte) in rawNeedle.enumerated() { precondition(bodyByte(UInt64(index)) == UInt64(byte)) }
        precondition(passageSearch.next(h, r, o, o + 1) == "{}" && argument(2) == o && argument(3) == o + 1)
        precondition(passageSearch.read(h, r, o, 63) == "{}" && argument(3) == 63)
        precondition(passageSearch.clear(h, r, o) == "{}" && argument(2) == o)
        precondition(calls() == 5 && frees() == 5)
        precondition(passageSearch.begin(h, r, 0, .text, true, textNeedle) == nil)
        precondition(passageSearch.begin(h, r, o, .text, true, rawNeedle) == nil)
        precondition(passageSearch.begin(h, r, o, .bytes, false, rawNeedle) == nil)
        precondition(passageSearch.begin(h, r, o, .bytes, true, []) == nil)
        precondition(passageSearch.begin(h, r, o, .bytes, true, Array(repeating: 0, count: 1025)) == nil)
        precondition(passageSearch.next(h, r, o, o) == nil)
        precondition(passageSearch.read(h, r, o, 64) == nil)
        precondition(passageSearch.clear(h, r, 0) == nil && calls() == 5)
        mode(1)
        precondition(passageSearch.begin(h, r, o, .bytes, true, rawNeedle) == nil && calls() == 6 && frees() == 5,
            "An absent query reply is not retried by the adapter")
        precondition(retained.domain == AtlasReaderTransport.native.comparison!.domain)
        let retainedStart: UInt64 = 5 * 1024 * 1024, retainedEnd = retainedStart + 262_144
        reset()
        precondition(retained.keep(h, r, a, reader, retainedStart, retainedEnd) == "{}")
        for (index, value) in [h, r, a, reader, retainedStart, retainedEnd].enumerated() {
            precondition(argument(UInt64(index)) == value)
        }
        precondition(calls() == 1 && frees() == 1)
        precondition(retained.keep(h, r, a, 0, retainedStart, retainedEnd) == nil)
        for (first, last) in [(retainedStart, retainedStart), (retainedEnd, retainedStart),
            (retainedStart, retainedEnd + 1), (UInt64(0), UInt64.max),
            (AtlasDeskRetainedPassageImport.maximumCaptureBytes, AtlasDeskRetainedPassageImport.maximumCaptureBytes + 1)] {
            precondition(retained.keep(h, r, a, reader, first, last) == nil)
        }
        precondition(calls() == 1 && frees() == 1, "Rejected retained selections never cross the ABI")

        let search = AtlasReadingDeskTransport.native.search!
        let query = "a\0😀\r\ne\u{301}"
        reset()
        precondition(search.begin(h, r, o, .literal, false, query) == "{}")
        for (index, value) in [h, r, o, 0, 3, 0, 64, 32 * 1024 * 1024, UInt64(query.utf8.count)].enumerated() {
            precondition(argument(UInt64(index)) == value)
        }
        precondition(bodyLength() == UInt64(query.utf8.count) && calls() == 1 && frees() == 1)
        for (index, value) in query.utf8.enumerated() { precondition(bodyByte(UInt64(index)) == UInt64(value)) }
        let whitespace = " \t\n"
        precondition(search.begin(h, r, o + 1, .literal, true, whitespace) == "{}")
        precondition(argument(4) == 2 && bodyLength() == UInt64(whitespace.utf8.count))
        for (index, value) in whitespace.utf8.enumerated() { precondition(bodyByte(UInt64(index)) == UInt64(value)) }
        precondition(search.begin(h, r, o + 2, .expression, true, #""a1" -missing"#) == "{}" && argument(3) == 1)
        precondition(search.begin(h, r, o + 3, .identifier, false, "a1") == "{}" && argument(3) == 2 && argument(4) == 3)
        precondition(search.begin(h, r, o + 4, .literal, true, String(repeating: "é", count: 512)) == "{}" && bodyLength() == 1024)
        precondition(search.supportsRegex)
        precondition(search.begin(h, r, o + 5, .regex, true, "a[0-9]+") == "{}" && argument(3) == 3 && argument(4) == 2)
        precondition(search.next(h, r, o, o + 1) == "{}")
        precondition(argument(0) == h && argument(1) == r && argument(2) == o && argument(3) == o + 1)
        precondition(search.activate(h, r, a, o + 1, 63) == "{}")
        precondition(argument(2) == a && argument(3) == o + 1 && argument(4) == 63)
        precondition(search.clear(h, r, o + 1) == "{}" && argument(2) == o + 1)
        let searched = calls()
        precondition(search.begin(h, r, o, .literal, true, "") == nil)
        precondition(search.begin(h, r, o, .literal, true, String(repeating: "a", count: 1025)) == nil)
        precondition(search.begin(h, r, 0, .literal, true, query) == nil)
        precondition(search.begin(h, r, o, .regex, false, "a[0-9]+") == nil)
        precondition(search.next(h, r, 0, o) == nil && search.next(h, r, o, o) == nil)
        precondition(search.activate(h, r, r, o, 0) == nil && search.activate(h, r, a, o, 64) == nil)
        precondition(search.clear(h, r, 0) == nil && calls() == searched && frees() == searched)

        let keepRetainedBytes = retained.keepBytes!
        reset()
        precondition(keepRetainedBytes(h, r, a, reader, retainedStart, retainedEnd) == "{}")
        for (index, value) in [h, r, a, reader, retainedStart, retainedEnd, 1].enumerated() {
            precondition(argument(UInt64(index)) == value)
        }
        precondition(calls() == 1 && frees() == 1,
            "Retained original bytes use their additive ABI with full-width handles and exact bounds")
        precondition(keepRetainedBytes(h, r, a, reader, 1, 2) == "{}")
        precondition(argument(4) == 1 && argument(5) == 2 && argument(6) == 1,
            "A partial encoding marker is kept as one byte without boundary expansion")
        precondition(keepRetainedBytes(h, r, a, 0, retainedStart, retainedEnd) == nil)
        for (first, last) in [(retainedStart, retainedStart), (retainedEnd, retainedStart),
            (retainedStart, retainedEnd + 1), (UInt64(0), UInt64.max),
            (AtlasDeskRetainedPassageImport.maximumCaptureBytes, AtlasDeskRetainedPassageImport.maximumCaptureBytes + 1)] {
            precondition(keepRetainedBytes(h, r, a, reader, first, last) == nil)
        }
        precondition(calls() == 2 && frees() == 2, "Rejected byte passages never cross the ABI")
        mode(1)
        precondition(keepRetainedBytes(h, r, a, reader, 1, 2) == nil && calls() == 3 && frees() == 2,
            "A lost original-byte import reply is delivered once without replay")

        reset(); mode(1)
        precondition(observed.read(h, r, o) == nil && calls() == 1 && frees() == 0)
        mode(2)
        precondition(observed.read(h, r, o) == nil && frees() == 1, "Malformed UTF-8 is freed once")
        mode(3)
        precondition(observed.read(h, r, o) == nil && frees() == 2, "Oversized framing is freed once")
        mode(4)
        precondition(observed.read(h, r, o)?.utf8.count == 5 * 1024 * 1024 && frees() == 3,
            "The shared bridge framing admits large state delivery; command-specific decoding applies its own limit")
        print("Observed passage native C ABI and owned reply regressions passed")
    }
}
