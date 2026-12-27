import Foundation

struct SpaceRow {
    let path: String
    let viewed: Bool
    let pinned: Bool
    var snapshot: SpaceSnapshot?
    var error: String?

    var folder: String { URL(fileURLWithPath: path).lastPathComponent }

    var note: String {
        guard let snapshot else { return error ?? "Reading local worktree…" }
        var messages = [String]()
        if let error = snapshot.statusError { messages.append(error) }
        if let error = snapshot.comparisonError {
            messages.append(error)
        } else {
            switch snapshot.tracking {
            case "detached": messages.append("Detached HEAD has no branch upstream.")
            case "none": messages.append("No upstream configured for this branch.")
            case "unborn": messages.append("No commits on this branch yet.")
            case "local", "remote":
                if let ahead = snapshot.ahead, let behind = snapshot.behind {
                    let state = ahead > 0 && behind > 0 ? "Diverged" : "Compared locally"
                    messages.append("\(state)  ·  \(ahead) ahead, \(behind) behind \(snapshot.upstream ?? "")")
                }
                if snapshot.refUpdatedAt == nil { messages.append("Ref movement time unknown.") }
            default: messages.append("Upstream unknown.")
            }
        }
        return messages.joined(separator: "    ")
    }
}

struct SpaceSnapshot: Codable {
    let name, path, gitDir, family, instance, memberId, tracking: String
    let branch, head, operation, statusError, upstream, upstreamTip, comparisonError: String?
    let staged, unstaged, untracked, conflicts, ahead, behind: Int?
    let refUpdatedAt: Int64?
    let recent, incoming: [Commit]

    var location: Location {
        let branchName = branch ?? "Detached HEAD  \(head?.prefix(10) ?? "")"
        return Location(path: path, family: family, gitDir: gitDir, name: name, branch: branchName,
                        instance: instance, memberId: memberId)
    }

    var dirty: Bool? {
        guard statusError == nil, let staged, let unstaged, let untracked, let conflicts else { return nil }
        return staged > 0 || unstaged > 0 || untracked > 0 || conflicts > 0
    }

    private struct Lookup: Encodable {
        let path: String
        let gitDir, family, instance, memberId: String?
    }

    static func read(path: String, expected: Location?, catalog: RepoManagerState?) throws -> SpaceSnapshot {
        guard expected == nil || (expected?.instance != nil && expected?.memberId?.isEmpty == false) else {
            throw ReaderError(message: "Older checkout identity. Reopen the folder explicitly.")
        }
        let request = Lookup(path: path, gitDir: expected?.gitDir, family: expected?.family,
                             instance: expected?.instance, memberId: expected?.memberId)
        let snapshot: Self
        if let expected {
            snapshot = try expected.readVerified(in: catalog) {
                try Bridge.send(request, to: "desktop-overview")
            }
        } else {
            // Only a first lookup of an unregistered tab has no saved identity.
            guard catalog?.entry(path) == nil else { throw FamilySnapshot.changed }
            snapshot = try Bridge.send(request, to: "desktop-overview")
        }
        guard !snapshot.memberId.isEmpty, snapshot.path.utf8.elementsEqual(path.utf8),
              expected?.sameWorktree(as: snapshot.location) != false else {
            throw ReaderError(message: "Checkout changed. Reopen the intended folder explicitly.")
        }
        return snapshot
    }
}

struct SpaceChange {
    let checkout: SpaceSnapshot
    let commit: Commit
    let incoming: Bool
    let index: Int

    private struct Incoming: Encodable {
        let path, gitDir, family, instance, memberId, branch, head, upstream, upstreamTip, sha: String
    }

    func read(in catalog: RepoManagerState?) throws -> CommitDetail {
        if !incoming {
            return try CommitDetail.read(LinkEndpoint(location: checkout.location, sha: commit.sha), catalog: catalog)
        }
        // An upstream-only commit is outside HEAD. It must still belong to
        // this exact pair of tips when the user opens its patch.
        guard let branch = checkout.branch, let head = checkout.head, let ref = checkout.upstream,
              let tip = checkout.upstreamTip else {
            throw ReaderError(message: "Upstream unavailable. Refresh the overview.")
        }
        let request = Incoming(path: checkout.path, gitDir: checkout.gitDir, family: checkout.family,
                               instance: checkout.instance, memberId: checkout.memberId, branch: branch, head: head,
                               upstream: ref, upstreamTip: tip, sha: commit.sha)
        let result: CommitDetail = try checkout.location.readVerified(in: catalog) {
            try Bridge.send(request, to: "desktop-incoming")
        }
        guard result.sha == commit.sha, !result.verified else {
            throw ReaderError(message: "Unexpected local commit. Refresh the overview.")
        }
        return result
    }
}

// A saved watch must never make yesterday's
// branch tips, authors or patches reappear as today's results.
struct SpaceWatch: Codable, Equatable {
    var search = ""
    var authors = ""
    var noKey = false

    func matches(_ change: SpaceChange) -> Bool {
        let query = search.trimmingCharacters(in: .whitespacesAndNewlines)
        let commit = change.commit
        let fields = [commit.subject, commit.author, commit.sha, change.checkout.location.folder, change.checkout.name]
        if !query.isEmpty && !fields.contains(where: { $0.localizedCaseInsensitiveContains(query) }) { return false }
        let names = authors.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
        if !names.isEmpty && !names.contains(where: { commit.author.localizedCaseInsensitiveContains($0) }) { return false }
        // This is a subject filter, never evidence of issue or work membership.
        return !noKey || !CueSettings.hasIssueKey(commit.subject)
    }
}
