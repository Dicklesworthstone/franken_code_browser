import Foundation

/// Optional transport capability, separate from source-page-only hosts. Native
/// builds supply the existing Rust find/hit ABI, not another matcher or decoder.
struct AtlasReaderSearchTransport: Sendable {
    let find: @Sendable (UInt64, UInt64, String, UInt64, UInt64) -> String?
    let hit: @Sendable (UInt64, UInt64, UInt64, UInt64) -> String?
    var findWithOptions: (@Sendable (UInt64, UInt64, String, UInt64, UInt64, UInt64) -> String?)? = nil
    /// Ordinal pages replay the same immutable capture; they do not reopen disk.
    var findPage: (@Sendable (UInt64, UInt64, String, UInt64, UInt64, UInt64, UInt64) -> String?)? = nil
    /// A separate entry point preserves the literal meaning of older hosts.
    var findExpressionPage: (@Sendable (UInt64, UInt64, String, UInt64, UInt64, UInt64, UInt64) -> String?)? = nil

    /// Raw needles cross the ABI as bytes, including NUL and invalid UTF-8.
    var findBytesPage: (@Sendable (UInt64, UInt64, [UInt8], UInt64, UInt64, UInt64, Bool) -> String?)? = nil
    /// An explicit bounded engine; older hosts retain literal query semantics.
    var findRegexPage: (@Sendable (UInt64, UInt64, String, UInt64, UInt64, UInt64, UInt64) -> String?)? = nil

    func supportsPages(for mode: AtlasReaderFindMode) -> Bool {
        switch mode {
        case .literal: findPage != nil
        case .expression: findExpressionPage != nil
        case .hexBytes: findBytesPage != nil
        case .regex: findRegexPage != nil
        }
    }

    func performFind(_ handle: UInt64, _ generation: UInt64, _ needle: String,
                     _ matches: UInt64, _ bytes: UInt64, options: AtlasReaderFindOptions,
                     startAfter: UInt64 = 0) throws -> String? {
        if options.mode == .regex {
            guard let findRegexPage else { throw AtlasReaderError.unavailable }
            // Regex v1 is case sensitive and always counts its complete
            // admitted capture. Literal option bits are not regex flags.
            return findRegexPage(handle, generation, needle, startAfter, matches, bytes, 0)
        }
        if options.mode == .hexBytes {
            guard let findBytesPage else { throw AtlasReaderError.unavailable }
            return try findBytesPage(handle, generation, AtlasReaderFindReport.rawNeedle(needle),
                startAfter, matches, bytes, options.countAllMatches)
        }
        if options.mode == .expression {
            guard let findExpressionPage else { throw AtlasReaderError.unavailable }
            return findExpressionPage(handle, generation, needle, startAfter, matches, bytes, options.flags)
        }
        if let findPage { return findPage(handle, generation, needle, startAfter, matches, bytes, options.flags) }
        guard startAfter == 0 else { throw AtlasReaderError.unavailable }
        if let findWithOptions { return findWithOptions(handle, generation, needle, matches, bytes, options.flags) }
        guard options == .init() else { throw AtlasReaderError.unavailable }
        return find(handle, generation, needle, matches, bytes)
    }
}

enum AtlasReaderFindMode: String, CaseIterable, Identifiable, Sendable {
    case literal = "Text", expression = "Expression", regex = "Regex", hexBytes = "Hex bytes"
    var id: Self { self }
    var help: String {
        switch self {
        case .literal: "Find literal text in this retained file (⌘F); move between matches with ⌘G and ⇧⌘G."
        case .hexBytes: "Find exact original bytes, including NUL, BOMs and malformed text. Enter hexadecimal byte pairs, for example FF 00 7A. Spaces between pairs are optional; up to 4096 bytes."
        case .expression: "Required terms, quoted phrases and -excluded terms across this retained file. For example: \"request failed\" timeout -deprecated. Up to 1024 UTF-8 bytes; use project search for path or language filters."
        case .regex: "Case-sensitive Unicode patterns in retained sources up to 1 MiB: groups, alternatives, character classes and * + ?. Finds the longest match at the earliest position, then continues after it. Empty matches, flags, lookaround and backreferences are unavailable."
        }
    }
    var placeholder: String {
        switch self {
        case .literal: "Find in retained file…"
        case .expression: "Expression in retained file…"
        case .regex: "Regex, e.g. error[0-9]+…"
        case .hexBytes: "Hex bytes, e.g. FF 00 7A…"
        }
    }
}

struct AtlasReaderFindOptions: Equatable, Sendable {
    var caseSensitive = true
    var countAllMatches = false
    var mode = AtlasReaderFindMode.literal
    /// Preserve the user's text preferences when switching modes. Byte search
    /// has no case folding; regex v1 is case sensitive and always counts all
    /// matches within its separately bounded complete-source admission.
    var effective: Self {
        var result = self
        if mode == .hexBytes { result.caseSensitive = true }
        if mode == .regex { result.caseSensitive = true; result.countAllMatches = true }
        return result
    }
    /// Mode uses its own ABI entry point, never a reinterpretation of these bits.
    var flags: UInt64 { (caseSensitive ? 0 : 1) | (countAllMatches ? 2 : 0) }
}

/// The shared engine's query receipt. Swift validates its identity and bounds;
/// it does not parse predicates or decide whether a source qualifies.
struct AtlasReaderFindExpression: Equatable, Sendable {
    let query, primaryNeedle: String
    let qualified: Bool?
    static func == (a: Self, b: Self) -> Bool {
        a.query.utf8.elementsEqual(b.query.utf8)
            && a.primaryNeedle.utf8.elementsEqual(b.primaryNeedle.utf8) && a.qualified == b.qualified
    }
}

struct AtlasReaderHitTarget: Equatable, Sendable {
    let generation: UInt64
    let index: UInt64
    let start: UInt64
    let end: UInt64
    let needle: String
    let originalHex: String
    var mode: AtlasReaderFindMode = .literal
    static let contextBytes: UInt64 = 2048

    /// Swift String equality normalizes canonically equivalent text. Exact
    /// queries and their witnesses instead use the encoded byte spelling.
    static func == (a: Self, b: Self) -> Bool {
        a.generation == b.generation && a.index == b.index && a.start == b.start && a.end == b.end
            && a.needle.utf8.elementsEqual(b.needle.utf8) && a.originalHex == b.originalHex && a.mode == b.mode
    }
}

struct AtlasReaderHitSelection: Sendable {
    let target: AtlasReaderHitTarget
    let utf8Start: UInt64
    let utf8End: UInt64
}

struct AtlasReaderFindReport: Sendable {
    static let maxHits: UInt64 = 4096
    /// Workspace matches can carry a longer original spelling after Unicode
    /// lowercase comparison. Find still verifies that spelling exactly.
    static let maximumNeedleBytes = 4096
    static let maximumExpressionBytes = 1024
    static let maximumRegexBytes = 1024
    static let maximumRegexSourceBytes: UInt64 = 1024 * 1024
    static let maximumWitnessBytes: UInt64 = 16_384
    static let maximumMatchedTextBytes = 16_384
    let identity: AtlasReaderIdentity
    let generation: UInt64
    let needle: String
    let options: AtlasReaderFindOptions
    let expression: AtlasReaderFindExpression?
    let retainedLimit: UInt64
    /// Nil identifies a legacy, single-table response without paging authority.
    let pageStartAfter: UInt64?
    let skippedMatches: UInt64
    let hasMoreMatches: Bool
    let complete: Bool
    let state: String
    let matchesSeen: UInt64
    let hits: [Hit]
    let originalHex: String?
    struct Hit: Sendable {
        let index: UInt64
        let occurrence: UInt64
        let start: UInt64
        let end: UInt64
        let matchedText: String
        let originalHex: String
    }

    static func validateNeedle(_ needle: String, mode: AtlasReaderFindMode = .literal) throws {
        if mode == .hexBytes { _ = try rawNeedle(needle); return }
        let limit = mode == .regex ? maximumRegexBytes
            : (mode == .expression ? maximumExpressionBytes : maximumNeedleBytes)
        guard !needle.isEmpty, needle.utf8.count <= limit, !needle.utf8.contains(0) else {
            throw AtlasReaderError.invalidInput
        }
    }
    /// Input admission only: matching and source decoding remain in Rust.
    /// Whitespace may separate whole pairs, never split a byte.
    static func rawNeedle(_ draft: String) throws -> [UInt8] {
        guard draft.utf8.count <= maximumNeedleBytes * 4 else { throw AtlasReaderError.invalidInput }
        var bytes: [UInt8] = []
        var high: UInt8?
        for scalar in draft.utf8 {
            if [9, 10, 13, 32].contains(scalar) {
                guard high == nil else { throw AtlasReaderError.invalidInput }
                continue
            }
            let nibble: UInt8
            switch scalar {
            case 48...57: nibble = scalar - 48
            case 65...70: nibble = scalar - 55
            case 97...102: nibble = scalar - 87
            default: throw AtlasReaderError.invalidInput
            }
            if let first = high {
                guard bytes.count < maximumNeedleBytes else { throw AtlasReaderError.invalidInput }
                bytes.append(first * 16 + nibble)
                high = nil
            } else { high = nibble }
        }
        guard high == nil, !bytes.isEmpty else { throw AtlasReaderError.invalidInput }
        return bytes
    }
    static func canonicalNeedle(_ draft: String, mode: AtlasReaderFindMode) throws -> String {
        guard mode == .hexBytes else { try validateNeedle(draft, mode: mode); return draft }
        return try rawNeedle(draft).map { String(format: "%02x", $0) }.joined()
    }
    static func validateMatchedText(_ text: String, allowsNUL: Bool = false) throws {
        guard !text.isEmpty, text.utf8.count <= maximumMatchedTextBytes,
              allowsNUL || !text.utf8.contains(0) else {
            throw AtlasReaderError.invalidInput
        }
    }
    func target(at index: Int) -> AtlasReaderHitTarget? {
        guard hits.indices.contains(index) else { return nil }
        let hit = hits[index]
        return AtlasReaderHitTarget(generation: generation, index: hit.index, start: hit.start,
            end: hit.end, needle: hit.matchedText, originalHex: hit.originalHex, mode: options.mode)
    }
    var summary: String {
        if let expression {
            if expression.qualified == nil {
                return "Expression search incomplete: \(incompleteReason). No matches are available until the complete retained file satisfies every term."
            }
            if expression.qualified == false {
                return "No matches satisfy this expression in the retained file."
            }
        }
        let comparison = (options.mode == .regex ? "case-sensitive regex"
            : (options.mode == .hexBytes ? "exact byte" : (options.caseSensitive ? "exact" : "case-insensitive")))
            + (expression == nil ? "" : " primary-term")
        if pageStartAfter != nil, let first = hits.first, let last = hits.last {
            let count = complete ? "\(matchesSeen)" : "at least \(matchesSeen)"
            let more = hasMoreMatches ? " Next continues to later matches." : ""
            if complete || state == "match-limit" {
                return "Matches \(first.occurrence)–\(last.occurrence) of \(count) \(comparison) matches in the retained file.\(more)"
            }
        }
        if complete {
            if pageStartAfter != nil {
                return "\(matchesSeen) \(comparison) matches counted in the retained file; no matches on this page."
            }
            if matchesSeen > UInt64(hits.count) {
                return "\(matchesSeen) \(comparison) matches counted in the retained file; first \(hits.count) retained for navigation."
            }
            return "\(matchesSeen) \(comparison) matches in the retained file."
        }
        return "Partial file search: \(matchesSeen) matches counted, \(hits.count) retained; \(incompleteReason). More matches may exist."
    }
    private var incompleteReason: String {
        switch state {
        case "match-limit": "match limit reached"
        case "byte-limit": "scan byte limit reached"
        case "read-call-limit": "read-call limit reached"
        case "short-read": "source observation incomplete"
        case "unsupported-text": "unsupported text encountered"
        default: "coverage incomplete"
        }
    }

    static func decode(_ json: String?, info: AtlasReaderInfo, generation: UInt64, needle: String,
                       options: AtlasReaderFindOptions = .init(), startAfter: UInt64? = nil) throws -> Self {
        let options = options.effective
        let expectedNeedle = try canonicalNeedle(needle, mode: options.mode)
        let data = try AtlasReaderWire.admit(json, handle: info.identity.owner)
        do {
            let wire = try JSONDecoder().decode(Wire.self, from: data)
            let identity = try wire.header.identity(handle: info.identity.owner)
            let expression = try wire.expression.admit(mode: options.mode, query: expectedNeedle)
            try wire.regex.validate(mode: options.mode)
            let primaryNeedle = expression?.primaryNeedle ?? expectedNeedle
            let expectedMode: String
            switch options.mode {
            case .literal: expectedMode = options.caseSensitive ? "exact-decoded-literal" : "unicode-lowercase-literal"
            case .expression: expectedMode = "decoded-text-expression"
            case .hexBytes: expectedMode = "raw-bytes"
            case .regex: expectedMode = "decoded-text-regex"
            }
            guard identity.matches(info.identity), wire.header.command == "find", generation > 0,
                  AtlasReaderWire.integer(wire.query_generation) == generation,
                  wire.mode == expectedMode,
                  wire.needle.utf8.elementsEqual(expectedNeedle.utf8),
                  (wire.case_sensitive ?? true) == options.caseSensitive,
                  (wire.count_all_matches ?? false) == options.countAllMatches,
                  let seen = AtlasReaderWire.integer(wire.matches_seen),
                  // Exact and declared Unicode-lowercase occurrences cannot
                  // outnumber original input bytes, even when rows are omitted.
                  seen <= identity.capturedBytes,
                  let retained = AtlasReaderWire.integer(wire.retained_hits), retained <= maxHits,
                  let retainedLimit = AtlasReaderWire.integer(wire.retained_limit ?? String(maxHits)),
                  retained <= retainedLimit, retainedLimit <= maxHits,
                  retained == UInt64(wire.hits.count), seen >= retained,
                  let scanned = AtlasReaderWire.integer(wire.scanned_bytes), scanned <= identity.capturedBytes,
                  ["complete-observed-input", "match-limit", "byte-limit", "read-call-limit", "short-read", "unsupported-text"].contains(wire.state),
                  wire.search_complete == (wire.state == "complete-observed-input") else {
                throw AtlasReaderError.invalidResponse
            }
            if options.mode == .hexBytes {
                guard startAfter != nil, wire.needle_hex == expectedNeedle,
                      wire.state != "unsupported-text", wire.unsupported_at == nil,
                      retained == 0 || wire.literal_original_hex == expectedNeedle else {
                    throw AtlasReaderError.invalidResponse
                }
            } else if wire.needle_hex != nil { throw AtlasReaderError.invalidResponse }
            if options.mode == .regex {
                guard startAfter != nil, identity.capturedBytes <= maximumRegexSourceBytes,
                      wire.search_complete, wire.literal_original_hex == nil,
                      wire.unsupported_at == nil else { throw AtlasReaderError.invalidResponse }
            }
            if let expression {
                guard startAfter != nil, wire.state != "match-limit",
                      wire.search_complete == (expression.qualified != nil),
                      (expression.qualified == true ? seen > 0 : (seen == 0 && retained == 0)) else {
                    throw AtlasReaderError.invalidResponse
                }
            }
            let skipped: UInt64
            let more: Bool
            if let startAfter {
                guard startAfter <= identity.capturedBytes,
                      let cursor = wire.page_start_after, AtlasReaderWire.integer(cursor) == startAfter,
                      let skippedText = wire.skipped_matches,
                      let actualSkipped = AtlasReaderWire.integer(skippedText),
                      actualSkipped == min(startAfter, seen),
                      retained == min(retainedLimit, seen - actualSkipped),
                      let hasMore = wire.has_more_matches,
                      hasMore == (seen - actualSkipped > retained),
                      retainedLimit > 0 else { throw AtlasReaderError.invalidResponse }
                skipped = actualSkipped
                more = hasMore
            } else {
                guard wire.page_start_after == nil, wire.skipped_matches == nil,
                      wire.has_more_matches == nil else { throw AtlasReaderError.invalidResponse }
                skipped = 0
                more = seen > retained
            }
            if options != .init() || startAfter != nil {
                guard wire.case_sensitive != nil, wire.count_all_matches != nil,
                      wire.retained_limit != nil, wire.match_count_complete == wire.search_complete,
                      wire.rows_truncated == (seen > retained) else { throw AtlasReaderError.invalidResponse }
            }
            if wire.search_complete {
                guard (expression != nil || options.countAllMatches || seen - skipped == retained), wire.unsupported_at == nil,
                      scanned == identity.capturedBytes else { throw AtlasReaderError.invalidResponse }
            }
            if let unsupported = wire.unsupported_at {
                guard wire.state == "unsupported-text", let offset = AtlasReaderWire.integer(unsupported),
                      offset <= identity.capturedBytes else { throw AtlasReaderError.invalidResponse }
            }
            let witnessBytes: UInt64
            let sharedWitness = options.caseSensitive && options.mode != .regex
            if sharedWitness, let hex = wire.literal_original_hex {
                // Exact UTF-16 can use twice the UTF-8 query byte count. This is
                // a marshaling bound, not a second source-encoding algorithm.
                witnessBytes = UInt64(hex.utf8.count / 2)
                guard retained > 0, witnessBytes > 0, witnessBytes <= maximumWitnessBytes,
                      AtlasReaderWire.validHex(hex, bytes: witnessBytes) else { throw AtlasReaderError.invalidResponse }
            } else {
                guard !sharedWitness || retained == 0,
                      wire.literal_original_hex == nil else { throw AtlasReaderError.invalidResponse }
                witnessBytes = 0
            }
            var occurrences: Set<UInt64> = []
            var previousEnd: UInt64 = 0
            let hits = try wire.hits.enumerated().map { index, hit in
                let range = try hit.original_range.values()
                let text = sharedWitness ? primaryNeedle : hit.matched_text
                let hex = sharedWitness ? wire.literal_original_hex : hit.original_hex
                guard let text, let hex else { throw AtlasReaderError.invalidResponse }
                if options.mode != .hexBytes {
                    do { try validateMatchedText(text, allowsNUL: options.mode == .regex) }
                    catch { throw AtlasReaderError.invalidResponse }
                }
                let bytes = sharedWitness ? witnessBytes : UInt64(hex.utf8.count / 2)
                guard AtlasReaderWire.integer(hit.hit_index) == UInt64(index),
                      let occurrence = AtlasReaderWire.integer(hit.occurrence_id),
                      occurrence > 0, occurrence <= seen,
                      occurrences.insert(occurrence).inserted,
                      range.start < range.end, range.end <= identity.capturedBytes,
                      bytes > 0, bytes <= maximumWitnessBytes,
                      AtlasReaderWire.validHex(hex, bytes: bytes),
                      range.end - range.start == bytes else { throw AtlasReaderError.invalidResponse }
                if options.mode == .regex {
                    guard range.start >= previousEnd else { throw AtlasReaderError.invalidResponse }
                    previousEnd = range.end
                }
                if let startAfter {
                    let (expected, overflow) = startAfter.addingReportingOverflow(UInt64(index) + 1)
                    guard !overflow, occurrence == expected else { throw AtlasReaderError.invalidResponse }
                }
                return Hit(index: UInt64(index), occurrence: occurrence, start: range.start, end: range.end,
                    matchedText: text, originalHex: hex)
            }
            return Self(identity: identity, generation: generation, needle: expectedNeedle, options: options,
                expression: expression, retainedLimit: retainedLimit,
                pageStartAfter: startAfter, skippedMatches: skipped, hasMoreMatches: more,
                complete: wire.search_complete, state: wire.state, matchesSeen: seen,
                hits: hits, originalHex: wire.literal_original_hex)
        } catch let error as AtlasReaderError { throw error }
        catch { throw AtlasReaderError.invalidResponse }
    }

    private struct Wire: Decodable {
        let header: AtlasReaderWire.Header
        let expression: ExpressionWire
        let regex: RegexWire
        let query_generation, mode, needle, state, scanned_bytes, matches_seen, retained_hits: String
        let search_complete: Bool
        let case_sensitive, count_all_matches, match_count_complete, rows_truncated: Bool?
        let retained_limit: String?
        let page_start_after, skipped_matches: String?
        let has_more_matches: Bool?
        let literal_original_hex, needle_hex, unsupported_at: String?
        let hits: [HitWire]
        enum CodingKeys: CodingKey {
            case query_generation, mode, needle, state, scanned_bytes, matches_seen, retained_hits,
                 search_complete, literal_original_hex, needle_hex, unsupported_at, hits,
                 case_sensitive, count_all_matches, match_count_complete, rows_truncated, retained_limit,
                 page_start_after, skipped_matches, has_more_matches
        }
        struct HitWire: Decodable {
            let hit_index, occurrence_id: String
            let original_range: AtlasReaderWire.Range
            let matched_text, original_hex: String?
        }
        init(from decoder: Decoder) throws {
            header = try .init(from: decoder)
            expression = try .init(from: decoder)
            regex = try .init(from: decoder)
            let c = try decoder.container(keyedBy: CodingKeys.self)
            query_generation = try c.decode(String.self, forKey: .query_generation)
            mode = try c.decode(String.self, forKey: .mode)
            needle = try c.decode(String.self, forKey: .needle)
            state = try c.decode(String.self, forKey: .state)
            scanned_bytes = try c.decode(String.self, forKey: .scanned_bytes)
            matches_seen = try c.decode(String.self, forKey: .matches_seen)
            retained_hits = try c.decode(String.self, forKey: .retained_hits)
            search_complete = try c.decode(Bool.self, forKey: .search_complete)
            case_sensitive = try c.decodeIfPresent(Bool.self, forKey: .case_sensitive)
            count_all_matches = try c.decodeIfPresent(Bool.self, forKey: .count_all_matches)
            match_count_complete = try c.decodeIfPresent(Bool.self, forKey: .match_count_complete)
            rows_truncated = try c.decodeIfPresent(Bool.self, forKey: .rows_truncated)
            retained_limit = try c.decodeIfPresent(String.self, forKey: .retained_limit)
            page_start_after = try c.decodeIfPresent(String.self, forKey: .page_start_after)
            skipped_matches = try c.decodeIfPresent(String.self, forKey: .skipped_matches)
            has_more_matches = try c.decodeIfPresent(Bool.self, forKey: .has_more_matches)
            literal_original_hex = try c.decodeIfPresent(String.self, forKey: .literal_original_hex)
            needle_hex = try c.decodeIfPresent(String.self, forKey: .needle_hex)
            unsupported_at = try c.decodeIfPresent(String.self, forKey: .unsupported_at)
            var rows = try c.nestedUnkeyedContainer(forKey: .hits)
            if let count = rows.count, count > Int(AtlasReaderFindReport.maxHits) { throw AtlasReaderError.invalidResponse }
            var admitted: [HitWire] = []
            while !rows.isAtEnd {
                guard admitted.count < Int(AtlasReaderFindReport.maxHits) else { throw AtlasReaderError.invalidResponse }
                admitted.append(try rows.decode(HitWire.self))
            }
            hits = admitted
        }
    }

    /// Null qualification means the bounded scan could not decide the complete
    /// conjunction/exclusion predicate. An omitted key is a malformed receipt.
    private struct ExpressionWire: Decodable {
        let anyPresent, allPresent, revalidationPresent, expressionPresent: Bool
        let requested_mode, realized_mode, expression, primary_needle, query_syntax, predicate_scope: String?
        let expression_qualified: Bool?
        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            let required: [CodingKeys] = [.requested_mode, .realized_mode, .expression, .primary_needle,
                .query_syntax, .predicate_scope, .expression_qualified]
            revalidationPresent = c.contains(.expression_revalidated)
            let expressionKeys: [CodingKeys] = [.expression, .primary_needle, .predicate_scope, .expression_qualified]
            expressionPresent = expressionKeys.contains { c.contains($0) } || revalidationPresent
            anyPresent = required.contains { c.contains($0) } || revalidationPresent
            allPresent = required.allSatisfy { c.contains($0) }
            requested_mode = try c.decodeIfPresent(String.self, forKey: .requested_mode)
            realized_mode = try c.decodeIfPresent(String.self, forKey: .realized_mode)
            expression = try c.decodeIfPresent(String.self, forKey: .expression)
            primary_needle = try c.decodeIfPresent(String.self, forKey: .primary_needle)
            query_syntax = try c.decodeIfPresent(String.self, forKey: .query_syntax)
            predicate_scope = try c.decodeIfPresent(String.self, forKey: .predicate_scope)
            expression_qualified = try c.decodeIfPresent(Bool.self, forKey: .expression_qualified)
        }
        func admit(mode: AtlasReaderFindMode, query: String) throws -> AtlasReaderFindExpression? {
            guard mode == .expression else {
                guard (mode == .regex ? !expressionPresent : !anyPresent) else {
                    throw AtlasReaderError.invalidResponse
                }
                return nil
            }
            guard allPresent, !revalidationPresent, requested_mode == "expression",
                  realized_mode == "decoded-text-expression", let expression, let primary_needle,
                  expression.utf8.elementsEqual(query.utf8), !primary_needle.isEmpty,
                  primary_needle.utf8.count <= AtlasReaderFindReport.maximumExpressionBytes, !primary_needle.utf8.contains(0),
                  query_syntax == "fcb-bounded-expression/1", predicate_scope == "retained-source-capture" else {
                throw AtlasReaderError.invalidResponse
            }
            return .init(query: expression, primaryNeedle: primary_needle, qualified: expression_qualified)
        }
        private enum CodingKeys: CodingKey {
            case requested_mode, realized_mode, expression, primary_needle, query_syntax, predicate_scope,
                 expression_qualified, expression_revalidated
        }
    }

    /// Regex compatibility is separate from the expression parser. A receipt
    /// must name the exact engine policy before variable-length witnesses gain
    /// navigation authority; the native shell never reparses the pattern.
    private struct RegexWire: Decodable {
        let policyPresent, allPresent: Bool
        let requestedMode, realizedMode, syntax, policy: String?
        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            policyPresent = c.contains(.match_policy)
            let required: [CodingKeys] = [.requested_mode, .realized_mode, .query_syntax, .match_policy]
            allPresent = required.allSatisfy { c.contains($0) }
            requestedMode = try c.decodeIfPresent(String.self, forKey: .requested_mode)
            realizedMode = try c.decodeIfPresent(String.self, forKey: .realized_mode)
            syntax = try c.decodeIfPresent(String.self, forKey: .query_syntax)
            policy = try c.decodeIfPresent(String.self, forKey: .match_policy)
        }
        func validate(mode: AtlasReaderFindMode) throws {
            guard mode == .regex else {
                guard !policyPresent else { throw AtlasReaderError.invalidResponse }
                return
            }
            guard allPresent, requestedMode == "regex", realizedMode == "decoded-text-regex",
                  syntax == "fcb-bounded-regex/1", policy == "leftmost-longest-nonoverlapping" else {
                throw AtlasReaderError.invalidResponse
            }
        }
        private enum CodingKeys: CodingKey {
            case requested_mode, realized_mode, query_syntax, match_policy
        }
    }
}
