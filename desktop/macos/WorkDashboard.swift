import AppKit

@MainActor
final class WorkDashboard: NSObject, NSTableViewDataSource, NSTableViewDelegate, NSTextFieldDelegate {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 890, height: 600),
                          styleMask: [.titled, .resizable], backing: .buffered, defer: false)
    let name = NSTextField()
    let shared = NSTextField()
    let table = NSTableView()
    let start = NSButton(title: "Prepare Reviews", target: nil, action: nil)
    let review = NSButton(title: "Review Selected…", target: nil, action: nil)
    let openTab = NSButton(title: "Open Original Tab", target: nil, action: nil)
    let execute = NSButton(title: "Commit Locally", target: nil, action: nil)
    let verify = NSButton(title: "Check Receipt", target: nil, action: nil)
    let openLinks = NSButton(title: "Open Linked Work", target: nil, action: nil)
    var onOpenLinks: (() -> Void)?
    let link = NSButton(title: "Retry Link Save", target: nil, action: nil)
    let newWork = NSButton(title: "New Work", target: nil, action: nil)
    let confirmEnd = NSButton(title: "End Work", target: nil, action: nil)
    let keep = NSButton(title: "Keep Working", target: nil, action: nil)
    let close = NSButton(title: "Close", target: nil, action: nil)
    let status = label("", weight: .medium)
    let sessionWarning = label("", weight: .medium, color: .systemOrange)
    let parent = label("")
    let commit = label("")
    let detail = NSTextField(wrappingLabelWithString: "")
    private let fields = NSStackView()
    private let confirmation = NSStackView()
    private let warning = label("", weight: .medium, color: .systemOrange)
    private var ending = false
    private let title = label("", size: 20, weight: .semibold)
    private let progress = label("", weight: .medium, color: .secondaryLabelColor)
    private let location = label("", size: 14, weight: .semibold)
    private var drafts = [Draft]()
    private var picks = IndexSet()
    private var run: WorkRun?
    private var states = [WorkDraftState]()
    private var sessionFailed = false
    private var busy = false
    private var linkStatus = ""
    private let onClose: () -> Void
    private let onStart: (String, [Int], String) -> Void
    private let onReview: (Int) -> Void
    private let onOpenTab: (Int) -> Void
    private let onExecute: () -> Void
    private let onVerify: (Int) -> Void
    private let onLink: () -> Void
    private let onNew: () -> Void

    var selected: Int? {
        let index = table.selectedRow
        return (0..<(run?.targets.count ?? drafts.count)).contains(index) ? index : nil
    }

    init(onClose: @escaping () -> Void, onStart: @escaping (String, [Int], String) -> Void,
         onReview: @escaping (Int) -> Void, onOpenTab: @escaping (Int) -> Void, onExecute: @escaping () -> Void,
         onVerify: @escaping (Int) -> Void, onLink: @escaping () -> Void, onNew: @escaping () -> Void) {
        self.onClose = onClose
        self.onStart = onStart
        self.onReview = onReview
        self.onOpenTab = onOpenTab
        self.onExecute = onExecute
        self.onVerify = onVerify
        self.onLink = onLink
        self.onNew = onNew
        super.init()
        window.title = "Work Commit"
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        window.contentMinSize = NSSize(width: 830, height: 560)
        name.placeholderString = "Work name"
        shared.placeholderString = "Optional shared message. Leave blank to use each draft’s message."
        fields.orientation = .vertical
        fields.distribution = .fill
        for (caption, field) in [("Work name", name), ("Shared message", shared)] {
            field.delegate = self
            field.setAccessibilityLabel(caption)
            field.setContentHuggingPriority(.defaultLow, for: .horizontal)
            let heading = label(caption, weight: .medium)
            heading.widthAnchor.constraint(equalToConstant: 120).isActive = true
            let line = NSStackView(views: [heading, field])
            line.distribution = .fill
            fields.addArrangedSubview(line)
            line.widthAnchor.constraint(equalTo: fields.widthAnchor).isActive = true
        }
        for button in [start, review, openTab, execute, verify, link, openLinks, newWork, close, confirmEnd, keep] {
            button.target = self
            button.action = #selector(performAction(_:))
        }
        close.keyEquivalent = "\u{1b}"
        start.bezelColor = .systemBlue
        execute.bezelColor = .systemBlue
        verify.toolTip = "Compare the existing receipt and repository state without attempting another commit."
        link.toolTip = "Save local links between successful commits without running Git again."
        let list = NSScrollView()
        list.borderType = .bezelBorder
        list.hasVerticalScroller = true
        list.autohidesScrollers = true
        list.setContentHuggingPriority(.defaultLow, for: .vertical)
        table.headerView = nil
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("Repository"))
        column.resizingMask = .autoresizingMask
        table.addTableColumn(column)
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.rowHeight = 53
        table.usesAlternatingRowBackgroundColors = true
        table.setAccessibilityLabel("Repositories for this work")
        table.dataSource = self
        table.delegate = self
        list.documentView = table
        for field in [parent, commit] { field.font = .monospacedSystemFont(ofSize: 12, weight: .regular) }
        for field in [location, parent, commit, detail, status] { field.isSelectable = true }
        detail.maximumNumberOfLines = 2
        detail.lineBreakMode = .byTruncatingTail
        detail.heightAnchor.constraint(equalToConstant: 36).isActive = true
        title.setContentHuggingPriority(.defaultLow, for: .horizontal)
        progress.setContentCompressionResistancePriority(.required, for: .horizontal)
        let header = NSStackView(views: [title, progress])
        let actions = NSStackView(views: [close, NSView(), openLinks, link, verify, openTab, review, execute, start, newWork])
        header.distribution = .fill
        actions.distribution = .fill
        let hint = label("Each repository commits separately. The first failure stops the run. No automatic rollback, retry or push.",
                         color: .secondaryLabelColor)
        link.bezelColor = .systemBlue
        warning.setContentHuggingPriority(.defaultLow, for: .horizontal)
        confirmation.distribution = .fill
        for item in [warning, keep, confirmEnd] { confirmation.addArrangedSubview(item) }
        let content = Surface()
        content.orientation = .vertical
        content.alignment = .leading
        content.distribution = .fill
        content.spacing = 10
        content.edgeInsets = NSEdgeInsets(top: 18, left: 20, bottom: 16, right: 20)
        for item in [header, hint, sessionWarning, fields, list, location, parent, commit, detail, status, confirmation, actions] {
            content.addArrangedSubview(item)
            item.widthAnchor.constraint(equalTo: content.widthAnchor, constant: -40).isActive = true
        }
        window.contentView = content
        window.setContentSize(NSSize(width: 890, height: 600))
    }

    func configure(drafts: [Draft], run: WorkRun?, states: [WorkDraftState], linkStatus: String,
                   busy: Bool, sessionFailed: Bool) {
        let previous = selected
        let changed = self.run?.id != run?.id
        // Indices refer only to the exact list shown when the boxes were checked.
        if changed || self.drafts.map(\.location) != drafts.map(\.location) { picks.removeAll() }
        if changed {
            name.stringValue = ""
            shared.stringValue = ""
        }
        self.drafts = drafts
        self.run = run
        self.states = states
        self.sessionFailed = sessionFailed
        // A failure on an earlier row must stay visible when focus moves
        // to the next repository, even if the sheet is later reopened.
        sessionWarning.isHidden = !sessionFailed && run?.events?.contains { $0.kind == .sessionError } != true
        sessionWarning.stringValue = sessionFailed
            ? "Commit verified. Could not save the session. Close and retry saving the session. Do not retry the commit."
            : "A session save failed after a verified commit. Check saved drafts. Do not retry that commit."
        sessionWarning.toolTip = sessionWarning.stringValue
        self.linkStatus = linkStatus
        self.busy = busy
        ending = false
        picks = IndexSet(picks.filter { eligible(drafts[$0]) })
        fields.isHidden = run != nil
        name.isEnabled = !busy
        shared.isEnabled = !busy
        close.isEnabled = !busy
        table.reloadData()
        var row = changed ? nil : previous
        if let targets = run?.targets {
            let focused = row.flatMap { targets.indices.contains($0) ? targets[$0].status : nil }
            if let uncertain = targets.firstIndex(where: { $0.status == .uncertain }) {
                row = uncertain
            } else if let failed = targets.firstIndex(where: { $0.status == .failed }) {
                row = failed
            } else if focused == nil || focused == .approved || focused == .succeeded {
                row = targets.firstIndex { $0.status == .pending } ?? row
            }
        }
        if table.numberOfRows > 0 {
            let index = min(row ?? 0, table.numberOfRows - 1)
            table.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
            table.scrollRowToVisible(index)
        }
        refresh()
    }

    private func eligible(_ draft: Draft) -> Bool {
        draft.head != nil && draft.location.instance?.isEmpty == false && draft.location.memberId?.isEmpty == false &&
            !draft.files.isEmpty && draft.workingPaths.isEmpty && draft.files.allSatisfy(\.staged)
    }

    private func selectable(_ index: Int) -> Bool {
        if picks.contains(index) { return true }
        let draft = drafts[index]
        return picks.count < 4 && eligible(draft) && !picks.contains {
            let place = drafts[$0].location
            return place.family == draft.location.family || place.instance == draft.location.instance
        }
    }

    private var workName: String { name.stringValue.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var message: String {
        shared.stringValue.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "" : shared.stringValue
    }

    private func refresh() {
        let selectedTarget = selected.flatMap { run?.targets[$0] }
        let selectedDraft = run == nil ? selected.map { drafts[$0] } : nil
        let place = selectedTarget?.location ?? selectedDraft?.location
        location.stringValue = place.map { "\($0.title)    ·    \($0.shortIdentity)" } ?? "No repository selected"
        location.toolTip = place?.path
        parent.stringValue = "Parent    " + (selectedTarget?.parent ?? selectedDraft?.head ?? "—")
        commit.stringValue = "Commit    " + (selectedTarget?.receipt?.commit ?? "—")
        confirmation.isHidden = !ending
        start.isHidden = run != nil
        review.isHidden = run == nil || run?.complete == true
        openTab.isHidden = true
        openTab.isEnabled = false
        execute.isHidden = review.isHidden
        verify.isHidden = selectedTarget?.status != .uncertain
        newWork.isHidden = run == nil
        link.isHidden = true
        openLinks.isHidden = true
        status.textColor = .labelColor
        if let run {
            let done = run.successes.count
            let approved = run.targets.filter { $0.status == .approved }.count
            let remaining = run.targets.count - done
            title.stringValue = run.name
            progress.stringValue = "\(done) committed    ·    \(approved) approved    ·    \(remaining) remaining"
            let interactive = !busy && !ending && !sessionFailed
            openLinks.isHidden = run.linkedCount < 2 || run.needsLink || run.unresolved
            openLinks.isEnabled = interactive && approved == 0
            // A missing receipt blocks the whole queue, even on other rows.
            let resolved = interactive && !run.targets.contains { $0.status == .uncertain || $0.status == .executing }
            let needsReview = selectedTarget?.status == .pending || selectedTarget?.status == .failed
            let state = needsReview ? selected.map { states[$0] } : nil
            review.isEnabled = resolved && state == .open
            if state == .closed {
                review.isHidden = true
                openTab.isHidden = false
                openTab.isEnabled = resolved
            }
            verify.isEnabled = interactive && !verify.isHidden
            link.isHidden = !run.needsLink
            link.isEnabled = resolved && run.needsLink
            if run.unresolved {
                newWork.title = "Archive…"
                warning.stringValue = "Check HEAD and reflog manually first. Archive as unresolved without a retry?"
                confirmEnd.title = "I Checked Git · Archive"
            } else if run.needsLink {
                newWork.title = "Archive…"
                warning.stringValue = "Archive without saving remaining links? Commits and results stay on disk."
                confirmEnd.title = "Archive Anyway"
            } else {
                newWork.title = run.complete ? "New Work" : "End Work…"
                warning.stringValue = "End this run? Previous commits and drafts stay in place."
                confirmEnd.title = "End Work"
            }
            newWork.isEnabled = interactive && run.canEnd
            confirmEnd.isEnabled = !busy && ending && run.canEnd && (run.needsLink || !run.complete)
            keep.isEnabled = !busy && ending
            execute.isEnabled = resolved && run.canExecute && !run.needsLink
            execute.title = done == 0 ? "Commit Locally (\(remaining))" : "Commit Remaining (\(remaining))"
            detail.stringValue = selectedTarget?.detail ?? ""
            if detail.stringValue.isEmpty { detail.stringValue = selectedTarget?.message ?? "" }
            if run.targets.contains(where: { $0.status == .uncertain }) {
                status.stringValue = "Select the uncertain repository and use Check Receipt. Do not retry the commit."
                status.textColor = .systemOrange
            } else if state == .closed {
                status.stringValue = "Tab closed. Opening it clears approvals. Return to Work Commit for a fresh review."
            } else if state == .changed {
                showError("The original draft or checkout changed. End this work and prepare a new review.")
            } else if state == .missing {
                showError("The original draft is missing. End this work and prepare a new review.")
            } else if state == .unverified {
                showError("Cannot verify the original draft identity. End this work and reselect files in the original checkout.")
            } else if !linkStatus.isEmpty {
                status.stringValue = linkStatus
            } else if run.needsLink {
                status.stringValue = "Use Retry Link Save to keep these commits connected, or archive this run without the missing links."
                status.textColor = .systemOrange
            } else if run.complete {
                status.stringValue = "All repositories committed locally."
            } else {
                status.stringValue = run.canExecute ? "Ready to commit approved repositories in order." :
                    "Review each remaining repository before execution."
            }
        } else {
            title.stringValue = "New Work Commit"
            progress.stringValue = "\(picks.count) of 4 repositories selected"
            let missing = message.isEmpty && picks.contains {
                drafts[$0].message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            }
            start.isEnabled = !busy && !workName.isEmpty && picks.count >= 2 && !missing
            detail.stringValue = selectedDraft.map { message.isEmpty ? $0.message : message } ?? ""
            if drafts.isEmpty {
                detail.stringValue = "In each tab, choose Set as Work Target and select staged files. Then return here."
                status.stringValue = "Choose staged files in two or more repositories."
            } else if missing {
                status.stringValue = "Supply a shared message or fill the empty draft."
            } else {
                status.stringValue = "Select 2–4 different repositories. Preparing reviews makes no Git changes."
            }
        }
        if busy {
            status.stringValue = "Working… Please wait."
        } else if run?.linkError != nil {
            status.textColor = .systemOrange
        }
        detail.toolTip = detail.stringValue
        status.toolTip = status.stringValue
    }

    func showError(_ message: String) {
        status.stringValue = message
        status.toolTip = message
        status.textColor = .systemOrange
    }

    @objc private func toggle(_ button: NSButton) {
        let index = button.tag
        guard !busy, run == nil, drafts.indices.contains(index), selectable(index) else { return }
        if picks.contains(index) { picks.remove(index) } else { picks.insert(index) }
        table.reloadData()
        table.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
        refresh()
    }

    @objc private func performAction(_ sender: NSButton) {
        guard !busy, sender.isEnabled, !sender.isHidden else { return }
        switch sender {
        case close: onClose()
        case start: onStart(workName, Array(picks), message)
        case review: if let selected { onReview(selected) }
        case openTab: if let selected { onOpenTab(selected) }
        case verify: if let selected { onVerify(selected) }
        case execute:
            execute.isEnabled = false
            onExecute()
        case link: onLink()
        case openLinks: onOpenLinks?()
        case newWork:
            guard let run, run.canEnd else { return }
            if run.complete && !run.needsLink {
                onNew()
            } else {
                ending = true
                refresh()
            }
        case keep:
            ending = false
            refresh()
        case confirmEnd:
            guard ending, run?.canEnd == true else { return }
            confirmEnd.isEnabled = false
            onNew()
        default: break
        }
    }

    func controlTextDidChange(_ notification: Notification) { refresh() }
    func tableViewSelectionDidChange(_ notification: Notification) { refresh() }
    func numberOfRows(in tableView: NSTableView) -> Int { run?.targets.count ?? drafts.count }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        let target = run?.targets[row]
        let draft = run == nil ? drafts[row] : nil
        let place = target?.location ?? drafts[row].location
        let controls = NSStackView()
        controls.distribution = .fill
        controls.spacing = 12
        controls.edgeInsets = NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 8)
        var state: String
        var tint = NSColor.secondaryLabelColor
        if let target {
            switch target.status {
            case .pending: state = "Needs review"
            case .approved:
                state = "Approved"
                tint = .systemBlue
            case .executing: state = "Committing…"
            case .succeeded:
                state = "Committed  ·  " + (target.receipt?.commit.prefix(10) ?? "")
                tint = .systemGreen
            case .failed:
                state = "Failed  ·  Review again"
                tint = .systemOrange
            case .uncertain:
                state = "Uncertain  ·  Verify"
                tint = .systemOrange
            }
            if target.status == .pending || target.status == .failed {
                switch states[row] {
                case .open: break
                case .closed: state = "Tab closed"
                case .missing: state = "Draft missing"
                case .changed: state = "Draft changed"
                case .unverified: state = "Check identity"
                }
            }
        } else if let draft {
            let box = NSButton(checkboxWithTitle: "", target: self, action: #selector(toggle(_:)))
            box.widthAnchor.constraint(equalToConstant: 18).isActive = true
            box.tag = row
            box.state = picks.contains(row) ? .on : .off
            box.isEnabled = !busy && selectable(row)
            box.setAccessibilityLabel("Include draft for \(place.title)")
            controls.addArrangedSubview(box)
            if !draft.workingPaths.isEmpty { state = "Needs staging  ·  \(draft.workingPaths.count)" }
            else if draft.head == nil || draft.location.instance?.isEmpty != false ||
                draft.location.memberId?.isEmpty != false { state = "Refresh checkout" }
            else if !eligible(draft) { state = "Select staged files" }
            else if !selectable(row) { state = picks.count == 4 ? "Limit reached" : "Same repository" }
            else { state = "Ready to review" }
        } else { return nil }
        let title = label(place.title, size: 14, weight: .semibold)
        title.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let count = target?.paths.count ?? draft?.files.count ?? 0
        let identity = label("\(place.shortIdentity)    ·    \(count) selected", size: 12, color: .secondaryLabelColor)
        let subject = label((target?.message ?? draft?.message ?? "").components(separatedBy: .newlines).first ?? "")
        let badge = label(state, size: 12, weight: .medium, color: tint)
        let checkout = NSStackView(views: [title, identity])
        checkout.orientation = .vertical
        checkout.alignment = .leading
        checkout.spacing = 3
        checkout.widthAnchor.constraint(equalToConstant: 270).isActive = true
        badge.widthAnchor.constraint(equalToConstant: 175).isActive = true
        subject.setContentHuggingPriority(.defaultLow, for: .horizontal)
        for item in [checkout, subject, badge] { controls.addArrangedSubview(item) }
        controls.toolTip = place.path
        return controls
    }
}
