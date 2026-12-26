import Foundation

struct LogEntry {
    let commit: Commit
    let source: Location
    let label: String
    let head: String
    let offset: Int
    var reference: RefQuery?
    var names: [String] = []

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
        query.isEmpty || ([commit.subject, commit.sha, commit.author, label] + names).contains {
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

    mutating func append(_ next: Page) {
        page = next
        commits.append(contentsOf: next.commits)
    }

    func rows(including other: Timeline?, matching query: String) -> [LogEntry] {
        let place = page.location
        guard let other else {
            let name = place.folder
            return commits.enumerated().map { index, commit in
                LogEntry(commit: commit, source: place, label: name, head: page.head ?? "", offset: index / 100 * 100)
            }.filter { $0.matches(query) }
        }

        let second = other.page.location
        var seen = Set<LogEntry.ID>()
        var result = [LogEntry]()
        // Linked checkouts can share ancestry. Collapse only an exact family
        // and full ID match, keeping the viewed checkout as its source.
        for log in [self, other] {
            let origin = log.page.location
            let name = origin.logLabel(comparedTo: origin.sameWorktree(as: place) ? second : place)
            for (index, commit) in log.commits.enumerated() {
                let entry = LogEntry(commit: commit, source: origin, label: name, head: log.page.head ?? "", offset: index / 100 * 100)
                if entry.matches(query), seen.insert(entry.id).inserted {
                    result.append(entry)
                }
            }
        }
        // A time-ordered list has no cross-repository graph edges.
        return result.sorted { $0.commit.timestamp > $1.commit.timestamp }
    }
}
