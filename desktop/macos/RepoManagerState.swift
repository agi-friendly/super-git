import Darwin
import Foundation

struct RepoEntry: Codable, Equatable {
    var location: Location
    var main: Bool
    var available: Bool
}

struct RepoSpace: Codable {
    var id = UUID()
    var name: String
    var paths: [String]
    var lastViewed: String?

    var destination: String? {
        if let lastViewed, paths.containsPath(lastViewed) { return lastViewed }
        return paths.first
    }
}

extension Array where Element == String {
    // Swift String equality can merge two distinct filesystem byte sequences.
    func indexOfPath(_ path: String) -> Int? {
        firstIndex { $0.utf8.elementsEqual(path.utf8) }
    }

    func containsPath(_ path: String) -> Bool { indexOfPath(path) != nil }

    func samePaths(_ other: [String]) -> Bool {
        elementsEqual(other) { $0.utf8.elementsEqual($1.utf8) }
    }
}

struct RepoManagerState: Codable {
    static let limit = 32

    // Foundation may decompose Korean folder names, whereas the Git reader
    // uses the filesystem spelling. Never normalize by text alone or follow a
    // moved shortcut to a different path. Registered identities stay exact.
    static func shortcut(_ path: String) -> String {
        guard !path.utf8.allSatisfy({ $0 < 128 }), !path.utf8.contains(0),
              let bytes = realpath(path, nil) else { return path }
        defer { free(bytes) }
        guard let actual = String(validatingUTF8: bytes), actual == path else { return path }
        return actual
    }

    var version = 1
    var entries = [RepoEntry]()
    var spaces = [RepoSpace]()
    var active: UUID?
    var viewing: String?

    var locations: [Location] { entries.map(\.location).filter { !$0.gitDir.isEmpty } }
    var current: RepoSpace? { spaces.first { $0.id == active } }

    func entry(_ path: String) -> RepoEntry? {
        entries.first { $0.location.path.utf8.elementsEqual(path.utf8) }
    }

    func title(for place: Location) -> String {
        let matches = locations.filter { $0.folder == place.folder }
        guard matches.count > 1 else { return place.title }
        let parent = URL(fileURLWithPath: place.path).deletingLastPathComponent().lastPathComponent
        let duplicate = matches.filter {
            URL(fileURLWithPath: $0.path).deletingLastPathComponent().lastPathComponent == parent
        }.count > 1
        let label = parent + "/" + place.folder
        return label + "    ·    " + place.branch + (duplicate ? "    " + place.shortIdentity : "")
    }

    mutating func remember(_ path: String?) {
        viewing = path
        guard let path, let i = spaces.firstIndex(where: { $0.id == active }),
              spaces[i].paths.containsPath(path) else { return }
        // A reading cursor is independent of changes to the saved membership.
        spaces[i].lastViewed = path
    }

    func validate(tabs: [String]) throws {
        func valid(_ paths: [String]) -> Bool {
            paths.allSatisfy { $0.hasPrefix("/") && !$0.utf8.contains(0) } &&
            Set(paths.map { Data($0.utf8) }).count == paths.count
        }
        guard version == 1, valid(entries.map { $0.location.path }),
              valid(tabs), tabs.count <= Self.limit,
              active == nil || current != nil, viewing?.hasPrefix("/") != false,
              Set(spaces.map(\.id)).count == spaces.count,
              spaces.allSatisfy({ !$0.name.isEmpty && !$0.paths.isEmpty &&
                  $0.paths.count <= Self.limit && valid($0.paths) }) else {
            throw ReaderError(message: "Invalid Repo Manager state. Your existing session was preserved.")
        }
    }
}

// The catalog is a list of trusted locations. A new checkout at an old path
// cannot inherit its saved membership, tab, draft or permission to write.
struct RepoCatalog {
    private struct Query: Encodable { let path: String }
    private struct Response: Decodable {
        struct Row: Decodable {
            let path, gitDir, family, instance, name, branch: String
            let main, available: Bool

            var entry: RepoEntry {
                let place = Location(path: path, family: family, gitDir: gitDir, name: name,
                                     branch: branch, instance: instance)
                return RepoEntry(location: place, main: main, available: available)
            }
        }
        let selected: String
        let entries: [Row]
    }

    var entries: [RepoEntry]
    var reveal: String?
    var refused = 0

    init(state: RepoManagerState, known: [Location], requested: [String], adding: Bool) {
        entries = state.entries
        let trusted = state.locations + known
        var checked = Set<Data>()
        let paths = adding ? requested : requested + trusted.map(\.path) + entries.map { $0.location.path }
        if !adding {
            for i in entries.indices { entries[i].available = false }
        }

        for path in paths {
            if !checked.insert(Data(path.utf8)).inserted {
                if adding { reveal = path }
                continue
            }
            do {
                let result: Response = try Bridge.send(Query(path: path), to: "desktop-catalog")
                let group = result.entries.map(\.entry)
                guard adding || result.selected.utf8.elementsEqual(path.utf8),
                      let selected = group.first(where: { $0.location.path.utf8.elementsEqual(result.selected.utf8) }),
                      selected.available, accepts(selected, trusted: trusted) else {
                    throw ReaderError(message: "This checkout could not be verified.")
                }
                for row in group {
                    let key = row.location.path
                    if row.available { checked.insert(Data(key.utf8)) }
                    if let root = Trial.demoRoot, !key.hasPrefix(root.path + "/") { continue }
                    merge(row, trusted: trusted)
                }
                if adding { reveal = result.selected }
            } catch {
                refused += 1
                if let i = entries.firstIndex(where: { $0.location.path.utf8.elementsEqual(path.utf8) }) {
                    entries[i].available = false
                }
                // Retain a disconnected shortcut, but never register an invalid
                // new folder merely because a user tried to add it.
                if !adding, !entries.contains(where: { $0.location.path.utf8.elementsEqual(path.utf8) }) {
                    let prior = trusted.first { $0.path.utf8.elementsEqual(path.utf8) }
                    let name = URL(fileURLWithPath: path).lastPathComponent
                    let place = prior ?? Location(path: path, family: "", gitDir: "", name: name,
                                                  branch: "Unknown", instance: nil)
                    entries.append(RepoEntry(location: place, main: prior == nil || place.gitDir == path + "/.git",
                                             available: false))
                }
            }
        }
    }

    private func accepts(_ row: RepoEntry, trusted: [Location]) -> Bool {
        trusted.filter { $0.path.utf8.elementsEqual(row.location.path.utf8) }
            .allSatisfy { row.location.sameWorktree(as: $0) }
    }

    private mutating func merge(_ row: RepoEntry, trusted: [Location]) {
        let existing = entries.firstIndex { $0.location.path.utf8.elementsEqual(row.location.path.utf8) }
        if !accepts(row, trusted: trusted) {
            if let existing { entries[existing].available = false }
            return
        }
        if let existing { entries[existing] = row } else { entries.append(row) }
    }
}
