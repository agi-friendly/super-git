import Foundation

extension Location {
    // A replacement clone must not inherit the old repository's path rules.
    var cueKey: String { instance.map { family + "/" + $0 } ?? "" }
}

struct CueSettings: Codable, Equatable {
    var enabled = false
    var authors = ""
    var subjects = ""
    var noKey = false
    var paths = [String: [String]]()

    static func hasIssueKey(_ subject: String) -> Bool {
        subject.range(of: #"\b[A-Za-z][A-Za-z0-9_]*-[0-9]+\b|#[0-9]+\b"#,
                      options: .regularExpression) != nil
    }

    static func terms(_ value: String) -> [String] {
        value.split(separator: ",").map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
    }

    func validated() throws -> Self {
        var result = self
        for value in [authors, subjects] {
            guard Self.terms(value).count <= 16, value.utf8.count <= 1024,
                  value.rangeOfCharacter(from: .controlCharacters) == nil else {
                throw ReaderError(message: "Use up to 16 author or title fragments per field, on one line.")
            }
        }
        result.authors = Self.terms(authors).joined(separator: ", ")
        result.subjects = Self.terms(subjects).joined(separator: ", ")
        let invalid = CharacterSet(charactersIn: "\\:*?[]{}^$|").union(.controlCharacters)
        for (key, values) in paths {
            var clean = [String]()
            for path in values {
                let prefix = path.hasSuffix("/") ? String(path.dropLast()) : path
                let parts = prefix.components(separatedBy: "/")
                guard !key.isEmpty, path.utf8.count <= 256, path == path.trimmingCharacters(in: .whitespaces),
                      path.rangeOfCharacter(from: invalid) == nil,
                      parts.allSatisfy({ !$0.isEmpty && $0 != "." && $0 != ".." }) else {
                    throw ReaderError(message: "Use literal repository-relative paths up to 256 bytes. No wildcards or parent paths.")
                }
                if !clean.contains(where: { $0.utf8.elementsEqual(prefix.utf8) }) { clean.append(prefix) }
            }
            guard clean.count <= 16 else {
                throw ReaderError(message: "Use up to 16 paths per repository.")
            }
            result.paths[key] = clean.isEmpty ? nil : clean
        }
        return result
    }
}

// A batch is bound to the history that supplied the row, before searching,
// sorting or combining logs. Matching author, subject or time is insufficient.
struct CuePage: Hashable {
    let location: Location
    let head: String
    let upstream: String?
    let upstreamTip: String?
    let offset: Int
    var scope: RefScope?
    var branch: String?

    static func == (a: Self, b: Self) -> Bool {
        a.location.memberId == b.location.memberId &&
        a.location.sameWorktree(as: b.location) && a.scope == b.scope && a.branch == b.branch && a.head == b.head && a.offset == b.offset &&
        a.upstreamTip == b.upstreamTip && a.upstream.map { Data($0.utf8) } == b.upstream.map { Data($0.utf8) }
    }

    func hash(into hasher: inout Hasher) {
        hasher.combine(location.cueKey)
        hasher.combine(location.memberId)
        hasher.combine(Data(location.gitDir.utf8))
        hasher.combine(head)
        hasher.combine(upstream)
        hasher.combine(upstreamTip)
        hasher.combine(offset)
        hasher.combine(scope)
        hasher.combine(branch)
    }
}

struct CueItem {
    let commit: Commit
    let page: CuePage

    init(_ row: LogEntry) {
        commit = row.commit
        page = CuePage(location: row.source, head: row.head, upstream: nil, upstreamTip: nil, offset: row.offset,
                       scope: row.reference?.scope, branch: row.reference?.branch)
    }

    init(_ row: SpaceChange) {
        let source = row.checkout
        commit = row.commit
        page = CuePage(location: source.location, head: source.head ?? "",
                       upstream: row.incoming ? source.upstream : nil,
                       upstreamTip: row.incoming ? source.upstreamTip : nil, offset: 0)
    }
}

struct PathEvidence: Decodable {
    let sha: String
    let matches: [String]
    let matchedCount: Int
    let error: String?

    private struct Request: Encodable {
        let path, gitDir, family, instance, head: String
        let memberId: String?
        let upstream, upstreamTip: String?
        let offset: Int
        let shas, prefixes: [String]
        let scope: RefScope?
        let branch: String?
    }
    private struct Response: Decodable { let rows: [PathEvidence] }

    static func read(_ page: CuePage, shas: [String], prefixes: [String], catalog: RepoManagerState?) -> [PathEvidence] {
        let place = page.location
        let request = Request(path: place.path, gitDir: place.gitDir, family: place.family,
                              instance: place.instance ?? "", head: page.head,
                              memberId: place.memberId,
                              upstream: page.upstream, upstreamTip: page.upstreamTip, offset: page.offset,
                              shas: shas, prefixes: prefixes, scope: page.scope, branch: page.branch)
        do {
            let result: Response = try place.readVerified(in: catalog) {
                try Bridge.send(request, to: "desktop-cues")
            }
            guard result.rows.map(\.sha) == shas else {
                throw ReaderError(message: "Incomplete path evidence.")
            }
            return result.rows
        } catch {
            return shas.map { PathEvidence(sha: $0, matches: [], matchedCount: 0,
                                           error: "Could not verify changed paths. Refresh the log.") }
        }
    }
}

struct CueEvidence {
    let item: CueItem
    var kinds = [String]()
    var reasons = [String]()
    var paths = [String]()
    var pending = false
    var unknown = false

    var summary: String {
        let extra = pending ? ["…"] : (unknown ? ["Path ?"] : [])
        return (kinds + extra).joined(separator: " · ")
    }

    var reason: String {
        var result = reasons
        if pending { result.append("Checking paths…") }
        if result.isEmpty { return "No cues matched." }
        return result.joined(separator: "    ·    ")
    }

    init(_ item: CueItem, authorTerms: [String], subjectTerms: [String], noKey: Bool) {
        self.item = item
        let commit = item.commit
        if let term = authorTerms.first(where: { commit.author.localizedCaseInsensitiveContains($0) }) {
            kinds.append("Author")
            reasons.append("Author “\(term)”")
        }
        if let term = subjectTerms.first(where: { commit.subject.localizedCaseInsensitiveContains($0) }) {
            kinds.append("Title")
            reasons.append("Title “\(term)”")
        }
        if noKey && !CueSettings.hasIssueKey(commit.subject) {
            kinds.append("No key")
            reasons.append("No issue key")
        }
    }

    mutating func attach(_ evidence: PathEvidence) {
        pending = false
        if let error = evidence.error {
            unknown = true
            reasons.append("Paths unverified. " + error)
        } else if let first = evidence.matches.first {
            kinds.append("Path")
            paths = evidence.matches
            let extra = evidence.matchedCount > 1 ? " and \(evidence.matchedCount - 1) more" : ""
            let name = first.rangeOfCharacter(from: .controlCharacters) == nil ? first : String(reflecting: first)
            reasons.append("Changed \(name)" + extra)
        }
    }
}
