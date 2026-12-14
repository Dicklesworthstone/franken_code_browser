import Foundation

// Exercises the production admission value. These tests do not claim that an
// installed IME, AppKit focus or physical-Mac input has been qualified.
@main private enum AtlasProjectSearchInputTests {
    private static func check(_ value: @autoclosure () -> Bool, _ label: String) {
        precondition(value(), label)
    }

    static func main() {
        do {
            var input = AtlasProjectSearchInput(query: "old")
            let revision = input.revision
            check(input.admitSearch(), "An ordinary committed query can start")
            for draft in ["k", "ka", "か", "漢"] {
                check(input.edit(text: draft, composing: true, revision: revision) == .draft,
                      "Every marked stage stays a native draft")
                check(input.query.utf8.elementsEqual("old".utf8),
                      "Composition does not replace the exact committed result context")
                check(input.isComposing, "A marked draft remains active")
            }
            check(input.edit(text: "漢字", composing: false, revision: revision) == .committed,
                  "The completed candidate commits once")
            check(input.query == "漢字" && !input.isComposing, "Only the final candidate becomes the query")
            check(input.admitSearch(), "The committed candidate can enter the existing coordinator")
            check(input.edit(text: "漢字", composing: false, revision: revision) == .unchanged,
                  "Duplicate unmark/end-edit notifications do not schedule a second query")
        }
        do {
            var input = AtlasProjectSearchInput(query: "prefix old suffix")
            let revision = input.revision
            _ = input.edit(text: "prefix か suffix", composing: true, revision: revision)
            check(input.query == "prefix old suffix", "Replacing a native selection does not publish its draft")
            check(!input.admitSearch() && !input.admitSearch(),
                  "Filter changes and explicit submissions coalesce without admitting marked text")
            check(input.hasDeferredSearch, "The pending request survives byte-identical composition cancellation")
            check(input.edit(text: "prefix old suffix", composing: false, revision: revision) == .resume,
                  "Canceling back to the committed spelling resumes deferred current-control work")
            check(!input.hasDeferredSearch && input.admitSearch(), "A resumed search is admitted once")
            check(input.edit(text: "prefix old suffix", composing: false, revision: revision) == .unchanged,
                  "A duplicate completion cannot replay a deferred request")
        }
        do {
            var input = AtlasProjectSearchInput(query: "same")
            let revision = input.revision
            _ = input.edit(text: "same", composing: true, revision: revision)
            check(input.isComposing, "Marking attributes alone can start composition")
            check(input.edit(text: "same", composing: false, revision: revision) == .unchanged,
                  "Unmarking identical bytes clears composition without restarting accepted work")
            check(!input.isComposing && input.admitSearch(), "Same-byte completion never strands admission")
            _ = input.edit(text: "draft", composing: true, revision: revision)
            _ = input.admitSearch()
            input.cancelDeferredSearch()
            check(input.edit(text: "same", composing: false, revision: revision) == .unchanged,
                  "Explicit cancellation prevents a deferred same-query restart")
        }
        do {
            let composed = "\u{00E9}"
            let decomposed = "e\u{0301}"
            check(composed == decomposed, "Negative control: Swift equality alone merges canonical spellings")
            var input = AtlasProjectSearchInput(query: composed)
            check(input.edit(text: decomposed, composing: false, revision: input.revision) == .committed,
                  "Byte-distinct canonical spellings must issue distinct exact queries")
            check(input.query.utf8.elementsEqual(decomposed.utf8), "Committed query keeps original spelling")
            check(input.edit(text: "", composing: false, revision: input.revision) == .committed,
                  "Deleting all text is a committed edit so the app revokes old rows")
        }
        do {
            var input = AtlasProjectSearchInput(query: "old")
            let retired = input.revision
            _ = input.edit(text: "draft", composing: true, revision: retired)
            _ = input.admitSearch()
            input.replace(text: "selected source")
            check(input.revision != retired && !input.isComposing && !input.hasDeferredSearch,
                  "Programmatic selection-search revokes marked text and deferred old input")
            check(input.edit(text: "late candidate", composing: false, revision: retired) == .ignored,
                  "A retired editor cannot overwrite a newer source selection")
            check(input.query == "selected source", "New query authority survives delayed callbacks")
            let beforeSameReplacement = input.revision
            input.replace(text: "selected source")
            check(input.revision != beforeSameReplacement,
                  "Byte-identical programmatic replacement still retires its native editor")
            input.replace(text: "")
            check(input.edit(text: "late candidate", composing: true, revision: retired) == .ignored
                    && input.query.isEmpty && !input.isComposing,
                  "Clear cannot be undone by a delayed marked callback")
        }
        do {
            var first = AtlasProjectSearchInput(query: "one")
            var second = AtlasProjectSearchInput(query: "two")
            let firstRevision = first.revision
            _ = first.edit(text: "draft", composing: true, revision: firstRevision)
            _ = first.admitSearch()
            check(first.retireEditor(), "Hiding a composing sidebar reports deferred work to resume")
            check(first.query == "one" && !first.isComposing && !first.hasDeferredSearch,
                  "Editor retirement preserves the committed query and releases its pending state")
            check(first.edit(text: "late", composing: false, revision: firstRevision) == .ignored,
                  "Detached/project-replaced editors cannot deliver late text")
            check(!first.retireEditor(), "Retirement cannot replay a drained request")
            check(second.edit(text: "cross-window", composing: false, revision: first.revision) == .ignored,
                  "One window's editor cannot publish into another")
            check(second.admitSearch() && second.query == "two",
                  "One window's retirement does not block another window")
        }
        print("AtlasProjectSearchInputTests: passed committed/draft, deferred, exact-byte and editor-revision cases")
    }
}
