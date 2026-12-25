import Foundation

struct Commit: Codable {
    let sha: String
    let parents: [String]
    let author: String
    let date: String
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
}

struct Location: Codable, Equatable {
    let path: String
    let family: String
    let gitDir: String
    let name: String
    let branch: String

    var shortIdentity: String {
        let id = family.dropFirst("sha256:".count).prefix(8)
        return "\(id) / \(URL(fileURLWithPath: gitDir).lastPathComponent)"
    }

    var title: String {
        let folder = URL(fileURLWithPath: path).lastPathComponent
        let label = name == folder ? name : "\(name)  /  \(folder)"
        return "\(label)    ·    \(branch)"
    }
}

struct Page: Decodable {
    let path: String
    let family: String
    let gitDir: String
    let name: String
    let branch: String?
    let head: String?
    let worktrees: [Worktree]
    let commits: [Commit]
    let next: Cursor?
    let selectionAvailable: Bool

    var location: Location {
        let branchName = branch ?? "Detached HEAD  \(head?.prefix(10) ?? "")"
        return Location(path: path, family: family, gitDir: gitDir, name: name, branch: branchName)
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

    mutating func show(_ visit: Visit) {
        if target == nil { target = visit.location }
        visits.removeAll { $0.location.path == visit.location.path }
        visits.insert(visit, at: 0)
    }

    static func file() throws -> URL {
        if let home = ProcessInfo.processInfo.environment["SUPER_GIT_DESKTOP_HOME"] {
            guard home.hasPrefix("/") else {
                throw ReaderError(message: "SUPER_GIT_DESKTOP_HOME must be absolute.")
            }
            return URL(fileURLWithPath: home).appendingPathComponent("session.json")
        }
        return try FileManager.default.url(for: .applicationSupportDirectory, in: .userDomainMask,
                                            appropriateFor: nil, create: false)
            .appendingPathComponent("Super Git/session.json")
    }

    static func load() throws -> Session {
        let url = try file()
        guard FileManager.default.fileExists(atPath: url.path) else { return Session() }
        return try JSONDecoder().decode(Session.self, from: Data(contentsOf: url))
    }

    func save() throws {
        let url = try Self.file()
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(),
                                                withIntermediateDirectories: true,
                                                attributes: [.posixPermissions: 0o700])
        try JSONEncoder().encode(self).write(to: url, options: .atomic)
    }
}

struct ReaderError: LocalizedError, Decodable {
    let message: String
    var errorDescription: String? { message }
}

struct Request: Encodable {
    let path: String
    let family: String?
    let gitDir: String?
    let selection: String?
    var cursor: Cursor?
    var metadataOnly = false

    init(path: String, visit: Visit? = nil, family: String? = nil) {
        self.path = path
        self.family = visit?.location.family ?? family
        gitDir = visit?.location.gitDir
        selection = visit?.selection
    }

    private struct Response: Decodable {
        let data: Page?
        let error: ReaderError?
    }

    func read() throws -> Page {
        let process = Process()
        process.executableURL = Bundle.main.executableURL!.deletingLastPathComponent()
            .appendingPathComponent("desktop-reader")
        // A missing object must stay missing. Never prompt for a remote or credentials.
        var env = ProcessInfo.processInfo.environment
        env["GIT_ALLOW_PROTOCOL"] = ""
        env["GIT_TERMINAL_PROMPT"] = "0"
        process.environment = env
        let input = Pipe()
        let output = Pipe()
        process.standardInput = input
        process.standardOutput = output
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        let data = try encoder.encode(self)
        try process.run()
        try input.fileHandleForWriting.write(contentsOf: data)
        try input.fileHandleForWriting.close()
        let bytes = output.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let response = try decoder.decode(Response.self, from: bytes)
        guard let page = response.data else {
            throw response.error ?? ReaderError(message: "No response from the Git reader.")
        }
        return page
    }
}
