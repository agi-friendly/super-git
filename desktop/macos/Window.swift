import AppKit

private func label(_ text: String, size: CGFloat = 13, weight: NSFont.Weight = .regular,
                   color: NSColor = .labelColor) -> NSTextField {
    let field = NSTextField(labelWithString: text)
    field.font = .systemFont(ofSize: size, weight: weight)
    field.textColor = color
    field.lineBreakMode = .byTruncatingMiddle
    field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    return field
}

private final class Surface: NSStackView {
    override var isOpaque: Bool { true }

    override func draw(_ dirtyRect: NSRect) {
        NSColor.windowBackgroundColor.setFill()
        dirtyRect.fill()
        super.draw(dirtyRect)
    }
}

private func bar(_ views: [NSView], height: CGFloat) -> NSStackView {
    let stack = NSStackView(views: views)
    stack.orientation = .horizontal
    stack.distribution = .fill
    stack.alignment = .centerY
    stack.spacing = 12
    stack.edgeInsets = NSEdgeInsets(top: 0, left: 18, bottom: 0, right: 18)
    stack.heightAnchor.constraint(equalToConstant: height).isActive = true
    stack.detachesHiddenViews = false
    return stack
}

@MainActor
final class HistoryWindow {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1100, height: 730),
                          styleMask: [.titled, .closable, .miniaturizable, .resizable],
                          backing: .buffered, defer: false)
    let history = HistoryTable()
    let viewing = label("Open a Git folder", size: 18, weight: .semibold)
    let target = label("No worktree pinned", size: 14, weight: .medium)
    let open = NSButton(title: "Open Folder…", target: nil, action: nil)
    let switcher = NSPopUpButton(frame: .zero, pullsDown: true)
    let pin = NSButton(title: "Set Target to Viewed Worktree", target: nil, action: nil)
    let more = NSButton(title: "Load More   ⌘L", target: nil, action: nil)
    let status = label("Choose a folder with ⌘O", weight: .medium)
    let subject = label("No commit selected", size: 15, weight: .semibold)
    let sha = label("")
    let parents = label("")
    let details = label("", color: .secondaryLabelColor)

    init() {
        window.title = "Super Git  ·  Read Only"
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        window.contentMinSize = NSSize(width: 880, height: 530)
        window.center()
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.hasHorizontalScroller = true
        scroll.autohidesScrollers = true
        scroll.documentView = history.table
        scroll.setContentHuggingPriority(.defaultLow, for: .vertical)
        switcher.addItem(withTitle: "Switch Log")
        switcher.setAccessibilityLabel("Switch log without changing work target")
        switcher.widthAnchor.constraint(equalToConstant: 130).isActive = true
        switcher.isEnabled = false
        pin.isEnabled = false
        more.isEnabled = false
        for field in [sha, parents] {
            field.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
        }
        for field in [subject, sha, parents, details, status, target, viewing] {
            field.isSelectable = true
            field.setContentHuggingPriority(.defaultLow, for: .horizontal)
        }
        for field in [viewing, target, status, subject] {
            field.setContentHuggingPriority(NSLayoutConstraint.Priority(100), for: .horizontal)
        }
        let logLabel = label("VIEWING", size: 12, weight: .bold, color: .systemBlue)
        let pinLabel = label("WORK TARGET", size: 12, weight: .bold)
        logLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        pinLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        let separator = NSBox()
        separator.boxType = .separator
        let rows: [NSView] = [
            bar([logLabel, viewing, switcher, open], height: 50),
            bar([pinLabel, target, label("Read only", weight: .medium, color: .secondaryLabelColor), pin], height: 42),
            scroll,
            bar([status, more], height: 42),
            separator,
            bar([subject, details], height: 36),
            bar([sha], height: 24),
            bar([parents], height: 28),
        ]
        let stack = Surface(views: rows)
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 0
        stack.detachesHiddenViews = false
        stack.edgeInsets.bottom = 10
        for row in rows {
            row.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        }
        window.contentView = stack
        window.setContentSize(NSSize(width: 1100, height: 730))
    }

    func showStatus(_ message: String, warning: Bool = false) {
        status.stringValue = message
        status.toolTip = message
        status.textColor = warning ? .systemRed : .labelColor
    }

    func showDetails(_ commit: Commit?) {
        subject.stringValue = commit?.subject ?? "No commit selected"
        subject.toolTip = commit?.subject
        sha.stringValue = commit.map { "Commit    " + $0.sha } ?? ""
        details.stringValue = commit.map { "\($0.author)   ·   \($0.date)" } ?? ""
        parents.stringValue = commit.map { row in
            if row.parents.isEmpty { return "Root commit" }
            return row.parents.enumerated().map { "P\($0.offset + 1)  \($0.element)" }.joined(separator: "    ")
        } ?? ""
        parents.toolTip = parents.stringValue
        parents.setAccessibilityLabel("Parent commits in Git order")
    }
}
