import Foundation
import Observation
import Dispatch

enum AtlasProjectBrowserError: Error, Sendable {
    case unavailable, invalidResponse, stale, canceled
    case engine(String)
    var captureMessage: String {
        if case .engine("CLI_INPUT_LIMIT") = self {
            return "The complete reader admits up to 32 MiB per file. Choose Read ranges beside this file to read bounded observations of its current contents."
        }
        return message
    }
    var message: String {
        switch self {
        case .unavailable: return "Project browsing is unavailable. Refresh the project to try again."
        case .invalidResponse: return "The project page could not be verified. Reload the latest page before opening files."
        case .stale: return "This file page is no longer retained. Choose a file from a current page."
        case .canceled: return "Project work stopped. An entered discovery batch may still be finishing."
        case .engine(let code):
            switch code {
            case "CATALOG_SESSION_LINK_TARGET_NOT_RETAINED":
                return "The linked file is outside the retained project pages. Continue discovery to locate it; this does not mean the file is missing."
            case "CATALOG_SESSION_STALE_READER_RECEIPT", "CATALOG_SESSION_READER_RECEIPT_MISMATCH":
                return "This capture can no longer open new project links. Reopen its file from Project Files; the retained capture stays readable."
            case "CATALOG_SESSION_ORIGIN_CAPTURE_CHANGED":
                return "The source file in this project differs from the retained capture. Open or refresh its current version to follow project links; this capture remains readable."
            case "CATALOG_SESSION_STALE_PAGE":
                return "The source project page is no longer retained. Reopen the file from a current page to follow its links."
            case "CATALOG_SESSION_UNSUPPORTED_DOCUMENT_LINK":
                return "This link cannot be opened as a local project file."
            default: return "Project operation unavailable (\(code))."
            }
        }
    }
}

private struct AtlasCatalogNumber: Decodable {
    let value: UInt64
    init(from decoder: Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        guard let value = AtlasReaderWire.integer(text) else { throw AtlasProjectBrowserError.invalidResponse }
        self.value = value
    }
}

/// Direct link captures have receipt identities outside the discovery range.
/// Page zero names that bounded receipt; it is never a catalog metadata page.
private enum AtlasProjectLinkIdentity {
    static let firstDirectFile: UInt64 = 1 << 63
}

struct AtlasProjectBrowserFile: Decodable, Sendable, Identifiable {
    let id: UInt64
    let rawPath: [UInt8]
    let display: String
    let observedBytes: UInt64
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(AtlasCatalogNumber.self, forKey: .file_id).value
        observedBytes = try c.decode(AtlasCatalogNumber.self, forKey: .observed_bytes).value
        let path = try c.decode(AtlasCatalogPath.self, forKey: .path)
        rawPath = path.raw; display = path.display
        guard id > 0 else { throw AtlasProjectBrowserError.invalidResponse }
    }
    func matches(_ other: Self) -> Bool {
        id == other.id && rawPath == other.rawPath && observedBytes == other.observedBytes
    }
    private enum CodingKeys: CodingKey { case file_id, path, observed_bytes }
}

/// A discovered immediate child of the accepted browse scope. Directory IDs
/// have their own namespace; they can never be used to open a source reader.
struct AtlasProjectBrowserDirectory: Decodable, Sendable, Identifiable {
    let id: UInt64
    let rawPath: [UInt8]
    let display: String
    let withinBrowseLimits: Bool
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(AtlasCatalogNumber.self, forKey: .directory_id).value
        let path = try c.decode(AtlasCatalogPath.self, forKey: .path)
        rawPath = path.raw; display = path.display
        withinBrowseLimits = try c.decode(Bool.self, forKey: .within_browse_limits)
        guard id > 0,
              withinBrowseLimits == (rawPath.split(separator: 47).count <= AtlasProjectBrowserScope.maximumDirectoryComponents) else {
            throw AtlasProjectBrowserError.invalidResponse
        }
    }
    func matches(_ other: Self) -> Bool {
        id == other.id && rawPath == other.rawPath && withinBrowseLimits == other.withinBrowseLimits
    }
    private enum CodingKeys: CodingKey { case directory_id, path, within_browse_limits }
}

private struct AtlasCatalogPath: Decodable {
    let raw: [UInt8]
    let display: String
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let hex = try c.decode(String.self, forKey: .hex)
        guard try c.decode(String.self, forKey: .encoding) == "unix-bytes", hex.utf8.count <= 4096 else {
            throw AtlasProjectBrowserError.invalidResponse
        }
        raw = try AtlasReaderWire.pathBytes(hex)
        display = try c.decode(String.self, forKey: .display)
        guard !raw.isEmpty, raw.count <= 2048, raw.first != 47, !raw.contains(0),
              !raw.split(separator: 47, omittingEmptySubsequences: false).contains(where: {
                  $0.isEmpty || $0.elementsEqual([46]) || $0.elementsEqual([46, 46])
              }), !display.isEmpty, display.utf8.count <= 16_384 else {
            throw AtlasProjectBrowserError.invalidResponse
        }
    }
    private enum CodingKeys: CodingKey { case encoding, hex, display }
}

/// Discovery scope is separate from the project grant. Paths in every page
/// remain relative to that original root; linked readers can leave this folder.
struct AtlasProjectBrowserScope: Decodable, Equatable, Sendable {
    let directory: AtlasDirectoryFocus
    let echoed: Bool
    static let maximumDirectoryComponents = 31

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let keys: [CodingKeys] = [.discovery_scope, .discovery_directory, .path_basis]
        if keys.allSatisfy({ !c.contains($0) }) {
            // Old workspace transports had no scope fields. They cannot
            // satisfy a scoped request or lose an already witnessed echo.
            directory = .project; echoed = false; return
        }
        guard keys.allSatisfy({ c.contains($0) }),
              try c.decode(String.self, forKey: .path_basis) == "project-root" else {
            throw AtlasProjectBrowserError.invalidResponse
        }
        let scope = try c.decode(String.self, forKey: .discovery_scope)
        if scope == "workspace" {
            guard try c.decodeNil(forKey: .discovery_directory) else { throw AtlasProjectBrowserError.invalidResponse }
            directory = .project
        } else if scope == "directory" {
            let path = try c.decode(AtlasCatalogPath.self, forKey: .discovery_directory)
            guard path.raw.split(separator: 47).count <= Self.maximumDirectoryComponents else {
                throw AtlasProjectBrowserError.invalidResponse
            }
            directory = try AtlasDirectoryFocus(rawPath: path.raw)
        } else { throw AtlasProjectBrowserError.invalidResponse }
        echoed = true
    }
    private enum CodingKeys: CodingKey { case discovery_scope, discovery_directory, path_basis }
}

struct AtlasProjectBrowserInfo: Sendable {
    let owner, latest, firstRetained, retainedPages, retainedFiles, retainedPathBytes, discovered: UInt64
    let supportsDirectoryRows: Bool
    let cataloguedDirectories, retainedDirectories: UInt64
    let state: String
    let more, paused, complete: Bool
    let directories, excluded, symlinks, special, unavailable, cycles, pathLimited, depthLimited, queueRefused: UInt64
    let policy: AtlasRepositoryPolicy
    let scope: AtlasProjectBrowserScope
    func retains(_ page: UInt64) -> Bool { page >= firstRetained && page <= latest }
    var completesProjectDiscovery: Bool { scope.directory.isProject && complete && !more && omissionCount == 0 }
    var omissionCount: UInt64 {
        // Presentation only: never wrap counters from a very long discovery.
        [unavailable, cycles, pathLimited, depthLimited, queueRefused].reduce(0) {
            let (sum, overflow) = $0.addingReportingOverflow($1); return overflow ? UInt64.max : sum
        }
    }
    static func decode(_ json: String?, owner: UInt64, command: String = "info") throws -> Self {
        try decode(AtlasProjectBrowserWire.admit(json, owner: owner, command: command), owner: owner)
    }
    fileprivate static func decode(_ data: Data, owner: UInt64) throws -> Self {
        do {
            let info = try JSONDecoder().decode(Metadata.self, from: data).info
            guard info.owner == owner else { throw AtlasProjectBrowserError.invalidResponse }
            return info
        } catch let error as AtlasProjectBrowserError { throw error }
        catch { throw AtlasProjectBrowserError.invalidResponse }
    }

    /// Scope and directory coverage share the top-level decoder with counters.
    /// Pages also consume this adapter while decoding rows from the same input.
    fileprivate struct Metadata: Decodable {
        let info: AtlasProjectBrowserInfo
        init(from decoder: Decoder) throws {
            let w = try Wire(from: decoder), owner = w.owner.value
            let scope = try AtlasProjectBrowserScope(from: decoder)
            let folders = try DirectoryRows(from: decoder)
            let latest = w.latest_page.value, first = w.first_retained_page.value
            let policy = try AtlasRepositoryPolicy.admit(name: w.policy, enabled: w.rule_files_enabled,
                evidence: w.rule_policy, discoveryComplete: w.discovery_complete)
            guard owner > 0, w.identity_scope == "retained-session",
                  w.ordering == "provisional-discovery-order",
                  !w.native_presented, w.discovery_source_bytes_read.value == 0, w.discovery_source_read_calls.value == 0,
                  ["discovering", "paused", "complete", "partial"].contains(w.state),
                  w.paused == (w.state == "paused"), w.more == (w.state == "discovering" || w.state == "paused"),
                  w.discovery_complete == (w.state == "complete"),
                  !w.discovery_complete || [w.discovery.unavailable.value, w.discovery.cycles.value,
                    w.discovery.path_limited.value, w.discovery.depth_limited.value, w.discovery.queue_refused.value].allSatisfy({ $0 == 0 }),
                  w.catalogued_files.value <= w.discovery.files.value,
                  w.catalogued_files.value < AtlasProjectLinkIdentity.firstDirectFile,
                  latest > 0, first > 0, first <= latest, latest - first < 4,
                  w.retained_pages.value == latest - first + 1,
                  w.retained_files.value <= 1024, w.retained_files.value <= w.catalogued_files.value,
                  !folders.enabled || scope.echoed,
                  folders.catalogued <= w.discovery.directories.value,
                  folders.retained <= folders.catalogued,
                  folders.retained <= 1024 - w.retained_files.value,
                  w.retained_path_bytes.value <= 270_336,
                  w.limits.page_entries.value == 256, w.limits.page_path_bytes.value == 67_584,
                  w.limits.max_path_bytes.value == 2048, w.limits.retained_pages.value == 4,
                  w.limits.retained_files.value == 1024, w.limits.retained_path_bytes.value == 270_336 else {
                throw AtlasProjectBrowserError.invalidResponse
            }
            info = AtlasProjectBrowserInfo(owner: owner, latest: latest, firstRetained: first, retainedPages: w.retained_pages.value,
                retainedFiles: w.retained_files.value, retainedPathBytes: w.retained_path_bytes.value,
                discovered: w.catalogued_files.value, supportsDirectoryRows: folders.enabled,
                cataloguedDirectories: folders.catalogued, retainedDirectories: folders.retained,
                state: w.state, more: w.more, paused: w.paused,
                complete: w.discovery_complete, directories: w.discovery.directories.value,
                excluded: w.discovery.excluded_entries.value, symlinks: w.discovery.symlinks_not_followed.value,
                special: w.discovery.special_objects.value, unavailable: w.discovery.unavailable.value,
                cycles: w.discovery.cycles.value, pathLimited: w.discovery.path_limited.value,
                depthLimited: w.discovery.depth_limited.value, queueRefused: w.discovery.queue_refused.value,
                policy: policy, scope: scope)
        }
    }
    private struct DirectoryRows: Decodable {
        let enabled: Bool
        let catalogued, retained: UInt64
        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            let keys: [CodingKeys] = [.directory_rows_policy, .catalogued_directories, .retained_directories]
            if keys.allSatisfy({ !c.contains($0) }) {
                enabled = false; catalogued = 0; retained = 0; return
            }
            guard keys.allSatisfy({ c.contains($0) }),
                  try c.decode(String.self, forKey: .directory_rows_policy) == "direct-child-directories-v1" else {
                throw AtlasProjectBrowserError.invalidResponse
            }
            enabled = true
            catalogued = try c.decode(AtlasCatalogNumber.self, forKey: .catalogued_directories).value
            retained = try c.decode(AtlasCatalogNumber.self, forKey: .retained_directories).value
        }
        private enum CodingKeys: CodingKey { case directory_rows_policy, catalogued_directories, retained_directories }
    }
    private struct Limits: Decodable {
        let page_entries, page_path_bytes, max_path_bytes, retained_pages, retained_files, retained_path_bytes: AtlasCatalogNumber
    }
    private struct Discovery: Decodable {
        let files, directories, excluded_entries, symlinks_not_followed, special_objects: AtlasCatalogNumber
        let unavailable, cycles, path_limited, depth_limited, queue_refused: AtlasCatalogNumber
    }
    private struct Wire: Decodable {
        let owner, latest_page, first_retained_page, retained_pages, retained_files, retained_path_bytes, catalogued_files: AtlasCatalogNumber
        let identity_scope, ordering, policy, state: String
        let native_presented, more, paused, discovery_complete: Bool
        let discovery_source_bytes_read, discovery_source_read_calls: AtlasCatalogNumber
        let rule_files_enabled: Bool?
        let rule_policy: AtlasRepositoryRuleEvidence?
        let limits: Limits
        let discovery: Discovery
    }
}

struct AtlasProjectBrowserPage: Sendable {
    let info: AtlasProjectBrowserInfo
    let id: UInt64
    let files: [AtlasProjectBrowserFile]
    let directories: [AtlasProjectBrowserDirectory]
    static func decode(_ json: String?, owner: UInt64, page expected: UInt64? = nil) throws -> Self {
        let data = try AtlasProjectBrowserWire.admit(json, owner: owner, command: "page")
        do {
            let w = try JSONDecoder().decode(Wire.self, from: data), id = w.page_id.value
            let info = w.info
            guard info.owner == owner, info.retains(id), expected == nil || expected == id, w.after_page.value == id - 1,
                  UInt64(w.files.count) <= info.retainedFiles,
                  info.supportsDirectoryRows == (w.directories != nil),
                  UInt64(w.directories?.count ?? 0) <= info.retainedDirectories else {
                throw AtlasProjectBrowserError.invalidResponse
            }
            var ids = Set<UInt64>(), paths = Set<[UInt8]>(), bytes = 0, charged = 0, previousID: UInt64 = 0
            for file in w.files {
                guard file.id > previousID, file.id <= info.discovered,
                      info.scope.directory.containsFile(file.rawPath),
                      ids.insert(file.id).inserted, paths.insert(file.rawPath).inserted else {
                    throw AtlasProjectBrowserError.invalidResponse
                }
                previousID = file.id
                bytes += file.rawPath.count
                charged += file.rawPath.count * 3 + file.display.utf8.count + 256
                guard bytes <= 67_584, charged <= AtlasProjectBrowserWire.maximumResponseBytes else {
                    throw AtlasProjectBrowserError.invalidResponse
                }
            }
            var previousDirectoryID: UInt64 = 0
            for directory in w.directories ?? [] {
                guard directory.id > previousDirectoryID, directory.id <= info.cataloguedDirectories,
                      try AtlasDirectoryFocus.containingFile(rawPath: directory.rawPath) == info.scope.directory,
                      paths.insert(directory.rawPath).inserted else {
                    throw AtlasProjectBrowserError.invalidResponse
                }
                previousDirectoryID = directory.id
                bytes += directory.rawPath.count
                charged += directory.rawPath.count * 3 + directory.display.utf8.count + 256
                guard bytes <= 67_584, charged <= AtlasProjectBrowserWire.maximumResponseBytes else {
                    throw AtlasProjectBrowserError.invalidResponse
                }
            }
            guard UInt64(bytes) <= info.retainedPathBytes else { throw AtlasProjectBrowserError.invalidResponse }
            return Self(info: info, id: id, files: w.files, directories: w.directories ?? [])
        } catch let error as AtlasProjectBrowserError { throw error }
        catch { throw AtlasProjectBrowserError.invalidResponse }
    }
    private struct Wire: Decodable {
        let info: AtlasProjectBrowserInfo
        let page_id, after_page: AtlasCatalogNumber
        let files: [AtlasProjectBrowserFile]
        let directories: [AtlasProjectBrowserDirectory]?
        enum CodingKeys: CodingKey { case page_id, after_page, files, directories }
        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            info = try AtlasProjectBrowserInfo.Metadata(from: decoder).info
            page_id = try c.decode(AtlasCatalogNumber.self, forKey: .page_id)
            after_page = try c.decode(AtlasCatalogNumber.self, forKey: .after_page)
            var rows = try c.nestedUnkeyedContainer(forKey: .files)
            guard rows.count.map({ $0 <= 256 }) ?? true else { throw AtlasProjectBrowserError.invalidResponse }
            var files: [AtlasProjectBrowserFile] = []; files.reserveCapacity(rows.count ?? 0)
            while !rows.isAtEnd {
                guard files.count < 256 else { throw AtlasProjectBrowserError.invalidResponse }
                files.append(try rows.decode(AtlasProjectBrowserFile.self))
            }
            self.files = files
            if c.contains(.directories) {
                var rows = try c.nestedUnkeyedContainer(forKey: .directories)
                let remaining = 256 - files.count
                guard rows.count.map({ $0 <= remaining }) ?? true else { throw AtlasProjectBrowserError.invalidResponse }
                var directories: [AtlasProjectBrowserDirectory] = []; directories.reserveCapacity(rows.count ?? 0)
                while !rows.isAtEnd {
                    guard directories.count < remaining else { throw AtlasProjectBrowserError.invalidResponse }
                    directories.append(try rows.decode(AtlasProjectBrowserDirectory.self))
                }
                self.directories = directories
            } else { self.directories = nil }
        }
    }
}

/// Geometry is prepared by the engine for one already retained metadata page.
/// The session's complete-walk flag never becomes full-map membership proof.
enum AtlasProjectAtlasPage {
    static func decode(_ json: String?, root: String, expected: AtlasProjectBrowserPage,
        discoveryPolicy: AtlasDiscoveryPolicy) throws -> AtlasProjectCatalog {
        guard root.hasPrefix("/"), root.utf8.count <= 16_384, !root.utf8.contains(0) else {
            throw AtlasProjectBrowserError.invalidResponse
        }
        let data = try AtlasProjectBrowserWire.admit(json, owner: expected.info.owner, command: "atlas-page")
        do {
            let info = try AtlasProjectBrowserInfo.decode(data, owner: expected.info.owner)
            let wire = try JSONDecoder().decode(Wire.self, from: data)
            guard info.scope == expected.info.scope, info.scope.echoed,
                  info.policy == expected.info.policy,
                  discoveryPolicy.admits(info.policy.name, legacyDefault: false),
                  info.latest == expected.info.latest, info.firstRetained == expected.info.firstRetained,
                  info.retainedPages == expected.info.retainedPages,
                  info.retainedFiles == expected.info.retainedFiles,
                  info.retainedPathBytes == expected.info.retainedPathBytes,
                  info.discovered == expected.info.discovered,
                  info.more == expected.info.more, info.complete == expected.info.complete,
                  info.omissionCount == expected.info.omissionCount,
                  wire.page_id.value == expected.id, wire.after_page.value == expected.id - 1,
                  info.retains(wire.page_id.value), !wire.atlas_is_full_scope,
                  !wire.source_payload_read, wire.payload_bytes_read.value == 0, wire.read_calls.value == 0,
                  wire.atlas_files.value == UInt64(expected.files.count),
                  wire.files.count == expected.files.count,
                  wire.world.w == 4096, wire.world.h == 4096 else {
                throw AtlasProjectBrowserError.invalidResponse
            }
            var entries: [AtlasProjectCatalog.Entry] = []
            entries.reserveCapacity(wire.files.count)
            for (geometry, member) in zip(wire.files, expected.files) {
                guard geometry.member.matches(member),
                      [geometry.x, geometry.y, geometry.w, geometry.h].allSatisfy({ $0.isFinite && $0 >= 0 }),
                      geometry.x + geometry.w <= wire.world.w + 0.000001,
                      geometry.y + geometry.h <= wire.world.h + 0.000001 else {
                    throw AtlasProjectBrowserError.invalidResponse
                }
                let sourcePath = String(bytes: member.rawPath, encoding: .utf8).flatMap {
                    $0.utf8.elementsEqual(member.rawPath) ? $0 : nil
                }
                entries.append(AtlasProjectCatalog.Entry(id: member.id, rawPath: member.rawPath,
                    displayPath: member.display, sourcePath: sourcePath, observedBytes: member.observedBytes,
                    x: geometry.x, y: geometry.y, width: geometry.w, height: geometry.h))
            }
            return AtlasProjectCatalog(entries: entries, discoveryComplete: false, policy: info.policy.name,
                requestedRoot: root, requestedTarget: .directory(info.scope.directory),
                batch: AtlasCatalogBatch(owner: info.owner, page: expected.id, discovered: info.discovered,
                    more: info.more, discoveryComplete: info.complete, omissions: info.omissionCount))
        } catch let error as AtlasProjectBrowserError { throw error }
        catch { throw AtlasProjectBrowserError.invalidResponse }
    }
    private struct Geometry: Decodable {
        let member: AtlasProjectBrowserFile
        let x, y, w, h: Double
        init(from decoder: Decoder) throws {
            member = try AtlasProjectBrowserFile(from: decoder)
            let c = try decoder.container(keyedBy: Key.self)
            x = try c.decode(Double.self, forKey: .x); y = try c.decode(Double.self, forKey: .y)
            w = try c.decode(Double.self, forKey: .w); h = try c.decode(Double.self, forKey: .h)
        }
        private enum Key: CodingKey { case x, y, w, h }
    }
    private struct World: Decodable { let w, h: Double }
    private struct Wire: Decodable {
        let page_id, after_page, atlas_files, payload_bytes_read, read_calls: AtlasCatalogNumber
        let atlas_is_full_scope, source_payload_read: Bool
        let world: World
        let files: [Geometry]
        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: Key.self)
            page_id = try c.decode(AtlasCatalogNumber.self, forKey: .page_id)
            after_page = try c.decode(AtlasCatalogNumber.self, forKey: .after_page)
            atlas_files = try c.decode(AtlasCatalogNumber.self, forKey: .atlas_files)
            payload_bytes_read = try c.decode(AtlasCatalogNumber.self, forKey: .payload_bytes_read)
            read_calls = try c.decode(AtlasCatalogNumber.self, forKey: .read_calls)
            atlas_is_full_scope = try c.decode(Bool.self, forKey: .atlas_is_full_scope)
            source_payload_read = try c.decode(Bool.self, forKey: .source_payload_read)
            world = try c.decode(World.self, forKey: .world)
            var rows = try c.nestedUnkeyedContainer(forKey: .files)
            guard rows.count.map({ $0 <= 256 }) ?? true else { throw AtlasProjectBrowserError.invalidResponse }
            var files: [Geometry] = []; files.reserveCapacity(rows.count ?? 0)
            while !rows.isAtEnd {
                guard files.count < 256 else { throw AtlasProjectBrowserError.invalidResponse }
                files.append(try rows.decode(Geometry.self))
            }
            self.files = files
        }
        private enum Key: CodingKey {
            case page_id, after_page, atlas_files, payload_bytes_read, read_calls,
                 atlas_is_full_scope, source_payload_read, world, files
        }
    }
}

enum AtlasProjectBrowserWire {
    static let maximumResponseBytes = 1024 * 1024
    static func admit(_ json: String?, owner: UInt64, command: String) throws -> Data {
        guard let json, !json.isEmpty, json.utf8.count <= maximumResponseBytes else { throw AtlasProjectBrowserError.unavailable }
        let data = Data(json.utf8)
        struct Header: Decodable {
            let schema, status: String
            let command: String?
            let owner: AtlasCatalogNumber
            let error: Failure?
        }
        struct Failure: Decodable { let code: String }
        do {
            let header = try JSONDecoder().decode(Header.self, from: data)
            guard owner > 0, header.owner.value == owner, header.schema == "fcb.project-catalog-session/1" else {
                throw AtlasProjectBrowserError.invalidResponse
            }
            if header.status == "error" {
                guard let code = header.error?.code, !code.isEmpty, code.utf8.count <= 512,
                      code.unicodeScalars.allSatisfy({ $0.value >= 32 && $0.value != 127 }) else {
                    throw AtlasProjectBrowserError.invalidResponse
                }
                throw AtlasProjectBrowserError.engine(code)
            }
            guard header.status == "ok", header.error == nil, header.command == command else {
                throw AtlasProjectBrowserError.invalidResponse
            }
            return data
        } catch let error as AtlasProjectBrowserError { throw error }
        catch { throw AtlasProjectBrowserError.invalidResponse }
    }
}

enum AtlasProjectBrowserRequest: Sendable {
    case open(String), info, page(UInt64), advance(after: UInt64), stop
    case openReader(reader: UInt64, page: UInt64, file: UInt64, bytes: UInt64)
    case openDocumentLink(origin: UInt64, destination: UInt64, page: UInt64, file: UInt64,
                          generation: UInt64, link: UInt64, bytes: UInt64)
}
struct AtlasProjectBrowserTransport: Sendable {
    typealias VerifiedDocumentLink = @Sendable (UInt64, UInt64, UInt64, UInt64, UInt64, UInt64) -> String?
    typealias OpenWithPolicy = @Sendable (UInt64, String, AtlasDiscoveryPolicy) -> String?
    typealias OpenDirectoryWithPolicy = @Sendable (UInt64, String, AtlasDirectoryFocus, AtlasDiscoveryPolicy) -> String?
    let create: @Sendable () -> UInt64
    let run: @Sendable (UInt64, AtlasProjectBrowserRequest) -> String?
    let cancel: @Sendable (UInt64) -> Bool
    let close: @Sendable (UInt64) -> Bool
    let retirementFailed: @Sendable () -> Void
    let readerDomain: UUID?
    let verifiedDocumentLink: VerifiedDocumentLink?
    let openWithPolicy: OpenWithPolicy?
    let openDirectoryWithPolicy: OpenDirectoryWithPolicy?
    let atlasPage: (@Sendable (UInt64, UInt64) -> String?)?

    init(create: @escaping @Sendable () -> UInt64,
        run: @escaping @Sendable (UInt64, AtlasProjectBrowserRequest) -> String?,
        cancel: @escaping @Sendable (UInt64) -> Bool, close: @escaping @Sendable (UInt64) -> Bool,
        retirementFailed: @escaping @Sendable () -> Void, readerDomain: UUID?,
        verifiedDocumentLink: VerifiedDocumentLink? = nil, openWithPolicy: OpenWithPolicy? = nil,
        openDirectoryWithPolicy: OpenDirectoryWithPolicy? = nil,
        atlasPage: (@Sendable (UInt64, UInt64) -> String?)? = nil) {
        self.create = create; self.run = run; self.cancel = cancel; self.close = close
        self.retirementFailed = retirementFailed; self.readerDomain = readerDomain
        self.verifiedDocumentLink = verifiedDocumentLink
        self.openWithPolicy = openWithPolicy
        self.openDirectoryWithPolicy = openDirectoryWithPolicy
        self.atlasPage = atlasPage
    }
}

enum AtlasProjectBrowserFragmentStatus: String, Decodable, Sendable {
    case none, documentStart = "document-start", resolved, missingHeading = "missing-heading"
    case resolvedLines = "resolved-lines", missingLine = "missing-line"
    case ambiguous, limited, unsupported, invalid, notApplied = "not-applied"
}

/// The service qualifies headings or source lines against the captured target. Swift
/// validates its bounded result without decoding URLs or deriving source spans.
struct AtlasProjectBrowserFragment: Sendable {
    let status: AtlasProjectBrowserFragmentStatus
    let slug: String?
    let suffix: String
    let targetRange: AtlasDocumentByteRange?
    let initialOriginalOffset: UInt64

    static let none = Self(status: .none, slug: nil, suffix: "", targetRange: nil, initialOriginalOffset: 0)
    var isFallback: Bool { ![.none, .documentStart, .resolved, .resolvedLines].contains(status) }
    var navigationDescription: String {
        switch status {
        case .none: "Opened at the beginning of the captured file."
        case .documentStart: "The empty link fragment selects the captured document's beginning."
        case .resolved: "Opened at heading #\(slug ?? "") in this capture."
        case .resolvedLines: "Opened at \(AtlasSourceLineFragment(slug)?.label ?? "the requested source lines") in this capture."
        case .missingLine: "The requested source line range is absent from this capture. Opened at the beginning."
        case .missingHeading: "The requested heading is absent from this captured document. Opened at the beginning."
        case .ambiguous: "Multiple captured headings share this identity. Opened at the beginning."
        case .limited: "Fragment navigation reached a source, document or memory limit. Opened at the beginning."
        case .unsupported: "The fragment's source position could not be verified in this capture. Opened at the beginning."
        case .invalid: "The link fragment is invalid. Opened at the beginning."
        case .notApplied: "The link fragment was not applied. Opened at the beginning."
        }
    }

    fileprivate static func decode(_ data: Data, suffix expected: String, identity: AtlasReaderIdentity) throws -> Self {
        let wire = try JSONDecoder().decode(Wire.self, from: data)
        guard wire.suffix.utf8.elementsEqual(expected.utf8),
              wire.suffix.utf8.count <= AtlasReaderDocumentLimits.destinationBytes else {
            throw AtlasProjectBrowserError.invalidResponse
        }
        if let slug = wire.slug {
            guard !slug.isEmpty, slug.utf8.count <= AtlasReaderDocumentLimits.destinationBytes,
                  slug.unicodeScalars.allSatisfy({ $0.value >= 32 && !(127...159).contains($0.value) }) else {
                throw AtlasProjectBrowserError.invalidResponse
            }
        }
        switch wire.status {
        case .none:
            guard expected.isEmpty, wire.slug == nil else { throw AtlasProjectBrowserError.invalidResponse }
        case .documentStart:
            guard expected == "#", wire.slug == nil else { throw AtlasProjectBrowserError.invalidResponse }
        case .resolved, .missingHeading, .ambiguous, .limited, .unsupported:
            guard expected.hasPrefix("#"), expected.utf8.count > 1, wire.slug != nil else {
                throw AtlasProjectBrowserError.invalidResponse
            }
        case .resolvedLines, .missingLine:
            guard expected.hasPrefix("#"), expected.utf8.count > 1,
                  AtlasSourceLineFragment(wire.slug) != nil,
                  AtlasSourceLineFragment.admitsIdentity(identity) else {
                throw AtlasProjectBrowserError.invalidResponse
            }
        case .invalid:
            guard expected.hasPrefix("#"), expected.utf8.count > 1, wire.slug == nil else {
                throw AtlasProjectBrowserError.invalidResponse
            }
        case .notApplied:
            guard expected.hasPrefix("#"), wire.slug == nil else { throw AtlasProjectBrowserError.invalidResponse }
        }
        if wire.status == .resolved {
            guard identity.encoding == "utf8", identity.capturedBytes <= 256 * 1024,
                  let range = wire.targetRange, range.valid(upTo: identity.capturedBytes, nonempty: true),
                  wire.offset == range.start else { throw AtlasProjectBrowserError.invalidResponse }
        } else if wire.status == .resolvedLines {
            guard let range = wire.targetRange, AtlasSourceLineFragment.admits(range, in: identity),
                  wire.offset == range.start else { throw AtlasProjectBrowserError.invalidResponse }
        } else {
            guard wire.targetRange == nil, wire.offset == 0 else { throw AtlasProjectBrowserError.invalidResponse }
        }
        return Self(status: wire.status, slug: wire.slug, suffix: wire.suffix,
            targetRange: wire.targetRange, initialOriginalOffset: wire.offset)
    }
    private struct Wire: Decodable {
        let status: AtlasProjectBrowserFragmentStatus
        let slug: String?
        let suffix: String
        let targetRange: AtlasDocumentByteRange?
        let offset: UInt64
        private enum CodingKeys: CodingKey {
            case fragment_status, fragment_slug, fragment_suffix, target_range, initial_original_offset
        }
        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            status = try c.decode(AtlasProjectBrowserFragmentStatus.self, forKey: .fragment_status)
            // Legacy inert receipts had neither optional field. They cannot
            // acquire a source range or a nonzero position through omission.
            guard status == .notApplied || (c.contains(.fragment_slug) && c.contains(.target_range)) else {
                throw AtlasProjectBrowserError.invalidResponse
            }
            slug = try c.decodeIfPresent(String.self, forKey: .fragment_slug)
            suffix = try c.decode(String.self, forKey: .fragment_suffix)
            targetRange = try c.decodeIfPresent(AtlasDocumentByteRange.self, forKey: .target_range)
            offset = try c.decode(AtlasCatalogNumber.self, forKey: .initial_original_offset).value
        }
    }
}

private struct AtlasProjectBrowserReceipt: Sendable {
    let readerJSON: String
    let info: AtlasReaderInfo
    let window: AtlasReaderPage
    let initialOriginalOffset: UInt64
    static func decode(_ json: String?, owner: UInt64, page: UInt64, file: AtlasProjectBrowserFile,
        destination: UInt64, scope: AtlasProjectBrowserScope, discoveryPolicy: AtlasDiscoveryPolicy? = nil,
        legacyDefault: Bool = false) throws -> Self {
        let data = try AtlasProjectBrowserWire.admit(json, owner: owner, command: "open-reader")
        do {
            let current = try AtlasProjectBrowserInfo.decode(data, owner: owner)
            guard current.scope == scope,
                  discoveryPolicy?.admits(current.policy.name, legacyDefault: legacyDefault) != false else {
                throw AtlasProjectBrowserError.invalidResponse
            }
            struct Selection: Decodable {
                let page_id, file_id, reader_owner, source_bytes_read, source_read_calls: AtlasCatalogNumber
                let path: AtlasCatalogPath
                let source_observation: String
            }
            let selected = try JSONDecoder().decode(Selection.self, from: data)
            guard current.retains(page), selected.page_id.value == page, selected.file_id.value == file.id,
                  selected.path.raw == file.rawPath, destination > 0, destination != owner,
                  selected.reader_owner.value == destination,
                  selected.source_observation == "new-capture-after-metadata-selection" else {
                throw AtlasProjectBrowserError.invalidResponse
            }
            return try capture(data, destination: destination, file: file,
                bytes: selected.source_bytes_read.value, calls: selected.source_read_calls.value)
        } catch let error as AtlasProjectBrowserError { throw error }
        catch { throw AtlasProjectBrowserError.invalidResponse }
    }
    static func capture(_ data: Data, destination: UInt64, file: AtlasProjectBrowserFile,
        bytes: UInt64, calls: UInt64, initialOriginalOffset: UInt64 = 0) throws -> Self {
        guard let object = try JSONSerialization.jsonObject(with: data) as? [String: Any],
              let nested = object["reader"] as? [String: Any], let window = object["window"] as? [String: Any] else {
            throw AtlasProjectBrowserError.invalidResponse
        }
        func encoded(_ value: [String: Any]) throws -> String {
            String(decoding: try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]), as: UTF8.self)
        }
        let readerJSON = try encoded(nested)
        let reader = try AtlasReaderInfo.decodeRetainedInitialization(readerJSON, handle: destination, pathBytes: file.rawPath)
        guard bytes == reader.identity.capturedBytes, bytes <= AtlasReaderLimits.captureBytes,
              (bytes == 0 && calls == 0) || (bytes > 0 && calls > 0 && calls <= 1_048_576) else {
            throw AtlasProjectBrowserError.invalidResponse
        }
        // Earlier observedBytes is metadata, not a capture/digest promise.
        let first = try AtlasReaderPage.decode(encoded(window), info: reader,
            request: .window(offset: initialOriginalOffset, bytes: 16_384))
        return Self(readerJSON: readerJSON, info: reader, window: first, initialOriginalOffset: initialOriginalOffset)
    }
    func validate(_ page: AtlasReaderPage?) throws {
        guard let page, page.identity.matches(window.identity), page.start == window.start else {
            throw AtlasProjectBrowserError.invalidResponse
        }
        let common = Int(min(page.end, window.end) - page.start) * 2
        guard page.originalHex.utf8.prefix(common).elementsEqual(window.originalHex.utf8.prefix(common)) else {
            throw AtlasProjectBrowserError.invalidResponse
        }
    }
}
private final class AtlasProjectBrowserReceiptBox: @unchecked Sendable {
    private let lock = NSLock()
    private var receipt: AtlasProjectBrowserReceipt?
    func set(_ value: AtlasProjectBrowserReceipt) throws {
        lock.lock(); defer { lock.unlock() }
        guard receipt == nil else { throw AtlasProjectBrowserError.invalidResponse }
        receipt = value
    }
    func accepted() throws -> AtlasProjectBrowserReceipt {
        lock.lock(); defer { lock.unlock() }
        guard let receipt else { throw AtlasProjectBrowserError.invalidResponse }
        return receipt
    }
}

private struct AtlasProjectBrowserLinkOrigin: Sendable {
    let catalog: UInt64
    let page: UInt64
    let file: UInt64
    let identity: AtlasReaderIdentity
    let digest: String
    let verifiesCurrentSource: Bool
}
private struct AtlasProjectBrowserLinkReceipt: Sendable {
    let capture: AtlasProjectBrowserReceipt
    let file: AtlasProjectBrowserFile
    let page: UInt64
    let fragment: AtlasProjectBrowserFragment
    static func decode(_ json: String?, source: AtlasProjectBrowserLinkOrigin,
        target: AtlasReaderDocumentLinkTarget, destination: UInt64,
        scope: AtlasProjectBrowserScope, discoveryPolicy: AtlasDiscoveryPolicy, legacyDefault: Bool) throws -> Self {
        let data = try AtlasProjectBrowserWire.admit(json, owner: source.catalog, command: "open-document-link")
        do {
            let current = try AtlasProjectBrowserInfo.decode(data, owner: source.catalog)
            guard current.scope == scope,
                  discoveryPolicy.admits(current.policy.name, legacyDefault: legacyDefault) else {
                throw AtlasProjectBrowserError.invalidResponse
            }
            struct Wire: Decodable {
                let source_page_id, source_file_id, source_reader_owner, document_generation, link_id: AtlasCatalogNumber
                let target_page_id, reader_owner, source_bytes_read, source_read_calls, initial_original_offset: AtlasCatalogNumber
                let source_capture_sha256, source_observation, source_authority, target_resolution: String
                let destination, destination_suffix: String
                let target_file: AtlasProjectBrowserFile
                let source_verification_bytes_read, source_verification_read_calls: AtlasCatalogNumber?
            }
            let w = try JSONDecoder().decode(Wire.self, from: data)
            let fragment = w.destination_suffix.firstIndex(of: "#").map { String(w.destination_suffix[$0...]) } ?? ""
            // The source receipt retains its exact capture independently of
            // the four metadata pages. A direct target similarly has no page
            // membership, and must use the disjoint receipt identity range.
            switch w.target_resolution {
            case "retained-catalog-entry":
                guard current.retains(w.target_page_id.value), w.target_file.id <= current.discovered else {
                    throw AtlasProjectBrowserError.invalidResponse
                }
            case "root-grant-path":
                guard w.target_page_id.value == 0,
                      w.target_file.id >= AtlasProjectLinkIdentity.firstDirectFile,
                      w.target_file.observedBytes == w.source_bytes_read.value else {
                    throw AtlasProjectBrowserError.invalidResponse
                }
            default: throw AtlasProjectBrowserError.invalidResponse
            }
            if source.verifiesCurrentSource {
                guard w.source_authority == "verified-current-source", w.source_page_id.value == 0,
                      w.source_file_id.value >= AtlasProjectLinkIdentity.firstDirectFile,
                      let bytes = w.source_verification_bytes_read?.value,
                      let calls = w.source_verification_read_calls?.value,
                      bytes == source.identity.capturedBytes, bytes <= AtlasReaderLimits.captureBytes,
                      (bytes == 0 && calls == 0) || (bytes > 0 && calls > 0 && calls <= 1_048_576) else {
                    throw AtlasProjectBrowserError.invalidResponse
                }
            } else {
                guard w.source_authority == "retained-catalog-capture",
                      w.source_page_id.value == source.page, w.source_file_id.value == source.file else {
                    throw AtlasProjectBrowserError.invalidResponse
                }
            }
            guard w.source_reader_owner.value == source.identity.owner,
                  w.source_capture_sha256.utf8.elementsEqual(source.digest.utf8),
                  target.inventory.identity.matches(source.identity), target.link.kind == .local,
                  w.document_generation.value == target.inventory.generation, w.link_id.value == target.link.id,
                  w.destination.utf8.elementsEqual(target.link.destination.utf8),
                  w.destination_suffix.utf8.count <= AtlasReaderDocumentLimits.destinationBytes,
                  destination > 0, destination != source.catalog, destination != source.identity.owner,
                  w.reader_owner.value == destination, w.source_observation == "new-capture-after-document-link" else {
                throw AtlasProjectBrowserError.invalidResponse
            }
            let capture = try AtlasProjectBrowserReceipt.capture(data, destination: destination, file: w.target_file,
                bytes: w.source_bytes_read.value, calls: w.source_read_calls.value,
                initialOriginalOffset: w.initial_original_offset.value)
            let qualified = try AtlasProjectBrowserFragment.decode(data, suffix: fragment, identity: capture.info.identity)
            return Self(capture: capture, file: w.target_file, page: w.target_page_id.value, fragment: qualified)
        } catch let error as AtlasProjectBrowserError { throw error }
        catch { throw AtlasProjectBrowserError.invalidResponse }
    }
}
private final class AtlasProjectBrowserLinkReceiptBox: @unchecked Sendable {
    private let lock = NSLock()
    private var receipt: AtlasProjectBrowserLinkReceipt?
    func set(_ value: AtlasProjectBrowserLinkReceipt) throws {
        lock.lock(); defer { lock.unlock() }
        guard receipt == nil else { throw AtlasProjectBrowserError.invalidResponse }
        receipt = value
    }
    func accepted() throws -> AtlasProjectBrowserLinkReceipt {
        lock.lock(); defer { lock.unlock() }
        guard let receipt else { throw AtlasProjectBrowserError.invalidResponse }
        return receipt
    }
}
@MainActor final class AtlasProjectBrowserCapture: Identifiable {
    let id = UUID()
    let file: AtlasProjectBrowserFile
    let reader: AtlasPagedReaderModel
    let catalogOwner: UInt64
    let pageID: UInt64
    let captureSHA256: String
    let fragment: AtlasProjectBrowserFragment
    var unappliedFragment: String { fragment.isFallback ? fragment.suffix : "" }
    init(file: AtlasProjectBrowserFile, reader: AtlasPagedReaderModel, catalogOwner: UInt64,
        pageID: UInt64, captureSHA256: String, fragment: AtlasProjectBrowserFragment = .none) {
        self.file = file; self.reader = reader; self.catalogOwner = catalogOwner
        self.pageID = pageID; self.captureSHA256 = captureSHA256; self.fragment = fragment
    }

    /// Transfer only the accepted immutable reader from this current project.
    /// Its row may have left the discovery window, but its origin and source
    /// identity must still agree before it enters the main source history.
    func canTransfer(from browser: AtlasProjectBrowserModel, root: String,
        accessIdentity: ObjectIdentifier?) -> Bool {
        !browser.closed && !browser.busy && browser.root.utf8.elementsEqual(root.utf8)
            && browser.rootAccessIdentity == accessIdentity && browser.info?.owner == catalogOwner
            && !reader.busy && reader.page?.identity.pathBytes == file.rawPath
            && reader.retainedCaptureSHA256 == captureSHA256
    }
}

private final class AtlasProjectBrowserAccess: @unchecked Sendable {
    let reference: AnyObject?
    init(_ reference: AnyObject?) { self.reference = reference }
}
private final class AtlasProjectBrowserSession: @unchecked Sendable {
    let owner: UInt64
    let transport: AtlasProjectBrowserTransport
    let discoveryPolicy: AtlasDiscoveryPolicy
    let directory: AtlasDirectoryFocus
    private let access: AtlasProjectBrowserAccess
    /// Share only the native root-access lifetime with a captured reader. The
    /// catalog itself can retire while the independent reader keeps this grant.
    var retainedAccessLease: AnyObject { access }
    var accessReference: AnyObject? { access.reference }
    var legacyPolicy: Bool { directory.isProject && transport.openWithPolicy == nil }
    private static let retirement = DispatchQueue(label: "dev.frankencode.browser.discovery-retirement", qos: .utility)
    init(transport: AtlasProjectBrowserTransport, access: AnyObject?, discoveryPolicy: AtlasDiscoveryPolicy,
        directory: AtlasDirectoryFocus) throws {
        guard directory.rawPath.split(separator: 47).count <= AtlasProjectBrowserScope.maximumDirectoryComponents,
              directory.isProject ? (discoveryPolicy == .repositoryRules || transport.openWithPolicy != nil)
                : transport.openDirectoryWithPolicy != nil else {
            throw AtlasProjectBrowserError.unavailable
        }
        let owner = transport.create()
        guard owner != 0 else { throw AtlasProjectBrowserError.unavailable }
        self.owner = owner; self.transport = transport; self.access = AtlasProjectBrowserAccess(access)
        self.discoveryPolicy = discoveryPolicy
        self.directory = directory
    }
    func validate(_ info: AtlasProjectBrowserInfo, expected: AtlasProjectBrowserInfo? = nil) throws {
        guard info.scope.directory == directory, directory.isProject || info.scope.echoed,
              expected == nil || (expected?.scope == info.scope
                && expected?.supportsDirectoryRows == info.supportsDirectoryRows),
              discoveryPolicy.admits(info.policy.name, legacyDefault: legacyPolicy) else {
            throw AtlasProjectBrowserError.invalidResponse
        }
    }
    func response(to request: AtlasProjectBrowserRequest) throws -> String? {
        if case .open(let root) = request {
            if !directory.isProject {
                guard let open = transport.openDirectoryWithPolicy else { throw AtlasProjectBrowserError.unavailable }
                return open(owner, root, directory, discoveryPolicy)
            }
            if let open = transport.openWithPolicy { return open(owner, root, discoveryPolicy) }
        }
        return transport.run(owner, request)
    }
    func cancel() { _ = transport.cancel(owner) }
    deinit {
        let owner = owner, transport = transport, access = access
        Self.retirement.async {
            withExtendedLifetime(access) {
                for attempt in 0..<8 {
                    if transport.close(owner) { return }
                    if attempt < 7 { Thread.sleep(forTimeInterval: 0.001) }
                }
                transport.retirementFailed()
            }
        }
    }
}

enum AtlasSavedFileOpening {
    case verifiedPage(digest: String, offset: UInt64)
    case currentVersion
}

enum AtlasProjectFileOpening {
    case captured(AtlasProjectBrowserCapture)
    case readRanges(AtlasProjectBrowserFile)
}

enum AtlasProjectBrowserDirectoryMove { case visit, back, forward }

struct AtlasProjectBrowserBreadcrumb: Identifiable, Sendable {
    let directory: AtlasDirectoryFocus
    let title: String
    var id: [UInt8] { directory.rawPath }

    static func trail(to directory: AtlasDirectoryFocus) -> [Self] {
        var result: [Self] = [], current: AtlasDirectoryFocus? = directory
        while let target = current, result.count <= AtlasProjectBrowserScope.maximumDirectoryComponents {
            let component = target.rawPath.split(separator: 47).last.map { Array($0) } ?? []
            let title = (try? AtlasDirectoryFocus(rawPath: component))?.display ?? target.display
            result.append(Self(directory: target, title: title))
            current = target.parent
        }
        return Array(result.reversed())
    }
}

/// One visible metadata page and one entered operation. The Rust session owns
/// at most four pages; Swift never accumulates the traversed project tree.
@Observable @MainActor final class AtlasProjectBrowserModel {
    private(set) var info: AtlasProjectBrowserInfo?
    private(set) var page: AtlasProjectBrowserPage?
    private(set) var root = ""
    private(set) var discoveryPolicy: AtlasDiscoveryPolicy = .repositoryRules
    private(set) var directory: AtlasDirectoryFocus = .project
    private(set) var pendingDirectory: AtlasDirectoryFocus?
    private(set) var previousDirectories: [AtlasDirectoryFocus] = []
    private(set) var followingDirectories: [AtlasDirectoryFocus] = []
    static let maximumDirectoryHistory = 32
    /// Lifetime identity of the native grant supplied by the project owner.
    /// Same-path grant replacement must revoke local-link history; a catalog
    /// refresh using this same grant may preserve already retained readers.
    private(set) var rootAccessIdentity: ObjectIdentifier?
    private(set) var busy = false
    private(set) var closed = false
    private(set) var notice = "Opening the first project page…"
    @ObservationIgnored private let transport: AtlasProjectBrowserTransport
    @ObservationIgnored private let io = AtlasProjectIO()
    @ObservationIgnored private var session: AtlasProjectBrowserSession?
    @ObservationIgnored private var pendingSession: AtlasProjectBrowserSession?
    @ObservationIgnored private var flag: AtlasSearchCancellation?
    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored private var stopRequested = false
    @ObservationIgnored private var atlasRecoveryRequired = false
    @ObservationIgnored private var atlasPendingPage: UInt64?

    init(transport: AtlasProjectBrowserTransport) { self.transport = transport }
    var canOperate: Bool { !busy && !closed && info != nil }
    var canOpenVerifiedDocumentLinks: Bool { canOperate && transport.verifiedDocumentLink != nil }
    var canContinue: Bool { canOperate && info?.more == true }
    var currentPage: Bool { guard let info, let page else { return false }; return info.owner == page.info.owner && info.retains(page.id) }

    /// A clicked row must still belong to this session's displayed retained
    /// page. Return the accepted raw identity, never the caller's display text.
    /// Both complete capture and explicit current-range reading use this check;
    /// admitting metadata alone performs no filesystem or source operation.
    func currentFile(_ file: AtlasProjectBrowserFile, from page: AtlasProjectBrowserPage) -> AtlasProjectBrowserFile? {
        guard canOperate, currentPage, let accepted = self.page, let lease = session,
              page.info.owner == lease.owner, accepted.id == page.id,
              accepted.info.owner == page.info.owner, page.files.contains(where: { $0.matches(file) }) else { return nil }
        return accepted.files.first(where: { $0.matches(file) })
    }

    /// A folder action uses the same accepted page as its displayed row, then
    /// the existing root-granted navigation transaction. Labels confer no scope.
    func currentDirectory(_ directory: AtlasProjectBrowserDirectory,
        from page: AtlasProjectBrowserPage) -> AtlasProjectBrowserDirectory? {
        guard canOperate, currentPage, directory.withinBrowseLimits,
              let accepted = self.page, let lease = session,
              page.info.owner == lease.owner, accepted.id == page.id,
              accepted.info.owner == page.info.owner,
              page.directories.contains(where: { $0.matches(directory) }) else { return nil }
        return accepted.directories.first(where: { $0.matches(directory) })
    }

    var directoryBreadcrumbs: [AtlasProjectBrowserBreadcrumb] { AtlasProjectBrowserBreadcrumb.trail(to: directory) }
    var supportsDiscoveryPolicy: Bool { transport.openWithPolicy != nil }
    var supportsDirectoryBrowsing: Bool { transport.openDirectoryWithPolicy != nil }

    func open(root: String, accessLease: AnyObject?, discoveryPolicy: AtlasDiscoveryPolicy = .repositoryRules,
        directory: AtlasDirectoryFocus = .project) async throws {
        try Task.checkCancellation()
        guard !closed, !busy, session == nil, root.hasPrefix("/"), root.utf8.count <= 16_384,
              !root.utf8.contains(0) else { throw AtlasProjectBrowserError.unavailable }
        let lease = try AtlasProjectBrowserSession(transport: transport, access: accessLease,
            discoveryPolicy: discoveryPolicy, directory: directory)
        self.root = root; rootAccessIdentity = accessLease.map(ObjectIdentifier.init)
        self.discoveryPolicy = discoveryPolicy; self.directory = directory
        session = lease; busy = true
        let flag = AtlasSearchCancellation(); self.flag = flag
        defer {
            if Task.isCancelled { close() }
            finish()
        }
        try await withTaskCancellationHandler(operation: {
            do {
                let first = try await readPage(lease, .open(root), expected: 1, flag: flag)
                try lease.validate(first.info)
                try Task.checkCancellation()
                guard !closed, session === lease else { throw AtlasProjectBrowserError.canceled }
                accept(first)
            } catch {
                // A lost reply can follow an accepted native batch. Recover
                // that page only while this opening attempt still owns it.
                guard !Task.isCancelled, !closed, await recover(lease) else {
                    notice = Self.message(error); throw error
                }
                try Task.checkCancellation()
            }
        }, onCancel: { flag.cancel(); lease.cancel() })
    }
    /// Stage one independent cursor under the same project grant. Only a
    /// verified first page changes the accepted scope, row authority or history.
    /// Returning synchronously lets the host bind a watcher epoch before work.
    @discardableResult
    func navigate(to destination: AtlasDirectoryFocus, move: AtlasProjectBrowserDirectoryMove = .visit) -> Bool {
        guard canOperate, supportsDirectoryBrowsing, let previous = session,
              destination != directory, pendingSession == nil else { return false }
        switch move {
        case .visit: break
        case .back: guard previousDirectories.last == destination else { return false }
        case .forward: guard followingDirectories.last == destination else { return false }
        }
        let candidate: AtlasProjectBrowserSession
        do {
            candidate = try AtlasProjectBrowserSession(transport: transport, access: previous.accessReference,
                discoveryPolicy: discoveryPolicy, directory: destination)
        } catch { notice = Self.message(error); return false }
        let requestedRoot = root, sourceDirectory = directory
        let flag = AtlasSearchCancellation(); self.flag = flag
        busy = true; pendingSession = candidate; pendingDirectory = destination
        notice = destination.isProject ? "Opening a new whole-project discovery…"
            : "Opening folder \(destination.display)…"
        task = Task {
            defer { pendingSession = nil; pendingDirectory = nil; finish() }
            do {
                let first = try await readPage(candidate, .open(requestedRoot), expected: 1, flag: flag)
                try candidate.validate(first.info)
                guard !closed, !flag.isCanceled, !Task.isCancelled, session === previous,
                      pendingSession === candidate, directory == sourceDirectory,
                      root.utf8.elementsEqual(requestedRoot.utf8) else { throw AtlasProjectBrowserError.canceled }
                switch move {
                case .visit:
                    previousDirectories.append(sourceDirectory); followingDirectories = []
                case .back:
                    _ = previousDirectories.popLast(); followingDirectories.append(sourceDirectory)
                case .forward:
                    _ = followingDirectories.popLast(); previousDirectories.append(sourceDirectory)
                }
                previousDirectories = Array(previousDirectories.suffix(Self.maximumDirectoryHistory))
                followingDirectories = Array(followingDirectories.suffix(Self.maximumDirectoryHistory))
                session = candidate; directory = destination; accept(first)
            } catch {
                if !closed { notice = "Folder navigation was not applied. " + Self.message(error) }
            }
        }
        return true
    }
    /// Refresh keeps navigation destinations, never old catalog pages or leases.
    func inheritDirectoryHistory(from previous: AtlasProjectBrowserModel) {
        guard currentPage, !closed, root.utf8.elementsEqual(previous.root.utf8),
              rootAccessIdentity == previous.rootAccessIdentity, directory == previous.directory else { return }
        previousDirectories = Array(previous.previousDirectories.suffix(Self.maximumDirectoryHistory))
        followingDirectories = Array(previous.followingDirectories.suffix(Self.maximumDirectoryHistory))
    }
    func advance() {
        guard canContinue, let info, info.latest < UInt64.max else { return }
        let after = info.latest
        perform { model, lease, flag in
            do {
                let next = try await model.readPage(lease, .advance(after: after), expected: after + 1, flag: flag)
                try lease.validate(next.info, expected: model.info)
                guard !model.closed, model.session === lease else { throw AtlasProjectBrowserError.canceled }
                model.accept(next)
            } catch {
                let recovered = await model.recover(lease)
                model.notice = recovered ? "Reloaded the latest discovered page after the interrupted batch. Continue when ready."
                    : Self.message(error)
            }
        }
    }
    /// Used by a separate atlas cursor. Project Files keeps its own current
    /// page, reader receipts and discovery lifetime. An interrupted advance may
    /// move the cursor, but never authorizes publishing an unverified atlas.
    func atlasCatalog(page requestedPage: UInt64? = nil, advance: Bool = false) async throws -> AtlasProjectCatalog {
        try Task.checkCancellation()
        guard canOperate, let lease = session, info != nil, let atlasPage = transport.atlasPage,
              !(advance && requestedPage != nil) else { throw AtlasProjectBrowserError.unavailable }
        let flag = AtlasSearchCancellation(); self.flag = flag; busy = true
        let requestedRoot = root, requestedPolicy = discoveryPolicy
        defer { finish() }
        do {
            return try await withTaskCancellationHandler(operation: {
                if atlasRecoveryRequired {
                    guard await recover(lease) else { throw AtlasProjectBrowserError.unavailable }
                    try Task.checkCancellation()
                }
                guard let current = self.info, !closed, !flag.isCanceled, session === lease else {
                    throw AtlasProjectBrowserError.canceled
                }
                // A canceled native advance may have consumed one page. Show
                // that recovered page before asking the walker to move again.
                let pending = advance ? atlasPendingPage : nil
                if let pending, pending <= current.latest, !current.retains(pending) {
                    throw AtlasProjectBrowserError.stale
                }
                let replayPending = pending.map { current.retains($0) } == true
                let shouldAdvance = advance && !replayPending
                let id = replayPending ? pending! : requestedPage ?? page?.id ?? current.latest
                guard shouldAdvance ? (current.more && current.latest < UInt64.max) : current.retains(id) else {
                    throw AtlasProjectBrowserError.stale
                }
                atlasRecoveryRequired = true
                if shouldAdvance { atlasPendingPage = current.latest + 1 }
                let candidate = try await readPage(lease,
                    shouldAdvance ? .advance(after: current.latest) : .page(id),
                    expected: shouldAdvance ? current.latest + 1 : id, flag: flag)
                try lease.validate(candidate.info, expected: current)
                let catalog = try await io.perform(cancellation: flag, keepingAlive: [lease]) {
                    guard !flag.isCanceled else { throw AtlasProjectBrowserError.canceled }
                    return try AtlasProjectAtlasPage.decode(atlasPage(lease.owner, candidate.id),
                        root: requestedRoot, expected: candidate, discoveryPolicy: requestedPolicy)
                }
                try Task.checkCancellation()
                guard !closed, !flag.isCanceled, session === lease,
                      root.utf8.elementsEqual(requestedRoot.utf8), discoveryPolicy == requestedPolicy else {
                    throw AtlasProjectBrowserError.canceled
                }
                accept(candidate); atlasRecoveryRequired = false
                if candidate.id == atlasPendingPage { atlasPendingPage = nil }
                return catalog
            }, onCancel: { flag.cancel(); lease.cancel() })
        } catch {
            if !closed, !Task.isCancelled, !flag.isCanceled { _ = await recover(lease) }
            throw error
        }
    }

    func load(page id: UInt64) {
        guard canOperate, info?.retains(id) == true else { return }
        perform { model, lease, flag in
            let page = try await model.readPage(lease, .page(id), expected: id, flag: flag)
            try lease.validate(page.info, expected: model.info)
            guard !model.closed, model.session === lease else { throw AtlasProjectBrowserError.canceled }
            model.accept(page)
        }
    }
    func reload() {
        perform { model, lease, _ in
            model.notice = await model.recover(lease) ? "Reloaded the latest retained page without advancing discovery."
                : "The latest project page is unavailable. Refresh the project to start a new discovery."
        }
    }
    func stop() {
        guard !closed else { return }
        if busy {
            if let pendingSession {
                flag?.cancel(); pendingSession.cancel()
                notice = "Stopping folder navigation; the previous file page remains available."
                return
            }
            stopRequested = true; flag?.cancel(); session?.cancel()
            notice = "Stopping after entered project work drains…"
            return
        }
        guard info?.more == true else { return }
        perform { model, lease, flag in
            do {
                let info = try await model.run(lease, .stop, flag: flag) {
                    try AtlasProjectBrowserInfo.decode($0, owner: lease.owner, command: "stop")
                }
                try lease.validate(info, expected: model.info)
                guard !model.closed, model.session === lease else { throw AtlasProjectBrowserError.canceled }
                model.info = info
                model.notice = "Discovery paused. Retained pages remain readable; Continue resumes from this cursor."
            } catch {
                _ = await model.recover(lease); model.notice = Self.message(error)
            }
        }
    }
    /// The discovery page selects the initial reading strategy. If a formerly
    /// small file grew, only the engine's actual capture-size refusal may fall
    /// back to live ranges. The host still verifies its current grant and row.
    func openForReading(_ file: AtlasProjectBrowserFile, from page: AtlasProjectBrowserPage,
        allowRanges: Bool, readerTransport: AtlasReaderTransport, search: AtlasReaderSearchTransport? = nil,
        outline: AtlasReaderOutlineTransport? = nil, document: AtlasReaderDocumentTransport? = nil) async throws -> AtlasProjectFileOpening {
        try Task.checkCancellation()
        guard let accepted = currentFile(file, from: page) else { throw AtlasProjectBrowserError.stale }
        if allowRanges && accepted.observedBytes > AtlasReaderLimits.captureBytes { return .readRanges(accepted) }
        do {
            let capture = try await openFile(accepted, from: page, readerTransport: readerTransport,
                search: search, outline: outline, document: document)
            return .captured(capture)
        } catch AtlasProjectBrowserError.engine("CLI_INPUT_LIMIT") where allowRanges {
            try Task.checkCancellation()
            guard let current = currentFile(accepted, from: page) else { throw AtlasProjectBrowserError.stale }
            return .readRanges(current)
        }
    }

    /// Both actions rediscover and capture the current row under this catalog's policy.
    /// Opening a changed version uses the capture's first page and never borrows an old offset.
    func openSavedFile(_ rawPath: [UInt8], destination: AtlasSavedFileOpening, readerTransport: AtlasReaderTransport,
        search: AtlasReaderSearchTransport? = nil, outline: AtlasReaderOutlineTransport? = nil,
        document: AtlasReaderDocumentTransport? = nil) async throws -> AtlasProjectBrowserCapture {
        let (file, page) = try await locateSavedFile(rawPath)
        let capture = try await openFile(file, from: page, readerTransport: readerTransport,
            search: search, outline: outline, document: document)
        do {
            try Task.checkCancellation()
            if case let .verifiedPage(digest, offset) = destination {
                try await capture.reader.restoreReadingPlace(digest: digest, offset: offset)
            }
            return capture
        } catch { capture.reader.close(); throw error }
    }

    /// A private catalog for restoring a place can discard pages as it walks.
    /// It uses the same raw filenames and retained-row admission as Project Files.
    func locateSavedFile(_ rawPath: [UInt8]) async throws -> (AtlasProjectBrowserFile, AtlasProjectBrowserPage) {
        guard canOperate, let lease = session, directory.containsFile(rawPath) else { throw AtlasProjectBrowserError.stale }
        let flag = AtlasSearchCancellation()
        self.flag = flag; busy = true
        defer { finish() }
        return try await withTaskCancellationHandler(operation: {
            for step in 0..<256 {
                try Task.checkCancellation()
                guard !closed, !flag.isCanceled, session === lease, let current = page else {
                    throw AtlasProjectBrowserError.canceled
                }
                if let file = current.files.first(where: { $0.rawPath == rawPath }) { return (file, current) }
                guard current.info.more else {
                    throw AtlasReaderError.engine(current.info.complete && current.info.omissionCount == 0
                        ? "SAVED_READER_UNAVAILABLE" : "SAVED_READER_SCAN_LIMIT")
                }
                guard step < 255, current.info.latest < UInt64.max else { break }
                let next = try await readPage(lease, .advance(after: current.info.latest),
                    expected: current.info.latest + 1, flag: flag)
                try lease.validate(next.info, expected: current.info)
                guard !closed, !flag.isCanceled, session === lease else { throw AtlasProjectBrowserError.canceled }
                accept(next)
            }
            throw AtlasReaderError.engine("SAVED_READER_SCAN_LIMIT")
        }, onCancel: { flag.cancel(); lease.cancel() })
    }

    func openFile(_ file: AtlasProjectBrowserFile, from page: AtlasProjectBrowserPage,
        readerTransport: AtlasReaderTransport, search: AtlasReaderSearchTransport? = nil,
        outline: AtlasReaderOutlineTransport? = nil, document: AtlasReaderDocumentTransport? = nil) async throws -> AtlasProjectBrowserCapture {
        guard currentFile(file, from: page) != nil, let lease = session, let domain = transport.readerDomain,
              readerTransport.comparison?.domain == domain else {
            throw AtlasProjectBrowserError.stale
        }
        try Task.checkCancellation()
        let flag = AtlasSearchCancellation(); self.flag = flag; busy = true
        let reader = AtlasPagedReaderModel(transport: readerTransport, search: search, outline: outline, document: document)
        defer { finish() }
        do {
            return try await withTaskCancellationHandler(operation: {
                let receipt = AtlasProjectBrowserReceiptBox()
                let imageSource = Self.imageSource(root: root, rawPath: file.rawPath)
                try await reader.openRetained(registryDomain: domain, accessLease: lease.retainedAccessLease) { destination in
                    guard !flag.isCanceled else { throw AtlasProjectBrowserError.canceled }
                    return try withExtendedLifetime(lease) {
                        let admitted = try AtlasProjectBrowserReceipt.decode(lease.transport.run(lease.owner,
                            .openReader(reader: destination, page: page.id, file: file.id, bytes: AtlasReaderLimits.captureBytes)),
                            owner: lease.owner, page: page.id, file: file, destination: destination, scope: page.info.scope,
                            discoveryPolicy: lease.discoveryPolicy, legacyDefault: lease.legacyPolicy)
                        try receipt.set(admitted)
                        return AtlasReaderRetainedInitialization(info: admitted.info, initialOriginalOffset: 0,
                            imageSource: imageSource)
                    }
                }
                try Task.checkCancellation()
                guard !closed, !flag.isCanceled, session === lease else { throw AtlasProjectBrowserError.canceled }
                let accepted = try receipt.accepted()
                try accepted.validate(reader.page)
                guard let digest = accepted.info.captureSHA256 else { throw AtlasProjectBrowserError.invalidResponse }
                notice = "Opened a new source capture from the selected file. Its reader survives page eviction and project closure."
                return AtlasProjectBrowserCapture(file: file, reader: reader, catalogOwner: lease.owner,
                    pageID: page.id, captureSHA256: digest)
            }, onCancel: { flag.cancel(); lease.cancel() })
        } catch {
            reader.close()
            let failure: Error = closed || flag.isCanceled || Task.isCancelled ? AtlasProjectBrowserError.canceled : error
            notice = Self.message(failure); throw failure
        }
    }
    func openDocumentLink(_ target: AtlasReaderDocumentLinkTarget, from origin: AtlasProjectBrowserCapture,
        readerTransport: AtlasReaderTransport, search: AtlasReaderSearchTransport? = nil,
        outline: AtlasReaderOutlineTransport? = nil, document: AtlasReaderDocumentTransport? = nil) async throws -> AtlasProjectBrowserCapture {
        guard canOperate, let lease = session, let info, let domain = transport.readerDomain,
              readerTransport.comparison?.domain == domain, origin.reader.retainedRegistryDomain == domain,
              origin.catalogOwner == lease.owner, info.owner == lease.owner,
              target.link.kind == .local, origin.reader.documentPreview.allows(target),
              let identity = origin.reader.page?.identity, identity.matches(target.inventory.identity),
              identity.pathBytes == origin.file.rawPath else { throw AtlasProjectBrowserError.stale }
        try Task.checkCancellation()
        let source = AtlasProjectBrowserLinkOrigin(catalog: lease.owner, page: origin.pageID,
            file: origin.file.id, identity: identity, digest: origin.captureSHA256, verifiesCurrentSource: false)
        return try await captureDocumentLink(target, from: origin.reader, source: source, lease: lease,
            readerTransport: readerTransport, search: search, outline: outline, document: document) { destination in
                lease.transport.run(lease.owner, .openDocumentLink(origin: source.identity.owner,
                    destination: destination, page: source.page, file: source.file,
                    generation: target.inventory.generation, link: target.link.id, bytes: AtlasReaderLimits.captureBytes))
            }
    }
    /// A retained reader can outlive the catalog that originally opened it.
    /// Its page/file receipt must never be replayed against a refreshed catalog.
    /// Crossing that boundary requires the existing exact-current-source proof;
    /// the original capture stays readable if that proof fails or is unavailable.
    func openRetainedDocumentLink(_ target: AtlasReaderDocumentLinkTarget, from origin: AtlasProjectBrowserCapture,
        readerTransport: AtlasReaderTransport, search: AtlasReaderSearchTransport? = nil,
        outline: AtlasReaderOutlineTransport? = nil, document: AtlasReaderDocumentTransport? = nil) async throws -> AtlasProjectBrowserCapture {
        if origin.catalogOwner == info?.owner {
            return try await openDocumentLink(target, from: origin, readerTransport: readerTransport,
                search: search, outline: outline, document: document)
        }
        return try await openVerifiedDocumentLink(target, from: origin.reader, readerTransport: readerTransport,
            search: search, outline: outline, document: document)
    }
    /// A displayed, pinned or search capture has no catalog receipt. On this
    /// explicit action the service reads its normalized path under the active
    /// project grant and compares exact bytes before resolving the captured
    /// link. A label or equal filename alone never authorizes navigation.
    func openVerifiedDocumentLink(_ target: AtlasReaderDocumentLinkTarget, from origin: AtlasPagedReaderModel,
        readerTransport: AtlasReaderTransport, search: AtlasReaderSearchTransport? = nil,
        outline: AtlasReaderOutlineTransport? = nil, document: AtlasReaderDocumentTransport? = nil) async throws -> AtlasProjectBrowserCapture {
        guard let verify = transport.verifiedDocumentLink else { throw AtlasProjectBrowserError.unavailable }
        guard canOperate, let lease = session, let info, let domain = transport.readerDomain,
              readerTransport.comparison?.domain == domain, origin.retainedRegistryDomain == domain,
              info.owner == lease.owner, target.link.kind == .local, origin.documentPreview.allows(target),
              let identity = origin.page?.identity, identity.matches(target.inventory.identity),
              let digest = origin.retainedCaptureSHA256 else { throw AtlasProjectBrowserError.stale }
        let source = AtlasProjectBrowserLinkOrigin(catalog: lease.owner, page: 0, file: 0,
            identity: identity, digest: digest, verifiesCurrentSource: true)
        return try await captureDocumentLink(target, from: origin, source: source, lease: lease,
            readerTransport: readerTransport, search: search, outline: outline, document: document) { destination in
                verify(lease.owner, source.identity.owner, destination, target.inventory.generation,
                    target.link.id, AtlasReaderLimits.captureBytes)
            }
    }
    private func captureDocumentLink(_ target: AtlasReaderDocumentLinkTarget, from origin: AtlasPagedReaderModel,
        source: AtlasProjectBrowserLinkOrigin, lease: AtlasProjectBrowserSession,
        readerTransport: AtlasReaderTransport, search: AtlasReaderSearchTransport?,
        outline: AtlasReaderOutlineTransport?, document: AtlasReaderDocumentTransport?,
        initialize: @escaping @Sendable (UInt64) -> String?) async throws -> AtlasProjectBrowserCapture {
        try Task.checkCancellation()
        guard canOperate, session === lease, let scope = info?.scope, let domain = transport.readerDomain,
              origin.page?.identity.matches(source.identity) == true,
              origin.retainedCaptureSHA256 == source.digest,
              origin.documentPreview.allows(target) else { throw AtlasProjectBrowserError.stale }
        let flag = AtlasSearchCancellation(); self.flag = flag; busy = true
        let reader = AtlasPagedReaderModel(transport: readerTransport, search: search, outline: outline, document: document)
        let imageRoot = root
        defer { finish() }
        do {
            return try await withTaskCancellationHandler(operation: {
                let receipt = AtlasProjectBrowserLinkReceiptBox()
                try await reader.openRetained(registryDomain: domain, accessLease: lease.retainedAccessLease) { destination in
                    guard !flag.isCanceled else { throw AtlasProjectBrowserError.canceled }
                    return try withExtendedLifetime(lease) {
                        let admitted = try AtlasProjectBrowserLinkReceipt.decode(initialize(destination),
                            source: source, target: target, destination: destination,
                            scope: scope, discoveryPolicy: lease.discoveryPolicy, legacyDefault: lease.legacyPolicy)
                        try receipt.set(admitted)
                        return AtlasReaderRetainedInitialization(info: admitted.capture.info,
                            initialOriginalOffset: admitted.capture.initialOriginalOffset,
                            imageSource: Self.imageSource(root: imageRoot, rawPath: admitted.file.rawPath))
                    }
                }
                try Task.checkCancellation()
                guard !closed, !flag.isCanceled, session === lease,
                      origin.page?.identity.matches(source.identity) == true,
                      origin.retainedCaptureSHA256 == source.digest,
                      origin.documentPreview.allows(target) else { throw AtlasProjectBrowserError.canceled }
                let accepted = try receipt.accepted()
                try accepted.capture.validate(reader.page)
                guard let digest = accepted.capture.info.captureSHA256 else { throw AtlasProjectBrowserError.invalidResponse }
                notice = source.verifiesCurrentSource
                    ? "Verified this capture against the current project file and opened the linked file as a new capture. The originating reader remains available."
                    : "Opened the linked project file as a new capture. The originating reader remains available."
                return AtlasProjectBrowserCapture(file: accepted.file, reader: reader, catalogOwner: lease.owner,
                    pageID: accepted.page, captureSHA256: digest, fragment: accepted.fragment)
            }, onCancel: { flag.cancel(); lease.cancel() })
        } catch {
            reader.close()
            let failure: Error = closed || flag.isCanceled || Task.isCancelled ? AtlasProjectBrowserError.canceled : error
            notice = Self.message(failure); throw failure
        }
    }
    /// Preserve the verified raw spelling. Non-UTF8 filenames still open as
    /// captured source, but cannot enter the UTF8-only local-image boundary.
    private nonisolated static func imageSource(root: String, rawPath: [UInt8]) -> AtlasDocumentImageSource? {
        guard let path = String(bytes: rawPath, encoding: .utf8),
              path.utf8.elementsEqual(rawPath) else { return nil }
        return try? AtlasDocumentImageSource(root: root, relativePath: path)
    }
    func close() {
        guard !closed else { return }
        closed = true; stopRequested = false; flag?.cancel(); session?.cancel(); pendingSession?.cancel(); task?.cancel()
        info = nil; page = nil
        if !busy { session = nil; pendingSession = nil; pendingDirectory = nil }
    }
    private func accept(_ page: AtlasProjectBrowserPage) {
        self.page = page; info = page.info
        let subject = directory.isProject ? "Project" : "Folder"
        notice = page.info.more ? "\(subject) page ready. Continue discovers the next bounded batch."
            : (page.info.complete ? "\(subject) discovery finished for this policy." : "\(subject) discovery finished with omissions; inspect the coverage counts.")
        notice += " " + page.info.policy.summary
    }
    private func recover(_ lease: AtlasProjectBrowserSession) async -> Bool {
        guard !closed, session === lease else { return false }
        let recovery = AtlasSearchCancellation()
        do {
            let info = try await run(lease, .info, flag: recovery) {
                try AtlasProjectBrowserInfo.decode($0, owner: lease.owner)
            }
            try lease.validate(info, expected: self.info)
            let page = try await readPage(lease, .page(info.latest), expected: info.latest, flag: recovery)
            try lease.validate(page.info, expected: info)
            guard !closed, session === lease else { return false }
            accept(page); return true
        } catch {
            if !closed, session === lease { info = nil; page = nil }
            return false
        }
    }
    private func readPage(_ lease: AtlasProjectBrowserSession, _ request: AtlasProjectBrowserRequest,
        expected: UInt64, flag: AtlasSearchCancellation) async throws -> AtlasProjectBrowserPage {
        try await run(lease, request, flag: flag) {
            try AtlasProjectBrowserPage.decode($0, owner: lease.owner, page: expected)
        }
    }
    /// Retire the wire response on the same bounded worker as the native call.
    /// The interaction thread only receives a validated page or status.
    private func run<Value: Sendable>(_ lease: AtlasProjectBrowserSession, _ request: AtlasProjectBrowserRequest,
        flag: AtlasSearchCancellation, decode: @escaping @Sendable (String?) throws -> Value) async throws -> Value {
        try await io.perform(cancellation: flag, keepingAlive: [lease]) {
            let response = try lease.response(to: request)
            guard !flag.isCanceled else { throw AtlasProjectBrowserError.canceled }
            return try decode(response)
        }
    }
    private func perform(_ work: @escaping @MainActor (AtlasProjectBrowserModel, AtlasProjectBrowserSession, AtlasSearchCancellation) async throws -> Void) {
        guard !busy, !closed, let lease = session else { return }
        let flag = AtlasSearchCancellation(); self.flag = flag; busy = true
        task = Task {
            do { try await work(self, lease, flag) }
            catch { notice = Self.message(error) }
            finish()
        }
    }
    private func finish() {
        busy = false; flag = nil; task = nil
        if closed { session = nil }
        else if stopRequested { stopRequested = false; stop() }
    }
    private static func message(_ error: Error) -> String {
        if let error = error as? AtlasProjectBrowserError { return error.message }
        if let error = error as? AtlasReaderError { return error.message }
        if error is CancellationError { return AtlasProjectBrowserError.canceled.message }
        if let error = error as? AtlasProjectIOError, case .canceled = error { return AtlasProjectBrowserError.canceled.message }
        return AtlasProjectBrowserError.invalidResponse.message
    }
}
