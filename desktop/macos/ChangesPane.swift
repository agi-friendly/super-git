import AppKit

@MainActor
final class ChangesPane: NSObject {
    let view = Surface()
    let refresh = NSButton(title: "Refresh Changes", target: nil, action: nil)
    let versions = NSSegmentedControl(labels: ["Staged", "Unstaged"], trackingMode: .selectOne,
                                      target: nil, action: nil)
    private let target = label("", size: 16, weight: .semibold)
    private let checkout = label("", size: 12, color: .secondaryLabelColor)
    private let path = label("", size: 15, weight: .semibold)
    private let choice = label("", size: 12, weight: .medium)
    let status = label("", size: 13, weight: .medium)
    private let activity = label("", size: 12, weight: .medium)
    let patch = NSTextView()
    private let queue = DispatchQueue(label: "work.changes.read", qos: .userInitiated)
    private var task: ScanControl?
    private var preferred: (location: Location, head: String?, file: Change, side: ChangeInspection.Side)?
    var catalog: () -> RepoManagerState? = { nil }
    var settled: () -> Void = {}
    private(set) var targetPath = ""
    private var page: Page?
    private(set) var selected: Change?
    private(set) var side: ChangeInspection.Side?
    var pending: Bool { task != nil }
    var visible: Bool { !view.isHidden }

    override init() {
        super.init()
        view.orientation = .vertical
        view.alignment = .leading
        view.spacing = 9
        view.edgeInsets = NSEdgeInsets(top: 14, left: 18, bottom: 6, right: 18)
        view.isHidden = true
        let heading = label("CHANGES", size: 12, weight: .bold, color: .systemTeal)
        heading.setContentCompressionResistancePriority(.required, for: .horizontal)
        let top = NSStackView(views: [heading, target, NSView(), refresh])
        refresh.toolTip = "Recheck the pinned work target and reread the selected file (⌘R)."
        versions.target = self
        versions.action = #selector(changeSide)
        versions.setAccessibilityLabel("Diff to inspect. This does not change the draft version.")
        versions.setToolTip(ChangeInspection.Side.staged.title, forSegment: 0)
        versions.setToolTip(ChangeInspection.Side.unstaged.title, forSegment: 1)
        versions.widthAnchor.constraint(equalToConstant: 200).isActive = true
        let controls = NSStackView(views: [versions, status])
        for field in [target, checkout, path, choice, status, activity] {
            field.isSelectable = true
            field.setContentHuggingPriority(.defaultLow, for: .horizontal)
        }
        patch.isEditable = false
        patch.isSelectable = true
        patch.isRichText = false
        patch.isAutomaticLinkDetectionEnabled = false
        patch.isHorizontallyResizable = true
        patch.isVerticallyResizable = true
        patch.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        patch.textContainer?.containerSize = patch.maxSize
        patch.textContainer?.widthTracksTextView = false
        patch.textContainerInset = NSSize(width: 12, height: 10)
        patch.setAccessibilityLabel("Read-only Git diff")
        let scroll = NSScrollView()
        scroll.hasHorizontalScroller = true
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.borderType = .bezelBorder
        scroll.documentView = patch
        scroll.setContentHuggingPriority(.defaultLow, for: .vertical)
        let reminder = label("Inspecting a diff never stages a file. Review whole files in the work target.",
                             size: 12, color: .secondaryLabelColor)
        let divider = NSBox()
        divider.boxType = .separator
        for row in [top, checkout, divider, path, controls, choice, scroll, reminder, activity] as [NSView] {
            view.addArrangedSubview(row)
            row.widthAnchor.constraint(equalTo: view.widthAnchor, constant: -36).isActive = true
        }
    }

    func showActivity(_ message: String, warning: Bool) {
        activity.stringValue = message
        activity.toolTip = message
        activity.textColor = warning ? .systemRed : .secondaryLabelColor
    }

    func close() {
        clearSelection()
        page = nil
        preferred = nil
    }

    func refreshing(_ pinned: Location) {
        if let page, let selected, let side {
            preferred = (page.location, page.head, selected, side)
        }
        clearSelection()
        page = nil
        targetPath = pinned.path
        target.stringValue = "Work target  ·  " + pinned.title
        checkout.stringValue = pinned.path
        checkout.toolTip = pinned.path
        report("Refreshing work target…")
        showActivity("", warning: false)
    }

    func invalidate() {
        close()
        report("Review ended with an error. Refresh changes before comparing again.", warning: true)
    }

    private func clearSelection() {
        task?.cancel()
        task = nil
        patch.string = ""
        selected = nil
        side = nil
        versions.selectedSegment = -1
        versions.setEnabled(false, forSegment: 0)
        versions.setEnabled(false, forSegment: 1)
        path.stringValue = ""
        path.toolTip = nil
        choice.stringValue = ""
    }

    func bind(_ targetPage: Page?, pinned: Location) {
        clearSelection()
        page = targetPage
        if targetPage == nil { preferred = nil }
        targetPath = pinned.path
        target.stringValue = "Work target  ·  " + (targetPage?.location ?? pinned).title
        checkout.stringValue = pinned.path + "     ·     " + (targetPage?.head ?? "No verified HEAD")
        checkout.toolTip = checkout.stringValue
        showActivity("", warning: false)
        if let targetPage {
            if let changes = targetPage.changes {
                report(changes.isEmpty ? "Working tree clean." : "Select a changed file.")
            } else {
                report(targetPage.changesError ?? "Status unavailable. Refresh changes.", warning: true)
            }
        } else {
            report("Work target unavailable. Reconnect it and refresh.", warning: true)
        }
    }

    func inspect(_ file: Change?, requested: String?, draft: Draft?) {
        guard visible, let page, let changes = page.changes else { return }
        var previous = selected?.pathKey == file?.pathKey ? side : nil
        // A refresh can keep the chosen side only for the same checkout,
        // commit and path. Never transfer it to a newly selected target.
        if let preferred, preferred.location.sameWorktree(as: page.location),
           preferred.head == page.head, preferred.file.pathKey == file?.pathKey,
           preferred.file.original.map({ Data($0.utf8) }) == file?.original.map({ Data($0.utf8) }) {
            previous = preferred.side
        }
        preferred = nil
        clearSelection()
        guard let file else {
            report(changes.isEmpty ? "Working tree clean." : "Choose a file in the current list.")
            return
        }
        selected = file
        path.stringValue = file.path
        path.toolTip = file.path
        guard !file.conflict, changes.lazy.filter({ $0.pathKey == file.pathKey }).count == 1,
              changes.contains(file) else {
            report("Conflict or ambiguous file. Review the worktree in Git.", warning: true)
            return
        }
        versions.setEnabled(file.staged, forSegment: 0)
        versions.setEnabled(file.unstaged || file.untracked, forSegment: 1)
        let preferred = requested.flatMap(ChangeInspection.Side.init) ?? previous
        let working = !file.staged || (preferred == .unstaged && file.unstaged)
        versions.selectedSegment = working ? 1 : 0
        showDraft(draft)
        changeSide()
    }

    func showDraft(_ draft: Draft?) {
        guard let file = selected, let draft else { return }
        if let page, draft.needsHeadReview(on: page) {
            choice.stringValue = "Draft needs review at the current HEAD."
        } else if !draft.has(file.path) {
            choice.stringValue = "Outside draft  ·  Check the file on the left to include it."
        } else if !draft.files.contains(file) {
            choice.stringValue = "Saved draft choice changed. Review the file on the left."
        } else {
            choice.stringValue = draft.usesWorking(file)
                ? "Draft uses the entire working version  ·  Review Stage before committing."
                : "Draft uses the staged version  ·  Later edits stay in the working tree."
        }
        choice.toolTip = choice.stringValue
    }

    @objc private func changeSide() {
        let index = versions.selectedSegment
        guard visible, let page, let file = selected, (0...1).contains(index),
              versions.isEnabled(forSegment: index) else { return }
        task?.cancel()
        let control = ScanControl()
        task = control
        let version: ChangeInspection.Side = index == 0 ? .staged : .unstaged
        side = version
        let code = version == .staged ? file.index : file.worktree
        if let original = file.original, code == "R" || code == "C" {
            path.stringValue = original + " → " + file.path
        } else {
            path.stringValue = file.path
        }
        path.toolTip = path.stringValue
        patch.string = ""
        report("Reading " + version.title + "…")
        let request = ChangeInspection(page: page, change: file, side: version)
        let state = catalog()
        // No selection or status from the replaced view may revive its patch.
        queue.async { [weak self] in
            let result = Result { try request.read(at: page.location, catalog: state, control: control) }
            DispatchQueue.main.async { [weak self] in
                guard let self, self.task === control else { return }
                self.task = nil
                switch result {
                case .success(let text):
                    self.render(text)
                    self.report(version.title + (text.isEmpty ? "  ·  No textual difference." : ""))
                case .failure(let error):
                    self.report(error.localizedDescription, warning: true)
                }
                self.settled()
            }
        }
    }

    private func report(_ message: String, warning: Bool = false) {
        status.stringValue = message
        status.toolTip = message
        status.textColor = warning ? .systemOrange : .labelColor
    }

    private func render(_ text: String) {
        let content = NSMutableAttributedString(string: text, attributes: [
            .font: NSFont.monospacedSystemFont(ofSize: 13, weight: .regular),
            .foregroundColor: NSColor.textColor,
        ])
        // A readable large patch must not require styling every line.
        if text.utf8.count <= 192 * 1024 {
            text.enumerateSubstrings(in: text.startIndex..<text.endIndex, options: .byLines) { line, range, _, _ in
                guard let line, let first = line.first else { return }
                let color: NSColor
                switch first {
                case "+": color = .systemGreen
                case "-": color = .systemRed
                case "@": color = .systemBlue
                default: return
                }
                content.addAttribute(.foregroundColor, value: color, range: NSRange(range, in: text))
            }
        }
        patch.textStorage?.setAttributedString(content)
        patch.scrollToBeginningOfDocument(nil)
    }
}
