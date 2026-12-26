import AppKit

@MainActor
final class CommitSheet: NSObject {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 970, height: 710),
                          styleMask: [.titled, .resizable], backing: .buffered, defer: false)
    let acknowledge = NSButton(checkboxWithTitle: "I reviewed the target, message and staged versions.",
                               target: nil, action: nil)
    let acknowledgeOverwrite = NSButton(checkboxWithTitle: "I agree to replace the staged versions listed above.",
                                        target: nil, action: nil)
    let confirm = NSButton(title: "Commit Locally", target: nil, action: nil)
    let cancel = NSButton(title: "Cancel", target: nil, action: nil)
    let tabs = NSSegmentedControl(labels: ["Staged", "Unstaged"], trackingMode: .selectOne,
                                  target: nil, action: nil)
    let diffText = NSTextView()
    let statusText = NSTextView()
    let targetName = label("", size: 16, weight: .semibold)
    let targetHeading = label("WORK TARGET", size: 12, weight: .bold, color: .systemTeal)
    private let diffHint = label("", size: 12, weight: .medium)
    private enum Review {
        case commit(CommitReview, message: String)
        case stage(StageReview)
    }
    private let review: Review
    private var requiresOverwrite: Bool {
        if case .stage(let stage) = review { return !stage.overwrites.isEmpty }
        return false
    }
    private let onCancel: () -> Void
    private let onConfirm: () -> Void
    private var workName: String?
    private var busy = false
    private var submitted = false
    private var blocked = false

    convenience init(preview: CommitPreview, location: Location, message: String,
                     onCancel: @escaping () -> Void, onConfirm: @escaping () -> Void) {
        self.init(review: .commit(preview.review, message: message), location: location,
                  onCancel: onCancel, onConfirm: onConfirm)
    }

    convenience init(work: String, preview: CommitPreview, location: Location, message: String,
                     onCancel: @escaping () -> Void, onApprove: @escaping () -> Void) {
        self.init(review: .commit(preview.review, message: message), location: location, workName: work,
                  onCancel: onCancel, onConfirm: onApprove)
    }

    convenience init(preview: StagePreview, location: Location,
                     onCancel: @escaping () -> Void, onConfirm: @escaping () -> Void) {
        self.init(review: .stage(preview.review), location: location, onCancel: onCancel, onConfirm: onConfirm)
    }

    private init(review: Review, location: Location, workName: String? = nil,
                 onCancel: @escaping () -> Void, onConfirm: @escaping () -> Void) {
        self.review = review
        self.workName = workName
        self.onCancel = onCancel
        self.onConfirm = onConfirm
        super.init()

        window.isReleasedWhenClosed = false
        window.isRestorable = false
        window.contentMinSize = NSSize(width: 850, height: 590)
        let scope = label("", weight: .medium)
        let target = targetName
        target.stringValue = location.title
        target.toolTip = location.path
        let identity = label(location.shortIdentity, size: 12, color: .secondaryLabelColor)
        let parent = label("")
        parent.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        for field in [target, identity, parent] { field.isSelectable = true }

        let summary: NSStackView
        var people = [NSView]()
        let issues: [String]
        switch review {
        case .commit(let commit, let message):
            window.title = "Review local commit"
            scope.stringValue = "One worktree   ·   No push   ·   No automatic undo"
            if let workName {
                window.title = "Review for " + workName
                scope.stringValue = "Approval only   ·   No Git write yet"
                confirm.title = "Approve This Repository"
            }
            parent.stringValue = "Parent    " + commit.head
            let author = label("Author    " + commit.author)
            let committer = label("Committer    " + commit.committer)
            for field in [author, committer] {
                field.isSelectable = true
                field.toolTip = field.stringValue
            }
            people.append(line([author, committer, NSView()]))
            let messageView = textBox(NSTextView(), "Commit message", message)
            let included = textBox(NSTextView(), "Paths to commit", paths(commit.stagedPaths))
            let kept = textBox(NSTextView(), "Paths left staged", paths(commit.remainingStaged))
            let excluded = textBox(NSTextView(), "Excluded working changes", paths(commit.excluded))
            summary = column([
                label("Commit message", size: 14, weight: .semibold), messageView,
                label("Commit these paths  ·  \(commit.stagedPaths.count)", weight: .semibold), included,
                label("Keep staged  ·  \(commit.remainingStaged.count)", weight: .semibold), kept,
                label("Excluded working changes  ·  \(commit.excluded.count)", weight: .semibold), excluded,
            ])
            included.heightAnchor.constraint(equalTo: kept.heightAnchor).isActive = true
            included.heightAnchor.constraint(equalTo: excluded.heightAnchor).isActive = true
            messageView.heightAnchor.constraint(equalTo: included.heightAnchor, multiplier: 1.25).isActive = true
            if !commit.blockers.isEmpty {
                issues = ["Commit blocked. Resolve these issues and review again."] + commit.blockers
            } else if commit.branch != location.branch || commit.stagedPaths.isEmpty ||
                        commit.stagedDiff.isEmpty || message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                issues = ["Cannot confirm this preview. Check the pinned branch, staged files and message, then review again."]
            } else {
                issues = []
            }
        case .stage(let stage):
            window.title = "Review staging"
            scope.stringValue = "Index only   ·   No commit   ·   Working files unchanged"
            parent.stringValue = "HEAD    " + stage.head
            acknowledge.title = "I reviewed the target and proposed index changes."
            confirm.title = requiresOverwrite ? "Replace Staged Versions" : "Stage Selected Files"
            tabs.isHidden = true
            let selected = textBox(NSTextView(), "Paths to stage", paths(stage.paths))
            let kept = textBox(NSTextView(), "Staged paths kept intact", paths(stage.remainingStaged))
            var sections: [NSView] = [
                label("Stage these paths  ·  \(stage.paths.count)", weight: .semibold), selected,
                label("Keep staged  ·  \(stage.remainingStaged.count)", weight: .semibold), kept,
            ]
            if requiresOverwrite {
                let warning = label("Replace staged versions  ·  \(stage.overwrites.count)",
                                    weight: .bold, color: .systemOrange)
                let replaced = textBox(NSTextView(), "Staged versions to replace", paths(stage.overwrites))
                sections.append(contentsOf: [warning, replaced])
            }
            summary = column(sections)
            for case let box as NSScrollView in sections where box !== selected {
                box.heightAnchor.constraint(equalTo: selected.heightAnchor).isActive = true
            }
            if !stage.blockers.isEmpty {
                issues = ["Staging blocked. Resolve these issues and review again."] + stage.blockers
            } else if stage.branch != location.branch || stage.paths.isEmpty || stage.patch.isEmpty {
                issues = ["Cannot stage these files. Check the pinned branch and selected changes, then review again."]
            } else {
                issues = []
            }
        }
        summary.widthAnchor.constraint(equalToConstant: 286).isActive = true

        tabs.selectedSegment = 0
        tabs.target = self
        tabs.action = #selector(switchDiff)
        tabs.setAccessibilityLabel("Choose which changes to review")
        let diff = textBox(diffText, "Staged diff", "")
        let comparison = column([tabs.isHidden ? diffHint : line([tabs, diffHint]), diff])
        switchDiff()
        let body = line([summary, comparison])
        summary.heightAnchor.constraint(equalTo: body.heightAnchor).isActive = true
        comparison.heightAnchor.constraint(equalTo: body.heightAnchor).isActive = true

        let notice = textBox(statusText, "Review status", "")
        notice.heightAnchor.constraint(equalToConstant: 60).isActive = true
        for box in [acknowledge, acknowledgeOverwrite] {
            box.target = self
            box.action = #selector(updateControls)
        }
        confirm.target = self
        confirm.action = #selector(submit)
        cancel.target = self
        cancel.action = #selector(close)
        cancel.keyEquivalent = "\u{1b}"
        // Return may still be pressed as a draft editor loses focus.
        confirm.keyEquivalent = ""
        window.defaultButtonCell = nil
        let separator = NSBox()
        separator.boxType = .separator
        let title = label(window.title, size: 21, weight: .semibold)
        var rows: [NSView] = [
            line([title, NSView(), scope]),
            line([targetHeading, target, NSView(), identity]),
            parent,
        ]
        rows.append(contentsOf: people)
        rows.append(contentsOf: [separator, body, notice])
        if requiresOverwrite { rows.append(acknowledgeOverwrite) }
        rows.append(line([acknowledge, NSView(), cancel, confirm]))
        window.contentView = column(rows, inset: 18)
        window.setContentSize(NSSize(width: 970, height: 710))
        window.initialFirstResponder = cancel

        if issues.isEmpty {
            setBusy(false)
        } else {
            showFailure(issues.joined(separator: "\n"))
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
        let raw: String
        let empty: String
        switch review {
        case .commit(let commit, _):
            let staged = tabs.selectedSegment == 0
            raw = staged ? commit.stagedDiff : commit.unstagedDiff
            diffHint.stringValue = staged ? "Included   ·   HEAD → Selected versions" : "Excluded   ·   Index → Working tree"
            diffText.setAccessibilityLabel(staged ? "Staged diff" : "Unstaged diff")
            empty = staged ? "No staged patch to display." : "No unstaged patch. Untracked files are excluded."
        case .stage(let stage):
            raw = stage.patch
            diffHint.stringValue = "Current index (−)  →  Proposed index (+)"
            diffText.setAccessibilityLabel("Changes to staged versions")
            empty = "No index changes to display."
        }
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

    private var canSubmit: Bool {
        !blocked && !busy && !submitted && acknowledge.state == .on &&
            (!requiresOverwrite || acknowledgeOverwrite.state == .on)
    }

    @objc private func updateControls() {
        acknowledge.isEnabled = !blocked && !busy && !submitted
        acknowledgeOverwrite.isEnabled = acknowledge.isEnabled && requiresOverwrite
        confirm.isEnabled = canSubmit
        cancel.isEnabled = !busy
    }

    func setBusy(_ busy: Bool) {
        guard !blocked else { return }
        self.busy = busy
        switch review {
        case .commit:
            if workName != nil {
                statusText.string = "Approve only this target, message and staged patch. Execution is a separate step. Changes outside this selection stay untouched."
            } else {
                statusText.string = busy ? "Rechecking the target and committing locally…" :
                "Only the selected staged versions enter this commit. Other staged changes remain in the index. Later edits and untracked files stay in the working tree."
            }
        case .stage:
            if busy {
                statusText.string = "Rechecking the target and updating its index…"
            } else if requiresOverwrite {
                statusText.textColor = .systemOrange
                statusText.string = "Staging replaces the listed staged versions with the selected working copies. To keep those versions, cancel and choose Staged in the file list. HEAD and working files stay unchanged."
            } else {
                statusText.string = "Staging updates this worktree’s index. HEAD and working files stay unchanged. Review and commit separately when ready."
            }
        }
        updateControls()
    }

    func showFailure(_ message: String) {
        blocked = true
        busy = false
        acknowledge.state = .off
        acknowledgeOverwrite.state = .off
        statusText.string = message
        statusText.textColor = .systemOrange
        statusText.scrollToBeginningOfDocument(nil)
        cancel.title = "Close"
        updateControls()
    }

    @objc private func submit() {
        guard canSubmit else { return }
        submitted = true
        setBusy(true)
        onConfirm()
    }

    @objc private func close() {
        guard !busy else { return }
        onCancel()
    }
}
