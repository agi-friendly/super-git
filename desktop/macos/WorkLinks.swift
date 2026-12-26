import Foundation

// A checkout tells us where to open a log. Membership follows the repository
// and full commit ID, including shared history seen through a sibling tree.
struct LinkEndpoint: Codable, Equatable {
    let location: Location
    let sha: String

    var id: LogEntry.ID {
        LogEntry.ID(family: location.family, instance: location.instance, sha: sha)
    }

    var shortTitle: String { "\(location.folder)  ·  \(sha.prefix(10))" }

    func validate() throws {
        let hex = CharacterSet(charactersIn: "0123456789abcdef")
        guard [40, 64].contains(sha.utf8.count), sha.unicodeScalars.allSatisfy(hex.contains),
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
    }

    func locate() throws -> EndpointStatus {
        try validate()
        let lookup = Lookup(path: location.path, gitDir: location.gitDir, family: location.family,
                            instance: location.instance ?? "", sha: sha)
        return try Bridge.send(lookup, to: "desktop-locate")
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
        case "outside_history": reason = "Commit outside this HEAD history. The branch may have changed."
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
