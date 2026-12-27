import Foundation

struct FetchTarget: Encodable {
    let path, gitDir, family, instance, memberId, branch, head, upstream: String
    let upstreamTip: String?

    init?(_ snapshot: SpaceSnapshot) {
        guard !snapshot.memberId.isEmpty, let branch = snapshot.branch, let head = snapshot.head,
              let upstream = snapshot.upstream, upstream.hasPrefix("refs/remotes/"),
              ["remote", "missing"].contains(snapshot.tracking) else { return nil }
        path = snapshot.path
        gitDir = snapshot.gitDir
        family = snapshot.family
        instance = snapshot.instance
        memberId = snapshot.memberId
        self.branch = branch
        self.head = head
        self.upstream = upstream
        upstreamTip = snapshot.upstreamTip
    }

    var remote: String { String(shortRef.prefix { $0 != "/" }) }
    var shortRef: String { String(upstream.dropFirst("refs/remotes/".count)) }
    var key: String { family + "/" + instance + "/" + upstream }
    var group: String { family + "/" + instance + "/" + remote }
}

// Only the helper's private execution request can encode this value.
// A review row can display attachment state without ever owning the token.
struct FetchCredential: Codable {
    let username: String
    let token: String
}

// These are measured Git payload sizes. TLS, HTTP headers and outbound
// requests are deliberately excluded. A no-op still reads the advertisement.
struct FetchTransfer: Codable, Equatable {
    let mode: String
    let advertisementBytes, responseBytes, packBytes, objects, haves: Int

    var valid: Bool {
        guard (1...4_194_304).contains(advertisementBytes),
              (0...67_108_864).contains(responseBytes), (0...responseBytes).contains(packBytes),
              (0...1_000_000).contains(objects), (0...4).contains(haves) else { return false }
        switch mode {
        case "unchanged": return responseBytes == 0 && packBytes == 0 && objects == 0 && haves == 0
        case "full": return haves == 0 && objects > 0 && packBytes > 0
        case "incremental": return haves > 0 && packBytes > 0
        default: return false
        }
    }

    var title: String {
        switch mode {
        case "full": return "Full history"
        case "incremental": return "Incremental"
        default: return "Refs only"
        }
    }

    var totals: String {
        "\(title)   ·   \(packBytes.formatted()) B pack   ·   \(objects.formatted()) objects"
    }

    var breakdown: String {
        let post = responseBytes == 0 ? "No POST" : "POST \(responseBytes.formatted()) B"
        return "Response bodies   ·   GET \(advertisementBytes.formatted()) B   ·   \(post)   ·   \(haves) prior tips sent"
    }
}

struct FetchReport: Decodable {
    struct Update: Decodable {
        let upstream: String
        let before: String?
        let after: String
        let count: Int
        let commits: [Commit]
    }

    let planId, originId, source, remote, state, transport: String
    let demo, incremental, baseSaved: Bool
    let transfer: FetchTransfer?
    let updates: [Update]

    private struct Request: Encodable {
        let action: String
        let targets: [FetchTarget]
        var approval: String?
        var confirmed: Bool?
        var credential: FetchCredential?
    }

    static func preview(_ targets: [FetchTarget]) throws -> Self {
        let input = Request(action: "preview", targets: targets)
        let result: Self = try Bridge.send(input, to: "desktop-fetch")
        guard result.state == "ready", result.transfer == nil, result.updates.isEmpty, !result.planId.isEmpty,
              !result.originId.isEmpty,
              (result.transport == "local" && result.source.hasPrefix("/") && !result.demo) ||
                (result.transport == "https" && result.source.hasPrefix("https://")),
              targets.allSatisfy({ $0.remote == result.remote }) else {
            throw ReaderError(message: "Could not prepare this fetch.")
        }
        return result
    }

    private var validTransfer: Bool {
        if transport == "local" { return transfer == nil && !incremental }
        guard let transfer, transfer.valid else { return false }
        if transfer.mode == "unchanged" { return state == "unchanged" }
        return transfer.mode == (incremental ? "incremental" : "full")
    }

    func execute(_ targets: [FetchTarget], credential: FetchCredential?) throws -> Self {
        let input = Request(action: "execute", targets: targets, approval: planId, confirmed: true, credential: credential)
        let result: Self = try Bridge.send(input, to: "desktop-fetch")
        let refs = Set(targets.map(\.upstream))
        guard result.planId == planId, result.originId == originId, result.remote == remote,
              result.transport == transport, result.demo == demo, result.incremental == incremental,
              result.validTransfer,
              result.source.utf8.elementsEqual(source.utf8),
              ["unchanged", "updated"].contains(result.state),
              Set(result.updates.map(\.upstream)) == refs, result.updates.count == refs.count,
              result.updates.allSatisfy({ update in
                  update.after.utf8.count == 40 && update.count >= 0 &&
                  update.commits.count == min(update.count, 50) &&
                  targets.contains { $0.upstream == update.upstream && $0.upstreamTip == update.before }
              }) else {
            throw ReaderError(message: "The fetch response could not be confirmed.")
        }
        return result
    }
}

struct FetchChange {
    let folder: String
    let commit: Commit
    let checkout: SpaceSnapshot
    let tip: String

    func read(in catalog: RepoManagerState?) throws -> CommitDetail {
        let current = try SpaceSnapshot.read(path: checkout.path, expected: checkout.location, catalog: catalog)
        guard current.head == checkout.head, current.branch == checkout.branch,
              current.upstream == checkout.upstream, current.upstreamTip == tip else {
            throw ReaderError(message: "Tracking or checkout changed. Return to Overview and refresh.")
        }
        // Arrivals cover old upstream..new upstream. A local branch can
        // already contain an arrival, so it may require the HEAD reader.
        let incoming = current.incoming.contains { $0.sha == commit.sha }
        return try SpaceChange(checkout: current, commit: commit, incoming: incoming, index: 0).read(in: catalog)
    }
}

struct FetchRow {
    // Multiple tabs can share a single remote or ref. Bound approvals by
    // checkout count even when grouping reduces the number of rows.
    static let checkoutLimit = 4

    static func approvedCheckouts(_ rows: [FetchRow]) -> Int {
        rows.reduce(0) { $0 + ($1.checked ? $1.checkouts.count : 0) }
    }

    func canToggle(approved: Int) -> Bool {
        status == "Ready" && (checked || approved + checkouts.count <= Self.checkoutLimit)
    }

    let title: String
    var isHTTPS: Bool { preview?.transport == "https" }
    var hasCredential = false
    var source = ""
    var path = ""
    var refs = [String]()
    var checked = false
    var status = "Blocked"
    var detail = ""
    var time = ""
    var changes = [FetchChange]()
    var checkouts = [SpaceSnapshot]()
    var preview: FetchReport?
    var transfer: FetchTransfer?
    var previous: FetchTransfer?
    var range: String {
        preview?.incremental == true
            ? "Incremental   ·   Offer only previously verified tips for these tracking refs"
            : "Full if changed   ·   No prior commit IDs will be sent"
    }
    var targets: [FetchTarget] { checkouts.compactMap(FetchTarget.init) }

    // Recheck every member before passing anything to the Fetch helper.
    // A later group can be waiting while an earlier transfer finishes.
    func verifyScope(in catalog: RepoManagerState?) throws {
        guard !checkouts.isEmpty, targets.count == checkouts.count else { throw FamilySnapshot.changed }
        for item in checkouts {
            guard catalog?.entry(item.path)?.location.sameWorktree(as: item.location) != false else {
                throw FamilySnapshot.changed
            }
            try catalog?.verifyStored(item.path)
            try item.location.verifyGeneration()
        }
    }

    static func prepare(_ rows: [SpaceRow], journal: FetchJournal, catalog: RepoManagerState?) -> [FetchRow] {
        var groups = [FetchRow]()
        for row in rows {
            guard let snapshot = row.snapshot, let target = FetchTarget(snapshot) else {
                var unavailable = FetchRow(title: row.folder)
                // Explain the local prerequisite without copying raw Git errors
                // or paths into the review. The helper still decides eligibility.
                switch row.snapshot?.tracking {
                case "detached": unavailable.detail = "Detached HEAD has no branch upstream."
                case "unborn": unavailable.detail = "This branch has no commits yet."
                case "none": unavailable.detail = "This branch has no configured upstream."
                case "local": unavailable.detail = "The upstream is a local branch. Fetch requires a remote upstream."
                case nil: unavailable.detail = "Cannot verify this worktree. Check its location in Overview."
                default: unavailable.detail = "No verified remote-tracking branch. Check the upstream in Overview."
                }
                groups.append(unavailable)
                continue
            }
            if let index = groups.firstIndex(where: { $0.targets.first?.group == target.group }) {
                groups[index].checkouts.append(snapshot)
            } else {
                let duplicate = rows.compactMap(\.snapshot).first {
                    $0.name == snapshot.name && ($0.family != snapshot.family || $0.instance != snapshot.instance)
                }
                let display = duplicate.map { snapshot.location.logLabel(comparedTo: $0.location) } ?? snapshot.name
                var entry = FetchRow(title: display + "  /  " + target.remote)
                entry.checkouts = [snapshot]
                groups.append(entry)
            }
        }
        for index in groups.indices where !groups[index].checkouts.isEmpty {
            groups[index].review(journal: journal, catalog: catalog)
        }
        return groups
    }

    private mutating func review(journal: FetchJournal, catalog: RepoManagerState?) {
        let request = targets
        refs = request.map { target in
            let before = target.upstreamTip.map { String($0.prefix(10)) } ?? "new ref"
            return "\(target.branch) → \(target.shortRef)  ·  \(before)"
        }
        // Never split one family/remote or silently review only its first tabs.
        guard request.count <= Self.checkoutLimit else {
            detail = "This group has \(request.count) worktrees. Keep up to \(Self.checkoutLimit) of them in Open Tabs to review a fetch."
            return
        }
        do {
            try verifyScope(in: catalog)
            let report = try FetchReport.preview(request)
            path = report.source
            if report.transport == "https" {
                source = "HTTPS  ·  " + String(path.dropFirst("https://".count).prefix { $0 != "/" })
            } else {
                source = URL(fileURLWithPath: path).lastPathComponent
            }
            preview = report
            previous = journal.lastTransfer(for: request, originId: report.originId)
            status = "Ready"
            let names = checkouts.map { $0.location.folder }.joined(separator: ", ")
            let previous = request.compactMap { journal.description(for: $0, originId: report.originId) }
            detail = "Worktrees   " + names + "    ·    " + (previous.isEmpty ? "No previous check recorded." : previous.joined(separator: "   "))
            time = "Awaiting approval"
        } catch { detail = error.localizedDescription }
    }

    mutating func apply(_ result: FetchReport) {
        status = result.state == "updated" ? "Updated" : "Unchanged"
        let count = result.updates.reduce(0) { $0 + $1.count }
        let noun = result.updates.count == 1 ? "tracking ref" : "tracking refs"
        detail = "\(count) new across \(result.updates.count) \(noun)."
        if result.updates.contains(where: { $0.before == nil }) {
            detail += " First observation includes all reachable commits."
        }
        if let received = result.transfer {
            transfer = received
            detail += "    " + received.totals
            if !result.baseSaved {
                detail += "    The next fetch may need full history."
            } else if let previous, previous.packBytes > 0 {
                detail += "    ·    Previous pack \(previous.packBytes.formatted()) B"
            }
            detail += "\n" + received.breakdown
        }
        refs = result.updates.map { update in
            let ref = String(update.upstream.dropFirst("refs/remotes/".count))
            return "\(ref)  ·  \(update.after.prefix(10))  ·  +\(update.count)"
        }
        changes = result.updates.flatMap { update -> [FetchChange] in
            guard let checkout = checkouts.first(where: { $0.upstream == update.upstream }) else { return [] }
            return update.commits.map {
                FetchChange(folder: checkout.location.folder, commit: $0, checkout: checkout, tip: update.after)
            }
        }.sorted { $0.commit.timestamp > $1.commit.timestamp }
    }
}

// The session lock guards this sibling file. Record intent first so a lost
// process response cannot turn an interrupted attempt into a success.
struct FetchJournal: Codable {
    struct Observation: Codable {
        let state: String
        let date: Date
        let tip: String?
        let originId: String?
        let scope: [String]?
        let transfer: FetchTransfer?
    }
    private var entries = [String: Observation]()
    private static func file() throws -> URL {
        try Session.file().deletingLastPathComponent().appendingPathComponent("fetch.json")
    }

    static func load() throws -> Self {
        let url = try file()
        guard FileManager.default.fileExists(atPath: url.path) else { return Self() }
        return try JSONDecoder().decode(Self.self, from: Data(contentsOf: url))
    }

    static func stamp(_ date: Date) -> String {
        let formatter = DateFormatter()
        formatter.dateFormat = "yyyy-MM-dd HH:mm:ss z"
        return formatter.string(from: date)
    }

    func description(for target: FetchTarget, originId: String? = nil) -> String? {
        guard let entry = entries[target.key] else { return nil }
        guard let originId else {
            return "\(entry.state)  \(Self.stamp(entry.date))  ·  Origin not rechecked"
        }
        guard entry.originId == originId else { return "\(target.shortRef)  ·  Different origin, not checked" }
        let confirmed = entry.state == "Updated" || entry.state == "Unchanged"
        let state = confirmed && entry.tip != target.upstreamTip ? "Ref moved since fetch" : entry.state
        return "\(target.shortRef)  ·  \(state)  \(Self.stamp(entry.date))"
    }

    // A result covers the whole approved group. Never compare bytes from a
    // different origin or a different set of refs. This is display-only.
    func lastTransfer(for targets: [FetchTarget], originId: String) -> FetchTransfer? {
        let scope = Array(Set(targets.map(\.upstream))).sorted()
        guard let key = targets.first?.key, let previous = entries[key],
              let transfer = previous.transfer, transfer.valid else { return nil }
        for target in targets {
            guard let entry = entries[target.key], entry.originId == originId,
                  entry.scope == scope, entry.date == previous.date, entry.transfer == transfer,
                  entry.tip == target.upstreamTip else { return nil }
        }
        return transfer
    }

    mutating func record(_ targets: [FetchTarget], originId: String, state: String, at date: Date, report: FetchReport? = nil) throws {
        var next = self
        let scope = Array(Set(targets.map(\.upstream))).sorted()
        for target in targets {
            let tip = report?.updates.first { $0.upstream == target.upstream }?.after
            next.entries[target.key] = Observation(state: state, date: date, tip: tip, originId: originId,
                                                   scope: report?.transfer == nil ? nil : scope,
                                                   transfer: report?.transfer)
        }
        let url = try Self.file()
        try JSONEncoder().encode(next).write(to: url, options: .atomic)
        try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
        self = next
    }
}
