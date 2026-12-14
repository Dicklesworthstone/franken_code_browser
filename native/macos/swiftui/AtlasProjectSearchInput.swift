import Foundation

/// The committed project query is independent of AppKit's marked-text draft.
/// This value owns admission only; the existing search coordinator owns work,
/// debounce, cancellation and exact-capture results.
struct AtlasProjectSearchInput {
    enum Edit: Equatable {
        case ignored
        case draft
        case unchanged
        case committed
        case resume
    }

    private(set) var query: String
    private(set) var revision = UUID()
    private(set) var isComposing = false
    private(set) var hasDeferredSearch = false

    init(query: String = "") { self.query = query }

    mutating func edit(text: String, composing: Bool, revision: UUID) -> Edit {
        guard revision == self.revision else { return .ignored }
        isComposing = composing
        // Marked text is owned by the native field editor, never by the query
        // or its capture context. Existing committed-query work stays valid.
        if composing { return .draft }
        let changed = !query.utf8.elementsEqual(text.utf8)
        let deferred = hasDeferredSearch
        query = text
        hasDeferredSearch = false
        if changed { return .committed }
        return deferred ? .resume : .unchanged
    }

    /// Coalesce scope/filter/refresh requests while the native draft is marked.
    /// The caller re-reads current controls when composition ends.
    mutating func admitSearch() -> Bool {
        guard !isComposing else {
            hasDeferredSearch = true
            return false
        }
        hasDeferredSearch = false
        return true
    }

    /// Explicit Clear/selection-search actions supersede even a byte-identical
    /// draft. Its old editor cannot publish into this replacement revision.
    mutating func replace(text: String) {
        revision = UUID()
        query = text
        isComposing = false
        hasDeferredSearch = false
    }

    /// Detaching an editor discards its draft, preserving the committed query.
    /// A hidden sidebar may still resume a previously requested scope change;
    /// project/window teardown can intentionally discard that request instead.
    @discardableResult mutating func retireEditor() -> Bool {
        let deferred = hasDeferredSearch
        replace(text: query)
        return deferred
    }

    mutating func cancelDeferredSearch() { hasDeferredSearch = false }
}
