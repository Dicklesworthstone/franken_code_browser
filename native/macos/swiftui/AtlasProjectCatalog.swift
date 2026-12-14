import Foundation
#if canImport(CoreGraphics)
import CoreGraphics
#endif

/// A directory within the already granted project, never a replacement root.
/// Identity stays in original Unix bytes; escaped labels are presentation only.
struct AtlasDirectoryFocus: Hashable, Sendable {
    enum ValidationError: Error { case invalidPath, limit }
    static let maximumPathBytes = 2048
    static let project = Self(validatedPath: [])
    let rawPath: [UInt8]

    init(rawPath: [UInt8]) throws {
        guard rawPath.count <= Self.maximumPathBytes else { throw ValidationError.limit }
        guard rawPath.isEmpty || Self.isRelativePath(rawPath) else { throw ValidationError.invalidPath }
        self.rawPath = rawPath
    }
    private init(validatedPath: [UInt8]) { rawPath = validatedPath }
    var isProject: Bool { rawPath.isEmpty }
    var parent: Self? {
        guard !isProject else { return nil }
        guard let slash = rawPath.lastIndex(of: 47) else { return .project }
        return Self(validatedPath: Array(rawPath[..<slash]))
    }
    static func containingFile(rawPath: [UInt8]) throws -> Self {
        guard rawPath.count <= 16_384 else { throw ValidationError.limit }
        guard Self.isRelativePath(rawPath) else { throw ValidationError.invalidPath }
        guard let slash = rawPath.lastIndex(of: 47) else { return .project }
        return try Self(rawPath: Array(rawPath[..<slash]))
    }
    func containsFile(_ path: [UInt8]) -> Bool {
        guard path.count <= 16_384, Self.isRelativePath(path) else { return false }
        return isProject || (path.count > rawPath.count + 1 && path.starts(with: rawPath)
            && path[rawPath.count] == 47)
    }
    var display: String { Self.display(rawPath: rawPath) }
    fileprivate static func display(rawPath: [UInt8]) -> String {
        guard !rawPath.isEmpty else { return "Project" }
        if let text = String(bytes: rawPath, encoding: .utf8) {
            return text.unicodeScalars.map { scalar in
                switch scalar.properties.generalCategory {
                case .control, .format, .lineSeparator, .paragraphSeparator:
                    return "\\u{\(String(scalar.value, radix: 16))}"
                default: return scalar.value == 92 ? "\\\\" : String(scalar)
                }
            }.joined()
        }
        return rawPath.map { byte in
            (32...126).contains(byte) && byte != 92 ? String(UnicodeScalar(byte))
                : "\\x" + (byte < 16 ? "0" : "") + String(byte, radix: 16)
        }.joined()
    }
    fileprivate static func isRelativePath(_ raw: [UInt8]) -> Bool {
        !raw.isEmpty && raw.first != 47 && !raw.contains(0)
            && !raw.split(separator: 47, omittingEmptySubsequences: false).contains(where: {
                $0.isEmpty || $0.elementsEqual([46]) || $0.elementsEqual([46, 46])
            })
    }
}

/// One exact file within the granted project. Its containing directory is
/// presentation context, never a substitute for this catalog's raw identity.
struct AtlasFileFocus: Hashable, Sendable {
    enum ValidationError: Error { case invalidPath, limit }
    static let maximumPathBytes = 2048
    static let maximumComponents = 32
    let rawPath: [UInt8]
    let directory: AtlasDirectoryFocus

    init(rawPath: [UInt8]) throws {
        guard rawPath.count <= Self.maximumPathBytes,
              rawPath.split(separator: 47, omittingEmptySubsequences: false).count <= Self.maximumComponents else {
            throw ValidationError.limit
        }
        guard AtlasDirectoryFocus.isRelativePath(rawPath) else { throw ValidationError.invalidPath }
        directory = try AtlasDirectoryFocus.containingFile(rawPath: rawPath)
        self.rawPath = rawPath
    }
    var display: String { AtlasDirectoryFocus.display(rawPath: rawPath) }
}

/// The metadata scan's exact scope, independently of the current file-type
/// filter. A file and its parent folder remain distinct through all navigation.
enum AtlasCatalogTarget: Hashable, Sendable {
    case directory(AtlasDirectoryFocus)
    case file(AtlasFileFocus)
    static let project = Self.directory(.project)

    var directory: AtlasDirectoryFocus {
        switch self { case .directory(let value): return value; case .file(let value): return value.directory }
    }
    var file: AtlasFileFocus? { if case .file(let value) = self { return value }; return nil }
    var isProject: Bool { self == .project }
    var display: String {
        switch self { case .directory(let value): return value.display; case .file(let value): return value.display }
    }
    var parentDirectory: AtlasDirectoryFocus? {
        switch self { case .directory(let value): return value.parent; case .file(let value): return value.directory }
    }
    func containsFile(_ rawPath: [UInt8]) -> Bool {
        switch self {
        case .directory(let value): return value.containsFile(rawPath)
        case .file(let value): return value.rawPath == rawPath
        }
    }
}

enum AtlasParcelFocus { case file, folder }

/// First-use metadata from the shared Rust catalog. Source payload, syntax,
/// line counts and text previews are deliberately absent from this protocol.
/// Transient membership of one retained discovery page. A finished walk does
/// not make this bounded map a complete project or folder catalog.
struct AtlasCatalogBatch: Equatable, Sendable {
    let owner, page, discovered: UInt64
    let more, discoveryComplete: Bool
    let omissions: UInt64
}

struct AtlasProjectCatalog: Sendable {
    enum DecodeError: Error { case invalidResponse, limit }
    struct Entry: Sendable, Identifiable {
        let id: UInt64 // Local to this response, never a retained-reader handle.
        let rawPath: [UInt8]
        let displayPath: String
        let sourcePath: String?
        let observedBytes: UInt64
        let x, y, width, height: Double

        /// A file and its folder have independent path limits. Both must be
        /// resolved from the admitted raw identity, including non-UTF-8 bytes.
        func focusTarget(_ focus: AtlasParcelFocus) -> AtlasCatalogTarget? {
            switch focus {
            case .file:
                guard let file = try? AtlasFileFocus(rawPath: rawPath) else { return nil }
                return .file(file)
            case .folder:
                guard let directory = try? AtlasDirectoryFocus.containingFile(rawPath: rawPath),
                      directory.rawPath.split(separator: 47).count < AtlasFileFocus.maximumComponents else { return nil }
                return .directory(directory)
            }
        }

        enum ReaderRoute: Equatable { case retained(String), observed }

        /// Catalog size selects the initial reading mode only. The opener still
        /// checks the live regular file and enforces its own byte limits.
        func readerRoute(captureLimit: UInt64) -> ReaderRoute? {
            guard !rawPath.isEmpty, rawPath.count <= 16_384,
                  AtlasDirectoryFocus.isRelativePath(rawPath) else { return nil }
            if let sourcePath {
                guard sourcePath.utf8.elementsEqual(rawPath) else { return nil }
                return observedBytes <= captureLimit ? .retained(sourcePath) : .observed
            }
            guard String(bytes: rawPath, encoding: .utf8) == nil else { return nil }
            return .observed
        }
    }
    let entries: [Entry]
    let openableCount: Int
    let discoveryComplete: Bool
    let policy: String
    let batch: AtlasCatalogBatch?
    /// Supplied by the requesting worker, NOT decoded from the response. This
    /// correlates startup selection with a catalog; it is not a native grant.
    let requestedRoot: String?
    let requestedTarget: AtlasCatalogTarget
    var requestedDirectory: AtlasDirectoryFocus { requestedTarget.directory }
    init(entries: [Entry], discoveryComplete: Bool, policy: String, requestedRoot: String? = nil,
        requestedDirectory: AtlasDirectoryFocus = .project) {
        self.init(entries: entries, discoveryComplete: discoveryComplete, policy: policy,
            requestedRoot: requestedRoot, requestedTarget: .directory(requestedDirectory))
    }
    init(entries: [Entry], discoveryComplete: Bool, policy: String, requestedRoot: String? = nil,
        requestedTarget: AtlasCatalogTarget, batch: AtlasCatalogBatch? = nil) {
        self.entries = entries; self.discoveryComplete = batch == nil && discoveryComplete
        self.batch = batch
        openableCount = entries.reduce(into: 0) { count, entry in
            if entry.readerRoute(captureLimit: .max) != nil { count += 1 }
        }
        self.policy = policy; self.requestedRoot = requestedRoot; self.requestedTarget = requestedTarget
    }
    var summary: String {
        let unavailable = entries.count - openableCount
        var text = discoveryComplete ? "\(entries.count) catalogued files." : "Partial catalog: \(entries.count) known files; more may exist."
        if let batch {
            text = "Batch \(batch.page): \(entries.count) files; \(batch.discovered) discovered so far."
            if batch.discoveryComplete { text += " Discovery finished for this scope and policy." }
            else if !batch.more { text += " Discovery finished with omissions." }
            if batch.omissions > 0 { text += " \(batch.omissions) discovery omissions." }
            text += " This map contains only the displayed batch."
        } else if requestedTarget.file != nil {
            text = discoveryComplete ? "Single-file scope: \(entries.count) catalogued file."
                : "Single-file scope: discovery is incomplete; \(entries.count) known file."
        }
        if unavailable > 0 { text += " \(unavailable) paths cannot be opened by the available readers." }
        return text + " Source previews are separate; files can be opened now."
    }

    static let maximumFiles = 20_000
    static let maximumResponseBytes = 16 * 1024 * 1024

    /// A requested policy binds the metadata receipt to its discovery scope.
    /// Snapshot-enabled hosts append the rule-observation fingerprint; retain
    /// that identity while checking the selected policy independently.
    func matchesDiscoveryPolicy(_ requested: String) -> Bool {
        Self.matchesDiscoveryPolicy(policy, requested: requested)
    }

    private static func matchesDiscoveryPolicy(_ reported: String, requested: String) -> Bool {
        switch requested {
        case "all-regular-files/no-rule-files-v1": return reported == requested
        case "repository-rules-v1":
            if reported == requested { return true }
            let prefix = requested + ":"
            guard reported.hasPrefix(prefix) else { return false }
            let fingerprint = reported.utf8.dropFirst(prefix.utf8.count)
            return fingerprint.count == 64 && fingerprint.allSatisfy {
                (48...57).contains($0) || (97...102).contains($0)
            }
        default: return false
        }
    }

    static func decode(_ data: Data, requestedRoot: String? = nil,
        requestedPolicy: String? = nil) throws -> Self {
        try decodeReport(data, requestedRoot: requestedRoot, requestedPolicy: requestedPolicy, target: .project)
    }

    static func decodeDirectory(_ data: Data, requestedRoot: String, directory: AtlasDirectoryFocus,
        requestedPolicy: String? = nil) throws -> Self {
        guard !directory.isProject, !requestedRoot.isEmpty, requestedRoot.utf8.count <= 16_384,
              !requestedRoot.utf8.contains(0) else { throw DecodeError.invalidResponse }
        return try decodeReport(data, requestedRoot: requestedRoot, requestedPolicy: requestedPolicy, target: .directory(directory))
    }

    static func decodeFile(_ data: Data, requestedRoot: String, file: AtlasFileFocus,
        requestedPolicy: String? = nil) throws -> Self {
        guard !requestedRoot.isEmpty, requestedRoot.utf8.count <= 16_384,
              !requestedRoot.utf8.contains(0) else { throw DecodeError.invalidResponse }
        return try decodeReport(data, requestedRoot: requestedRoot, requestedPolicy: requestedPolicy, target: .file(file))
    }

    private static func decodeReport(_ data: Data, requestedRoot: String?, requestedPolicy: String?,
        target: AtlasCatalogTarget) throws -> Self {
        guard data.count <= maximumResponseBytes else { throw DecodeError.invalidResponse }
        do {
            let wire = try JSONDecoder().decode(Wire.self, from: data)
            switch target {
            case .directory(let directory) where directory.isProject:
                guard wire.schema == "fcb.project-catalog/1", wire.command == "catalog",
                      wire.file == nil else {
                    throw DecodeError.invalidResponse
                }
            case .directory(let directory):
                guard wire.schema == "fcb.project-directory-catalog/1", wire.command == "directory-catalog",
                      wire.file == nil, wire.path_basis == "project-root", let echoed = wire.directory,
                      echoed.encoding == "unix-bytes", !echoed.display.isEmpty, echoed.display.utf8.count <= 16_384,
                      try decodePath(echoed.hex) == directory.rawPath else { throw DecodeError.invalidResponse }
            case .file(let file):
                guard wire.schema == "fcb.project-file-catalog/1", wire.command == "file-catalog",
                      wire.directory == nil, wire.path_basis == "project-root", let echoed = wire.file,
                      echoed.encoding == "unix-bytes", !echoed.display.isEmpty, echoed.display.utf8.count <= 16_384,
                      try decodePath(echoed.hex) == file.rawPath, wire.files.count <= 1 else {
                    throw DecodeError.invalidResponse
                }
            }
            guard wire.status == "ok",
                  wire.identity_scope == "response-local", !wire.native_presented, !wire.source_payload_read,
                  wire.payload_bytes_read == "0", wire.read_calls == "0",
                  wire.world.w == 4096, wire.world.h == 4096,
                  try integer(wire.catalogued_files) == UInt64(wire.files.count),
                  !wire.policy.isEmpty, wire.policy.utf8.count <= 256,
                  requestedPolicy.map({ matchesDiscoveryPolicy(wire.policy, requested: $0) }) != false else {
                throw DecodeError.invalidResponse
            }
            var paths = Set<[UInt8]>(), ids = Set<UInt64>()
            var retainedBytes = 0
            var entries: [Entry] = []
            entries.reserveCapacity(wire.files.count)
            for file in wire.files {
                let id = try integer(file.file_id), bytes = try integer(file.observed_bytes)
                let raw = try decodePath(file.path.hex)
                guard id > 0, ids.insert(id).inserted, paths.insert(raw).inserted,
                      target.containsFile(raw),
                      file.path.encoding == "unix-bytes", file.path.display.utf8.count <= 65_536,
                      [file.x, file.y, file.w, file.h].allSatisfy({ $0.isFinite && $0 >= 0 }),
                      file.x + file.w <= 4096.000001, file.y + file.h <= 4096.000001 else {
                    throw DecodeError.invalidResponse
                }
                // Conservatively charge raw path, decoded path, display and
                // duplicate-detection keys before retaining native entries.
                let charge = 3 * raw.count + file.path.display.utf8.count + 256
                guard charge <= maximumResponseBytes - retainedBytes else { throw DecodeError.limit }
                retainedBytes += charge
                entries.append(Entry(id: id, rawPath: raw, displayPath: file.path.display,
                    sourcePath: String(bytes: raw, encoding: .utf8), observedBytes: bytes,
                    x: file.x, y: file.y, width: file.w, height: file.h))
            }
            return Self(entries: entries, discoveryComplete: wire.discovery_complete,
                policy: wire.policy, requestedRoot: requestedRoot, requestedTarget: target)
        } catch let error as DecodeError { throw error }
        catch { throw DecodeError.invalidResponse }
    }

    private static func integer(_ text: String) throws -> UInt64 {
        guard let n = UInt64(text), String(n) == text else { throw DecodeError.invalidResponse }
        return n
    }
    private static func decodePath(_ text: String) throws -> [UInt8] {
        let hex = Array(text.utf8)
        guard !hex.isEmpty, hex.count <= 32_768, hex.count.isMultiple(of: 2) else { throw DecodeError.invalidResponse }
        func nibble(_ b: UInt8) throws -> UInt8 {
            switch b { case 48...57: return b - 48; case 97...102: return b - 87; default: throw DecodeError.invalidResponse }
        }
        var raw: [UInt8] = []; raw.reserveCapacity(hex.count / 2)
        for i in stride(from: 0, to: hex.count, by: 2) { raw.append(try nibble(hex[i]) * 16 + nibble(hex[i + 1])) }
        guard !raw.contains(0), raw.first != 47,
              !raw.split(separator: 47, omittingEmptySubsequences: false).contains(where: {
                  $0.isEmpty || $0.elementsEqual([46]) || $0.elementsEqual([46, 46])
              }) else { throw DecodeError.invalidResponse }
        return raw
    }
    private struct Wire: Decodable {
        let schema, status, command, identity_scope, payload_bytes_read, read_calls, catalogued_files, policy: String
        let native_presented, source_payload_read, discovery_complete: Bool
        let directory, file: NativePath?
        let path_basis: String?
        let world: World
        let files: [File]
        enum CodingKeys: String, CodingKey {
            case schema, status, command, identity_scope, payload_bytes_read, read_calls, catalogued_files, policy
            case native_presented, source_payload_read, discovery_complete, world, files
            case directory, file, path_basis
        }
        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            schema = try c.decode(String.self, forKey: .schema); status = try c.decode(String.self, forKey: .status)
            command = try c.decode(String.self, forKey: .command); identity_scope = try c.decode(String.self, forKey: .identity_scope)
            payload_bytes_read = try c.decode(String.self, forKey: .payload_bytes_read); read_calls = try c.decode(String.self, forKey: .read_calls)
            catalogued_files = try c.decode(String.self, forKey: .catalogued_files); policy = try c.decode(String.self, forKey: .policy)
            native_presented = try c.decode(Bool.self, forKey: .native_presented); source_payload_read = try c.decode(Bool.self, forKey: .source_payload_read)
            discovery_complete = try c.decode(Bool.self, forKey: .discovery_complete); world = try c.decode(World.self, forKey: .world)
            directory = try c.decodeIfPresent(NativePath.self, forKey: .directory)
            file = try c.decodeIfPresent(NativePath.self, forKey: .file)
            path_basis = try c.decodeIfPresent(String.self, forKey: .path_basis)
            var rows = try c.nestedUnkeyedContainer(forKey: .files), files: [File] = []
            if let count = rows.count, count > maximumFiles { throw DecodeError.limit }
            while !rows.isAtEnd {
                guard files.count < maximumFiles else { throw DecodeError.limit }
                files.append(try rows.decode(File.self))
            }
            self.files = files
        }
    }
    private struct World: Decodable { let w, h: Double }
    private struct File: Decodable { let file_id, observed_bytes: String; let path: NativePath; let x, y, w, h: Double }
    private struct NativePath: Decodable { let encoding, hex, display: String }
}

/// One launch's explicit filename selection, not a persisted preference or an
/// exact source anchor. Resolving it does no I/O and uses raw Unix path identity.
/// The established project consumes it once, including failure. An explicitly
/// named file does not depend on discovery limits, ignores or a display filter;
/// the retained reader still admits the actual file under this exact root.
struct AtlasStartupFileRequest {
    enum Outcome: Equatable {
        case none, open(path: String, line: UInt64?, column: UInt64 = 1), observe(path: String, line: UInt64?, column: UInt64 = 1, offset: UInt64? = nil)
        case invalid, differentRoot, grantRequired
        var message: String? {
            switch self {
            case .none, .open, .observe: return nil
            case .invalid: return "The startup file request is invalid; no file was opened."
            case .differentRoot: return "The startup project changed; choose the file from this project's catalog."
            case .grantRequired: return "This build requires the native folder picker; command-line filenames do not grant access."
            }
        }
    }
    private enum Pending { case none, invalid, file(root: String, path: String, line: UInt64?, column: UInt64, offset: UInt64?, observedBytes: UInt64?) }
    private var pending: Pending

    init(arguments: [String]) { pending = Self.parse(arguments) }
    var isPending: Bool { if case .none = pending { return false }; return true }

    mutating func consume(root currentRoot: String?,
        permitsProjectArguments: Bool = true, captureLimit: UInt64 = .max) -> Outcome {
        let request = pending
        pending = .none
        switch request {
        case .none: return .none
        case .invalid: return .invalid
        case .file(let root, let path, let line, let column, let offset, let observedBytes):
            guard permitsProjectArguments else { return .grantRequired }
            guard currentRoot?.utf8.elementsEqual(root.utf8) == true else { return .differentRoot }
            if let offset { return .observe(path: path, line: nil, offset: offset) }
            if let observedBytes, observedBytes > captureLimit { return .observe(path: path, line: line, column: column) }
            return .open(path: path, line: line, column: column)
        }
    }

    private static func parse(_ arguments: [String]) -> Pending {
        // Never read UserDefaults: a saved filename cannot authorize startup.
        guard arguments.dropFirst().contains(where: { $0 == "-fcb.file-hex" || $0 == "-fcb.relative-file-hex" || $0 == "-fcb.line" || $0 == "-fcb.column" || $0 == "-fcb.offset" || $0 == "-fcb.file-bytes" }) else { return .none }
        guard arguments.count <= 64 else { return .invalid }
        var total = 0
        for argument in arguments.dropFirst() {
            let count = argument.utf8.count
            guard count <= 32_768, count <= 65_536 - total else { return .invalid }
            total += count
        }
        var root: String?, hex: String?, line: UInt64?, column: UInt64?, offset: UInt64?, observedBytes: UInt64?
        var relative = false
        var i = 1
        while i < arguments.count {
            let key = arguments[i]; i += 1
            if key != "-fcb.root" && key != "-fcb.file-hex" && key != "-fcb.relative-file-hex" && key != "-fcb.line" && key != "-fcb.column" && key != "-fcb.offset" && key != "-fcb.file-bytes" { continue }
            guard i < arguments.count else { return .invalid }
            let value = arguments[i]; i += 1
            if key == "-fcb.root" {
                guard root == nil else { return .invalid }; root = value
            } else if key == "-fcb.file-hex" || key == "-fcb.relative-file-hex" {
                guard hex == nil else { return .invalid }
                hex = value
                relative = key == "-fcb.relative-file-hex"
            } else if key == "-fcb.offset" {
                guard offset == nil, let number = UInt64(value), String(number) == value else { return .invalid }
                offset = number
            } else if key == "-fcb.file-bytes" {
                guard observedBytes == nil, let number = UInt64(value), String(number) == value else { return .invalid }
                observedBytes = number
            } else {
                guard let number = UInt64(value), number > 0, String(number) == value else { return .invalid }
                if key == "-fcb.line" {
                    guard line == nil else { return .invalid }
                    line = number
                } else {
                    guard column == nil else { return .invalid }
                    column = number
                }
            }
        }
        guard offset == nil || line == nil, column == nil || line != nil, let root, root.hasPrefix("/"), root.utf8.count <= 16_384, !root.utf8.contains(0),
              let hex, !hex.isEmpty, hex.utf8.count.isMultiple(of: 2) else { return .invalid }
        func nibble(_ byte: UInt8) -> UInt8? {
            switch byte { case 48...57: return byte - 48; case 97...102: return byte - 87; default: return nil }
        }
        var raw: [UInt8] = []; raw.reserveCapacity(hex.utf8.count / 2)
        var digits = hex.utf8.makeIterator()
        while let high = digits.next() {
            guard let low = digits.next(), let h = nibble(high), let l = nibble(low) else { return .invalid }
            raw.append(h * 16 + l)
        }
        // Older launchers supply one component. An explicit project can carry
        // a nested member, with the same raw-path rules as the catalog.
        guard AtlasDirectoryFocus.isRelativePath(raw), relative || !raw.contains(47),
              let path = String(bytes: raw, encoding: .utf8) else { return .invalid }
        if relative {
            guard root.utf8.count + (root.hasSuffix("/") ? 0 : 1) + raw.count <= 16_384,
                  raw.split(separator: 47).count <= 256 else { return .invalid }
        }
        return .file(root: root, path: path, line: line, column: column ?? 1, offset: offset, observedBytes: observedBytes)
    }
}

/// Application-only, main-actor serialization of the process's single startup
/// action. Pure request state above is independently testable without a window.
@MainActor enum AtlasFileStartup {
    private static var pending = AtlasStartupFileRequest(arguments: ProcessInfo.processInfo.arguments)
    static var isPending: Bool { pending.isPending }
    static func consume(root: String, captureLimit: UInt64) -> AtlasStartupFileRequest.Outcome {
#if FCB_APP_STORE
        return pending.consume(root: root, permitsProjectArguments: false, captureLimit: captureLimit)
#else
        return pending.consume(root: root, captureLimit: captureLimit)
#endif
    }
}

/// A bounded conventional navigator over an already admitted atlas catalog.
/// It shares the immutable metadata array; installation never scans or sorts
/// the project. Each presentation reads at most one 32-row window, and actions
/// resolve one ordinal under the exact acknowledged layout/content receipt.
/// Focus belongs to this navigator and does not open or replace a source reader.
struct AtlasCatalogNavigation {
    struct Frame: Equatable, Sendable {
        let layout: UUID
        let content: UUID
    }
    struct Identity: Hashable, Sendable {
        let layout: UUID
        let ordinal: Int
        let file: UInt64
        let rawPath: [UInt8]
    }
    struct Row: Identifiable, Sendable {
        let id: Identity
        let label: String
        let canReveal: Bool
        let canRead: Bool
        let limitation: String?
    }
    enum Action { case reveal, read }
    static let pageSize = 32

    private var entries: [AtlasProjectCatalog.Entry] = []
    private var presented: Frame?
    private var active = false
    private(set) var frame: Frame?
    private(set) var pageOffset = 0
    private(set) var focusedOrdinal: Int?

    var count: Int { entries.count }
    var hasPreviousPage: Bool { pageOffset > 0 }
    var hasNextPage: Bool { pageOffset + Self.pageSize < entries.count }
    var rows: [Row] {
        (pageOffset..<min(entries.count, pageOffset + Self.pageSize)).compactMap { row(at: $0) }
    }
    var focusedRow: Row? { focusedOrdinal.flatMap { row(at: $0) } }

    @discardableResult mutating func install(_ entries: [AtlasProjectCatalog.Entry], frame: Frame) -> Bool {
        self.entries = []
        self.frame = nil; presented = nil; pageOffset = 0; focusedOrdinal = nil
        guard entries.count <= AtlasProjectCatalog.maximumFiles else { return false }
        self.entries = entries; self.frame = frame
        return true
    }

    /// Source residency changes retire action receipts without changing file
    /// identity, the current page, or keyboard focus within the same layout.
    @discardableResult mutating func request(_ frame: Frame) -> Bool {
        guard self.frame?.layout == frame.layout else { return false }
        if self.frame != frame { self.frame = frame; presented = nil }
        return true
    }

    mutating func setActive(_ active: Bool) {
        self.active = active
        if !active { presented = nil }
    }
    @discardableResult mutating func acknowledge(_ frame: Frame) -> Bool {
        guard active, self.frame == frame else { return false }
        presented = frame
        return true
    }
    func accepts(_ expected: Frame) -> Bool {
        active && frame == expected && presented == expected
    }

    @discardableResult mutating func focus(_ identity: Identity, expected: Frame) -> Bool {
        guard accepts(expected), matches(identity) else { return false }
        focusedOrdinal = identity.ordinal
        pageOffset = identity.ordinal / Self.pageSize * Self.pageSize
        return true
    }
    @discardableResult mutating func focusParcel(at ordinal: Int, expected: Frame) -> Bool {
        guard accepts(expected), let row = row(at: ordinal), row.canReveal else { return false }
        return focus(row.id, expected: expected)
    }
    @discardableResult mutating func moveFocus(_ direction: Int, expected: Frame) -> Bool {
        guard accepts(expected), direction == -1 || direction == 1, !entries.isEmpty else { return false }
        let ordinal: Int
        if let focusedOrdinal {
            ordinal = (focusedOrdinal + (direction < 0 ? entries.count - 1 : 1)) % entries.count
        } else {
            ordinal = direction < 0 ? entries.count - 1 : 0
        }
        guard let row = row(at: ordinal) else { return false }
        return focus(row.id, expected: expected)
    }
    @discardableResult mutating func movePage(_ direction: Int, expected: Frame) -> Bool {
        guard accepts(expected), direction == -1 || direction == 1 else { return false }
        if direction < 0 {
            guard hasPreviousPage else { return false }
            pageOffset -= Self.pageSize
        } else {
            guard hasNextPage else { return false }
            pageOffset += Self.pageSize
        }
        focusedOrdinal = pageOffset
        return true
    }

    /// Labels and Swift's canonical String equality never grant file access.
    /// A stale row, reused response ID, changed raw spelling, or pending frame
    /// cannot borrow a replacement catalog's geometry or source-opening action.
    func entry(for identity: Identity, expected: Frame, action: Action) -> AtlasProjectCatalog.Entry? {
        guard accepts(expected), matches(identity), let row = row(at: identity.ordinal) else { return nil }
        switch action {
        case .reveal: guard row.canReveal else { return nil }
        case .read: guard row.canRead else { return nil }
        }
        return entries[identity.ordinal]
    }

    private func matches(_ identity: Identity) -> Bool {
        guard identity.layout == frame?.layout, entries.indices.contains(identity.ordinal) else { return false }
        let entry = entries[identity.ordinal]
        return entry.id == identity.file && entry.rawPath == identity.rawPath
    }

    private func row(at ordinal: Int) -> Row? {
        guard let frame, entries.indices.contains(ordinal) else { return nil }
        let entry = entries[ordinal], raw = entry.rawPath
        let pathValid = !raw.isEmpty && raw.count <= 16_384 && AtlasDirectoryFocus.isRelativePath(raw)
        let geometryValid = entry.id > 0 && entry.width > 0 && entry.height > 0
            && [entry.x, entry.y, entry.width, entry.height, entry.x + entry.width, entry.y + entry.height]
                .allSatisfy { $0.isFinite && abs($0) <= 1e12 }
        let canReveal = pathValid && geometryValid
        let canRead = canReveal && entry.readerRoute(captureLimit: .max) != nil
        let limitation: String?
        if !pathValid { limitation = "Invalid native path; this atlas row cannot be activated." }
        else if !geometryValid { limitation = "Atlas geometry is unavailable; this row cannot be activated." }
        else if !canRead { limitation = "This row’s source spelling differs from its original filename." }
        else { limitation = nil }
        return Row(id: Identity(layout: frame.layout, ordinal: ordinal, file: entry.id, rawPath: raw),
            label: pathValid ? AtlasDirectoryFocus.display(rawPath: raw) : "Invalid file path",
            canReveal: canReveal, canRead: canRead, limitation: limitation)
    }
}

/// Directory outlines are sized in screen points. The largest eligible
/// outline in each subtree lets an overview skip whole neighborhoods even
/// when every parcel intersects the viewport.
struct AtlasDirectoryVisibility: Sendable {
    struct Summary: Sendable {
        let name: String
        let depth: Int
        var fileCount: Int
        // A file must satisfy both dimensions to carry its own caption.
        var largestFileFit: CGFloat
    }

    struct Member: Sendable {
        let path: String
        let rect: CGRect
        let order: Int
        let summary: Summary?
        var captionKey: String { "\0folder:" + path }
        var extent: CGFloat { min(rect.width, rect.height) }
    }
    private struct Node: Sendable {
        let bounds: CGRect
        let largestExtent: CGFloat
        let children: [Node]
        let members: [Member]

        init(_ members: [Member]) {
            let bounds = members.reduce(CGRect.null) { $0.union($1.rect) }
            self.bounds = bounds
            largestExtent = members.reduce(0) { max($0, $1.extent) }
            if members.count <= 8 {
                self.members = members; children = []
            } else {
                let horizontal = bounds.width >= bounds.height
                let sorted = members.sorted {
                    let x = horizontal ? $0.rect.midX : $0.rect.midY
                    let y = horizontal ? $1.rect.midX : $1.rect.midY
                    return x == y ? $0.order < $1.order : x < y
                }
                let split = sorted.count / 2
                children = [Node(Array(sorted[..<split])), Node(Array(sorted[split...]))]
                self.members = []
            }
        }

        func collect(in viewport: CGRect, scale: CGFloat, into result: inout [Member]) {
            guard bounds.intersects(viewport), largestExtent * scale >= 12 else { return }
            for member in members where member.extent * scale >= 12 && member.rect.intersects(viewport) {
                result.append(member)
            }
            for child in children { child.collect(in: viewport, scale: scale, into: &result) }
        }
    }
    private let root: Node?

    init(_ rects: [String: CGRect], summaries: [String: Summary] = [:]) {
        // Stable ties also keep colocated ancestor labels reproducible.
        let members = rects.sorted { $0.key < $1.key }.enumerated().map { order, entry in
            Member(path: entry.key, rect: entry.value, order: order, summary: summaries[entry.key])
        }
        root = members.isEmpty ? nil : Node(members)
    }

    struct Caption {
        let key: String
        let frame: CGRect
    }

    /// File captions have first claim on screen space. At overview scale,
    /// label mapped neighborhoods whose individual filenames no longer fit.
    static func overviewCaptions(visible: [Member], viewport: CGRect, scale: CGFloat,
                                 fileFrames: some Collection<CGRect>, limit: Int) -> [Caption] {
        guard limit > 0, scale.isFinite, scale > 0, !visible.isEmpty else { return [] }
        var accepted: [Caption] = []
        var occupied = Set<AtlasParcelDisplayGeometry.Cell>()
        func cells(_ frame: CGRect) -> [AtlasParcelDisplayGeometry.Cell] {
            // Clipped caption frames are at most 320 x 22 screen points.
            var result: [AtlasParcelDisplayGeometry.Cell] = []
            for y in Int(floor(frame.minY / 24))...Int(floor(frame.maxY / 24)) {
                for x in Int(floor(frame.minX / 64))...Int(floor(frame.maxX / 64)) {
                    result.append(.init(x: x, y: y))
                }
            }
            return result
        }
        for depth in 1...4 {
            for member in visible {
                guard let summary = member.summary, summary.depth == depth,
                      summary.fileCount >= 2, summary.largestFileFit * scale < 1 else { continue }
                let clip = member.rect.intersection(viewport)
                guard !clip.isNull, clip.width * scale >= 112, clip.height * scale >= 28 else { continue }
                let frame = CGRect(x: (clip.minX - viewport.minX) * scale + 1,
                                   y: (clip.minY - viewport.minY) * scale + 1,
                                   width: min(320, clip.width * scale - 2), height: 22)
                // A reading-scale frame with no eligible folder does no grid work.
                if occupied.isEmpty {
                    for file in fileFrames { occupied.formUnion(cells(file)) }
                }
                let footprint = cells(frame)
                guard occupied.isDisjoint(with: footprint) else { continue }
                occupied.formUnion(footprint)
                accepted.append(Caption(key: member.captionKey, frame: frame))
                if accepted.count == min(32, limit) { return accepted }
            }
        }
        return accepted
    }
    func visible(in viewport: CGRect, scale: CGFloat) -> [Member] {
        guard scale.isFinite, scale > 0, !viewport.isEmpty else { return [] }
        var result: [Member] = []
        root?.collect(in: viewport, scale: scale, into: &result)
        return result
    }
}

/// A hierarchy over immutable metadata. Exact viewport culling happens before
/// leaf candidates consume the bounded query allowance, so a late small parcel
/// in a dense region remains reachable when the camera zooms into that region.
struct AtlasViewportIndex: Sendable {
    private struct Leaf: Sendable {
        let id: UInt64
        let ordinal: Int  // Paint order is independent of response-local file IDs.
        let rect: CGRect
    }
    private struct Node: Sendable {
        let bounds: CGRect
        // Union bounds include gutters. These retained leaf maxima decide
        // whether any individual parcel can admit a readable source preview.
        let largestWidth, largestHeight: CGFloat
        let first, last: Int
        let children: [Int]
        let leaves: [Leaf]
    }
    private let nodes: [Node]
    private let previewRoot, readerOnlyRoot: Int?

    init(entries: [AtlasProjectCatalog.Entry], readerOnly: Set<UInt64> = []) {
        var result: [Node] = []
        result.reserveCapacity(entries.count * 2)
        func build(_ members: [Leaf]) -> Int {
            // Roots are nonempty; internal nodes split at least nine leaves.
            let first = members[0]
            var bounds = first.rect, lowest = first.ordinal, highest = first.ordinal
            var largestWidth = first.rect.width, largestHeight = first.rect.height
            for leaf in members.dropFirst() {
                bounds = bounds.union(leaf.rect)
                largestWidth = max(largestWidth, leaf.rect.width)
                largestHeight = max(largestHeight, leaf.rect.height)
                lowest = min(lowest, leaf.ordinal); highest = max(highest, leaf.ordinal)
            }
            let children: [Int], leaves: [Leaf]
            if members.count <= 8 {
                children = []; leaves = members
            } else {
                let horizontal = bounds.width >= bounds.height
                let ordered = members.sorted {
                    let left = horizontal ? $0.rect.midX : $0.rect.midY
                    let right = horizontal ? $1.rect.midX : $1.rect.midY
                    return left == right ? $0.id < $1.id : left < right
                }
                let middle = ordered.count / 2
                children = [build(Array(ordered[..<middle])), build(Array(ordered[middle...]))]
                leaves = []
            }
            result.append(Node(bounds: bounds, largestWidth: largestWidth, largestHeight: largestHeight,
                first: lowest, last: highest, children: children, leaves: leaves))
            return result.count - 1
        }
        var preview: [Leaf] = [], metadataOnly: [Leaf] = []
        for (ordinal, entry) in entries.enumerated() {
            let leaf = Leaf(id: entry.id, ordinal: ordinal, rect: Self.rect(entry))
            if readerOnly.contains(entry.id) { metadataOnly.append(leaf) }
            else { preview.append(leaf) }
        }
        previewRoot = preview.isEmpty ? nil : build(preview)
        readerOnlyRoot = metadataOnly.isEmpty ? nil : build(metadataOnly)
        nodes = result
    }
    static func rect(_ entry: AtlasProjectCatalog.Entry) -> CGRect {
        CGRect(x: entry.x, y: entry.y, width: entry.width, height: entry.height)
    }
    /// Both queries use metadata even before source previews load. Taps select
    /// the last painted parcel containing the point. A bookmark in a gutter
    /// chooses the nearest closed rectangle, with the first ordinal breaking ties.
    enum Direction { case left, right, up, down }
    enum PointQuery { case hit, nearest, neighbor(Direction) }
    func file(at point: CGPoint, query: PointQuery) -> UInt64? {
        leaf(at: point, query: query)?.id
    }

    /// A pointer can select only a painted parcel. Keyboard seeding may
    /// instead start from the nearest parcel, including across a gutter.
    func hitOrdinal(at point: CGPoint) -> Int? {
        leaf(at: point, query: .hit)?.ordinal
    }

    func ordinal(at point: CGPoint, direction: Direction?) -> Int? {
        leaf(at: point, query: direction.map(PointQuery.neighbor) ?? .nearest)?.ordinal
    }

    private func leaf(at point: CGPoint, query: PointQuery) -> Leaf? {
        guard point.x.isFinite, point.y.isFinite else { return nil }
        typealias Score = (CGFloat, Int)
        var best: Score = (.infinity, .max)
        var file: Leaf?
        let topmost: Bool
        if case .hit = query { topmost = true } else { topmost = false }
        func distance(to rect: CGRect, leaf: Bool) -> CGFloat {
            switch query {
            case .hit: return rect.contains(point) ? 0 : .infinity
            case .nearest: break
            case let .neighbor(direction):
                // Only centers strictly ahead are reachable. Weight sideways
                // displacement to prefer the natural row/column on a keypress.
                // A node's rectangle contains all of its parcel centers, so its
                // nearest admissible distance is a safe pruning bound.
                let x1 = (leaf ? rect.midX : rect.minX) - point.x
                let x2 = (leaf ? rect.midX : rect.maxX) - point.x
                let y1 = (leaf ? rect.midY : rect.minY) - point.y
                let y2 = (leaf ? rect.midY : rect.maxY) - point.y
                let dx = max(0, max(x1, -x2)), dy = max(0, max(y1, -y2))
                switch direction {
                case .left: return x1 < 0 ? hypot(dx, 2 * dy) : .infinity
                case .right: return x2 > 0 ? hypot(dx, 2 * dy) : .infinity
                case .up: return y1 < 0 ? hypot(2 * dx, dy) : .infinity
                case .down: return y2 > 0 ? hypot(2 * dx, dy) : .infinity
                }
            }
            let dx = max(0, max(rect.minX - point.x, point.x - rect.maxX))
            let dy = max(0, max(rect.minY - point.y, point.y - rect.maxY))
            return hypot(dx, dy)
        }
        func lowerBound(_ node: Node) -> Score {
            (distance(to: node.bounds, leaf: false), topmost ? -node.last : node.first)
        }
        func visit(_ index: Int) {
            let node = nodes[index], bound = lowerBound(node)
            guard bound.0.isFinite, bound < best else { return }
            if node.children.isEmpty {
                for leaf in node.leaves {
                    let score = (distance(to: leaf.rect, leaf: true), topmost ? -leaf.ordinal : leaf.ordinal)
                    if score.0.isFinite, score < best { best = score; file = leaf }
                }
            } else {
                let a = node.children[0], b = node.children[1]
                if lowerBound(nodes[a]) < lowerBound(nodes[b]) { visit(a); visit(b) }
                else { visit(b); visit(a) }
            }
        }
        if let previewRoot { visit(previewRoot) }
        if let readerOnlyRoot { visit(readerOnlyRoot) }
        return file
    }
    struct CandidateMetrics {
        var visitedNodes = 0
        var examinedLeaves = 0
    }

    func candidates(in viewport: CGRect, scale: Double, eligible: (UInt64) -> Bool) -> [UInt64] {
        var metrics = CandidateMetrics()
        return candidates(in: viewport, scale: scale, metrics: &metrics, eligible: eligible)
    }

    /// Work counts describe this query only, including branches rejected at
    /// their root; they do not require source payloads or a renderer.
    func candidates(in viewport: CGRect, scale: Double, metrics: inout CandidateMetrics,
        eligible: (UInt64) -> Bool) -> [UInt64] {
        metrics = CandidateMetrics()
        guard let previewRoot else { return [] }
        var stack = [previewRoot], result: [UInt64] = []
        while let index = stack.popLast(), metrics.visitedNodes < 16_384, result.count < 4096 {
            metrics.visitedNodes += 1
            let node = nodes[index], bounds = node.bounds
            guard bounds.intersects(viewport), bounds.width * scale >= 48, bounds.height * scale >= 32,
                  bounds.width * scale * bounds.height * scale >= 4096 else { continue }
            // Keep the leaf predicate's multiplication order at threshold
            // boundaries. Independent maxima can overestimate a parcel, but
            // never reject an admissible one, even when they come from
            // different leaves. Do not reassociate as area * scale * scale.
            guard node.largestWidth * scale >= 48, node.largestHeight * scale >= 32,
                  node.largestWidth * scale * node.largestHeight * scale >= 4096 else { continue }
            if node.children.isEmpty {
                for leaf in node.leaves {
                    guard result.count < 4096 else { break }
                    metrics.examinedLeaves += 1
                    let rect = leaf.rect
                    guard rect.intersects(viewport), rect.width * scale >= 48, rect.height * scale >= 32,
                          rect.width * scale * rect.height * scale >= 4096 else { continue }
                    if eligible(leaf.id) { result.append(leaf.id) }
                }
            }
            else {
                // Nearby branches reach admission first in a broad view; at
                // close zoom unrelated branches are rejected geometrically.
                let ordered = node.children.sorted {
                    let a = nodes[$0].bounds, b = nodes[$1].bounds
                    let left = pow(a.midX - viewport.midX, 2) + pow(a.midY - viewport.midY, 2)
                    let right = pow(b.midX - viewport.midX, 2) + pow(b.midY - viewport.midY, 2)
                    return left > right
                }
                stack.append(contentsOf: ordered)
            }
        }
        return result
    }
}

/// Renderer input for one accepted atlas layout. All parcel, caption and directory
/// indexes are built together by the project layout worker. The final path is
/// immutable and no layer or window crosses the worker boundary.
struct AtlasParcelDisplayGeometry: Sendable {
    struct Cell: Hashable, Sendable { let x: Int; let y: Int }
    private struct Directory {
        var bounds: CGRect
        var gutter: Double
        var summary: AtlasDirectoryVisibility.Summary
    }
    let revision: UUID
    let metadataParcels: [String: CGRect]
    let metadataLabels: [String: String]
    let metadataPathKeys: [[UInt8]: String]
    let metadataSpatial: [Cell: [String]]
    let largeMetadata: [String]
    let metadataCaptionOrder: [String]
    let metadataDirectoryRects: [String: CGRect]
    let directoryVisibility: AtlasDirectoryVisibility
    let metadataDirectoryGutters: [String: Double]
    let frame: CGRect
#if canImport(CoreGraphics)
    // CoreGraphics SDKs differ in their Sendable annotations. Only a frozen
    // copy of our private construction path crosses the worker boundary.
    struct Background: @unchecked Sendable { let path: CGPath }
    let background: Background
#endif

    init?(entries: [AtlasProjectCatalog.Entry], revision: UUID, canceled: () -> Bool = { false }) {
        var metadataParcels: [String: CGRect] = [:]
        var metadataLabels: [String: String] = [:]
        var metadataPathKeys: [[UInt8]: String] = [:]
        var metadataSpatial: [Cell: [String]] = [:]
        var largeMetadata: [String] = []
        var metadataCaptionOrder: [String] = []
        var directories: [[UInt8]: Directory] = [:]
#if canImport(CoreGraphics)
        let path = CGMutablePath()
#endif
        var bounds = CGRect.null
        guard entries.count <= AtlasProjectCatalog.maximumFiles, !canceled() else { return nil }
        for (index, entry) in entries.enumerated() {
            if index.isMultiple(of: 128), canceled() { return nil }
            let rect = CGRect(x: entry.x, y: entry.y, width: entry.width, height: entry.height)
            guard rect.width > 0, rect.height > 0,
                  [rect.minX, rect.minY, rect.maxX, rect.maxY].allSatisfy({ $0.isFinite && abs($0) < 1e12 }) else { continue }
            // Swift String equality folds canonically equivalent spellings.
            // Every parcel instead uses its distinct response-local ID;
            // selection lookup below compares the actual native bytes.
            let key = "\0raw:\(entry.id)"
            guard metadataParcels[key] == nil else { continue }
            metadataParcels[key] = rect; metadataLabels[key] = entry.displayPath
            metadataPathKeys[entry.rawPath] = key
            let gutter = min(5.0, min(rect.width, rect.height) * 0.02)
#if canImport(CoreGraphics)
            path.addRect(rect.insetBy(dx: gutter * 0.25, dy: gutter * 0.25))
#endif
            bounds = bounds.union(rect)
            if ceil(rect.width / 1024 + 1) * ceil(rect.height / 1024 + 1) > 64 {
                largeMetadata.append(key)
            } else {
                for y in Int(floor(rect.minY / 1024))...Int(floor(rect.maxY / 1024)) {
                    for x in Int(floor(rect.minX / 1024))...Int(floor(rect.maxX / 1024)) {
                        metadataSpatial[Cell(x: x, y: y), default: []].append(key)
                    }
                }
            }
            // Metadata annotations are bounded independently of source.
            // File geometry remains complete even when deep directory
            // labels fall outside this small retained annotation set.
            let fileFit = min(rect.width / 48, rect.height / 24)
            let separators = entry.rawPath.indices.lazy.filter { entry.rawPath[$0] == 47 }
            for (offset, slash) in separators.prefix(4).enumerated() {
                let raw = Array(entry.rawPath[..<slash])
                if var directory = directories[raw] {
                    directory.bounds = directory.bounds.union(rect)
                    directory.gutter = min(directory.gutter, gutter)
                    directory.summary.fileCount += 1
                    directory.summary.largestFileFit = max(directory.summary.largestFileFit, fileFit)
                    directories[raw] = directory
                } else if directories.count < 4096 {
                    let basename = raw.split(separator: 47).last.map(Array.init) ?? raw
                    directories[raw] = Directory(bounds: rect, gutter: gutter,
                        summary: .init(name: AtlasDirectoryFocus.display(rawPath: basename),
                            depth: offset + 1, fileCount: 1, largestFileFit: fileFit))
                }
            }
        }
        func captionPriority(_ key: String) -> Double {
            guard let rect = metadataParcels[key] else { return 0 }
            return min(rect.width / 48, rect.height / 24)
        }
        func earlier(_ lhs: String, _ rhs: String) -> Bool {
            let a = captionPriority(lhs), b = captionPriority(rhs)
            return a == b ? lhs < rhs : a > b
        }
        metadataCaptionOrder = metadataParcels.keys.sorted(by: earlier)
        largeMetadata.sort(by: earlier)
        for (index, cell) in Array(metadataSpatial.keys).enumerated() {
            if index.isMultiple(of: 128), canceled() { return nil }
            metadataSpatial[cell]?.sort(by: earlier)
        }
        guard !canceled() else { return nil }
        self.revision = revision
        self.frame = bounds.isNull ? .zero : CGRect(x: 0, y: 0,
            width: max(0, bounds.maxX), height: max(0, bounds.maxY))
#if canImport(CoreGraphics)
        guard let background = path.copy() else { return nil }
        self.background = Background(path: background)
#endif
        self.metadataParcels = metadataParcels
        var metadataDirectoryRects: [String: CGRect] = [:]
        var metadataDirectoryGutters: [String: Double] = [:]
        var summaries: [String: AtlasDirectoryVisibility.Summary] = [:]
        for (raw, directory) in directories {
            // Display strings cannot identify canonically equivalent native
            // paths. Preserve slash depth for the existing outline renderer.
            let key = raw.allSatisfy({ (32...126).contains($0) }) ? String(decoding: raw, as: UTF8.self)
                : "\0directory:" + raw.split(separator: 47).map {
                    Data($0).base64EncodedString().replacingOccurrences(of: "/", with: "_")
                }.joined(separator: "/")
            let summary = directory.summary
            metadataDirectoryRects[key] = directory.bounds
            metadataDirectoryGutters[key] = directory.gutter
            summaries[key] = summary
            if summary.fileCount >= 2 {
                metadataLabels["\0folder:" + key] = "\(summary.name) · \(summary.fileCount) mapped files"
            }
        }
        self.metadataLabels = metadataLabels
        self.metadataPathKeys = metadataPathKeys
        self.metadataSpatial = metadataSpatial
        self.largeMetadata = largeMetadata
        self.metadataCaptionOrder = metadataCaptionOrder
        self.directoryVisibility = AtlasDirectoryVisibility(metadataDirectoryRects, summaries: summaries)
        guard !canceled() else { return nil }
        self.metadataDirectoryRects = metadataDirectoryRects
        self.metadataDirectoryGutters = metadataDirectoryGutters
    }
}
