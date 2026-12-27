import Foundation

struct LogEntry {
    let commit: Commit
    let source: Location
    var label: String
    let head: String
    let offset: Int
    var reference: RefQuery?
    var names: [String] = []

    // A checked-out branch already appears in “HEAD → branch”. Keep its
    // full ref in the menu without counting that same label a second time.
    var extraLabels: Int {
        guard let first = names.first else { return 0 }
        let combined = first.hasPrefix("HEAD → ") &&
            names.containsPath("refs/heads/" + String(first.dropFirst("HEAD → ".count)))
        return names.count - (combined ? 2 : 1)
    }

    struct ID: Hashable {
        let family: String
        let instance: String?
        let sha: String
    }
    var id: ID { ID(family: source.family, instance: source.instance, sha: commit.sha) }

    // Paging must preserve the supplying checkout as well as the object.
    // Linked Work intentionally uses the broader family-level identity.
    struct RowKey: Hashable {
        let id: ID
        let path: Data
        let admin: Data
        let scope: RefScope?
    }
    var rowKey: RowKey {
        RowKey(id: id, path: Data(source.path.utf8), admin: Data(source.gitDir.utf8),
               scope: reference?.scope)
    }

    func matches(_ query: String) -> Bool {
        query.isEmpty || ([commit.subject, commit.sha, commit.author, commit.committer ?? "",
                           source.folder, label] + names).contains {
            $0.localizedCaseInsensitiveContains(query)
        }
    }
}

extension Location {
    func logLabel(comparedTo other: Location) -> String {
        guard folder == other.folder else { return folder }
        let parent = URL(fileURLWithPath: path).deletingLastPathComponent().lastPathComponent
        let peer = URL(fileURLWithPath: other.path).deletingLastPathComponent().lastPathComponent
        return parent == peer ? shortIdentity : parent + "/" + folder
    }
}

struct Timeline {
    private(set) var page: Page
    private(set) var commits: [Commit]

    init(_ first: Page) {
        page = first
        commits = first.commits
    }

    func nextRequest() -> Request? {
        guard let cursor = page.next else { return nil }
        var request = Request(path: page.path, visit: Visit(location: page.location))
        request.cursor = cursor
        return request
    }

    // Combined views must check both continuations before appending either.
    func validateContinuation(_ next: Page) throws {
        guard let cursor = page.next, cursor.offset == commits.count,
              page.location.sameWorktree(as: next.location),
              cursor.memberId == page.memberId, cursor.memberId == next.memberId,
              page.branch.map({ Data($0.utf8) }) == next.branch.map({ Data($0.utf8) }),
              cursor.tip == page.head, cursor.tip == next.head,
              !cursor.snapshot.isEmpty, cursor.snapshot == page.snapshot, cursor.snapshot == next.snapshot,
              let first = next.commits.first, first.sha == cursor.nextSha, first.parents == cursor.nextParents,
              next.commits.count <= 100 else {
            throw ReaderError(message: "Checkout or history changed. Reload the log.")
        }
        var seen = Set(commits.map(\.sha))
        guard next.commits.allSatisfy({ seen.insert($0.sha).inserted }) else {
            throw ReaderError(message: "Repeated history row. Reload the log.")
        }
        if let following = next.next {
            guard next.commits.count == 100, following.offset == cursor.offset + 100,
                  following.snapshot == cursor.snapshot, following.memberId == cursor.memberId,
                  following.tip == cursor.tip, !seen.contains(following.nextSha) else {
                throw ReaderError(message: "History order changed. Reload the log.")
            }
        }
    }

    mutating func append(_ next: Page) {
        page = next
        commits.append(contentsOf: next.commits)
    }

    func rows(including other: Timeline?, matching query: String, manager: RepoManagerState,
              labels: [String: [String]]) -> [LogEntry] {
        let place = page.location
        guard let other else {
            let name = manager.displayFolder(for: place)
            return commits.enumerated().map { index, commit in
                LogEntry(commit: commit, source: place, label: name, head: page.head ?? "", offset: index / 100 * 100,
                         names: labels[commit.sha] ?? [])
            }.filter { $0.matches(query) }
        }

        let second = other.page.location
        var seen = Set<LogEntry.ID>()
        var result = [LogEntry]()
        // Linked checkouts can share ancestry. Collapse only an exact family
        // and full ID match, keeping the viewed checkout as its source.
        for log in [self, other] {
            let origin = log.page.location
            let viewed = origin.sameWorktree(as: place)
            let name = manager.sourceLabel(for: origin, comparedTo: viewed ? second : place)
            let decorations = viewed ? labels : Reference.labels(for: log.page, scope: .head, refs: [])
            for (index, commit) in log.commits.enumerated() {
                let entry = LogEntry(commit: commit, source: origin, label: name, head: log.page.head ?? "", offset: index / 100 * 100,
                                     names: decorations[commit.sha] ?? [])
                if entry.matches(query), seen.insert(entry.id).inserted {
                    result.append(entry)
                }
            }
        }
        // A time-ordered list has no cross-repository graph edges.
        return result.sorted { $0.commit.timestamp > $1.commit.timestamp }
    }
}

extension RepoManagerState {
    func sourceLabel(for place: Location, comparedTo other: Location) -> String {
        let name = place.logLabel(comparedTo: other)
        guard let alias = alias(for: place) else { return name }
        return alias + " · " + name
    }
}
