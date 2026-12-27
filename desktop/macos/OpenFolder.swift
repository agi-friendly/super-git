import AppKit

// Opening one folder must not become permission to enumerate its children.
// Use the same non-recursive, no-follow inspection as Manager to distinguish
// ordinary folders from inaccessible paths, admin folders and broken markers.
enum FolderIssue: Error {
    case ordinary(ScanRoot)
    case unavailable(String)
    case checkout(String)

    static func inspect(_ request: Request) throws -> ScanRoot {
        let root: ScanRoot
        let kind: FolderKind
        do {
            (root, kind) = try DiscoveryWalker.inspectForOpening(request.path)
        } catch {
            throw FolderIssue.unavailable(error.localizedDescription)
        }
        switch kind {
        case .checkout: return root
        case .blocked(let reason): throw FolderIssue.unavailable(reason)
        case .folder:
            guard request.gitDir == nil else {
                throw FolderIssue.unavailable("The original checkout is no longer here. Reconnect it before retrying.")
            }
            throw FolderIssue.ordinary(root)
        }
    }

    var headline: String {
        switch self {
        case .ordinary: return "This folder isn’t a Git repository"
        case .unavailable: return "This folder isn’t available"
        case .checkout: return "Couldn’t open this Git checkout"
        }
    }

    var guidance: String {
        switch self {
        case .ordinary: return "Search inside this folder for repositories? You can review the results before registering anything."
        case .unavailable(let reason): return reason
        case .checkout: return "Check the Git metadata, folder permissions and saved checkout identity before trying again."
        }
    }

    var diagnostic: String {
        switch self {
        case .ordinary: return "No checkout marker was found here or in a parent folder. No child folders were searched."
        case .unavailable: return "Local folder verification stopped before opening a log. No child folders were searched."
        case .checkout(let reason): return reason
        }
    }
}

@MainActor
final class OpenFolderSheet: NSObject {
    enum Choice { case cancel, another, search(ScanRoot) }

    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 560, height: 230),
                          styleMask: [.titled], backing: .buffered, defer: false)
    let find = NSButton(title: "Find Repositories…", target: nil, action: nil)
    let another = NSButton(title: "Choose Another Folder…", target: nil, action: nil)
    let cancel = NSButton(title: "Cancel", target: nil, action: nil)
    let details = NSButton(title: "Show Technical Details", target: nil, action: nil)
    let diagnostic = NSTextField(wrappingLabelWithString: "")
    let issue: FolderIssue
    private let finish: (Choice) -> Void
    private var choice = Choice.cancel

    init(path: String, issue: FolderIssue, finish: @escaping (Choice) -> Void) {
        self.issue = issue
        self.finish = finish
        super.init()

        window.isReleasedWhenClosed = false
        window.isRestorable = false
        window.title = "Open Folder"
        let heading = label(issue.headline, size: 18, weight: .semibold)
        let folder = label(path, color: .secondaryLabelColor)
        folder.lineBreakMode = .byTruncatingHead
        folder.toolTip = path
        let message = NSTextField(wrappingLabelWithString: issue.guidance)
        diagnostic.stringValue = issue.diagnostic
        diagnostic.textColor = .secondaryLabelColor
        diagnostic.isSelectable = true
        diagnostic.isHidden = true
        details.isBordered = false
        details.contentTintColor = .linkColor
        details.alignment = .left
        cancel.keyEquivalent = "\u{1b}"
        for button in [find, another, cancel, details] {
            button.target = self
            button.action = #selector(choose(_:))
        }
        let footer = NSStackView(views: [NSView(), cancel, another, find])
        footer.distribution = .fill
        if case .ordinary = issue {
            find.bezelColor = .controlAccentColor
        } else {
            find.isHidden = true
        }
        let body = Surface(views: [heading, folder, message, details, diagnostic, NSView(), footer])
        body.orientation = .vertical
        body.alignment = .leading
        body.spacing = 8
        body.edgeInsets = NSEdgeInsets(top: 18, left: 20, bottom: 18, right: 20)
        for item in body.arrangedSubviews {
            item.widthAnchor.constraint(equalTo: body.widthAnchor, constant: -40).isActive = true
        }
        window.contentView = body
        window.initialFirstResponder = cancel
    }

    func present(on parent: NSWindow) {
        // Wait for dismissal before presenting a second native folder picker.
        parent.beginSheet(window) { [weak self] _ in
            guard let self else { return }
            self.finish(self.choice)
        }
    }

    @objc private func choose(_ button: NSButton) {
        if button === details {
            diagnostic.isHidden.toggle()
            details.title = diagnostic.isHidden ? "Show Technical Details" : "Hide Technical Details"
        } else if button === find, case .ordinary(let root) = issue {
            choice = .search(root)
        } else {
            choice = button === another ? .another : .cancel
        }
        guard button !== details else { return }
        if let parent = window.sheetParent {
            parent.endSheet(window)
        } else {
            finish(choice)
        }
    }
}
