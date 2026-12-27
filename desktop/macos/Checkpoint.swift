import Foundation

struct CheckRoot: Codable {
    let name, object, tip: String
    let symbolic: String?
}

struct Checkpoint: Codable {
    let version: Int
    let key: String
    let roots: [CheckRoot]
    let witness: String
}

struct CheckResult: Decodable {
    let snapshot: String
    let current: Checkpoint?
    let state: String
    let reason: String?
    let newIds: [String]

    private struct Input: Encodable {
        let request: RefQuery
        let baseline: Checkpoint?
    }

    static func compare(_ query: RefQuery, with saved: SavedCheck?, in catalog: RepoManagerState?) throws -> Self {
        let input = Input(request: query, baseline: saved?.checkpoint)
        let result: Self = try query.checkout.readVerified(in: catalog) {
            try Bridge.send(input, to: "desktop-checkpoint")
        }
        guard !result.snapshot.isEmpty,
              query.scope.snapshot == nil || result.snapshot == query.scope.snapshot,
              ["unset", "current", "new", "unverified", "empty"].contains(result.state),
              (result.state == "new") == !result.newIds.isEmpty,
              !(result.state == "current" || result.state == "new") || (saved != nil && result.current != nil),
              Set(result.newIds).count == result.newIds.count else {
            throw ReaderError(message: "The comparison could not be verified. Reload the history.")
        }
        return result
    }

    static func unavailable(_ reason: String) -> Self {
        Self(snapshot: "", current: nil, state: "unverified", reason: reason, newIds: [])
    }
}

// The local lookup key deliberately excludes changing HEAD and tracking tips.
// Git validates the saved tips and the administrative directory identity.
struct CheckIdentity: Codable, Hashable {
    let path, gitDir, family, instance: String
    let branch: String?
    let scope: RefScope

    init(_ request: RefQuery) {
        path = request.path
        gitDir = request.gitDir
        family = request.family
        instance = request.instance
        branch = request.branch
        scope = request.scope.live
    }

    static func == (a: Self, b: Self) -> Bool {
        a.family == b.family && a.instance == b.instance && a.scope == b.scope &&
        a.path.utf8.elementsEqual(b.path.utf8) && a.gitDir.utf8.elementsEqual(b.gitDir.utf8) &&
        a.branch.map { Data($0.utf8) } == b.branch.map { Data($0.utf8) }
    }

    func hash(into hasher: inout Hasher) {
        hasher.combine(family)
        hasher.combine(instance)
        hasher.combine(Data(path.utf8))
        hasher.combine(Data(gitDir.utf8))
        hasher.combine(branch)
        hasher.combine(scope)
    }
}

struct SavedCheck: Codable {
    let identity: CheckIdentity
    let checkpoint: Checkpoint
    let date: Date
    let example: Bool
}

// Keep review evidence separate from cursor and draft autosaves. The
// desktop session lock serializes app instances. Detect external edits too.
struct CheckpointStore {
    private struct File: Codable {
        let version: Int
        let entries: [SavedCheck]
    }
    private var data: Data?
    private var entries = [SavedCheck]()
    private static let limit = 16 * 1024 * 1024

    private static func file() throws -> URL {
        try Session.file().deletingLastPathComponent().appendingPathComponent("review-checkpoints.json")
    }

    private static func contents() throws -> Data? {
        let url = try file()
        let info: [FileAttributeKey: Any]
        do {
            info = try FileManager.default.attributesOfItem(atPath: url.path)
        } catch let error as CocoaError where error.code == .fileReadNoSuchFile {
            return nil
        }
        guard info[.type] as? FileAttributeType == .typeRegular,
              (info[.size] as? NSNumber)?.intValue ?? Int.max <= limit else {
            throw ReaderError(message: "Unsupported checkpoint file. The original was preserved.")
        }
        return try Data(contentsOf: url)
    }

    static func load() throws -> Self {
        guard let data = try contents() else { return Self() }
        let file = try JSONDecoder().decode(File.self, from: data)
        guard file.version == 1, Set(file.entries.map(\.identity)).count == file.entries.count else {
            throw ReaderError(message: "Invalid or duplicate checkpoint records.")
        }
        return Self(data: data, entries: file.entries)
    }

    func saved(for query: RefQuery) -> SavedCheck? {
        let key = CheckIdentity(query)
        return entries.first { $0.identity == key }
    }

    mutating func save(_ checkpoint: Checkpoint?, for query: RefQuery) throws {
        let key = CheckIdentity(query)
        var list = entries.filter { $0.identity != key }
        if let checkpoint {
            list.append(SavedCheck(identity: key, checkpoint: checkpoint, date: Date(), example: false))
        }
        let bytes = try JSONEncoder().encode(File(version: 1, entries: list))
        guard bytes.count <= Self.limit else {
            throw ReaderError(message: "The local checkpoint store is full. No record was replaced.")
        }
        let url = try Self.file()
        guard try Self.contents() == data else {
            throw ReaderError(message: "Checkpoint records changed. Reopen the app to review them.")
        }
        let temp = url.deletingLastPathComponent().appendingPathComponent(UUID().uuidString)
        guard FileManager.default.createFile(atPath: temp.path, contents: bytes, attributes: [.posixPermissions: 0o600]) else {
            throw ReaderError(message: "Cannot save the local checkpoint.")
        }
        if rename(temp.path, url.path) != 0 {
            try? FileManager.default.removeItem(at: temp)
            throw ReaderError(message: "Cannot replace the local checkpoint.")
        }
        entries = list
        data = bytes
    }
}
