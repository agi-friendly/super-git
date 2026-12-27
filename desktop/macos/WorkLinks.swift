import Foundation

// A checkout tells us where to open a log. Membership follows the repository
// and full commit ID, including shared history seen through a sibling tree.
struct LinkEndpoint: Codable, Equatable {
    let location: Location
    let sha: String
    var scope: RefScope?

    var id: LogEntry.ID {
        LogEntry.ID(family: location.family, instance: location.instance, sha: sha)
    }

    var shortTitle: String { "\(location.folder)  ·  \(sha.prefix(10))" }

    func validate() throws {
        let hex = CharacterSet(charactersIn: "0123456789abcdef")
        guard scope?.validLink != false, [40, 64].contains(sha.utf8.count), sha.unicodeScalars.allSatisfy(hex.contains),
              location.family.hasPrefix("sha256:"), location.instance?.isEmpty == false,
              location.path.hasPrefix("/"), location.gitDir.hasPrefix("/") else {
            throw ReaderError(message: "Invalid local repository or full commit ID.")
        }
    }

    private struct Lookup: Encodable {
        let path: String
        let gitDir: String
        let family: String
        let instance: String
        let sha: String
        let scope: RefScope?
    }

    func locate(in catalog: RepoManagerState?) throws -> EndpointStatus {
        try validate()
        let lookup = Lookup(path: location.path, gitDir: location.gitDir, family: location.family,
                            instance: location.instance ?? "", sha: sha, scope: scope)
        do {
            return try location.readVerified(in: catalog) {
                try Bridge.send(lookup, to: scope == nil ? "desktop-locate" : "desktop-ref-locate")
            }
        } catch {
            // Do not probe a failed path outside the checked reader, even
            // to label a missing checkout in an isolated example profile.
            if let state = (error as? ReaderError)?.outcome,
               state == "missing_checkout" || state == "identity_changed" {
                return EndpointStatus(state: state, subject: nil, head: nil, branch: nil)
            }
            throw error
        }
    }
}

struct EndpointStatus: Decodable {
    let state: String
    let subject: String?
    let head: String?
    let branch: String?

    var branchLabel: String { branch ?? "Detached HEAD  \(head?.prefix(10) ?? "")" }

    func requireAvailable(_ endpoint: LinkEndpoint) throws {
        let reason: String
        switch state {
        case "available": return
        case "missing_checkout": reason = "Saved worktree missing."
        case "identity_changed": reason = "Repository identity changed."
        case "missing_commit": reason = "Commit object missing locally."
        case "outside_history": reason = endpoint.scope == nil ? "Commit outside this HEAD history. The branch may have changed." :
            "Commit outside the saved reference history. Check the selected branch or tag."
        case "invalid_id": reason = "Invalid commit ID."
        default: reason = "Could not verify this commit."
        }
        throw ReaderError(message: "\(endpoint.shortTitle)  ·  \(reason) No substitute selected.")
    }
}

struct WorkGroup: Codable {
    let id: UUID
    var name: String
    var commits: [LinkEndpoint]
}

struct WorkLinks: Codable {
    private var version = 1
    var pending: LinkEndpoint?
    private(set) var groups: [WorkGroup] = []

    private static func file() throws -> URL {
        try Session.file().deletingLastPathComponent().appendingPathComponent("linked-work.json")
    }

    static func load() throws -> WorkLinks {
        let url = try file()
        guard FileManager.default.fileExists(atPath: url.path) else { return WorkLinks() }
        let links = try JSONDecoder().decode(WorkLinks.self, from: Data(contentsOf: url))
        try links.validate()
        return links
    }

    // The app holds SessionLock. Publish the new metadata only after validating
    // the whole edit. A broken link store must not invalidate the draft file.
    func save() throws {
        try validate()
        let url = try Self.file()
        let scratch = url.deletingLastPathComponent().appendingPathComponent(UUID().uuidString)
        let data = try JSONEncoder().encode(self)
        guard FileManager.default.createFile(atPath: scratch.path, contents: data,
                                             attributes: [.posixPermissions: 0o600]) else {
            throw ReaderError(message: "Could not save local links.")
        }
        if rename(scratch.path, url.path) != 0 {
            try? FileManager.default.removeItem(at: scratch)
            throw ReaderError(message: "Could not replace the local links file.")
        }
    }

    private func validate() throws {
        guard version == 1, Set(groups.map(\.id)).count == groups.count else {
            throw ReaderError(message: "Unsupported or inconsistent link data.")
        }
        try pending?.validate()
        var names = Set<String>()
        for group in groups {
            let name = group.name.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !name.isEmpty, name.count <= 100, name.rangeOfCharacter(from: .controlCharacters) == nil,
                  names.insert(name.lowercased()).inserted else {
                throw ReaderError(message: "Choose a unique, single-line work name (1–100 characters).")
            }
            guard group.commits.count >= 2, Set(group.commits.map(\.id)).count == group.commits.count else {
                throw ReaderError(message: "A group needs at least two distinct commits.")
            }
            for endpoint in group.commits { try endpoint.validate() }
        }
    }

    func containing(_ endpoint: LinkEndpoint) -> [WorkGroup] {
        groups.filter { $0.commits.contains { $0.id == endpoint.id } }
    }

    // The operation ID, never a similar name, determines which group can
    // receive new receipts after a partial success or a link-only retry.
    mutating func publish(work id: UUID, name: String, linkedCount: Int, verified: [LinkEndpoint]) throws {
        guard verified.count >= 2 else { throw ReaderError(message: "Two verified receipts are required.") }
        if let i = groups.firstIndex(where: { $0.id == id }) {
            // A crash may have saved the group but not its progress counter.
            // Manual membership edits must never be silently reversed.
            let recorded = groups[i].commits.map(\.id)
            if recorded == verified.map(\.id) { return }
            guard recorded == verified.prefix(linkedCount).map(\.id) else {
                throw ReaderError(message: "Group membership changed. Check Linked Work before continuing.")
            }
            groups[i].commits.append(contentsOf: verified.dropFirst(linkedCount))
        } else {
            guard linkedCount == 0 else {
                throw ReaderError(message: "The earlier group was removed. Archive and link these commits manually.")
            }
            groups.insert(WorkGroup(id: id, name: name, commits: verified), at: 0)
        }
        try validate()
    }

    mutating func create(_ name: String, second: LinkEndpoint) throws {
        guard let first = pending, first.id != second.id else {
            throw ReaderError(message: "Choose a different commit for the other end of the link.")
        }
        groups.insert(WorkGroup(id: UUID(), name: name.trimmingCharacters(in: .whitespacesAndNewlines),
                                commits: [first, second]), at: 0)
        pending = nil
    }

    mutating func include(_ endpoint: LinkEndpoint, in group: UUID) {
        guard let i = groups.firstIndex(where: { $0.id == group }) else { return }
        if let j = groups[i].commits.firstIndex(where: { $0.id == endpoint.id }) {
            // Repoint only on an explicit user action from the same verified
            // commit, never by matching a subject, time or branch label.
            groups[i].commits[j] = endpoint
        } else {
            groups[i].commits.append(endpoint)
        }
    }

    mutating func unlink(_ endpoint: LinkEndpoint, from group: UUID) {
        guard let i = groups.firstIndex(where: { $0.id == group }) else { return }
        groups[i].commits.removeAll { $0.id == endpoint.id }
        if groups[i].commits.count < 2 { groups.remove(at: i) }
    }

    mutating func changeName(_ id: UUID, to name: String) {
        guard let i = groups.firstIndex(where: { $0.id == id }) else { return }
        groups[i].name = name.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}
