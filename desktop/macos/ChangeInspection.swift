import Foundation

// This request has no write action, draft, plan ID or acknowledgement.
// Always bind it to the verified editor, never to the highlighted log row.
struct ChangeInspection: Encodable {
    let path, gitDir, family, instance, memberId: String
    let head, branch: String?
    let change: Change
    let side: Side

    enum Side: String, Codable {
        case staged, unstaged

        var title: String {
            self == .staged ? "HEAD → Index" : "Index → Working tree"
        }
    }

    private struct Response: Decodable {
        let side: Side
        let path, patch: String
    }

    init(page: Page, change: Change, side: Side) {
        path = page.path
        gitDir = page.gitDir
        family = page.family
        instance = page.instance
        memberId = page.memberId
        head = page.head
        branch = page.branch
        self.change = change
        self.side = side
    }

    func read(at location: Location, catalog: RepoManagerState?, control: ScanControl) throws -> String {
        guard location.memberId == memberId, !memberId.isEmpty, !instance.isEmpty,
              location.path.utf8.elementsEqual(path.utf8), !control.stopped else {
            throw ReaderError(message: "Work target unavailable. Refresh changes.")
        }
        let reply: Response = try location.readVerified(in: catalog) {
            try Bridge.send(self, to: "desktop-changes", scan: control)
        }
        guard !control.stopped, reply.side == side, reply.path.utf8.elementsEqual(change.path.utf8) else {
            throw ReaderError(message: "Cannot confirm the selected version. Refresh changes.")
        }
        return reply.patch
    }
}
