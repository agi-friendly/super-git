import Darwin
import Foundation

enum RepositoryBrowse {
    case all, favorites, recent, tabs
}

// Add Folders reports one outcome per user choice, even when several
// selections resolve to the same checkout. Only the catalog is persisted.
struct FolderResult {
    let path: String
    let selected: String?
    let reason: String
    let existing: Bool
}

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
    var favorites: [String]?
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
    var results = [FolderResult]()

    init(state: RepoManagerState, known: [Location], requested: [String], adding: Bool) {
        entries = state.entries
        let trusted = state.locations + known
        var checked = Set<Data>()
        if adding {
            for path in requested {
                // A previously verified sibling needs an outcome of its own,
                // but the same Git worktree list need not be requested twice.
                let outcome = register(path, trusted: trusted, exact: false, checked: &checked)
                results.append(outcome)
                if let selected = outcome.selected { reveal = selected }
                else { refused += 1 }
            }
            return
        }

        // A refresh is a snapshot of known roots, not another registration.
        // Skip siblings already verified by the same Git family read.
        let paths = requested + trusted.map(\.path) + entries.map { $0.location.path }
        for i in entries.indices { entries[i].available = false }
        for path in paths where checked.insert(Data(path.utf8)).inserted {
            let outcome = register(path, trusted: trusted, exact: true, checked: &checked)
            guard outcome.selected == nil else { continue }
            refused += 1
            // Keep disconnected shortcuts on refresh only.
            guard !entries.contains(where: { $0.location.path.utf8.elementsEqual(path.utf8) }) else { continue }
            let prior = trusted.first { $0.path.utf8.elementsEqual(path.utf8) }
            let name = URL(fileURLWithPath: path).lastPathComponent
            let place = prior ?? Location(path: path, family: "", gitDir: "", name: name,
                                          branch: "Unknown", instance: nil)
            entries.append(RepoEntry(location: place, main: prior == nil || place.gitDir == path + "/.git",
                                     available: false))
        }
    }

    private mutating func register(_ path: String, trusted: [Location], exact: Bool,
                                   checked: inout Set<Data>) -> FolderResult {
        func rejected(_ reason: String) -> FolderResult {
            FolderResult(path: path, selected: nil, reason: reason, existing: false)
        }

        guard path.hasPrefix("/"), !path.utf8.contains(0) else {
            return rejected("Choose a valid absolute folder path.")
        }
        guard !Self.administrative(path) else {
            return rejected("Git administrative folder. Choose the working folder.")
        }
        let requested = exact ? path : RepoManagerState.shortcut(path)
        if !exact, checked.contains(Data(requested.utf8)),
           let prior = entries.first(where: { $0.location.path.utf8.elementsEqual(requested.utf8) }), prior.available {
            return FolderResult(path: path, selected: prior.location.path, reason: "Already registered.", existing: true)
        }
        let result: Response
        do {
            result = try Bridge.send(Query(path: path), to: "desktop-catalog")
        } catch {
            markUnavailable(requested)
            return rejected(Self.reason(for: error))
        }
        let selected = result.selected
        let group = result.entries.map(\.entry)
        // A missing nested checkout can resolve to a parent repository.
        // Only a new subfolder selection may resolve to a different root.
        if !selected.utf8.elementsEqual(requested.utf8),
           exact || trusted.contains(where: { $0.path.utf8.elementsEqual(requested.utf8) }) ||
            entries.contains(where: { $0.location.path.utf8.elementsEqual(requested.utf8) }) {
            markUnavailable(requested)
            return rejected("Checkout identity changed. The original registration was kept.")
        }
        guard !Self.administrative(selected),
              let entry = group.first(where: { $0.location.path.utf8.elementsEqual(selected.utf8) }),
              entry.available, Trial.demoRoot.map({ selected.hasPrefix($0.path + "/") }) ?? true else {
            markUnavailable(requested)
            return rejected("Cannot verify this working folder. Choose the original checkout.")
        }
        guard accepts(entry, trusted: trusted) else {
            markUnavailable(selected)
            return rejected("Checkout identity changed. The original registration was kept.")
        }
        let existing = entries.contains { $0.location.sameWorktree(as: entry.location) }
        for row in group {
            let key = row.location.path
            if Self.administrative(key) { continue }
            if let root = Trial.demoRoot, !key.hasPrefix(root.path + "/") { continue }
            if merge(row, trusted: trusted) { checked.insert(Data(key.utf8)) }
        }
        return FolderResult(path: path, selected: selected, reason: existing ? "Already registered." : "Registered.",
                            existing: existing)
    }

    private static func administrative(_ path: String) -> Bool {
        path.split(separator: "/").contains { $0.lowercased() == ".git" }
    }

    private static func reason(for error: Error) -> String {
        // Raw Git diagnostics can contain private paths or configuration.
        let message = (error as? ReaderError)?.message ?? ""
        if message.hasPrefix("path does not exist:") { return "Folder unavailable. Reconnect the original checkout." }
        if message.hasPrefix("path is not a directory:") { return "Choose a folder containing a Git checkout." }
        if message.contains("must be run in a work tree") { return "Choose a working checkout with local files." }
        if message.contains("--show-toplevel") || message.localizedCaseInsensitiveContains("not a git repository") {
            return "Choose the Git checkout itself. Subfolders are not scanned."
        }
        return "Could not verify this checkout. Check access to the folder and its Git metadata."
    }

    private mutating func markUnavailable(_ path: String) {
        if let i = entries.firstIndex(where: { $0.location.path.utf8.elementsEqual(path.utf8) }) {
            entries[i].available = false
        }
    }

    private func accepts(_ row: RepoEntry, trusted: [Location]) -> Bool {
        let place = row.location
        // Include entries just discovered during this batch. A disconnected
        // sibling may have a known family but no verified admin path yet.
        if let prior = entries.first(where: { $0.location.path.utf8.elementsEqual(place.path.utf8) })?.location {
            if !prior.gitDir.isEmpty && !place.sameWorktree(as: prior) { return false }
            if !prior.family.isEmpty && (place.family != prior.family || place.instance != prior.instance) { return false }
        }
        return trusted.filter { $0.path.utf8.elementsEqual(place.path.utf8) }
            .allSatisfy { place.sameWorktree(as: $0) }
    }

    private mutating func merge(_ row: RepoEntry, trusted: [Location]) -> Bool {
        let existing = entries.firstIndex { $0.location.path.utf8.elementsEqual(row.location.path.utf8) }
        if !accepts(row, trusted: trusted) {
            if let existing { entries[existing].available = false }
            return false
        }
        if let existing { entries[existing] = row } else { entries.append(row) }
        return row.available
    }
}
