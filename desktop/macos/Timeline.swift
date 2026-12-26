import Foundation

struct LogEntry {
    let commit: Commit
    let source: Location
    let label: String

    struct ID: Hashable {
        let family: String
        let instance: String?
        let sha: String
    }
    var id: ID { ID(family: source.family, instance: source.instance, sha: commit.sha) }

    func matches(_ query: String) -> Bool {
        query.isEmpty || [commit.subject, commit.sha, commit.author, label].contains {
            $0.localizedCaseInsensitiveContains(query)
        }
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
            return commits.map { LogEntry(commit: $0, source: place, label: name) }
                .filter { $0.matches(query) }
        }

        let second = other.page.location
        func label(_ source: Location) -> String {
            place.folder == second.folder ? source.shortIdentity : source.folder
        }
        var seen = Set<LogEntry.ID>()
        var result = [LogEntry]()
        // Linked checkouts can share ancestry. Collapse only an exact family
        // and full ID match, keeping the viewed checkout as its source.
        for log in [self, other] {
            let origin = log.page.location
            let name = label(origin)
            for commit in log.commits {
                let entry = LogEntry(commit: commit, source: origin, label: name)
                if entry.matches(query), seen.insert(entry.id).inserted {
                    result.append(entry)
                }
            }
        }
        // A time-ordered list has no cross-repository graph edges.
        return result.sorted { $0.commit.timestamp > $1.commit.timestamp }
    }
}
