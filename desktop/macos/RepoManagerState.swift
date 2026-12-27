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
    var searchRoot: ScanRoot?
}

struct RepoEntry: Codable, Equatable {
    var location: Location
    var main: Bool
    var available: Bool
    var discoveredIn: ScanRoot?
    // Only an explicitly reviewed checkout carries this local snapshot.
    // Neither the settings themselves nor a family-wide grant are stored.
    var reviewProof: String?
    var member: FamilyMember?
}

// A replacement clone may occupy the same path and share the same commits.
// Keep the display preference independent of paths, branches and Git names.
struct RepositoryAlias: Codable {
    let family: String
    let instance: String
    let name: String

    func matches(_ place: Location) -> Bool {
        family == place.family && instance == place.instance
    }

    static func normalized(_ text: String?) throws -> String? {
        guard let text else { return nil }
        let value = text.trimmingCharacters(in: .whitespaces)
        guard value.count <= 64, value.utf8.count <= 512,
              text.rangeOfCharacter(from: CharacterSet.controlCharacters.union(.newlines)) == nil else {
            throw ReaderError(message: "Use up to 64 characters on one line.")
        }
        return value.isEmpty ? nil : value
    }
}

extension Location {
    var canAlias: Bool {
        !family.isEmpty && instance?.isEmpty == false && !gitDir.isEmpty
    }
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
    var aliases: [RepositoryAlias]?
    var trackedFamilies: [TrackedFamily]?
    var pathOrder: Bool?
    // A family read can rediscover an intentionally hidden sibling. Keep
    // its identity out of the catalog until an explicit registration.
    var forgotten: [Location]?

    func isForgotten(_ path: String) -> Bool {
        forgotten?.contains { $0.path.utf8.elementsEqual(path.utf8) } == true
    }

    mutating func moveFamily(_ from: String, relativeTo destination: String, after: Bool) -> Bool {
        guard pathOrder != true, let source = entry(from), let target = entry(destination),
              source.main, target.main, source.location.family != target.location.family,
              !source.location.family.isEmpty, !target.location.family.isEmpty else { return false }
        func belongs(_ row: RepoEntry, to family: RepoEntry) -> Bool {
            row.location.family == family.location.family && row.location.instance == family.location.instance
        }
        let moved = entries.filter { belongs($0, to: source) }
        var remaining = entries.filter { !belongs($0, to: source) }
        // A linked entry may have been registered long after its parent.
        // The main row anchors the family's position in Manual view.
        guard let index = remaining.firstIndex(where: { $0.main && belongs($0, to: target) }) else { return false }
        remaining.insert(contentsOf: moved, at: after ? index + 1 : index)
        entries = remaining
        return true
    }

    var scanRoots: [ScanRoot]?
    var spaces = [RepoSpace]()
    var active: UUID?
    var viewing: String?

    var locations: [Location] { entries.map(\.location).filter { !$0.gitDir.isEmpty } }
    var current: RepoSpace? { spaces.first { $0.id == active } }

    func entry(_ path: String) -> RepoEntry? {
        entries.first { $0.location.path.utf8.elementsEqual(path.utf8) }
    }

    func alias(for place: Location) -> String? {
        guard place.canAlias else { return nil }
        return aliases?.first { $0.matches(place) }?.name
    }

    mutating func setAlias(_ text: String?, for place: Location) throws {
        guard place.canAlias, let instance = place.instance,
              entry(place.path).map({ $0.available && $0.location.sameWorktree(as: place) }) != false else {
            throw ReaderError(message: "Verify the original checkout in Repo Manager before changing its alias.")
        }
        let name = try RepositoryAlias.normalized(text)
        var items = aliases ?? []
        items.removeAll { $0.matches(place) }
        if let name { items.append(RepositoryAlias(family: place.family, instance: instance, name: name)) }
        aliases = items.isEmpty ? nil : items
    }

    func displayFolder(for place: Location) -> String {
        guard let alias = alias(for: place) else { return place.folder }
        let folder = distinctFolder(for: place)
        return alias + "  ·  " + (folder?.name ?? place.folder) + (folder?.suffix ?? "")
    }

    func title(for place: Location) -> String {
        let prefix = alias(for: place).map { $0 + "    ·    " } ?? ""
        guard let folder = distinctFolder(for: place) else { return prefix + place.title }
        return prefix + folder.name + "    ·    " + place.branch + folder.suffix
    }

    // Even equal aliases must leave the actual checkout distinguishable.
    // Prefix duplicate folder names with the parent, then use the short ID
    // if both the folder and its immediate parent match.
    private func distinctFolder(for place: Location) -> (name: String, suffix: String)? {
        let folder = place.folder
        let matches = locations.filter { $0.folder == folder }
        guard matches.count > 1 else { return nil }
        let parent = URL(fileURLWithPath: place.path, isDirectory: true).deletingLastPathComponent().lastPathComponent
        let duplicate = matches.filter {
            URL(fileURLWithPath: $0.path, isDirectory: true).deletingLastPathComponent().lastPathComponent == parent
        }.count > 1
        return (parent + "/" + place.folder, duplicate ? "    " + place.shortIdentity : "")
    }

    mutating func remember(_ path: String?) {
        viewing = path
        guard let path, let i = spaces.firstIndex(where: { $0.id == active }),
              spaces[i].paths.containsPath(path) else { return }
        // A reading cursor is independent of changes to the saved membership.
        spaces[i].lastViewed = path
    }

    func validate(tabs: [String]) throws {
        try validateFamilies()
        func valid(_ paths: [String]) -> Bool {
            paths.allSatisfy { $0.hasPrefix("/") && !$0.utf8.contains(0) } &&
            Set(paths.map { Data($0.utf8) }).count == paths.count
        }
        var seen = Set<[String]>()
        for alias in aliases ?? [] {
            guard !alias.family.isEmpty, !alias.instance.isEmpty,
                  seen.insert([alias.family, alias.instance]).inserted,
                  try RepositoryAlias.normalized(alias.name) == alias.name else {
                throw ReaderError(message: "Invalid repository alias. Your existing session was preserved.")
            }
        }
        let roots = scanRoots ?? []
        let hidden = (forgotten ?? []).map(\.path)
        guard valid(hidden), !entries.contains(where: { hidden.containsPath($0.location.path) }),
              roots.count <= Self.limit, valid(roots.map(\.path)),
              roots.allSatisfy({ !$0.identity.isEmpty && $0.path != "/" }),
              entries.allSatisfy({ $0.discoveredIn.map(roots.contains) != false &&
                  ($0.reviewProof == nil || $0.discoveredIn != nil) }),
              version == 1, valid(entries.map { $0.location.path }),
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
    struct Response: Decodable {
        struct Row: Decodable {
            let path, gitDir, family, instance, name, branch, memberId: String
            let main, available: Bool

            var entry: RepoEntry {
                let place = Location(path: path, family: family, gitDir: gitDir, name: name,
                                     branch: branch, instance: instance, memberId: memberId.isEmpty ? nil : memberId)
                return RepoEntry(location: place, main: main, available: available)
            }
        }
        let selected: String
        let entries: [Row]
        let proof: String?
        let needsReview: Bool?
    }

    var entries: [RepoEntry]
    var reveal: String?
    var refused = 0
    var familyWarnings = [String]()
    var results = [FolderResult]()
    private let refresh: ScanControl?
    private let tracked: [TrackedFamily]
    private let excluded: Set<Data>

    init(state: RepoManagerState, known: [Location], requested: [String], adding: Bool,
         refresh: ScanControl? = nil) {
        self.refresh = refresh
        tracked = state.trackedFamilies ?? []
        entries = state.entries
        excluded = Set((state.forgotten ?? []).map { Data($0.path.utf8) })
        let trusted = state.locations + known
        var checked = Set<Data>()
        if adding {
            for path in requested {
                // A previously verified sibling needs an outcome of its own,
                // but the same Git worktree list need not be requested twice.
                let outcome = add(path, trusted: trusted, checked: &checked)
                results.append(outcome)
                if let selected = outcome.selected { reveal = selected }
                else if outcome.searchRoot == nil { refused += 1 }
            }
            return
        }

        // A refresh is a snapshot of known roots, not another registration.
        // Skip siblings already verified by the same Git family read.
        let paths = requested + trusted.map(\.path) + entries.map { $0.location.path }
        for i in entries.indices { entries[i].available = false }
        // One opt-in lookup covers all transient siblings. A failed check
        // must not fall back to the broader direct registration route.
        var current = state
        current.entries = entries
        for grant in tracked {
            if refresh?.stopped == true { return }
            let job = ScanControl(seconds: 15, parent: refresh)
            do {
                if grant.paused {
                    for i in current.entries.indices where grant.matches(current.entries[i].location) && current.entries[i].member != nil {
                        current.entries[i] = state.entry(current.entries[i].location.path) ?? current.entries[i]
                    }
                } else {
                    let live = try grant.read(control: job)
                    var verified = current
                    try verified.reconcile(grant, snapshot: live, known: known, enrolling: false, control: job)
                    current = verified
                }
            } catch {
                refused += 1
                let detail = (error as? ReaderError)?.message ?? "Family unavailable. Review the original folders."
                familyWarnings.append(grant.main.folder + "  ·  " + detail)
                for i in current.entries.indices where grant.matches(current.entries[i].location) && current.entries[i].member != nil {
                    current.entries[i].available = false
                    current.entries[i].member?.status = "unverified"
                }
            }
            for row in current.entries where grant.matches(row.location) && row.member != nil {
                checked.insert(Data(row.location.path.utf8))
            }
        }
        entries = current.entries
        for path in paths where !excluded.contains(Data(path.utf8)) && checked.insert(Data(path.utf8)).inserted {
            if refresh?.stopped == true { return }
            // A saved root is not permission to walk it at startup. Only
            // recheck a previously approved checkout at its original path.
            if let i = entries.firstIndex(where: { $0.location.path.utf8.elementsEqual(path.utf8) }),
               let root = entries[i].discoveredIn {
                if let row = try? DiscoveryScan.verifyKnown(path, root: root, approved: entries[i].reviewProof,
                                                           refresh: refresh),
                   accepts(row, trusted: trusted) {
                    entries[i] = row
                } else {
                    refused += 1
                }
                continue
            }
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

    private mutating func add(_ path: String, trusted: [Location], checked: inout Set<Data>) -> FolderResult {
        // Resolve ordinary parents without invoking Git there. In particular,
        // a directory inside someone else's checkout cannot register its parent.
        do {
            let (folder, kind) = try DiscoveryWalker.inspect(path)
            switch kind {
            case .checkout:
                if let index = entries.firstIndex(where: { $0.location.path.utf8.elementsEqual(folder.path.utf8) }),
                   entries[index].member != nil {
                    let row = entries[index]
                    do {
                        try FamilySnapshot.verify(row, in: tracked)
                        if let scope = row.discoveredIn {
                            let prior = try DiscoveryScan.verifyKnown(folder.path, root: scope, approved: row.reviewProof)
                            guard prior.location.sameWorktree(as: row.location) else { throw FamilySnapshot.changed }
                        }
                        return FolderResult(path: path, selected: folder.path, reason: "Already tracked.", existing: true)
                    } catch {
                        entries[index].available = false
                        return FolderResult(path: path, selected: nil, reason: "Cannot verify this family. Review its original folders.", existing: false)
                    }
                }
                if let index = entries.firstIndex(where: { $0.location.path.utf8.elementsEqual(folder.path.utf8) }),
                   let scope = entries[index].discoveredIn {
                    // Re-selecting one discovered checkout cannot silently add
                    // siblings the user previously left unchecked.
                    guard let row = try? DiscoveryScan.verifyKnown(folder.path, root: scope, approved: entries[index].reviewProof),
                          accepts(row, trusted: trusted) else {
                        entries[index].available = false
                        return FolderResult(path: path, selected: nil, reason: "Cannot verify this saved checkout. Rescan its original root to review changes.",
                                            existing: false)
                    }
                    entries[index] = row
                    return FolderResult(path: path, selected: folder.path, reason: "Already registered.", existing: true)
                }
                return register(folder.path, trusted: trusted, exact: false, checked: &checked, original: folder)
            case .folder:
                guard Trial.demoRoot == nil,
                      !entries.contains(where: { $0.location.path.utf8.elementsEqual(folder.path.utf8) }),
                      !trusted.contains(where: { $0.path.utf8.elementsEqual(folder.path.utf8) }) else {
                    markUnavailable(folder.path)
                    return FolderResult(path: path, selected: nil, reason: "The original checkout is unavailable.", existing: false)
                }
                return FolderResult(path: folder.path, selected: nil, reason: "Choose Find Repositories to search this folder.",
                                    existing: false, searchRoot: folder)
            case .blocked(let reason):
                return FolderResult(path: path, selected: nil, reason: reason, existing: false)
            }
        } catch {
            return FolderResult(path: path, selected: nil, reason: error.localizedDescription, existing: false)
        }
    }

    private mutating func register(_ path: String, trusted: [Location], exact: Bool,
                                   checked: inout Set<Data>, original: ScanRoot? = nil) -> FolderResult {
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
            let timeout = refresh.map { ScanControl(seconds: 3, parent: $0) }
            result = try Bridge.send(Query(path: path), to: "desktop-catalog", scan: timeout)
        } catch {
            markUnavailable(requested)
            return rejected(Self.reason(for: error))
        }
        let selected = result.selected
        let group = result.entries.map(\.entry)
        // A removed checkout may now resolve to an ancestor. Never promote
        // that ancestor or a symlink replacement into this registration.
        let changed = original.map { (try? DiscoveryWalker.inspect(requested).0) != $0 } ?? false
        if changed || !selected.utf8.elementsEqual(requested.utf8) {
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
            // Unverified siblings are diagnostic rows in the family response.
            // Only a previously saved path can become a missing registration.
            if !row.available && !entries.contains(where: { $0.location.path.utf8.elementsEqual(key.utf8) }) {
                continue
            }
            if excluded.contains(Data(key.utf8)) && (exact || !key.utf8.elementsEqual(requested.utf8)) { continue }
            // A direct selection is a snapshot, never ongoing approval.
            // Reopening a folder must not strip the generation check of a
            // tracked sibling, even when it was the selected path.
            if tracked.contains(where: { $0.matches(row.location) }) {
                if key.utf8.elementsEqual(selected.utf8), entries.contains(where: {
                    $0.member != nil && $0.location.sameWorktree(as: row.location)
                }) { return rejected("Already tracked. Use Refresh to verify the family.") }
                if !key.utf8.elementsEqual(selected.utf8) { continue }
            }
            if exact {
                if !trusted.contains(where: { $0.path.utf8.elementsEqual(key.utf8) }) &&
                    !key.utf8.elementsEqual(requested.utf8) { continue }
                // Reading a registered family must not silently accept new
                // siblings inside a search root or widen a prior selection.
                if entries.contains(where: { $0.discoveredIn != nil && $0.location.path.utf8.elementsEqual(key.utf8) }) { continue }
            }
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
        if let failure = error as? ReaderError, failure.outcome == "catalog_check" {
            return failure.localizedDescription
        }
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
        if let existing {
            // A wider family response must not erase or refresh a scoped decision.
            if entries[existing].discoveredIn != nil { return false }
            entries[existing] = row
        } else {
            entries.append(row)
        }
        return row.available
    }
}
