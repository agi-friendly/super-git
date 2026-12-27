import Foundation

extension Draft {
    // File names, branch names and messages are Git bytes. Swift's
    // canonical Unicode equivalence must not consume a newer revision.
    func matches(_ other: Draft) -> Bool {
        guard self == other, location.sameWorktree(as: other.location),
              location.branch.utf8.elementsEqual(other.location.branch.utf8),
              message.utf8.elementsEqual(other.message.utf8),
              (workingOverrides ?? []).samePaths(other.workingOverrides ?? []) else { return false }
        return zip(files, other.files).allSatisfy {
            $0.pathKey == $1.pathKey && $0.original.map { Data($0.utf8) } == $1.original.map { Data($0.utf8) }
        }
    }
}

// A saved review lets us find evidence after Git succeeds but saving the
// session fails. It grants no permission to execute or retry a Git operation.
struct CommitReviewRecord: Codable {
    let draft: Draft
    let planId: String

    func verify(in catalog: RepoManagerState?) throws -> LocalCommit {
        struct Lookup: Encodable {
            let action = "reconcile"
            let path, gitDir, family, instance, branch, head, planId: String
        }
        let place = draft.location
        guard let head = draft.head, let instance = place.instance, place.memberId != nil else {
            throw ReaderError(message: "Review lacks a verified checkout.")
        }
        let request = Lookup(path: place.path, gitDir: place.gitDir, family: place.family,
                             instance: instance, branch: place.branch, head: head, planId: planId)
        let receipt: LocalCommit = try place.readVerified(in: catalog) {
            try Bridge.send(request, to: "desktop-commit")
        }
        guard receipt.planId == planId, receipt.parent == head,
              receipt.branch.utf8.elementsEqual(place.branch.utf8) else {
            throw ReaderError(message: "Cannot verify the prior commit.")
        }
        return receipt
    }
}

struct DraftRecovery {
    let draft: Draft
    let receipt: LocalCommit
    let remainingMessage: String
}

extension Session {
    func hasOriginal(_ draft: Draft) -> Bool {
        let candidates = (drafts ?? []).filter { $0.location.sameWorktree(as: draft.location) }
        return candidates.count == 1 && candidates[0].matches(draft)
    }

    mutating func consume(_ result: DraftRecovery) {
        let place = result.draft.location
        lastTarget = place
        lastCommit = result.receipt
        // Do not move a cursor selected since the failed session write.
        if hasOriginal(result.draft) {
            update(Draft(location: place, head: result.receipt.commit, message: result.remainingMessage))
        }
    }

    func recover(review: CommitReviewRecord?, run: WorkRun?, recorded: [WorkTarget]) -> [DraftRecovery] {
        var results = [DraftRecovery]()
        if let review, hasOriginal(review.draft), let receipt = try? review.verify(in: manager) {
            results.append(DraftRecovery(draft: review.draft, receipt: receipt, remainingMessage: ""))
        }
        if let run {
            for target in recorded {
                guard target.status == .succeeded, target.receipt != nil,
                      target.location.memberId != nil, hasOriginal(target.draft),
                      !results.contains(where: { $0.draft.matches(target.draft) }) else { continue }
                guard let verified = try? target.location.readVerified(in: manager, {
                    try target.verifyReceipt(workId: run.id, trace: CommandTrace())
                }) else { continue }
                let original = target.draft.message
                let keep = original.utf8.elementsEqual(target.message.utf8) ? "" : original
                results.append(DraftRecovery(draft: target.draft, receipt: verified, remainingMessage: keep))
            }
        }
        return results
    }
}
