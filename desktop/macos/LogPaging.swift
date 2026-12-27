import AppKit

struct WindowRequest: Encodable {
    let memberId: String
    enum Kind: String, Encodable { case oldest, page, selection }
    let kind: Kind
}

struct WindowEvidence: Decodable {
    let memberId: String
    let offset, total: Int
    let lanes: [String]
    let shallow: Bool
    let nextSha: String?
    let nextParents: [String]?
}

// A forward page needs only the previous boundary. Never rescan the
// complete graph to continue reading, even after a large window fills.
struct LogBoundary {
    let offset: Int
    let lanes: [String]
    let sha: String
    let parents: [String]
    let total: Int?
}

// Keep the jump window separate from the loaded prefix. Absolute offsets
// let detail and path reads recheck the original page, including its gaps.
struct LogWindow {
    let offset: Int
    private(set) var total: Int?
    let lanes: [String]
    let shallow: Bool
    let refs: [Reference]
    private(set) var commits: [Commit]
    private(set) var nextSha: String?
    private(set) var nextParents: [String]?

    var end: Int { offset + commits.count }

    init(page: RefPage, request: RefQuery, continuing: LogBoundary?) throws {
        let invalid = ReaderError(message: "Cannot verify this history window. Reload the log.")
        refs = page.refs
        commits = page.commits
        if let edge = continuing {
            guard page.window == nil, request.offset == edge.offset,
                  page.commits.first?.sha == edge.sha, page.commits.first?.parents == edge.parents,
                  let limited = page.shallow else { throw invalid }
            offset = edge.offset
            lanes = edge.lanes
            shallow = limited
            total = edge.total ?? (page.next == nil ? offset + page.commits.count : nil)
            nextSha = page.nextSha
            nextParents = page.nextParents
        } else {
            guard let meta = page.window, meta.memberId == request.checkout.memberId,
                  meta.shallow == page.shallow,
                  request.window?.kind != .oldest || page.next == nil,
                  request.window?.kind != .page || request.offset == meta.offset,
                  request.selection == nil || page.commits.contains(where: { $0.sha == request.selection })
            else { throw invalid }
            offset = meta.offset
            total = meta.total
            lanes = meta.lanes
            shallow = meta.shallow
            nextSha = meta.nextSha
            nextParents = meta.nextParents
        }
        guard offset >= 0, offset <= Int(Int32.max), offset.isMultiple(of: 100),
              (1...100).contains(commits.count), Set(commits.map(\.sha)).count == commits.count,
              (page.next == nil || (commits.count == 100 && page.next == end)),
              (page.next == nil) == (nextSha == nil), (nextSha == nil) == (nextParents == nil)
        else { throw invalid }
        if let total {
            guard end <= total, (end == total) == (page.next == nil) else { throw invalid }
        }
    }

    mutating func append(_ next: LogWindow) throws {
        let seen = Set(commits.map(\.sha))
        guard next.offset == end, total == nil || next.total == total, next.shallow == shallow,
              next.commits.allSatisfy({ !seen.contains($0.sha) }) else {
            throw ReaderError(message: "History order changed. Reload the log.")
        }
        commits += next.commits
        nextSha = next.nextSha
        nextParents = next.nextParents
        total = next.total
    }

    func rows(checkout: Page, scope: RefScope?, name: String, labels: [String: [String]]) -> [LogEntry] {
        commits.enumerated().map { index, commit in
            let start = offset + index / 100 * 100
            let query = scope.map { RefQuery(page: checkout, scope: $0, offset: start, selection: commit.sha) }
            return LogEntry(commit: commit, source: checkout.location, label: name, head: checkout.head ?? "",
                            offset: start, reference: query, names: labels[commit.sha] ?? [])
        }
    }
}

struct ReadingPosition {
    let window: LogWindow?
    let viewport: LogViewport?
    let selected: Set<LogEntry.RowKey>
    let saved: String?
}

enum LogAction: Int, CaseIterable {
    case oldest, newest, back, newer, resume, stop

    var title: String {
        switch self {
        case .oldest: return "Oldest Local Commit    ⌘↓"
        case .newest: return "First Commit    ⌘↑"
        case .back: return "Back to Reading Position"
        case .newer: return "Previous 100 Commits"
        case .resume: return "Continue Reading    ⌘L"
        case .stop: return "Stop Reading"
        }
    }
}

@MainActor
final class LogPaging: NSObject {
    // Limit the resident prefix independently of the compact traversal.
    // A new window at the boundary requires an explicit navigation choice.
    #if UI_TESTS
    // Exercise rollover without needing a hundred UI captures per scope.
    static let rowLimit = ProcessInfo.processInfo.environment["TWO_PAGE_PROBE"] == "1" ? 200 : 10_000
    #else
    static let rowLimit = 10_000
    #endif
    static let reads = DispatchQueue(label: "local.history.pages", qos: .userInitiated)
    let menu = NSPopUpButton(frame: .zero, pullsDown: true)
    var run: (LogAction) -> Void = { _ in }
    var window: LogWindow?
    var origin: ReadingPosition?
    var blocked = false
    var stepFrom: LogEntry.RowKey?
    private(set) var task: ScanControl?

    override init() {
        super.init()
        menu.addItem(withTitle: "Jump")
        menu.setAccessibilityLabel("Navigate commit history")
        menu.autoenablesItems = false
        for action in LogAction.allCases {
            let item = NSMenuItem(title: action.title, action: #selector(choose(_:)), keyEquivalent: "")
            item.tag = action.rawValue
            item.target = self
            menu.menu?.addItem(item)
        }
        menu.isEnabled = false
    }

    @objc private func choose(_ sender: NSMenuItem) {
        guard sender.isEnabled, let action = LogAction(rawValue: sender.tag) else { return }
        run(action)
    }

    func update(enabled: Bool, single: Bool, more: Bool, search: Bool, capped: Bool) {
        for action in LogAction.allCases {
            guard let item = menu.item(at: action.rawValue + 1) else { continue }
            switch action {
            case .oldest, .newest: item.isEnabled = enabled && single
            case .back: item.isEnabled = enabled && single && origin != nil
            case .newer: item.isEnabled = enabled && single && (window?.offset ?? 0) > 0
            case .resume:
                item.isEnabled = enabled && more && (!capped || single)
                item.title = capped ? "Next History Window" :
                    (blocked ? "Retry Page    ⌘L" : (search ? "Continue Search    ⌘L" : action.title))
            case .stop: item.isEnabled = task != nil
            }
        }
        menu.item(at: 0)?.title = task != nil ? "Reading…" : (blocked && more ? "Retry" : "Jump")
        menu.isEnabled = task != nil || enabled && (more || single)
        if task != nil { menu.toolTip = "Stop this history read without changing the work target." }
        else if single { menu.toolTip = "Scroll to read older commits. Jump within this local history." }
        else { menu.toolTip = "Jump to first or oldest requires one unfiltered history." }
    }

    func begin() -> ScanControl {
        let control = ScanControl(seconds: 30)
        task = control
        blocked = false
        return control
    }

    func finish() {
        task = nil
    }

    func cancel() {
        task?.cancel()
        finish()
        stepFrom = nil
        blocked = false
    }

    func reset() {
        cancel()
        window = nil
        origin = nil
    }
}
