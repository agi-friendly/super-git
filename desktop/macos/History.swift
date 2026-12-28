import Darwin
import Foundation

struct Commit: Codable {
    let sha: String
    let parents: [String]
    let author: String
    // Previously saved history records may contain only the short date.
    // Never substitute the author or an inferred timestamp for missing data.
    let committer: String?
    let authoredAt: String?
    let committedAt: String?
    let date: String
    let timestamp: Int64
    let subject: String
}

struct Worktree: Decodable {
    let path: String
    let branch: String?
    let bare: Bool
}

struct Cursor: Codable {
    let tip: String
    let offset: Int
    let snapshot: String
    let memberId: String
    let nextSha: String
    let nextParents: [String]
}

struct Location: Codable, Equatable {
    let path: String
    let family: String
    let gitDir: String
    let name: String
    let branch: String
    let instance: String?
    var memberId: String?

    // Legacy read-only locations may lack the generation. A write needs
    // a verified generation on its own request, independent of this match.
    func sameWorktree(as other: Location) -> Bool {
        family == other.family &&
            instance == other.instance &&
            (memberId == nil || other.memberId == nil || memberId == other.memberId) &&
            path.utf8.elementsEqual(other.path.utf8) &&
            gitDir.utf8.elementsEqual(other.gitDir.utf8)
    }

    func verifyGeneration() throws {
        guard let memberId, !memberId.isEmpty else {
            throw ReaderError(message: "Older saved location. Reopen the checkout to verify it.")
        }
        var lookup = Request(path: path, visit: Visit(location: self))
        lookup.metadataOnly = true
        _ = try lookup.read()
    }

    var folder: String { (path as NSString).lastPathComponent }

    var shortIdentity: String {
        let id = family.dropFirst("sha256:".count).prefix(8)
        return "\(id) / \((gitDir as NSString).lastPathComponent)"
    }

    var title: String {
        let label = name == folder ? name : "\(name)  /  \(folder)"
        return "\(label)    ·    \(branch)"
    }
}

struct Page: Decodable {
    let memberId: String
    let instance: String
    let path: String
    let family: String
    let gitDir: String
    let name: String
    let branch: String?
    let head: String?
    let worktrees: [Worktree]
    let commits: [Commit]
    let snapshot: String?
    let next: Cursor?
    let shallow: Bool?
    let selectionAvailable: Bool
    let changes: [Change]?
    let changesError: String?

    var location: Location {
        let branchName = branch ?? "Detached HEAD  \(head?.prefix(10) ?? "")"
        return Location(path: path, family: family, gitDir: gitDir, name: name, branch: branchName, instance: instance, memberId: memberId)
    }
}

struct Visit: Codable {
    let location: Location
    var selection: String?
}

struct Session: Codable {
    // Only a deliberate target change can move the pin after the first open.
    var target: Location?
    var visits: [Visit] = []

    // Optional to accept existing history-only sessions. Drafts belong to
    // verified roots, never to an array position, a branch label or a tab.
    var drafts: [Draft]?
    // Keep the original ordered paths as the open tabs for older profiles.
    var space: [String]?
    var manager: RepoManagerState?
    var treeLayout: Bool?
    var logColumns: LogColumnLayout?
    var watch: SpaceWatch?
    var cues: CueSettings?
    var refHistory: [RefHistory]?
    var lastCommit: LocalCommit?
    var lastTarget: Location?
    var commitReview: CommitReviewRecord?

    func draft(for place: Location) -> Draft? {
        drafts?.first { $0.location.sameWorktree(as: place) }
    }

    mutating func update(_ draft: Draft) {
        if let prior = commitReview?.draft, prior.location.sameWorktree(as: draft.location),
           !prior.matches(draft) { commitReview = nil }
        var others = (drafts ?? []).filter { !$0.location.sameWorktree(as: draft.location) }
        if !draft.message.isEmpty || !draft.files.isEmpty { others.append(draft) }
        drafts = others.isEmpty ? nil : others
    }

    mutating func show(_ visit: Visit) {
        if target == nil { target = visit.location }
        visits.removeAll { $0.location.path.utf8.elementsEqual(visit.location.path.utf8) }
        visits.insert(visit, at: 0)
    }

    static func file() throws -> URL {
        let location: URL
        if let home = Trial.environment["SUPER_GIT_DESKTOP_HOME"] {
            guard home.hasPrefix("/") else {
                throw ReaderError(message: "SUPER_GIT_DESKTOP_HOME must be absolute.")
            }
            location = URL(fileURLWithPath: home)
        } else {
            guard Trial.demoRoot == nil else { throw ReaderError(message: "Missing isolated demo state.") }
            location = try FileManager.default.url(for: .applicationSupportDirectory, in: .userDomainMask,
                                                   appropriateFor: nil, create: false)
                .appendingPathComponent("Super Git Organizer/Workspace")
        }
        let directory = location.resolvingSymlinksInPath()
        let parent = directory.deletingLastPathComponent()
        let markers = [".trial-ready.json", ".super-git-demo.json"]
        if markers.contains(where: { FileManager.default.fileExists(atPath: parent.appendingPathComponent($0).path) }),
           parent.appendingPathComponent("repos").path != Trial.demoRoot?.path {
            throw ReaderError(message: "Choose a workspace directory separate from example data.")
        }
        return directory.appendingPathComponent("session.json")
    }

    static func load() throws -> Session {
        let url = try file()
        guard FileManager.default.fileExists(atPath: url.path) else { return Session() }
        let saved = try JSONDecoder().decode(Session.self, from: Data(contentsOf: url))
        try saved.manager?.validate(tabs: saved.space ?? [])
        return saved
    }

    func save() throws {
        let url = try Self.file()
        try JSONEncoder().encode(self).write(to: url, options: .atomic)
        try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
    }
}

// Lock a stable sibling: the atomic session save replaces the JSON inode.
// Closing the process releases the lock, even after an abnormal exit.
final class SessionLock {
    private let descriptor: Int32

    init() throws {
        let directory = try Session.file().deletingLastPathComponent()
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true,
                                                attributes: [.posixPermissions: 0o700])
        let path = directory.appendingPathComponent("session.lock").path
        let fd = Darwin.open(path, O_CREAT | O_RDWR | O_CLOEXEC | O_NOFOLLOW, 0o600)
        guard fd >= 0 else { throw ReaderError(message: "Cannot open the session lock.") }
        guard flock(fd, LOCK_EX | LOCK_NB) == 0 else {
            Darwin.close(fd)
            throw ReaderError(message: "Session already in use. Return to the first window.")
        }
        descriptor = fd
    }

    deinit { Darwin.close(descriptor) }
}

struct ReaderError: LocalizedError, Decodable {
    let message: String
    let outcome: String?
    let diagnostic: String?

    init(message: String, outcome: String? = nil) {
        self.message = message
        self.outcome = outcome
        diagnostic = nil
    }

    var errorDescription: String? {
        message.hasPrefix("I/O error: ") ? String(message.dropFirst("I/O error: ".count)) : message
    }
}

struct Request: Encodable {
    let path: String
    let family: String?
    let gitDir: String?
    let selection: String?
    private let expectedInstance: String?
    private let expectedMemberId: String?
    var expectedCheckout: String?
    var cursor: Cursor?
    var metadataOnly = false
    var includeChanges = false

    init(path: String, visit: Visit? = nil, family: String? = nil) {
        self.path = path
        self.family = visit?.location.family ?? family
        gitDir = visit?.location.gitDir
        selection = visit?.selection
        expectedInstance = visit?.location.instance
        expectedMemberId = visit?.location.memberId
    }

    func read(control: ScanControl? = nil) throws -> Page {
        // A failed catalog check can leave only an unavailable shortcut.
        // It has never established a checkout and cannot authorize a read.
        if gitDir?.isEmpty == true {
            let guidance = Trial.demoRoot == nil ? "Review the folder in Repo Manager." :
                "Choose a new practice profile. Existing files were kept."
            throw ReaderError(message: "Unverified checkout. " + guidance)
        }
        guard gitDir == nil || expectedInstance != nil else {
            throw ReaderError(message: "Older saved checkout without a local identity. Reopen the folder explicitly.")
        }
        let page: Page = try Bridge.send(self, to: "desktop-reader", scan: control)
        // A different clone can occupy the exact same canonical path.
        if let expectedInstance, page.instance != expectedInstance {
            throw ReaderError(message: "Repository identity changed. Open the intended folder explicitly.", outcome: "identity_changed")
        }
        guard !page.memberId.isEmpty, expectedMemberId == nil || expectedMemberId == page.memberId else {
            throw ReaderError(message: "Checkout identity changed. Reopen the intended worktree explicitly.", outcome: "identity_changed")
        }
        return page
    }
}

enum Bridge {
    private struct Response<Output: Decodable>: Decodable {
        let ok: Bool
        let data: Output?
        let error: ReaderError?
        let commands: [GitCommand]?
    }

    static func send<Input: Encodable, Output: Decodable>(_ request: Input, to tool: String,
                                                         trace: CommandTrace? = nil, scan: ScanControl? = nil) throws -> Output {
        let process = Process()
        process.executableURL = Bundle.main.executableURL!.deletingLastPathComponent()
            .appendingPathComponent(tool)
        // A missing object must stay missing. Never prompt for a remote or credentials.
        var env = Trial.environment
        env["GIT_ALLOW_PROTOCOL"] = ""
        env["GIT_TERMINAL_PROMPT"] = "0"
        if tool == "desktop-fetch" {
            env["SUPER_GIT_DESKTOP_HOME"] = try Session.file().deletingLastPathComponent().resolvingSymlinksInPath().path
        }
        process.environment = env
        let input = Pipe()
        let output = Pipe()
        process.standardInput = input
        process.standardOutput = output
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        var data = try encoder.encode(request)
        defer { if tool == "desktop-fetch" { data.resetBytes(in: 0..<data.count) } }
        let limit = tool == "desktop-checkpoint" ? 8 * 1024 * 1024 : 1024 * 1024
        guard data.count <= limit else {
            throw ReaderError(message: "This request exceeds the desktop read limit.")
        }
        if let root = Trial.demoRoot { try ExampleSpace.validate(data, under: root, tool: tool) }
        if scan?.stopped == true { throw ReaderError(message: "Search stopped.") }
        try process.run()
        let monitor = scan?.monitor(process)
        defer { monitor?.cancel() }
        try input.fileHandleForWriting.write(contentsOf: data)
        try input.fileHandleForWriting.close()
        let bytes = output.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationReason == .exit, process.terminationStatus == 0 else {
            throw ReaderError(message: "Git helper stopped unexpectedly. Verify HEAD before retrying.")
        }
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let response = try decoder.decode(Response<Output>.self, from: bytes)
        trace?.commands.append(contentsOf: response.commands ?? [])
        guard response.ok, let result = response.data else {
            throw response.error ?? ReaderError(message: "No result. Verify HEAD before retrying.")
        }
        return result
    }
}
