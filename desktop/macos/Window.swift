import AppKit

func label(_ text: String, size: CGFloat = 13, weight: NSFont.Weight = .regular,
           color: NSColor = .labelColor) -> NSTextField {
    let field = NSTextField(labelWithString: text)
    field.font = .systemFont(ofSize: size, weight: weight)
    field.textColor = color
    field.lineBreakMode = .byTruncatingMiddle
    field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    return field
}

final class Surface: NSStackView {
    override var isOpaque: Bool { true }

    override func draw(_ dirtyRect: NSRect) {
        NSColor.windowBackgroundColor.setFill()
        dirtyRect.intersection(bounds).fill()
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
func workModes(selected: Int) -> NSSegmentedControl {
    let modes = NSSegmentedControl(labels: ["Work", "Manager"], trackingMode: .selectOne,
                                   target: nil, action: nil)
    modes.selectedSegment = selected
    modes.setAccessibilityLabel("Switch between Work and Repo Manager")
    modes.setToolTip("Return to the log and pinned editor", forSegment: 0)
    modes.setToolTip("Manage repositories, worktrees and spaces", forSegment: 1)
    return modes
}

@MainActor
final class HistoryWindow {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1380, height: 780),
                          styleMask: [.titled, .closable, .miniaturizable, .resizable],
                          backing: .buffered, defer: false)
    let history = HistoryTable()
    let changes = ChangesPane()
    private let logPane = Surface()
    let profile = label("MY WORKSPACE", size: 11, weight: .bold, color: .secondaryLabelColor)
    var title: String { "Super Git Organizer  ·  " + profile.stringValue }
    let refs = ReferenceBar()
    let viewing = label("Open a Git folder", size: 18, weight: .semibold)
    let panel = DraftPanel()
    var target: NSTextField { panel.target }
    let search = NSSearchField()
    let spaces = NSPopUpButton(frame: .zero, pullsDown: false)
    let closeTab = NSButton(title: "Close Tab", target: nil, action: nil)
    let tabScroll = NSScrollView()
    let tabs = WorkTabs()
    let addTab = NSButton(title: "+", target: nil, action: nil)
    lazy var tabsWidth = tabs.widthAnchor.constraint(equalToConstant: 0)
    let combined = NSButton(checkboxWithTitle: "Include target log", target: nil, action: nil)
    let past = NSButton(title: "Work History…", target: nil, action: nil)
    let refNames = NSPopUpButton(frame: .zero, pullsDown: true)
    let files = NSPopUpButton(frame: .zero, pullsDown: true)
    let inspect = NSButton(title: "Details…", target: nil, action: nil)
    let work = NSButton(title: "Work Commit…", target: nil, action: nil)
    let copyRows = NSPopUpButton(frame: .zero, pullsDown: true)
    let fetch = NSButton(title: "Review Fetch…", target: nil, action: nil)
    let overview = NSButton(title: "Overview…", target: nil, action: nil)
    let modes = workModes(selected: 0)
    let open = NSButton(title: "Open Folder…", target: nil, action: nil)
    let switcher = NSPopUpButton(frame: .zero, pullsDown: true)
    let pin = NSButton(title: "Set as Work Target", target: nil, action: nil)
    let saveWarning = label("", weight: .semibold, color: .systemOrange)
    let retrySave = NSButton(title: "Retry Save", target: nil, action: nil)
    private(set) var saveBar: NSStackView!
    let paging = LogPaging()
    let status = label("Choose a folder with ⌘O", weight: .medium)
    let subject = label("No commit selected", size: 15, weight: .semibold)
    let sha = label("")
    let parents = label("")
    let mark = NSButton(title: "Mark for Link", target: nil, action: nil)
    let unmark = NSButton(title: "Clear", target: nil, action: nil)
    let linkedWork = NSButton(title: "Linked Work…", target: nil, action: nil)
    let jump = NSButton(title: "Open Related", target: nil, action: nil)
    let back = NSButton(title: "Back", target: nil, action: nil)
    let linkSummary = label("Select a commit to start a link.", weight: .medium, color: .secondaryLabelColor)
    let details = label("", color: .secondaryLabelColor)

    init() {
        window.title = title
        fetch.isEnabled = false
        fetch.setAccessibilityLabel("Review Fetch for Open Tabs")
        fetch.image = NSImage(systemSymbolName: "arrow.down.circle", accessibilityDescription: nil)
        fetch.imagePosition = .imageLeading
        copyRows.addItem(withTitle: "Copy")
        copyRows.isEnabled = false
        copyRows.setAccessibilityLabel("Copy selected commits")
        copyRows.toolTip = "Copy visible text columns in order (⌘C), full IDs, paths or a single commit message"
        overview.isEnabled = false
        overview.toolTip = "Check local worktrees and cached upstream changes (⇧⌘O)"
        past.isEnabled = false
        refNames.setAccessibilityLabel("References at the selected commit")
        // Keep a stable slot while the asynchronously verified labels arrive.
        refNames.addItem(withTitle: "Refs")
        refNames.isEnabled = false
        refNames.widthAnchor.constraint(equalToConstant: 88).isActive = true
        files.addItem(withTitle: "Files")
        files.setAccessibilityLabel("Browse files at a commit or the viewed checkout HEAD")
        files.toolTip = "Open an independent, read-only repository snapshot."
        files.isEnabled = false
        inspect.isEnabled = false
        past.toolTip = "Find active and archived work on this Mac (⌘Y)"
        inspect.toolTip = "Read the selected commit, files and patch"
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        window.contentMinSize = NSSize(width: 1060, height: 625)
        window.center()
        let scroll = LogScrollView()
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
        spaces.setAccessibilityLabel("Switch Repo Space")
        spaces.widthAnchor.constraint(equalToConstant: 180).isActive = true
        spaces.addItem(withTitle: "Open Tabs")
        spaces.isEnabled = false
        addTab.setAccessibilityLabel("Open a registered worktree tab")
        addTab.toolTip = "Open a registered worktree or Repo Manager (⌘T)"
        closeTab.toolTip = "Close the viewed tab (⌘W). The work target and draft stay pinned."
        addTab.isEnabled = false
        closeTab.isEnabled = false
        tabScroll.drawsBackground = false
        tabScroll.hasHorizontalScroller = true
        tabScroll.autohidesScrollers = true
        tabScroll.scrollerStyle = .overlay
        tabScroll.documentView = tabs
        tabScroll.heightAnchor.constraint(equalToConstant: 28).isActive = true
        tabScroll.setContentHuggingPriority(.defaultLow, for: .horizontal)
        tabScroll.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        tabs.trackingMode = .selectOne
        tabs.segmentStyle = .rounded
        tabs.setAccessibilityLabel("Worktree logs")
        tabsWidth.isActive = true
        tabs.heightAnchor.constraint(equalToConstant: 26).isActive = true
        combined.isEnabled = false
        combined.toolTip = "Show commits from the viewed worktree and the pinned work target"
        search.placeholderString = "Search subject, person, SHA, ref or source   ⌘F"
        search.setAccessibilityLabel("Search commit history")
        search.sendsSearchStringImmediately = true
        search.isEnabled = false
        search.setContentHuggingPriority(.defaultLow, for: .horizontal)
        logLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        linkSummary.setContentHuggingPriority(NSLayoutConstraint.Priority(50), for: .horizontal)
        let linkBar = bar([mark, unmark, linkSummary, back, jump, linkedWork], height: 38)
        linkBar.detachesHiddenViews = true
        unmark.isHidden = true
        jump.isHidden = true
        back.isHidden = true
        mark.isEnabled = false
        linkedWork.isEnabled = false
        let separator = NSBox()
        separator.boxType = .separator
        let refLine = bar([refs.head, refs.all, refs.browse, refs.caption, refs.quick], height: 36)
        refLine.detachesHiddenViews = true
        let checks = history.checks
        let checkLine = bar([checks.review, checks.status, checks.cued, checks.previous, checks.next], height: 34)
        checkLine.detachesHiddenViews = true
        let cueLine = history.cues.strip
        cueLine.edgeInsets = NSEdgeInsets(top: 2, left: 18, bottom: 8, right: 18)
        // Keep storage failures separate from transient log and Git status.
        saveWarning.lineBreakMode = .byTruncatingTail
        saveWarning.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        saveBar = bar([saveWarning, NSView(), retrySave], height: 36)
        saveBar.isHidden = true
        let historyRows: [NSView] = [
            refLine,
            checkLine,
            bar([search, combined, history.cues.configure], height: 42),
            cueLine,
            scroll,
            bar([status, copyRows, past, paging.menu], height: 42),
            separator,
            bar([subject, details, refNames, files, inspect], height: 36),
            bar([sha], height: 24),
            bar([parents], height: 28),
            linkBar,
        ]
        // Keep the table mounted so returning to the log preserves its
        // clipped first row, horizontal position and temporary selection.
        logPane.orientation = .vertical
        logPane.alignment = .leading
        logPane.spacing = 0
        logPane.detachesHiddenViews = true
        for row in historyRows {
            logPane.addArrangedSubview(row)
            row.widthAnchor.constraint(equalTo: logPane.widthAnchor).isActive = true
        }
        let browser = NSView()
        for pane in [logPane, changes.view] {
            pane.translatesAutoresizingMaskIntoConstraints = false
            browser.addSubview(pane)
            NSLayoutConstraint.activate([
                pane.leadingAnchor.constraint(equalTo: browser.leadingAnchor),
                pane.trailingAnchor.constraint(equalTo: browser.trailingAnchor),
                pane.topAnchor.constraint(equalTo: browser.topAnchor),
                pane.bottomAnchor.constraint(equalTo: browser.bottomAnchor),
            ])
        }
        let rows: [NSView] = [
            saveBar,
            bar([logLabel, viewing, work, switcher, open, modes], height: 50),
            bar([spaces, tabScroll, addTab, closeTab], height: 34),
            bar([profile, NSView(), history.columnsButton, fetch, overview, pin], height: 32),
            browser,
        ]
        let stack = Surface(views: rows)
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 0
        stack.detachesHiddenViews = true
        stack.edgeInsets.bottom = 10
        for row in rows {
            row.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        }
        let divider = NSBox()
        divider.boxType = .separator
        let content = Surface(views: [panel.view, divider, stack])
        content.orientation = .horizontal
        content.distribution = .fill
        content.alignment = .top
        content.spacing = 0
        content.detachesHiddenViews = false
        stack.widthAnchor.constraint(equalTo: content.widthAnchor, constant: -351).isActive = true
        panel.view.widthAnchor.constraint(equalToConstant: 350).isActive = true
        divider.widthAnchor.constraint(equalToConstant: 1).isActive = true
        for region in [panel.view, divider, stack] {
            region.heightAnchor.constraint(equalTo: content.heightAnchor).isActive = true
        }
        window.contentView = content
        window.setContentSize(NSSize(width: 1380, height: 780))
    }

    func showChanges(_ visible: Bool) {
        logPane.isHidden = visible
        changes.view.isHidden = !visible
        panel.setChangesVisible(visible)
    }

    func showStatus(_ message: String, warning: Bool = false) {
        if changes.visible { changes.showActivity(message, warning: warning) }
        status.stringValue = message
        status.toolTip = message
        status.textColor = warning ? .systemRed : .labelColor
    }

    func showDetails(_ commit: Commit?) {
        subject.stringValue = commit?.subject ?? "No commit selected"
        subject.toolTip = commit?.subject
        sha.stringValue = commit.map { "Commit    " + $0.sha } ?? ""
        refNames.isEnabled = false
        refNames.removeAllItems()
        refNames.addItem(withTitle: "Refs")
        refNames.toolTip = nil
        details.toolTip = nil
        details.stringValue = commit.map { "\($0.author)   ·   Committed \($0.date)" } ?? ""
        parents.stringValue = commit.map { row in
            if row.parents.isEmpty { return "Root commit" }
            return row.parents.enumerated().map { "P\($0.offset + 1)  \($0.element)" }.joined(separator: "    ")
        } ?? ""
        parents.toolTip = parents.stringValue
        parents.setAccessibilityLabel("Parent commits in Git order")
    }
}
