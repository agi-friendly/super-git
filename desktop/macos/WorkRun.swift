import Foundation
import Darwin

enum WorkStatus: String, Codable {
    case pending, approved, executing, succeeded, failed, uncertain
}

struct WorkTarget: Codable {
    let draft: Draft
    let message: String
    let parent: String
    var status = WorkStatus.pending
    var detail = ""
    var manualCheckRequired: Bool?
    var planId: String?
    var receipt: LocalCommit?

    var location: Location { draft.location }
    var paths: [String] { draft.files.map(\.path) }

    init(draft: Draft, shared: String) throws {
        guard draft.location.memberId?.isEmpty == false else {
            throw ReaderError(message: "Reopen the worktree and select its staged files again.")
        }
        guard let head = draft.head, !draft.files.isEmpty, draft.workingPaths.isEmpty,
              draft.files.allSatisfy(\.staged), draft.location.instance?.isEmpty == false else {
            throw ReaderError(message: "Prepare the staged versions in each worktree first.")
        }
        self.draft = draft
        parent = head
        message = shared.isEmpty ? draft.message : shared
        guard !message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            throw ReaderError(message: "Each commit needs a message.")
        }
    }

    func preview(workId: UUID, trace: CommandTrace) throws -> (CommitInput, CommitPreview) {
        // Old journals must remain readable for receipt recovery, even
        // though an unbound draft can no longer start a new approval.
        guard location.memberId?.isEmpty == false else {
            throw ReaderError(message: "End this work and reselect the staged files in the original worktree.")
        }
        var request = Request(path: location.path, visit: Visit(location: location))
        request.metadataOnly = true
        request.includeChanges = true
        let page = try request.read()
        var copy = draft
        copy.message = message
        let input = try CommitInput(page: page, draft: copy, workId: workId)
        guard input.head == parent, input.branch == location.branch else {
            throw ReaderError(message: "The pinned branch changed. End this work and select the intended checkout again.")
        }
        return (input, try input.preview(trace: trace))
    }

    // Reconciliation only reads completed evidence. It must never call execute.
    func verifyReceipt(workId: UUID, trace: CommandTrace) throws -> LocalCommit {
        struct Check: Encodable {
            let action = "reconcile"
            let trace = true
            let path: String
            let gitDir: String
            let family: String
            let instance: String
            let workId: UUID
            let branch: String
            let head: String
            let planId: String
        }
        guard let planId, let instance = location.instance else {
            throw ReaderError(message: "Missing operation identity. Check this checkout manually.")
        }
        let request = Check(path: location.path, gitDir: location.gitDir, family: location.family,
                            instance: instance, workId: workId, branch: location.branch, head: parent, planId: planId)
        let confirmed: LocalCommit = try Bridge.send(request, to: "desktop-commit", trace: trace)
        guard confirmed.planId == planId, confirmed.parent == parent, confirmed.branch == location.branch,
              receipt == nil || receipt == confirmed else {
            throw ReaderError(message: "Receipt mismatch. Verify the target manually.")
        }
        return confirmed
    }
}

struct WorkRun: Codable {
    let id: UUID
    let name: String
    var targets: [WorkTarget]
    var linkedCount = 0
    var linkError: String?
    private let version: Int
    // Earlier journals have a final state but no timestamps or event log.
    var events: [WorkEvent]?

    var successes: [WorkTarget] { targets.filter { $0.status == .succeeded } }
    var complete: Bool { targets.allSatisfy { $0.status == .succeeded } }
    var canExecute: Bool {
        !complete && targets.allSatisfy { $0.status == .approved || $0.status == .succeeded }
    }
    var needsLink: Bool { successes.count >= 2 && linkedCount < successes.count }
    var unresolved: Bool { targets.contains { $0.status == .uncertain } }
    var canEnd: Bool {
        !targets.contains { $0.status == .executing || ($0.status == .uncertain && $0.manualCheckRequired != true) }
    }

    init(name: String, drafts: [Draft], shared: String) throws {
        version = 1
        id = UUID()
        self.name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        targets = try drafts.map { try WorkTarget(draft: $0, shared: shared) }
        events = [WorkEvent(.prepared)]
        try validate()
    }

    private func validate() throws {
        try validateEvents()
        guard version == 1, (2...4).contains(targets.count),
              Set(targets.map { $0.location.family }).count == targets.count,
              Set(targets.compactMap { $0.location.instance }).count == targets.count else {
            throw ReaderError(message: "Choose two to four different repositories, one checkout each.")
        }
        guard !name.isEmpty, name.count <= 100, name.rangeOfCharacter(from: .controlCharacters) == nil else {
            throw ReaderError(message: "Choose a single-line work name up to 100 characters.")
        }
        guard linkedCount == 0 || (linkedCount >= 2 && linkedCount <= successes.count) else {
            throw ReaderError(message: "Inconsistent work links. Check the local record.")
        }
        for target in targets {
            guard target.parent == target.draft.head, !target.paths.isEmpty, target.draft.workingPaths.isEmpty,
                  target.location.path.hasPrefix("/"), target.location.gitDir.hasPrefix("/"),
                  target.location.instance?.isEmpty == false,
                  (target.status == .succeeded) == (target.receipt != nil) else {
                throw ReaderError(message: "Invalid work record. Execution is disabled.")
            }
            if [.succeeded, .uncertain, .executing].contains(target.status), target.planId == nil {
                throw ReaderError(message: "Missing plan identity in the work record.")
            }
            if let receipt = target.receipt {
                guard receipt.parent == target.parent, receipt.planId == target.planId,
                      receipt.branch == target.location.branch else {
                    throw ReaderError(message: "Inconsistent commit receipt.")
                }
                try LinkEndpoint(location: target.location, sha: receipt.commit).validate()
            }
        }
    }

    mutating func revokeApprovals() {
        for i in targets.indices where targets[i].status == .approved {
            targets[i].status = .pending
            targets[i].detail = "Review again before executing."
        }
    }

    static func file() throws -> URL {
        try Session.file().deletingLastPathComponent().appendingPathComponent("work-run.json")
    }

    static func load() throws -> WorkRun? {
        let url = try file()
        guard FileManager.default.fileExists(atPath: url.path) else { return nil }
        return try read(url)
    }

    static func read(_ url: URL) throws -> WorkRun {
        let attributes = try FileManager.default.attributesOfItem(atPath: url.path)
        guard attributes[.type] as? FileAttributeType == .typeRegular else {
            throw ReaderError(message: "Expected a regular local work record.")
        }
        var result = try JSONDecoder().decode(WorkRun.self, from: Data(contentsOf: url))
        try result.validate()
        result.revokeApprovals()
        for i in result.targets.indices where result.targets[i].status == .executing {
            result.targets[i].status = .uncertain
            result.targets[i].detail = "Interrupted. Verify the receipt. Do not retry."
        }
        return result
    }

    // Only the in-memory window can hold approval. Persist the intent before
    // launching a writer, and persist its outcome before touching the next root.
    func save() throws {
        try validate()
        var snapshot = self
        snapshot.revokeApprovals()
        let url = try Self.file()
        let directory = url.deletingLastPathComponent()
        let temp = directory.appendingPathComponent(UUID().uuidString)
        guard FileManager.default.createFile(atPath: temp.path, contents: nil,
                                             attributes: [.posixPermissions: 0o600]) else {
            throw ReaderError(message: "Cannot write the work journal. No further commits will run.")
        }
        defer { try? FileManager.default.removeItem(at: temp) }
        let file = try FileHandle(forWritingTo: temp)
        try file.write(contentsOf: JSONEncoder().encode(snapshot))
        try file.synchronize()
        try file.close()
        guard Darwin.rename(temp.path, url.path) == 0 else {
            throw ReaderError(message: "Cannot publish the work journal. Check storage before continuing.")
        }
        let fd = Darwin.open(directory.path, O_RDONLY | O_DIRECTORY)
        guard fd >= 0 else { throw ReaderError(message: "Cannot verify the journal directory.") }
        defer { Darwin.close(fd) }
        guard fsync(fd) == 0 else { throw ReaderError(message: "Cannot sync the work journal.") }
    }

    func archive() throws {
        guard canEnd else { throw ReaderError(message: "Resolve outstanding receipts first.") }
        try save()
        let url = try Self.file()
        let destination = url.deletingLastPathComponent().appendingPathComponent("work-\(id.uuidString).json")
        try FileManager.default.moveItem(at: url, to: destination)
    }
}
