import AppKit

struct StageReview: Decodable {
    let branch: String
    let head: String
    let paths: [String]
    let patch: String
    let overwrites: [String]
    let remainingStaged: [String]
    let blockers: [String]
}

struct StagePreview: Decodable {
    let planId: String
    let review: StageReview
}

struct StageReceipt: Decodable {
    let planId: String
    let paths: [String]
}

private struct StageRequest: Encodable {
    struct Selection: Encodable {
        let path: String
        let family: String
        let instance: String
        let memberId: String
        let gitDir: String
        let branch: String
        let head: String
        let selected: [String]
    }

    let action: String
    let input: Selection
    let planId: String?
    let confirmed: Bool?
    let replaceStaged: Bool?

    init(_ draft: CommitInput, plan: StagePreview? = nil, replace: Bool = false) {
        action = plan == nil ? "preview" : "execute"
        // Keep the message and picks already staged out of the staging request.
        input = Selection(path: draft.path, family: draft.family, instance: draft.instance,
                          memberId: draft.memberId, gitDir: draft.gitDir, branch: draft.branch,
                          head: draft.head, selected: draft.workingPaths)
        planId = plan?.planId
        confirmed = plan == nil ? nil : true
        replaceStaged = plan == nil ? nil : replace
    }
}

enum WriteReceipt {
    case stage(StageReceipt)
    case commit(LocalCommit)
}

enum ReviewPlan {
    case stage(StagePreview)
    case commit(CommitPreview)

    init(input: CommitInput, staging: Bool) throws {
        if staging {
            self = .stage(try Bridge.send(StageRequest(input), to: "desktop-stage"))
        } else {
            self = .commit(try input.preview())
        }
    }

    @MainActor
    func sheet(location: Location, message: String, onCancel: @escaping () -> Void,
               onConfirm: @escaping () -> Void) -> CommitSheet {
        switch self {
        case .stage(let preview):
            return CommitSheet(preview: preview, location: location, onCancel: onCancel, onConfirm: onConfirm)
        case .commit(let preview):
            return CommitSheet(preview: preview, location: location, message: message,
                               onCancel: onCancel, onConfirm: onConfirm)
        }
    }

    func execute(_ input: CommitInput, replace: Bool) throws -> WriteReceipt {
        switch self {
        case .stage(let preview):
            guard preview.review.blockers.isEmpty, replace || preview.review.overwrites.isEmpty else {
                throw ReaderError(message: "Review the staged versions before replacing them.")
            }
            let receipt: StageReceipt
            do {
                receipt = try Bridge.send(StageRequest(input, plan: preview, replace: replace), to: "desktop-stage")
            } catch let error as ReaderError {
                throw error
            } catch {
                throw ReaderError(message: "No staging receipt. Inspect the index before retrying.")
            }
            guard receipt.planId == preview.planId, receipt.paths == preview.review.paths else {
                throw ReaderError(message: "Staging receipt mismatch. Inspect the index before continuing.")
            }
            return .stage(receipt)
        case .commit(let preview):
            guard preview.review.blockers.isEmpty, input.workingPaths.isEmpty else {
                throw ReaderError(message: "Review the selected staged paths again.")
            }
            return .commit(try input.executeConfirmed(preview.planId))
        }
    }
}
