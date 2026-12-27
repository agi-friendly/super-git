import Foundation

extension Location {
    // A linked checkout can be recreated at exactly the same path and SHA.
    // Bracket each read with the approved scope and the member generation.
    // Legacy read-only evidence needs a matching, independently bound row.
    func readVerified<Value>(in catalog: RepoManagerState?, _ read: () throws -> Value) throws -> Value {
        let row = catalog?.entry(path)
        guard row?.location.sameWorktree(as: self) != false else {
            throw ReaderError(message: "Checkout identity changed. Reopen the log.", outcome: "identity_changed")
        }
        guard catalog?.isForgotten(path) != true else {
            throw ReaderError(message: "Reopen the forgotten checkout explicitly.")
        }
        let storedId = row?.location.memberId ?? row?.member?.memberId
        guard let expected = memberId ?? storedId, !expected.isEmpty else {
            throw ReaderError(message: "Reopen the checkout to verify this older location.")
        }
        guard storedId == nil || storedId == expected else {
            throw ReaderError(message: "Checkout identity changed. Reopen the log.", outcome: "identity_changed")
        }
        func verify() throws {
            try catalog?.verifyStored(path)
            // Unregistered tabs and legacy catalog rows have no bound
            // generation of their own. Verify the exact source of the row.
            if storedId == nil { try verifyGeneration() }
        }
        try verify()
        let value = try read()
        try verify()
        return value
    }
}

struct RefScope: Codable, Hashable {
    let kind: String
    var name: String?
    var snapshot: String?

    static let head = Self(kind: "head")
    static let all = Self(kind: "all")
    var live: Self { Self(kind: kind, name: name) }

    // Git ref names are byte sequences. Canonically equivalent Unicode
    // spellings must never share a saved selection or a link destination.
    static func == (a: Self, b: Self) -> Bool {
        a.kind == b.kind && a.name.map { Data($0.utf8) } == b.name.map { Data($0.utf8) } &&
            a.snapshot == b.snapshot
    }

    func hash(into hasher: inout Hasher) {
        hasher.combine(kind)
        hasher.combine(name.map { Data($0.utf8) })
        hasher.combine(snapshot)
    }

    var key: String { name ?? kind }
    var title: String {
        switch kind {
        case "all": return "All Commits"
        case "ref": return Reference.title(name ?? "")
        default: return "HEAD"
        }
    }

    var validLink: Bool {
        if kind == "all" { return name == nil && snapshot == nil }
        guard kind == "ref", snapshot == nil, let name,
              !name.isEmpty, name.rangeOfCharacter(from: .controlCharacters) == nil else { return false }
        return Reference.namespaces.contains { name.hasPrefix($0.prefix) && name != $0.prefix }
    }
}

struct Reference: Codable {
    let name, kind, object, subject: String
    let tip, symbolic: String?
    let timestamp: Int64?

    static let namespaces = [("refs/heads/", "Local"), ("refs/remotes/", "Remote"), ("refs/tags/", "Tag")]
        .map { (prefix: $0.0, label: $0.1) }

    static func title(_ name: String) -> String {
        guard let space = namespaces.first(where: { name.hasPrefix($0.prefix) }) else { return name }
        return "\(space.label)  " + name.dropFirst(space.prefix.count)
    }

    var shortName: String {
        guard let space = Self.namespaces.first(where: { name.hasPrefix($0.prefix) }) else { return name }
        return String(name.dropFirst(space.prefix.count))
    }

    func identifies(_ expected: Reference) -> Bool {
        name.utf8.elementsEqual(expected.name.utf8) && object == expected.object && tip == expected.tip &&
            symbolic.map { Data($0.utf8) } == expected.symbolic.map { Data($0.utf8) }
    }
}

struct RefPage: Decodable {
    let refs: [Reference]
    let snapshot: String
    let commits: [Commit]
    let next: Int?
    let nextSha: String?
    let nextParents: [String]?
    let window: WindowEvidence?
    let shallow: Bool?
    let selectionAvailable: Bool
}

struct RefQuery: Encodable {
    // The app checks the generation locally. Only send the fields the
    // reference helper uses for its own history and snapshot checks.
    private enum CodingKeys: String, CodingKey {
        case path, gitDir, family, instance, head, branch, scope, offset, selection, catalogOnly, window
    }
    let checkout: Location
    let path, gitDir, family, instance: String
    let head, branch: String?
    var scope: RefScope
    var offset: Int
    var selection: String?
    var catalogOnly: Bool?
    var window: WindowRequest?

    init(page: Page, scope: RefScope, offset: Int = 0, selection: String? = nil) {
        checkout = page.location
        path = page.path
        gitDir = page.gitDir
        family = page.family
        instance = page.instance
        head = page.head
        branch = page.branch
        self.scope = scope
        self.offset = offset
        self.selection = selection
    }

    func read(in catalog: RepoManagerState?, control: ScanControl? = nil) throws -> RefPage {
        let data: RefPage = try checkout.readVerified(in: catalog) {
            try Bridge.send(self, to: "desktop-refs", scan: control)
        }
        guard !data.snapshot.isEmpty, scope.snapshot == nil || scope.snapshot == data.snapshot,
              data.next == nil || data.next == (data.window?.offset ?? offset) + 100,
              (window == nil) == (data.window == nil) else {
            throw ReaderError(message: "This history changed. Reload the list before continuing.")
        }
        return data
    }

    func details(in catalog: RepoManagerState?) throws -> CommitDetail {
        let data: CommitDetail = try checkout.readVerified(in: catalog) {
            try Bridge.send(self, to: "desktop-ref-detail")
        }
        guard data.sha == selection, !data.verified else {
            throw ReaderError(message: "Cannot confirm this commit in the selected history.")
        }
        return data
    }
}

struct RefBookmark: Codable {
    let scope: RefScope
    var selection: String?
}

struct RefHistory: Codable {
    let location: Location
    var current: RefScope?
    var bookmarks = [RefBookmark]()
}

extension Session {
    // Before Manager registration, explicitly opened tabs have a visit but
    // no catalog row. Use those generations only for read-only evidence.
    // Never change a registration, a saved receipt or a write target here.
    func historyCatalog() -> RepoManagerState {
        var catalog = manager ?? RepoManagerState()
        var known = Set(catalog.entries.map { Data($0.location.path.utf8) })
        for visit in visits {
            let place = visit.location
            guard place.instance?.isEmpty == false, place.memberId?.isEmpty == false, !catalog.isForgotten(place.path),
                  known.insert(Data(place.path.utf8)).inserted else { continue }
            let main = place.gitDir.utf8.elementsEqual((place.path + "/.git").utf8)
            catalog.entries.append(RepoEntry(location: place, main: main, available: true))
        }
        return catalog
    }

    func currentRef(_ place: Location) -> RefScope? {
        refHistory?.first { $0.location.sameWorktree(as: place) }?.current
    }

    func bookmark(_ scope: RefScope, in place: Location) -> RefBookmark? {
        refHistory?.first { $0.location.sameWorktree(as: place) }?.bookmarks.first { $0.scope.live == scope.live }
    }

    mutating func remember(_ bookmark: RefBookmark?, in place: Location) {
        var histories = refHistory ?? []
        var item = histories.first { $0.location.sameWorktree(as: place) } ?? RefHistory(location: place)
        histories.removeAll { $0.location.sameWorktree(as: place) }
        if let bookmark {
            item.bookmarks.removeAll { $0.scope.live == bookmark.scope.live }
            item.bookmarks.insert(bookmark, at: 0)
        }
        item.current = bookmark?.scope.live
        if !item.bookmarks.isEmpty { histories.insert(item, at: 0) }
        refHistory = histories.isEmpty ? nil : histories
    }
}

// The checkout Page remains the source of write authority. A reference
// timeline owns only read results and can never supply a work target.
struct ReferenceLog {
    let checkout: Page
    var scope: RefScope
    var selected: String?
    var refs = [Reference]()
    var commits = [Commit]()
    var next: Int?
    private(set) var nextSha: String?
    private(set) var nextParents: [String]?
    var error = ""
    var moved = false
    var shallow = false
    var labels = [String: [String]]()

    mutating func append(_ page: RefPage) throws {
        // A ref snapshot fixes the tips. The extra row also binds the
        // exact order and parent edges at this particular page boundary.
        var seen = Set(commits.map(\.sha))
        guard page.commits.count <= 100,
              page.commits.allSatisfy({ seen.insert($0.sha).inserted }),
              commits.isEmpty || (next == commits.count && nextSha == page.commits.first?.sha &&
                                  nextParents == page.commits.first?.parents && scope.snapshot == page.snapshot),
              page.next == nil || (page.commits.count == 100 && page.nextSha != nil && page.nextParents != nil &&
                                   !seen.contains(page.nextSha ?? "")) else {
            throw ReaderError(message: "History order changed. Reload the log.")
        }
        shallow = page.shallow == true
        error = ""
        if commits.isEmpty {
            if let previous = scope.snapshot { moved = previous != page.snapshot }
            scope.snapshot = page.snapshot
        }
        refreshLabels(page.refs)
        commits.append(contentsOf: page.commits)
        next = page.next
        nextSha = page.nextSha
        nextParents = page.nextParents
    }

    mutating func refreshLabels(_ current: [Reference]) {
        // A tag can move without changing the selected branch tip.
        if labels.isEmpty || refs.count != current.count || !zip(refs, current).allSatisfy({ $0.0.identifies($0.1) }) {
            refs = current
            labels = Reference.labels(for: checkout, scope: scope, refs: refs)
        }
    }

    func rows(matching query: String, manager: RepoManagerState) -> [LogEntry] {
        let location = checkout.location
        return commits.enumerated().compactMap { index, commit in
            let offset = index / 100 * 100
            let names = labels[commit.sha] ?? []
            let id = RefQuery(page: checkout, scope: scope, offset: offset, selection: commit.sha)
            let row = LogEntry(commit: commit, source: location, label: manager.displayFolder(for: location),
                               head: checkout.head ?? "", offset: offset, reference: id, names: names)
            return row.matches(query) ? row : nil
        }
    }
}

extension Reference {
    // Names are decorations for one verified checkout. The peeled commit
    // is the join key. A symbolic tracking alias never outranks its target.
    static func labels(for page: Page, scope: RefScope, refs: [Reference]) -> [String: [String]] {
        var labels = [String: [String]]()
        if let head = page.head {
            labels[head] = [page.branch.map { "HEAD → " + $0 } ?? "HEAD (detached)"]
        }
        func rank(_ ref: Reference) -> Int {
            if ref.symbolic != nil { return 3 }
            switch ref.kind {
            case "local": return 0
            case "remote": return 1
            default: return 2
            }
        }
        for ref in refs.sorted(by: {
            let a = rank($0), b = rank($1)
            return a == b ? $0.name.utf8.lexicographicallyPrecedes($1.name.utf8) : a < b
        }) {
            guard let tip = ref.tip else { continue }
            if let chosen = scope.name, chosen.utf8.elementsEqual(ref.name.utf8) {
                labels[tip, default: []].insert(ref.name, at: 0)
            } else {
                labels[tip, default: []].append(ref.name)
            }
        }
        return labels
    }
}
