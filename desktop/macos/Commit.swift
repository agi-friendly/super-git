import Foundation

struct CommitReview: Decodable {
    let branch: String
    let head: String
    let author: String
    let committer: String
    let stagedPaths: [String]
    let remainingStaged: [String]
    let stagedDiff: String
    let unstagedDiff: String
    let excluded: [String]
    let blockers: [String]
}

struct CommitPreview: Decodable {
    let planId: String
    let review: CommitReview
}

struct LocalCommit: Codable, Equatable {
    let planId: String
    let branch: String
    let parent: String
    let tree: String
    let commit: String
}

struct CommitInput: Encodable, Equatable {
    let path: String
    let family: String
    let instance: String
    let memberId: String
    let workId: UUID?
    let gitDir: String
    let branch: String
    let head: String
    let message: String
    let selected: [String]
    let workingPaths: [String]

    // Never fall back to a full-index commit when a selection is invalid.
    private enum CodingKeys: String, CodingKey {
        case path, family, instance, memberId, workId, gitDir, branch, head, message, selected, scope
    }
    private let scope = "selected"

    init(page: Page, draft: Draft, workId: UUID? = nil) throws {
        if let demo = Trial.environment["SUPER_GIT_DEMO_ROOT"] {
            let root = URL(fileURLWithPath: demo).resolvingSymlinksInPath().path
            let folder = URL(fileURLWithPath: page.path).deletingLastPathComponent().path
            guard root == folder, page.gitDir.hasPrefix(root + "/") else {
                throw ReaderError(message: "This demo can change only the bundled examples.")
            }
        }
        guard let head = page.head, let branch = page.branch else {
            throw ReaderError(message: "Use a local branch with an existing commit.")
        }
        // A legacy draft can retain its message, but the current checkout
        // cannot supply a missing generation for earlier file selections.
        guard !page.memberId.isEmpty, draft.location.memberId == page.memberId,
              !page.instance.isEmpty, draft.location.instance == page.instance else {
            throw ReaderError(message: "Worktree identity needs review. Reopen the target and select its files again.")
        }
        guard page.location.sameWorktree(as: draft.location), page.changes != nil else {
            throw ReaderError(message: "Target status unavailable. Reload the worktree.")
        }
        guard draft.head == head, draft.location.branch.utf8.elementsEqual(branch.utf8),
              draft.files.allSatisfy({ page.changes?.contains($0) == true }) else {
            throw ReaderError(message: "Draft needs review. Reload and verify the current HEAD before choosing file versions.")
        }
        self.path = page.path
        self.family = page.family
        self.instance = page.instance
        self.memberId = page.memberId
        self.workId = workId
        self.gitDir = page.gitDir
        self.head = head
        self.branch = branch
        self.message = draft.message
        self.selected = draft.files.map(\.path).sorted()
        self.workingPaths = draft.workingPaths.sorted()
    }

    private struct Payload: Encodable {
        let action: String
        let input: CommitInput
        let planId: String?
        let confirmed: Bool?
        let trace: Bool?
    }

    func preview(trace: CommandTrace? = nil) throws -> CommitPreview {
        guard workingPaths.isEmpty else {
            throw ReaderError(message: "Review and stage the working versions before committing.")
        }
        return try Bridge.send(Payload(action: "preview", input: self, planId: nil, confirmed: nil, trace: trace == nil ? nil : true),
                               to: "desktop-commit", trace: trace)
    }

    func executeConfirmed(_ planId: String, trace: CommandTrace? = nil) throws -> LocalCommit {
        let request = Payload(action: "execute", input: self, planId: planId, confirmed: true,
                              trace: trace == nil ? nil : true)
        let receipt: LocalCommit
        do {
            receipt = try Bridge.send(request, to: "desktop-commit", trace: trace)
        } catch let error as ReaderError {
            throw error
        } catch {
            throw ReaderError(message: "Missing commit receipt. Do not retry. Check HEAD and the reflog.")
        }
        guard receipt.planId == planId, receipt.parent == head, receipt.branch == branch else {
            throw ReaderError(message: "Unexpected receipt. Check HEAD and the reflog before proceeding.")
        }
        return receipt
    }
}
