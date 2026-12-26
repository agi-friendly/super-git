import Foundation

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
    let selectionAvailable: Bool
}

struct RefQuery: Encodable {
    let path, gitDir, family, instance: String
    let head, branch: String?
    let scope: RefScope
    var offset: Int
    var selection: String?

    init(page: Page, scope: RefScope, offset: Int = 0, selection: String? = nil) {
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

    func read() throws -> RefPage {
        let data: RefPage = try Bridge.send(self, to: "desktop-refs")
        guard !data.snapshot.isEmpty, scope.snapshot == nil || scope.snapshot == data.snapshot,
              data.next == nil || data.next == offset + 100 else {
            throw ReaderError(message: "This history changed. Reload the list before continuing.")
        }
        return data
    }

    func details() throws -> CommitDetail {
        let data: CommitDetail = try Bridge.send(self, to: "desktop-ref-detail")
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
    var error = ""
    var moved = false
    var labels = [String: [String]]()

    mutating func append(_ page: RefPage) {
        if commits.isEmpty {
            if let previous = scope.snapshot { moved = previous != page.snapshot }
            scope.snapshot = page.snapshot
        }
        // An unrelated name can move while a single selected tip stays fixed.
        if refs.count != page.refs.count || !zip(refs, page.refs).allSatisfy({ $0.0.identifies($0.1) }) {
            labels.removeAll(keepingCapacity: true)
            refs = page.refs
            // Show the actual branch before its symbolic alias. A user
            // selecting a particular tag or ref should see that name first.
            let ordered = refs.sorted { left, right in
                func rank(_ item: Reference) -> Int {
                    if let name = scope.name, item.name.utf8.elementsEqual(name.utf8) { return 0 }
                    return item.symbolic == nil ? 1 : 2
                }
                return rank(left) < rank(right)
            }
            for ref in ordered {
                if let tip = ref.tip { labels[tip, default: []].append(ref.name) }
            }
        }
        commits.append(contentsOf: page.commits)
        next = page.next
    }

    func rows(matching query: String) -> [LogEntry] {
        let location = checkout.location
        return commits.enumerated().compactMap { index, commit in
            let offset = index / 100 * 100
            let names = labels[commit.sha] ?? []
            let id = RefQuery(page: checkout, scope: scope, offset: offset, selection: commit.sha)
            let row = LogEntry(commit: commit, source: location, label: location.folder,
                               head: checkout.head ?? "", offset: offset, reference: id, names: names)
            return row.matches(query) ? row : nil
        }
    }
}
