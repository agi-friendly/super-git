import Foundation

// The UI owns the lifetime of one explicit scan. Cancellation applies to
// both enumeration and the currently running, read-only catalog helper.
// Only the cancellation flag is mutable. Both accessors hold the lock.
final class ScanControl: @unchecked Sendable {
    private let lock = NSLock()
    private var cancelled = false
    private let deadline: DispatchTime

    // A single slow path still has its own deadline. Leaving Manager
    // cancels the entire refresh, including the helper currently in flight.
    private let parent: ScanControl?

    init(seconds: Int = 15, parent: ScanControl? = nil) {
        self.parent = parent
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
        if let reason = parent?.reason { return reason }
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

    var scope: ScanRoot?
    var proof: String?

    var needsReview: Bool { scope != nil && checkout != nil && entry == nil && proof != nil }
    var selectable: Bool { checkout != nil && entry != nil && proof != nil }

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
        if left.needsReview != right.needsReview { return left.needsReview }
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
        let assess: Bool?
        let reviewProof: String?
    }

    private enum Inspection {
        case pending(String)
        case verified(RepoEntry, String)
    }

    private(set) var rows: [DiscoveryRow] = []
    private var families = [String: FamilySnapshot]()

    mutating func registered(_ picks: IndexSet) {
        for index in picks {
            let old = rows[index]
            rows[index] = DiscoveryRow(path: old.path, status: "Registered", detail: old.detail, entry: old.entry)
        }
        rows.sort(by: DiscoveryRow.ordered)
    }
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

    static func verifyKnown(_ path: String, root: ScanRoot, approved: String?, refresh: ScanControl? = nil) throws -> RepoEntry {
        try unchanged(root, checkout: false)
        let (node, _) = try DiscoveryWalker.inspect(path)
        guard node.path.utf8.elementsEqual(path.utf8) else {
            throw ReaderError(message: "The saved checkout path changed.")
        }
        let control = ScanControl(seconds: 3, parent: refresh)
        switch try inspect(node, in: root, control: control) {
        case .verified(let row, _):
            return row
        case .pending(let proof):
            guard approved == proof else {
                throw ReaderError(message: "Settings changed. Rescan and review this checkout.")
            }
            var entry = try verified(node, in: root, proof: proof, control: control)
            entry.reviewProof = proof
            return entry
        }
    }

    private static func inspect(_ node: ScanRoot, in root: ScanRoot, proof: String? = nil,
                                control: ScanControl) throws -> Inspection {
        guard node.path.utf8.starts(with: (root.path + "/").utf8), !control.stopped else {
            throw ReaderError(message: "Outside the selected root or search stopped.")
        }
        try unchanged(root, checkout: false)
        try unchanged(node, checkout: true)
        let request = Request(path: node.path, discoveryRoot: root.path,
                              assess: proof == nil ? true : nil, reviewProof: proof)
        let reply: RepoCatalog.Response = try Bridge.send(request, to: "desktop-catalog", scan: control)
        try unchanged(node, checkout: true)
        try unchanged(root, checkout: false)
        guard !control.stopped, reply.selected.utf8.elementsEqual(node.path.utf8),
              let verified = reply.proof, !verified.isEmpty, proof == nil || proof == verified,
              let needsReview = reply.needsReview else {
            throw ReaderError(message: "Checkout verification changed or was interrupted. Search again.")
        }
        if needsReview && proof == nil && reply.entries.isEmpty { return .pending(verified) }
        guard !needsReview, reply.entries.count == 1, var row = reply.entries.first?.entry, row.available,
              row.location.path.utf8.elementsEqual(node.path.utf8),
              row.location.gitDir.utf8.starts(with: (root.path + "/").utf8) else {
            throw ReaderError(message: "Could not verify this checkout inside the selected root.")
        }
        row.discoveredIn = root
        return .verified(row, verified)
    }

    private static func verified(_ node: ScanRoot, in root: ScanRoot, proof: String,
                                 control: ScanControl) throws -> RepoEntry {
        guard case .verified(let entry, _) = try inspect(node, in: root, proof: proof, control: control) else {
            throw ReaderError(message: "Review this checkout again before registering.")
        }
        return entry
    }

    private static func row(_ entry: RepoEntry, node: ScanRoot, state: RepoManagerState,
                            known: [Location], proof: String) throws -> DiscoveryRow {
        let place = entry.location
        let prior = state.entry(node.path)
        let matches = known.filter { $0.path.utf8.elementsEqual(node.path.utf8) }
        guard matches.allSatisfy({ place.sameWorktree(as: $0) }),
              prior.map({ place.sameWorktree(as: $0.location) }) != false else {
            throw ReaderError(message: "The saved checkout identity changed. No replacement was registered.")
        }
        let kind = entry.main ? "Main Worktree" : "Linked Worktree"
        let renewing = prior?.discoveredIn == entry.discoveredIn && prior != nil &&
            entry.reviewProof != nil && prior?.reviewProof != entry.reviewProof
        let status = prior == nil ? "New" : (renewing ? "Reconfirm" : "Registered")
        return DiscoveryRow(path: node.path, status: status, detail: kind + "  ·  " + place.branch,
                            checkout: prior == nil || renewing ? node : nil, entry: entry, proof: proof)
    }

    mutating func review(_ index: Int, state: RepoManagerState, known: [Location],
                         control: ScanControl) throws {
        guard !stale, !cancelled, rows.indices.contains(index), rows[index].needsReview,
              let node = rows[index].checkout, let root = rows[index].scope,
              let proof = rows[index].proof else {
            throw ReaderError(message: "This review is no longer available. Search again.")
        }
        var entry = try Self.verified(node, in: root, proof: proof, control: control)
        entry.reviewProof = proof
        rows[index] = try Self.row(entry, node: node, state: state, known: known, proof: proof)
        rows.sort(by: DiscoveryRow.ordered)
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

    private mutating func markVerified(_ path: String, key: Data) {
        seen.insert(key)
        if let i = rows.firstIndex(where: { $0.status == "Skipped" && $0.path.utf8.elementsEqual(path.utf8) }) {
            rows.remove(at: i)
            issues -= 1
        }
    }

    private mutating func consider(_ node: ScanRoot, in root: ScanRoot, state: RepoManagerState,
                                   known: [Location], control: ScanControl) {
        let key = Data(node.path.utf8)
        markers += 1
        lastBatch += 1
        do {
            // Only an already tracked member can use the approved common
            // directory outside this particular scan root. Unrelated
            // pointers still go through the ordinary root-bound check.
            if let saved = state.entry(node.path), saved.member != nil,
               let grant = state.tracking(saved.location), !grant.paused,
               grant.parents.map(\.path).containsPath(root.path) {
                let id = grant.main.family
                if families[id] == nil { families[id] = try grant.read(control: control) }
                guard let row = families[id]?.entries.first(where: { $0.available && $0.describes(saved) }) else {
                    throw FamilySnapshot.changed
                }
                var current = saved
                current.location = row.location
                current.member = row.member
                current.available = true
                markVerified(node.path, key: key)
                rows.append(DiscoveryRow(path: node.path, status: "Registered",
                                         detail: "Tracked family  ·  " + row.branch, entry: current))
                return
            }
            let inspection = try Self.inspect(node, in: root, control: control)
            // A narrower overlapping root may not contain this worktree's
            // admin directory. Deduplicate only after a full verification.
            markVerified(node.path, key: key)
            switch inspection {
            case .pending(let proof):
                if let owner = state.entry(node.path)?.discoveredIn, owner != root {
                    issue(node.path, "This checkout was registered under a different search root. Rescan the original root to review it.", status: "Other Root")
                } else if let prior = state.entry(node.path), prior.discoveredIn == root, prior.reviewProof == proof {
                    // The same reviewed metadata is still present. A rescan
                    // does not need another Git process for this candidate.
                    rows.append(try Self.row(prior, node: node, state: state, known: known, proof: proof))
                } else {
                    let detail = "Unknown local metadata. Review this checkout before registration."
                    rows.append(DiscoveryRow(path: node.path, status: "Needs Review", detail: detail,
                                             checkout: node, scope: root, proof: proof))
                }
            case .verified(let entry, let proof):
                rows.append(try Self.row(entry, node: node, state: state, known: known, proof: proof))
            }
        } catch {
            if control.stopped { return }
            if !rows.contains(where: { $0.path.utf8.elementsEqual(node.path.utf8) }) {
                let reason = error.localizedDescription
                let hint = reason.contains("outside the discovery root") ?
                    " Or select the main checkout in Manager and use Track Family to include this folder." : ""
                issue(node.path, reason + hint, status: seen.contains(key) ? "Changed" : "Skipped")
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
        // In an overlapping search, prefer the root that owns the saved
        // decision. A different root cannot renew that checkout's approval.
        if roots.count > 1 {
            var original = [Data: ScanRoot]()
            for item in state.entries {
                if let scope = item.discoveredIn { original[Data(item.location.path.utf8)] = scope }
            }
            let found = Set(pending.compactMap { candidate -> Data? in
                let key = Data(candidate.node.path.utf8)
                return original[key] == candidate.root ? key : nil
            })
            pending.removeAll { candidate in
                let key = Data(candidate.node.path.utf8)
                return found.contains(key) && original[key] != candidate.root
            }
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
        families.removeAll()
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
                  saved.contains(root), let proof = rows[i].proof else {
                throw ReaderError(message: "The selection is stale. Search again.")
            }
            let admin = entry.location.gitDir
            let stamp = try DiscoveryWalker.approvalStamp(node, root: root, admin: admin)
            witnesses.append((node, root, admin, stamp))
            var fresh: RepoEntry
            do {
                fresh = try Self.verified(node, in: root, proof: proof, control: control)
            } catch {
                throw ReaderError(message: error.localizedDescription + "  ·  " + node.path)
            }
            fresh.reviewProof = entry.reviewProof
            guard fresh.location.sameWorktree(as: entry.location), fresh.main == entry.main,
                  fresh.location.branch.utf8.elementsEqual(entry.location.branch.utf8) else {
                throw ReaderError(message: "Checkout or branch changed after review. Search again.  ·  " + node.path)
            }
            if let slot = next.entries.firstIndex(where: { $0.location.path.utf8.elementsEqual(node.path.utf8) }) {
                // A renewal cannot move a saved path to a new identity or root.
                guard rows[i].status == "Reconfirm", next.entries[slot].discoveredIn == root,
                      next.entries[slot].location.sameWorktree(as: fresh.location) else {
                    throw ReaderError(message: "The registered checkout changed. Search again.")
                }
                let prior = next.entries[slot]
                if prior.member != nil {
                    try FamilySnapshot.verify(prior, in: state.trackedFamilies ?? [])
                    fresh.member = prior.member
                }
                next.entries[slot] = fresh
            } else {
                next.entries.append(fresh)
            }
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
