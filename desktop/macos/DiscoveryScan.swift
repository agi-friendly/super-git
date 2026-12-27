import Foundation

// The UI owns the lifetime of one explicit scan. Cancellation applies to
// both enumeration and the currently running, read-only catalog helper.
// Only the cancellation flag is mutable. Both accessors hold the lock.
final class ScanControl: @unchecked Sendable {
    private let lock = NSLock()
    private var cancelled = false
    private let deadline: DispatchTime

    init(seconds: Int = 15) {
        deadline = .now() + .seconds(seconds)
    }

    func cancel() {
        lock.lock()
        cancelled = true
        lock.unlock()
    }

    var reason: String? {
        lock.lock()
        defer { lock.unlock() }
        if cancelled { return "Cancelled" }
        if DispatchTime.now() >= deadline { return "Time limit reached" }
        return nil
    }

    var stopped: Bool { reason != nil }

    func monitor(_ process: Process) -> DispatchSourceTimer {
        let timer = DispatchSource.makeTimerSource(queue: .global(qos: .utility))
        timer.schedule(deadline: .now() + .milliseconds(100), repeating: .milliseconds(100))
        timer.setEventHandler { [weak process] in
            if self.stopped, let process, process.isRunning { process.terminate() }
        }
        timer.resume()
        return timer
    }
}

struct DiscoveryRow {
    let path: String
    let status: String
    let detail: String
    var checkout: ScanRoot?
    var entry: RepoEntry?

    var selectable: Bool { checkout != nil && entry != nil }

    // The verifier accepts a linked admin only at .git/worktrees/<id>.
    // Keep each family's rows together without grouping by display name.
    private var familyPath: String {
        guard let entry else { return path }
        if entry.main { return entry.location.gitDir }
        let worktrees = (entry.location.gitDir as NSString).deletingLastPathComponent
        return (worktrees as NSString).deletingLastPathComponent
    }

    static func ordered(_ left: Self, _ right: Self) -> Bool {
        if left.selectable != right.selectable { return left.selectable }
        if (left.entry != nil) != (right.entry != nil) { return left.entry != nil }
        let a = left.familyPath.utf8, b = right.familyPath.utf8
        if !a.elementsEqual(b) { return a.lexicographicallyPrecedes(b) }
        if left.entry?.main != right.entry?.main { return left.entry?.main == true }
        return left.path.utf8.lexicographicallyPrecedes(right.path.utf8)
    }
}

struct DiscoveryScan {
    private struct Request: Encodable {
        let path: String
        let discoveryRoot: String
    }

    private(set) var rows: [DiscoveryRow] = []
    private(set) var directories = 0
    private(set) var roots: [ScanRoot] = []
    private(set) var issues = 0
    private(set) var partial: String?
    private(set) var cancelled = false
    private(set) var stale = false
    private(set) var markers = 0
    private(set) var lastBatch = 0
    var remaining: Int { pending.count }
    var canContinue: Bool { !pending.isEmpty && !cancelled && !stale && !timedOut }
    static let markerLimit = 100
    private struct Candidate {
        let node: ScanRoot
        let root: ScanRoot
    }

    // Kept only while the review panel is open. A restart replaces both
    // the filesystem snapshot and all decisions made against it.
    private var pending = [Candidate]()
    private var stamps = [DiscoveryWalker.Stamp]()
    private var seen = Set<Data>()
    private var timedOut = false
    private var coverage: String?
    private static let issueLimit = 100

    private static func unchanged(_ root: ScanRoot, checkout: Bool) throws {
        let (actual, kind) = try DiscoveryWalker.inspect(root.path)
        if actual == root {
            switch kind {
            case .checkout where checkout, .folder where !checkout: return
            default: break
            }
        }
        throw ReaderError(message: "Folder changed. Restore the original folder and search again.")
    }

    static func verifyKnown(_ path: String, root: ScanRoot) throws -> RepoEntry {
        try unchanged(root, checkout: false)
        let (node, _) = try DiscoveryWalker.inspect(path)
        guard node.path.utf8.elementsEqual(path.utf8) else {
            throw ReaderError(message: "The saved checkout path changed.")
        }
        return try verify(node, in: root, control: ScanControl(seconds: 3))
    }

    private static func verify(_ node: ScanRoot, in root: ScanRoot, control: ScanControl) throws -> RepoEntry {
        guard node.path.utf8.starts(with: (root.path + "/").utf8), !control.stopped else {
            throw ReaderError(message: "Outside the selected root or search stopped.")
        }
        try unchanged(root, checkout: false)
        try unchanged(node, checkout: true)
        let request = Request(path: node.path, discoveryRoot: root.path)
        let reply: RepoCatalog.Response = try Bridge.send(request, to: "desktop-catalog", scan: control)
        guard !control.stopped, reply.selected.utf8.elementsEqual(node.path.utf8),
              reply.entries.count == 1, var row = reply.entries.first?.entry, row.available,
              row.location.path.utf8.elementsEqual(node.path.utf8),
              row.location.gitDir.utf8.starts(with: (root.path + "/").utf8) else {
            throw ReaderError(message: "Could not verify this checkout inside the selected root.")
        }
        try unchanged(node, checkout: true)
        try unchanged(root, checkout: false)
        row.discoveredIn = root
        return row
    }

    private mutating func issue(_ path: String, _ reason: String, status: String = "Skipped") {
        issues += 1
        if issues <= Self.issueLimit {
            rows.append(DiscoveryRow(path: path, status: status, detail: reason))
        }
        if reason.contains("limit") || reason.contains("permission") || reason.contains("interrupted") {
            partial = partial ?? "Some folders could not be searched"
        }
    }

    private mutating func consider(_ node: ScanRoot, in root: ScanRoot, state: RepoManagerState,
                                   known: [Location], control: ScanControl) {
        let key = Data(node.path.utf8)
        markers += 1
        lastBatch += 1
        do {
            let entry = try Self.verify(node, in: root, control: control)
            // A narrower overlapping root may not contain this worktree's
            // admin directory. Deduplicate only after a full verification.
            seen.insert(key)
            if let rejected = rows.firstIndex(where: { $0.status == "Skipped" && $0.path.utf8.elementsEqual(node.path.utf8) }) {
                rows.remove(at: rejected)
                issues -= 1
            }
            let location = entry.location
            let matches = known.filter { $0.path.utf8.elementsEqual(node.path.utf8) }
            guard matches.allSatisfy({ location.sameWorktree(as: $0) }),
                  state.entry(node.path).map({ $0.location.sameWorktree(as: location) }) != false else {
                issue(node.path, "The saved checkout identity changed. No replacement was registered.", status: "Changed")
                return
            }
            let saved = state.entry(node.path) != nil
            let kind = entry.main ? "Main Worktree" : "Linked Worktree"
            rows.append(DiscoveryRow(path: node.path, status: saved ? "Registered" : "New",
                                     detail: kind + "  ·  " + location.branch,
                                     checkout: saved ? nil : node, entry: entry))
        } catch {
            if control.stopped { return }
            if !rows.contains(where: { $0.path.utf8.elementsEqual(node.path.utf8) }) {
                issue(node.path, error.localizedDescription)
            }
        }
    }

    init(requested: [ScanRoot], state: RepoManagerState, known: [Location],
         control: ScanControl, progress: (String, String) -> Void) {
        for root in requested {
            if control.stopped { break }
            if let prior = state.scanRoots?.first(where: { $0.path.utf8.elementsEqual(root.path.utf8) }),
               prior != root {
                issue(root.path, "The saved search root was replaced.", status: "Changed")
                partial = "A saved root changed"
                continue
            }
            do {
                try Self.unchanged(root, checkout: false)
            } catch {
                issue(root.path, error.localizedDescription, status: "Unavailable")
                partial = "A root is unavailable"
                continue
            }
            roots.append(root)
            let base = directories
            var candidates = [Candidate]()
            let visited = DiscoveryWalker.walk(root, stop: { control.stopped }, record: { stamp in
                self.stamps.append(stamp)
            }, visit: { node in
                candidates.append(Candidate(node: node, root: root))
            }, issue: { path, reason in
                self.issue(path, reason)
            }, progress: { count in
                if count == 1 || count % 50 == 0 { progress("\(base + count) folders checked", root.path) }
            })
            directories += visited
            // Enumeration order is filesystem-specific. Keep page boundaries
            // stable within each chosen root, without guessing Git families.
            pending += candidates.sorted { $0.node.path.utf8.lexicographicallyPrecedes($1.node.path.utf8) }
        }
        coverage = partial
        checkBatch(state: state, known: known, control: control, progress: progress)
        // A pruned search is not proof of deletion. Queued candidates have
        // their own pending count and must not be reported as missing.
        var reported = Set(rows.map { Data($0.path.utf8) })
        reported.formUnion(pending.map { Data($0.node.path.utf8) })
        for entry in state.entries {
            let path = entry.location.path
            guard requested.contains(where: { path.utf8.starts(with: ($0.path + "/").utf8) }),
                  reported.insert(Data(path.utf8)).inserted else { continue }
            issue(path, "Saved checkout not verified in this search. Its registration is retained.",
                  status: entry.available ? "Not verified" : "Unavailable")
        }
        rows.sort(by: DiscoveryRow.ordered)
    }

    private mutating func checkBatch(state: RepoManagerState, known: [Location], control: ScanControl,
                                     progress: (String, String) -> Void) {
        lastBatch = 0
        partial = coverage
        var advanced = 0
        while advanced < pending.count && lastBatch < Self.markerLimit && !control.stopped {
            let candidate = pending[advanced]
            advanced += 1
            guard !seen.contains(Data(candidate.node.path.utf8)) else { continue }
            progress("Checking Git marker \(markers + 1)", candidate.node.path)
            consider(candidate.node, in: candidate.root, state: state, known: known, control: control)
        }
        pending.removeFirst(advanced)
        let verified = seen
        pending.removeAll { verified.contains(Data($0.node.path.utf8)) }
        coverage = partial
        if !pending.isEmpty { partial = "Checkout limit reached" }
        recordStop(control)
    }

    mutating func resume(state: RepoManagerState, known: [Location], control: ScanControl,
                         progress: (String, String) -> Void) {
        guard canContinue else { return }
        lastBatch = 0
        // Recheck the bounded snapshot without enumerating new folders.
        // An earlier page may already have checked rows. Never reinterpret
        // those choices using a new pathname, marker or parent.
        guard revalidate(control, progress: progress) else { return }
        checkBatch(state: state, known: known, control: control, progress: progress)
        _ = revalidate(control, progress: progress)
        rows.sort(by: DiscoveryRow.ordered)
    }

    private mutating func revalidate(_ control: ScanControl, progress: (String, String) -> Void) -> Bool {
        for (index, stamp) in stamps.enumerated() {
            if control.stopped { recordStop(control); return false }
            if index % 100 == 0 {
                progress("Rechecking folder \(index + 1) of \(stamps.count)", stamp.node.path)
            }
            guard (try? DiscoveryWalker.matches(stamp)) == true else {
                stale = true
                partial = "Search folders changed"
                return false
            }
        }
        return true
    }

    mutating func recordStop(_ control: ScanControl) {
        if let reason = control.reason {
            cancelled = reason == "Cancelled"
            timedOut = !cancelled
            partial = reason
        }
    }

    func applying(_ selected: IndexSet, to state: RepoManagerState, control: ScanControl) throws -> RepoManagerState {
        guard !cancelled, !stale, !roots.isEmpty, selected.count <= Self.markerLimit else {
            throw ReaderError(message: "Search again before saving up to 100 worktrees.")
        }
        var next = state
        var saved = state.scanRoots ?? []
        for root in roots {
            try Self.unchanged(root, checkout: false)
            if !saved.contains(root) { saved.append(root) }
        }
        guard saved.count <= RepoManagerState.limit else {
            throw ReaderError(message: "This build remembers up to 32 search roots.")
        }
        next.scanRoots = saved
        // Never widen a selection to siblings. Recheck the reviewed identity
        // and branch at the last moment, then publish a single local save.
        var witnesses = [(ScanRoot, ScanRoot, String, [String])]()
        for i in selected {
            guard rows.indices.contains(i), let entry = rows[i].entry,
                  let node = rows[i].checkout, let root = entry.discoveredIn,
                  saved.contains(root), next.entry(node.path) == nil else {
                throw ReaderError(message: "The selection is stale. Search again.")
            }
            let admin = entry.location.gitDir
            let stamp = try DiscoveryWalker.approvalStamp(node, root: root, admin: admin)
            witnesses.append((node, root, admin, stamp))
            let fresh = try Self.verify(node, in: root, control: control)
            guard fresh.location.sameWorktree(as: entry.location), fresh.main == entry.main,
                  fresh.location.branch.utf8.elementsEqual(entry.location.branch.utf8) else {
                throw ReaderError(message: "Checkout or branch changed after review. Search again.")
            }
            next.entries.append(fresh)
            next.forgotten?.removeAll { $0.path.utf8.elementsEqual(fresh.location.path.utf8) }
        }
        // An earlier selection could move while Git verifies later entries.
        // Check all folder identities once more before publishing the batch.
        for root in roots { try Self.unchanged(root, checkout: false) }
        for (node, root, admin, stamp) in witnesses {
            guard !control.stopped, try DiscoveryWalker.approvalStamp(node, root: root, admin: admin) == stamp else {
                throw ReaderError(message: "A selected checkout changed while verifying. Search again.")
            }
        }
        guard !control.stopped else { throw ReaderError(message: "Verification stopped. No changes saved.") }
        return next
    }
}
