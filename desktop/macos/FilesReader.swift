import Foundation

// Display labels may be escaped or canonically equivalent. Only pass the
// opaque raw-path token from this revision back to Git.
struct FilesEntry: Decodable {
    let token, name, mode, kind, oid: String

    var type: String {
        switch kind {
        case "tree": return "Folder"
        case "gitlink": return "Submodule"
        case "symlink": return "Symlink"
        default: return mode == "100755" ? "Executable" : "File"
        }
    }
}

struct FilesChange: Codable {
    let revision, subject, status, label: String
    let parent, previousLabel: String?
    let parentNumber, parentCount: Int?

    var path: String {
        if let previousLabel { return previousLabel + " → " + label }
        return label
    }

    var comparison: String {
        (parent ?? "Empty tree") + " → " + revision
    }
}

struct FilesResult: Decodable {
    let selection, token, label: String
    let entries: [FilesEntry]
    let history: [FilesChange]
    let text, notice: String?
    let size: Int?
    let partial: Bool
}

struct FilesRequest: Encodable {
    enum Action: String, Encodable { case tree, blob, history, diff }
    let query: RefQuery
    let memberId: String
    let action: Action
    let token: String
    let revision, parent: String?

    static func read(_ input: RefQuery, fromHead: Bool, action: Action, token: String, change: FilesChange?,
                     catalog: RepoManagerState?, control: ScanControl) throws -> (RefQuery, FilesResult) {
        let changed = ReaderError(message: "The source changed. Reopen Files from the log.")
        guard let member = input.checkout.memberId, !member.isEmpty, let sha = input.selection,
              !fromHead || (input.scope.live == .head && sha == input.head) else { throw changed }

        // A named log can have a metadata-only checkout. Resolve its HEAD
        // snapshot once, without changing the selected reference in Work.
        var query = input
        if query.scope.snapshot == nil {
            guard fromHead else { throw changed }
            let page = try query.read(in: catalog, control: control)
            guard page.commits.first?.sha == sha, page.selectionAvailable else { throw changed }
            query.scope.snapshot = page.snapshot
        }
        let request = FilesRequest(query: query, memberId: member, action: action, token: token,
                                   revision: change?.revision, parent: change?.parent)
        let reply: FilesResult = try query.checkout.readVerified(in: catalog) {
            try Bridge.send(request, to: "desktop-files", scan: control)
        }
        guard reply.selection == sha, reply.token == token else { throw changed }
        return (query, reply)
    }
}

// A modeless viewer outlives changes to the main window. Never silently
// downgrade a discovered checkout to an unregistered path on a later read.
struct FilesAccess: Equatable {
    let entry: RepoEntry?
    let forgotten: Bool
    let parents: [ScanRoot]?
    let anchor: String?
    let includedOnly: Bool?

    init(_ location: Location, catalog: RepoManagerState?) {
        entry = catalog?.entry(location.path)
        forgotten = catalog?.isForgotten(location.path) == true
        let grant = entry?.member == nil ? nil : catalog?.tracking(location)
        parents = grant?.parents
        anchor = grant?.memberId
        includedOnly = grant?.includedOnly
    }
}
