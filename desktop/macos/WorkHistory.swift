import Foundation

// A trace belongs to one synchronous helper call. Collect it even when Git
// refuses the operation. A lost process response has no command results.
struct GitCommand: Codable {
    let command: String
    let exitCode: Int?
    let elapsedMs: UInt64

    // The journal displays operation labels, never replayable command lines.
    static let labels: Set<String> = [
        "git rev-parse", "git worktree list", "git ls-files", "git status", "git symbolic-ref",
        "git var", "git config", "git diff", "git diff --cached", "git diff-index",
        "git diff-tree", "git read-tree", "git update-index", "git write-tree",
        "git commit-tree", "git cat-file", "git check-ref-format", "git update-ref --stdin",
        "git show-ref", "git hash-object --stdin",
    ]
}

final class CommandTrace {
    var commands = [GitCommand]()
}

enum EventKind: String, Codable {
    case prepared, reviewed, blocked, executing, committed, failed, uncertain
    case recovered, unverified, linked, linkFailed, sessionError

    var title: String {
        switch self {
        case .prepared: return "Work prepared"
        case .reviewed: return "Preview ready"
        case .blocked: return "Review blocked"
        case .executing: return "Commit requested"
        case .committed: return "Commit success recorded"
        case .failed: return "Commit refused"
        case .uncertain: return "Outcome uncertain"
        case .recovered: return "Recovery recorded after receipt check"
        case .unverified: return "Receipt check failed"
        case .linked: return "Links saved"
        case .linkFailed: return "Link save failed"
        case .sessionError: return "Session update failed"
        }
    }

    var problem: Bool {
        [.blocked, .failed, .uncertain, .unverified, .linkFailed, .sessionError].contains(self)
    }
}

struct WorkEvent: Codable {
    let time: TimeInterval
    let kind: EventKind
    let index: Int?
    let detail: String
    let commands: [GitCommand]

    init(_ kind: EventKind, index: Int? = nil, detail: String = "", commands: [GitCommand] = []) {
        time = Date().timeIntervalSince1970
        self.kind = kind
        self.index = index
        self.detail = detail
        self.commands = commands
    }
}

extension WorkRun {
    func validateEvents() throws {
        let malformed = ReaderError(message: "Inconsistent local activity record.")
        for event in events ?? [] {
            guard event.time.isFinite, event.time >= 0,
                  event.commands.allSatisfy({ GitCommand.labels.contains($0.command) &&
                      ($0.exitCode.map { (0...255).contains($0) } ?? true) }) else { throw malformed }
            switch event.kind {
            case .prepared, .linked, .linkFailed:
                guard event.index == nil else { throw malformed }
            default:
                guard let i = event.index, targets.indices.contains(i) else { throw malformed }
                if event.kind == .committed || event.kind == .recovered {
                    guard targets[i].status == .succeeded, targets[i].receipt?.commit == event.detail else {
                        throw malformed
                    }
                }
            }
        }
    }

    mutating func record(_ kind: EventKind, index: Int? = nil, detail: String = "", commands: [GitCommand] = []) {
        if events == nil { events = [] }
        events?.append(WorkEvent(kind, index: index, detail: detail, commands: commands))
    }
}

struct WorkRecord {
    let run: WorkRun
    let active: Bool

    var events: [WorkEvent] { run.events ?? [] }
    var lastDate: Date? { events.last.map { Date(timeIntervalSince1970: $0.time) } }
    var needsAttention: Bool {
        run.unresolved || run.needsLink || run.targets.contains { $0.status == .failed }
    }
    var result: String {
        if run.unresolved { return "Uncertain" }
        if run.needsLink { return "Links pending" }
        if run.complete { return "Completed" }
        if !run.successes.isEmpty { return "Partial" }
        if run.targets.contains(where: { $0.status == .failed }) { return "Failed" }
        return active ? "Needs review" : "Ended"
    }

    func matches(_ query: String, range: Int, filter: Int, now: Date = Date()) -> Bool {
        switch filter {
        case 1: guard active else { return false }
        case 2: guard !active else { return false }
        case 3: guard needsAttention || (!run.complete && active) else { return false }
        case 4: guard events.contains(where: { $0.kind.problem }) || needsAttention else { return false }
        case 5: guard run.complete && !run.needsLink else { return false }
        default: break
        }
        if range != 0 {
            let calendar = Calendar.current
            let today = calendar.startOfDay(for: now)
            let interval: DateInterval?
            if range == 3 {
                interval = calendar.date(byAdding: .weekOfYear, value: -1, to: today)
                    .flatMap { calendar.dateInterval(of: .weekOfYear, for: $0) }
            } else {
                let days = range == 1 ? 1 : (range == 2 ? 7 : 30)
                let start = calendar.date(byAdding: .day, value: 1 - days, to: today)
                let end = calendar.date(byAdding: .day, value: 1, to: today)
                interval = start.flatMap { lower in end.map { DateInterval(start: lower, end: $0) } }
            }
            // Include work active during that interval even if retried later.
            guard let interval, events.contains(where: {
                let date = Date(timeIntervalSince1970: $0.time)
                return date >= interval.start && date < interval.end
            }) else { return false }
        }
        guard !query.isEmpty else { return true }
        func hit(_ text: String) -> Bool { text.localizedCaseInsensitiveContains(query) }
        if hit(run.name) || hit(run.id.uuidString) || hit(result) { return true }
        if events.contains(where: { hit($0.kind.title) || hit($0.detail) || $0.commands.contains { hit($0.command) } }) {
            return true
        }
        return run.targets.contains { target in
            hit(target.location.title) || hit(target.message) || hit(target.receipt?.commit ?? "") ||
            hit(target.detail) || target.paths.contains(where: hit)
        }
    }
}

struct WorkCatalog {
    var records = [WorkRecord]()
    var rejected = 0

    static func load() throws -> Self {
        let current = try WorkRun.file()
        let directory = current.deletingLastPathComponent()
        var result = Self()
        let urls = try FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil)
        for url in urls {
            let active = url.lastPathComponent == current.lastPathComponent
            let stem = url.deletingPathExtension().lastPathComponent
            guard url.pathExtension == "json", stem.hasPrefix("work-") else { continue }
            let archiveID = UUID(uuidString: String(stem.dropFirst(5)))
            guard active || archiveID != nil else { continue }
            do {
                let run = try WorkRun.read(url)
                guard active || archiveID == run.id else { throw ReaderError(message: "Archive ID mismatch.") }
                result.records.append(WorkRecord(run: run, active: active))
            } catch {
                // One invalid record cannot hide all the other archived work.
                result.rejected += 1
            }
        }
        result.records.sort {
            if $0.active != $1.active { return $0.active }
            return ($0.lastDate ?? .distantPast) > ($1.lastDate ?? .distantPast)
        }
        return result
    }
}

struct CommitFile: Decodable {
    let path: String
    let status: String
}

struct CommitDetail: Decodable {
    let sha: String
    let subject: String
    let message: String
    let author: String
    let date: String
    let parents: [String]
    let tree: String
    let files: [CommitFile]
    let patch: String
    let verified: Bool

    struct Proof: Encodable {
        let workId: UUID
        let planId: String
        let parent: String
        let branch: String
        let tree: String
    }

    private struct Lookup: Encodable {
        let path: String
        let gitDir: String
        let family: String
        let instance: String
        let sha: String
        let proof: Proof?
    }

    func checkSelection(_ target: WorkTarget) throws {
        let messageBytes = target.message + (target.message.utf8.last == 10 ? "" : "\n")
        var expected = Set(target.draft.files.map(\.pathKey))
        // The object viewer reports a rename as a deletion and an addition.
        for file in target.draft.files where file.index == "R" {
            if let original = file.original { expected.insert(Data(original.utf8)) }
        }
        guard message.utf8.elementsEqual(messageBytes.utf8),
              expected == Set(files.map { Data($0.path.utf8) }) else {
            throw ReaderError(message: "The recorded message or selected paths differ from the Git commit.")
        }
    }

    static func read(_ endpoint: LinkEndpoint, proof: Proof? = nil, catalog: RepoManagerState? = nil) throws -> Self {
        try endpoint.validate()
        let place = endpoint.location
        let request = Lookup(path: place.path, gitDir: place.gitDir, family: place.family,
                             instance: place.instance ?? "", sha: endpoint.sha, proof: proof)
        let result: Self = try place.readVerified(in: catalog) {
            try Bridge.send(request, to: "desktop-history")
        }
        guard result.sha == endpoint.sha, result.verified == (proof != nil) else {
            throw ReaderError(message: "The returned commit does not match the selection.")
        }
        if let proof, result.tree != proof.tree || result.parents != [proof.parent] {
            throw ReaderError(message: "Recorded tree or parent differs from Git.")
        }
        return result
    }
}
