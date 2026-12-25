import AppKit

@MainActor
final class CommitSheet: NSObject {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 970, height: 710),
                          styleMask: [.titled, .resizable], backing: .buffered, defer: false)
    let acknowledge = NSButton(checkboxWithTitle: "I reviewed the target, message and staged versions.",
                               target: nil, action: nil)
    let confirm = NSButton(title: "Commit Locally", target: nil, action: nil)
    let cancel = NSButton(title: "Cancel", target: nil, action: nil)
    let tabs = NSSegmentedControl(labels: ["Staged", "Unstaged"], trackingMode: .selectOne,
                                  target: nil, action: nil)
    let diffText = NSTextView()
    let statusText = NSTextView()
    private let diffHint = label("", size: 12, weight: .medium)
    private let preview: CommitPreview
    private let onCancel: () -> Void
    private let onConfirm: () -> Void
    private var busy = false
    private var submitted = false
    private var blocked = false

    init(preview: CommitPreview, location: Location, message: String,
         onCancel: @escaping () -> Void, onConfirm: @escaping () -> Void) {
        self.preview = preview
        self.onCancel = onCancel
        self.onConfirm = onConfirm
        super.init()

        window.title = "Review local commit"
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        window.contentMinSize = NSSize(width: 850, height: 590)
        let review = preview.review
        let title = label("Review local commit", size: 21, weight: .semibold)
        let scope = label("One worktree   ·   No push   ·   No automatic undo", weight: .medium)
        let target = label(location.title, size: 16, weight: .semibold)
        target.toolTip = location.path
        let identity = label(location.shortIdentity, size: 12, color: .secondaryLabelColor)
        let parent = label("Parent    " + review.head)
        parent.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        let author = label("Author    " + review.author)
        let committer = label("Committer    " + review.committer)
        for field in [target, identity, parent, author, committer] {
            field.isSelectable = true
            if field.toolTip == nil { field.toolTip = field.stringValue }
        }

        let messageView = textBox(NSTextView(), "Commit message", message)
        let included = textBox(NSTextView(), "Staged files", paths(review.stagedPaths))
        let excluded = textBox(NSTextView(), "Excluded changes", paths(review.excluded))
        let summary = column([
            label("Commit message", size: 14, weight: .semibold), messageView,
            label("Staged paths  ·  \(review.stagedPaths.count)", weight: .semibold), included,
            label("Left out  ·  \(review.excluded.count)", weight: .semibold), excluded,
        ])
        summary.widthAnchor.constraint(equalToConstant: 286).isActive = true
        included.heightAnchor.constraint(equalTo: excluded.heightAnchor).isActive = true
        messageView.heightAnchor.constraint(equalTo: included.heightAnchor, multiplier: 1.25).isActive = true

        tabs.selectedSegment = 0
        tabs.target = self
        tabs.action = #selector(switchDiff)
        tabs.setAccessibilityLabel("Choose which changes to review")
        let diff = textBox(diffText, "Staged diff", "")
        let comparison = column([line([tabs, diffHint]), diff])
        switchDiff()
        let body = line([summary, comparison])
        summary.heightAnchor.constraint(equalTo: body.heightAnchor).isActive = true
        comparison.heightAnchor.constraint(equalTo: body.heightAnchor).isActive = true

        let notice = textBox(statusText, "Review status", "")
        notice.heightAnchor.constraint(equalToConstant: 60).isActive = true
        acknowledge.target = self
        acknowledge.action = #selector(updateControls)
        confirm.target = self
        confirm.action = #selector(commit)
        cancel.target = self
        cancel.action = #selector(close)
        cancel.keyEquivalent = "\u{1b}"
        // Return may still be pressed as a draft editor loses focus.
        confirm.keyEquivalent = ""
        window.defaultButtonCell = nil
        let separator = NSBox()
        separator.boxType = .separator
        let content = column([
            line([title, NSView(), scope]),
            line([label("WORK TARGET", size: 12, weight: .bold, color: .systemTeal), target, NSView(), identity]),
            parent, line([author, committer, NSView()]), separator,
            body, notice, line([acknowledge, NSView(), cancel, confirm]),
        ], inset: 18)
        window.contentView = content
        window.setContentSize(NSSize(width: 970, height: 710))
        window.initialFirstResponder = cancel

        if !review.blockers.isEmpty {
            showFailure("Commit blocked. Resolve these issues and review again.\n" +
                        review.blockers.joined(separator: "\n"))
        } else if review.branch != location.branch || review.stagedPaths.isEmpty ||
                    review.stagedDiff.isEmpty || message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            showFailure("Cannot confirm this preview. Check the pinned branch, staged files and message, then review again.")
        } else {
            setBusy(false)
        }
    }

    private func line(_ views: [NSView]) -> NSStackView {
        let stack = NSStackView(views: views)
        stack.orientation = .horizontal
        stack.alignment = .centerY
        stack.spacing = 12
        stack.distribution = .fill
        stack.detachesHiddenViews = false
        return stack
    }

    private func column(_ views: [NSView], inset: CGFloat = 0) -> NSStackView {
        let stack = Surface(views: views)
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.distribution = .fill
        stack.spacing = 10
        stack.edgeInsets = NSEdgeInsets(top: inset, left: inset, bottom: inset, right: inset)
        stack.detachesHiddenViews = false
        for view in views {
            view.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -2 * inset).isActive = true
        }
        return stack
    }

    private func paths(_ files: [String]) -> String {
        // A newline in a filename must not look like a second selected file.
        files.isEmpty ? "None" : files.map { path in
            path.rangeOfCharacter(from: .controlCharacters) == nil ? path : path.debugDescription
        }.joined(separator: "\n")
    }

    private func textBox(_ text: NSTextView, _ name: String, _ value: String) -> NSScrollView {
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.borderType = .bezelBorder
        text.isEditable = false
        text.isSelectable = true
        text.isVerticallyResizable = true
        text.isHorizontallyResizable = false
        text.autoresizingMask = [.width]
        text.textContainer?.widthTracksTextView = true
        text.textContainerInset = NSSize(width: 6, height: 7)
        text.font = .systemFont(ofSize: 13)
        text.string = value
        text.setAccessibilityLabel(name)
        scroll.documentView = text
        return scroll
    }

    @objc private func switchDiff() {
        let staged = tabs.selectedSegment == 0
        let raw = staged ? preview.review.stagedDiff : preview.review.unstagedDiff
        diffHint.stringValue = staged ? "Included   ·   HEAD → Index" : "Excluded   ·   Index → Working tree"
        diffText.setAccessibilityLabel(staged ? "Staged diff" : "Unstaged diff")
        let empty = staged ? "No staged patch to display." : "No unstaged patch. Untracked files are excluded."
        let patch = NSMutableAttributedString(string: raw.isEmpty ? empty : raw, attributes: [
            .font: NSFont.monospacedSystemFont(ofSize: 12, weight: .regular),
            .foregroundColor: NSColor.labelColor,
        ])
        // Preserve the actual patch text, including line endings and whitespace.
        let text = patch.string as NSString
        var start = 0
        while start < text.length {
            let range = text.lineRange(for: NSRange(location: start, length: 0))
            let line = text.substring(with: range)
            if line.hasPrefix("diff --git ") || line.hasPrefix("@@") {
                patch.addAttribute(.foregroundColor, value: NSColor.systemBlue, range: range)
            } else if line.hasPrefix("+") || line.hasPrefix("-") {
                let color: NSColor = line.hasPrefix("+") ? .systemGreen : .systemRed
                patch.addAttribute(.backgroundColor, value: color.withAlphaComponent(0.16), range: range)
            }
            start = NSMaxRange(range)
        }
        diffText.textStorage?.setAttributedString(patch)
        diffText.scrollToBeginningOfDocument(nil)
    }

    @objc private func updateControls() {
        acknowledge.isEnabled = !blocked && !busy && !submitted
        confirm.isEnabled = acknowledge.isEnabled && acknowledge.state == .on
        cancel.isEnabled = !busy
    }

    func setBusy(_ busy: Bool) {
        guard !blocked else { return }
        self.busy = busy
        statusText.string = busy ? "Rechecking the target and committing locally…" :
            "Only staged versions will be committed. A file can appear in both lists when it has additional edits. Unstaged edits and untracked files stay in the working tree."
        updateControls()
    }

    func showFailure(_ message: String) {
        blocked = true
        busy = false
        acknowledge.state = .off
        statusText.string = message
        statusText.textColor = .systemOrange
        statusText.scrollToBeginningOfDocument(nil)
        cancel.title = "Close"
        updateControls()
    }

    @objc private func commit() {
        guard !blocked, !busy, !submitted, acknowledge.state == .on else { return }
        submitted = true
        setBusy(true)
        onConfirm()
    }

    @objc private func close() {
        guard !busy else { return }
        onCancel()
    }
}
