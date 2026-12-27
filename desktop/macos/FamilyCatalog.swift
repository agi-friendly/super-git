import Foundation

// A family grant names one installation and the exact parent directories
// approved for its immediate children. It never authorizes walking a root.
struct TrackedFamily: Codable {
    let main: Location
    let memberId: String
    let parents: [ScanRoot]
    var includedOnly: Bool?
    var paused = false

    func matches(_ place: Location) -> Bool {
        main.family == place.family && main.instance == place.instance
    }

    func read(control: ScanControl) throws -> FamilySnapshot {
        let result = try FamilySnapshot.read(main, parents: parents, includedOnly: includedOnly, control: control)
        guard result.primary?.memberId == memberId else { throw FamilySnapshot.changed }
        return result
    }
}

// The direct name, branch or path can all be reused. Keep the generation
// from the first verified working folder and Git admin directory together.
struct FamilyMember: Codable, Equatable {
    let memberId: String
    var status: String
    let locked: Bool
    let detached: Bool
    let prunable: Bool
}

struct FamilySnapshot: Decodable {
    struct Row: Decodable {
        let path, gitDir, family, instance, name, branch: String
        let main, available, locked, detached, prunable: Bool
        let status, memberId: String

        var location: Location {
            Location(path: path, family: family, gitDir: gitDir, name: name, branch: branch, instance: instance, memberId: memberId.isEmpty ? nil : memberId)
        }

        var member: FamilyMember {
            FamilyMember(memberId: memberId, status: status, locked: locked, detached: detached, prunable: prunable)
        }

        func describes(_ prior: RepoEntry) -> Bool {
            main == prior.main && location.sameWorktree(as: prior.location) &&
                (prior.member == nil || prior.member?.memberId == memberId)
        }
    }

    private struct Query: Encodable {
        let path, family, instance, gitDir: String
        let includedOnly: Bool?
        let roots: [String]?
        let parents: [ScanRoot]?
        let proof: String?
    }

    private struct Request: Encodable {
        let familyQuery: Query
    }

    let selected: String
    let excluded: Int
    let entries: [Row]
    let parents: [ScanRoot]
    let proof: String
    var primary: Row? { entries.first(where: \.main) }

    static var changed: ReaderError {
        ReaderError(message: "Family identity or scope changed. Verify the original checkout and review again.")
    }

    static func read(_ place: Location, roots: [String]? = nil, parents: [ScanRoot]? = nil,
                     proof: String? = nil, includedOnly: Bool? = nil, control: ScanControl) throws -> FamilySnapshot {
        guard let identity = place.instance, !identity.isEmpty else { throw changed }
        let query = Query(path: place.path, family: place.family, instance: identity,
                          gitDir: place.gitDir, includedOnly: includedOnly, roots: roots, parents: parents, proof: proof)
        let reply: FamilySnapshot = try Bridge.send(Request(familyQuery: query), to: "desktop-catalog", scan: control)
        guard !control.stopped, reply.selected.utf8.elementsEqual(place.path.utf8),
              !reply.proof.isEmpty, proof == nil || reply.proof == proof,
              !reply.parents.isEmpty, reply.parents.count <= RepoManagerState.limit,
              (0...100).contains(reply.excluded), reply.excluded == 0 || includedOnly == true,
              reply.entries.count <= 100 - reply.excluded, reply.entries.filter(\.main).count == 1,
              reply.primary?.available == true,
              reply.entries.contains(where: { $0.available && $0.location.sameWorktree(as: place) }),
              Set(reply.entries.map { Data($0.path.utf8) }).count == reply.entries.count else { throw changed }
        if let parents {
            guard parents.count == reply.parents.count, parents.allSatisfy(reply.parents.contains) else { throw changed }
        }
        if let roots {
            let paths = reply.parents.map(\.path)
            guard roots.count == paths.count, roots.allSatisfy(paths.containsPath) else { throw changed }
        }
        for row in reply.entries {
            let parent = (row.path as NSString).deletingLastPathComponent
            guard row.family == place.family, row.instance == identity,
                  reply.parents.contains(where: { $0.path.utf8.elementsEqual(parent.utf8) }),
                  !row.available || (!row.memberId.isEmpty && !row.gitDir.isEmpty && !row.prunable && row.status == "ready")
            else { throw changed }
        }
        return reply
    }

    // Never promote a cached sibling to an inspected checkout on open.
    static func verify(_ entry: RepoEntry, in families: [TrackedFamily]) throws {
        guard entry.member != nil else { return }
        guard let grant = families.first(where: { $0.matches(entry.location) }) else { throw changed }
        let live = try grant.read(control: ScanControl())
        guard live.entries.contains(where: { $0.available && $0.describes(entry) }) else { throw changed }
    }
}

extension RepoManagerState {
    func tracking(_ location: Location) -> TrackedFamily? {
        trackedFamilies?.first { $0.matches(location) }
    }

    // An empty tab strip can still have a pinned editor. Use the same
    // identity check there, during pagination and at the review boundary.
    func verifyStored(_ path: String) throws {
        guard let row = entry(path) else { return }
        if row.member == nil, row.discoveredIn == nil, row.location.memberId != nil {
            try row.location.verifyGeneration()
        }
        try FamilySnapshot.verify(row, in: trackedFamilies ?? [])
        if let scope = row.discoveredIn {
            let current = try DiscoveryScan.verifyKnown(path, root: scope, approved: row.reviewProof)
            guard row.location.sameWorktree(as: current.location) else {
                throw ReaderError(message: "Checkout identity changed. Review the original search root in Manager.")
            }
        }
    }

    func validateFamilies() throws {
        let grants = trackedFamilies ?? []
        var anchors = Set<String>()
        for grant in grants {
            guard grant.main.canAlias, !grant.memberId.isEmpty, anchors.insert(grant.main.family).inserted,
                  !grant.parents.isEmpty, grant.parents.count <= Self.limit,
                  grant.parents.allSatisfy({ $0.path.hasPrefix("/") && $0.path != "/" && !$0.identity.isEmpty }),
                  Set(grant.parents.map { Data($0.path.utf8) }).count == grant.parents.count else {
                throw FamilySnapshot.changed
            }
        }
        for entry in entries where entry.member != nil {
            guard let grant = tracking(entry.location), entry.member?.memberId.isEmpty == false,
                  grant.parents.map(\.path).containsPath((entry.location.path as NSString).deletingLastPathComponent)
            else { throw FamilySnapshot.changed }
        }
    }

    mutating func enroll(_ snapshot: FamilySnapshot, includedOnly: Bool?, known: [Location], control: ScanControl) throws {
        guard let main = snapshot.primary, !isForgotten(main.path) else {
            throw ReaderError(message: "The main checkout was forgotten. Add it explicitly before tracking its family.")
        }
        if let existing = tracking(main.location) {
            guard existing.memberId == main.memberId, existing.main.sameWorktree(as: main.location) else {
                throw FamilySnapshot.changed
            }
        }
        var grants = trackedFamilies ?? []
        let grant = TrackedFamily(main: main.location, memberId: main.memberId, parents: snapshot.parents, includedOnly: includedOnly)
        grants.removeAll { $0.matches(main.location) }
        grants.append(grant)
        trackedFamilies = grants
        try reconcile(grant, snapshot: snapshot, known: known, enrolling: true, control: control)
        try validateFamilies()
    }

    // The family supplies observations, never updates to saved combinations,
    // individual search roots, favorites, aliases, tabs or work targets.
    mutating func reconcile(_ grant: TrackedFamily, snapshot: FamilySnapshot, known: [Location],
                            enrolling: Bool, control: ScanControl) throws {
        let byPath = Dictionary(uniqueKeysWithValues: snapshot.entries.map { (Data($0.path.utf8), $0) })
        for i in entries.indices where grant.matches(entries[i].location) {
            let prior = entries[i]
            // An existing individual registration outside the proposed
            // scope keeps its own approval. Never adopt it by family alone.
            let parent = (prior.location.path as NSString).deletingLastPathComponent
            if !grant.parents.map(\.path).containsPath(parent) {
                if prior.member != nil {
                    throw ReaderError(message: "Keep the approved parent of each tracked member. Forget unused members before removing a parent.")
                }
                continue
            }
            let row = byPath[Data(prior.location.path.utf8)]
            guard let current = row, current.available else {
                // There is no generation to pin for a disconnected legacy
                // row. Requiring reconnection avoids adopting a replacement.
                if enrolling && prior.member == nil {
                    throw ReaderError(message: "An existing family member cannot be verified. Reconnect it and review again.")
                }
                entries[i].available = false
                entries[i].member?.status = row?.status ?? "missing"
                continue
            }
            guard current.describes(prior) else {
                if enrolling { throw FamilySnapshot.changed }
                entries[i].available = false
                entries[i].member?.status = "changed"
                continue
            }
            if let root = prior.discoveredIn {
                // A wider grant cannot erase an earlier, narrower decision.
                let checked = try? DiscoveryScan.verifyKnown(prior.location.path, root: root,
                                                            approved: prior.reviewProof, refresh: control)
                guard let checked, current.describes(checked), checked.location.branch == current.branch else {
                    if enrolling { throw FamilySnapshot.changed }
                    entries[i].available = false
                    entries[i].member?.status = "unverified"
                    continue
                }
            }
            entries[i].member = current.member
            entries[i].location = current.location
            entries[i].available = true
        }
        for row in snapshot.entries where row.available && !isForgotten(row.path) {
            if let prior = entry(row.path) {
                if enrolling && !row.describes(prior) { throw FamilySnapshot.changed }
                continue
            }
            guard known.allSatisfy({ !$0.path.utf8.elementsEqual(row.path.utf8) || row.location.sameWorktree(as: $0) }) else {
                throw FamilySnapshot.changed
            }
            entries.append(RepoEntry(location: row.location, main: row.main, available: true, member: row.member))
        }
        guard !control.stopped else { throw FamilySnapshot.changed }
    }
}
