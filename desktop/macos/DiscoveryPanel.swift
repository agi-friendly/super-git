import AppKit

private final class CandidateTable: NSTableView {
    override func keyDown(with event: NSEvent) {
        guard isEnabled, event.charactersIgnoringModifiers == " ", selectedRow >= 0,
              let box = view(atColumn: 0, row: selectedRow, makeIfNecessary: true) as? NSButton else {
            super.keyDown(with: event)
            return
        }
        if box.isEnabled { box.performClick(nil) }
    }
}

@MainActor
final class DiscoveryPanel: NSObject, NSTableViewDataSource, NSTableViewDelegate {
    let table: NSTableView = CandidateTable()
    let summary = label("Checking the selected folders…", size: 15, weight: .semibold)
    let note = label("", size: 12, weight: .medium, color: .secondaryLabelColor)
    let roots: [ScanRoot]
    let review = NSButton(title: "Review This Checkout…", target: nil, action: nil)
    private(set) var confirmation: CatalogReview?
    let continueScan = NSButton(title: "Continue", target: nil, action: nil)
    let restart = NSButton(title: "Restart Search", target: nil, action: nil)
    let stop = NSButton(title: "Stop", target: nil, action: nil)
    let back = NSButton(title: "Back", target: nil, action: nil)
    let remember = NSButton(title: "Remember Roots", target: nil, action: nil)
    let register = NSButton(title: "Register Selected", target: nil, action: nil)
    let selectAll = NSButton(checkboxWithTitle: "Select verified worktrees", target: nil, action: nil)
    let selectEvery = NSButton(title: "Select All", target: nil, action: nil)
    let selectFamily = NSButton(title: "Select Family", target: nil, action: nil)
    let trackFamily = NSButton(title: "Track Family…", target: nil, action: nil)
    private let window: NSWindow
    private let manager: NSView
    private var catalog: RepoManagerState
    private let known: [Location]
    private let progress = NSProgressIndicator()
    private let detail = label("", size: 13, weight: .medium)
    private let fullPath = label("", size: 12, color: .secondaryLabelColor)
    private var job: ScanControl?
    private(set) var result: DiscoveryScan?
    private(set) var selected = IndexSet()
    private(set) var nextBatch = IndexSet()
    private(set) var completed = 0
    private var bulk = IndexSet()
    private var singleBatch = false
    var onBatch: ((RepoManagerState) throws -> Void)?
    var onFamily: ((RepoEntry) -> Void)?
    var onFinish: (RepoManagerState?, String?) throws -> Void = { _, _ in }
    var settled: () -> Void = {}

    init(window: NSWindow, roots: [ScanRoot], state: RepoManagerState, known: [Location]) {
        self.window = window
        self.manager = window.contentView!
        self.roots = roots
        self.catalog = state
        self.known = known
        super.init()
        configure()
    }

    private func row(_ views: [NSView]) -> NSStackView {
        let stack = NSStackView(views: views)
        stack.distribution = .fill
        stack.spacing = 12
        stack.detachesHiddenViews = true
        return stack
    }

    private func configure() {
        window.makeFirstResponder(nil)
        window.title = "Find Repositories"
        for (button, action) in [(back, #selector(closePanel)), (stop, #selector(cancel)),
                                 (remember, #selector(save)), (register, #selector(save)),
                                 (continueScan, #selector(more)), (restart, #selector(startOver)),
                                 (review, #selector(reviewSelected)),
                                 (selectEvery, #selector(toggleEvery)), (selectFamily, #selector(toggleFamily)),
                                 (trackFamily, #selector(track)), (selectAll, #selector(toggleAll))] {
            button.target = self
            button.action = action
        }
        selectFamily.toolTip = "Check or clear verified worktrees in this result that share the selected local Git family."
        selectEvery.toolTip = "Queue all verified results. Each batch requires a separate check and approval."
        review.bezelColor = .controlAccentColor
        review.toolTip = "Inspect only the highlighted checkout. Verification does not register or open it."
        review.isHidden = true
        register.bezelColor = .controlAccentColor
        continueScan.toolTip = "Check up to 100 more Git markers. Existing checks and choices stay visible."
        restart.toolTip = "Discard pending choices and search the same roots again."
        register.toolTip = "Recheck the selected worktrees, register only those folders and remember these roots."
        remember.toolTip = "Keep these locations for manual rescans without adding any worktrees."
        progress.style = .spinning
        progress.controlSize = .small
        progress.isDisplayedWhenStopped = false
        let title = row([label("Find Repositories", size: 22, weight: .bold), NSView(), back])
        // The search covers every chosen root. A pop-up here would imply
        // that changing its selection also changes the scope of registration.
        let locations = NSTextView()
        locations.isEditable = false
        locations.isRichText = false
        locations.drawsBackground = false
        locations.autoresizingMask = [.width]
        locations.textContainer?.widthTracksTextView = true
        locations.font = .systemFont(ofSize: 13)
        locations.string = roots.map(\.path).joined(separator: "\n")
        locations.setAccessibilityLabel("Selected search roots")
        let paths = NSScrollView()
        paths.drawsBackground = false
        paths.documentView = locations
        paths.hasVerticalScroller = true
        paths.autohidesScrollers = true
        paths.heightAnchor.constraint(equalToConstant: CGFloat(min(roots.count, 3) * 18 + 4)).isActive = true
        let rootCount = label("Search roots  ·  \(roots.count)", weight: .semibold)
        rootCount.setContentCompressionResistancePriority(.required, for: .horizontal)
        let scope = row([rootCount, paths])
        scope.alignment = .top
        let limits = label("Local only   ·   5 levels   ·   2,000 folders and 20,000 entries per root   ·   100 Git checks and 15 seconds per step",
                           size: 12, color: .secondaryLabelColor)
        let indicators = row([progress, summary, NSView(), restart, continueScan, stop])
        table.headerView = nil
        table.style = .plain
        table.rowHeight = 49
        table.usesAlternatingRowBackgroundColors = true
        table.setAccessibilityLabel("Discovered worktrees and skipped folders")
        let columns: [(String, CGFloat)] = [("State", 158), ("Folder", 510), ("Details", 350)]
        for (id, width) in columns {
            let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(id))
            column.resizingMask = id == "State" ? [] : .autoresizingMask
            column.minWidth = id == "State" ? width : 280
            column.width = width
            table.addTableColumn(column)
        }
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.delegate = self
        table.dataSource = self
        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.borderType = .bezelBorder
        scroll.setContentHuggingPriority(.defaultLow, for: .vertical)
        for field in [detail, fullPath, note, summary] { field.isSelectable = true }
        fullPath.lineBreakMode = .byTruncatingHead
        selectAll.allowsMixedState = true
        let footer = row([selectAll, selectEvery, NSView(), remember, register])
        detail.lineBreakMode = .byTruncatingTail
        detail.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        review.setContentCompressionResistancePriority(.required, for: .horizontal)
        let decision = row([detail, NSView(), review, selectFamily, trackFamily])
        let body = Surface(views: [title, scope, limits, indicators, scroll, decision, fullPath, note, footer])
        body.orientation = .vertical
        body.alignment = .leading
        body.distribution = .fill
        body.spacing = 12
        body.edgeInsets = NSEdgeInsets(top: 18, left: 20, bottom: 18, right: 20)
        for item in body.arrangedSubviews {
            item.widthAnchor.constraint(equalTo: body.widthAnchor, constant: -40).isActive = true
        }
        window.contentView = body
        window.makeFirstResponder(table)
    }

    private func message(_ text: String, warning: Bool = false) {
        note.stringValue = text
        note.toolTip = text
        note.textColor = warning ? .systemOrange : .secondaryLabelColor
    }

    private func busy(_ job: ScanControl?) {
        self.job = job
        let running = job != nil
        if running { progress.startAnimation(nil) } else { progress.stopAnimation(nil) }
        back.isEnabled = !running
        stop.isHidden = !running
        stop.isEnabled = running
        table.isEnabled = !running
        back.keyEquivalent = running ? "" : "\u{1b}"
        stop.keyEquivalent = running ? "\u{1b}" : ""
        controls()
        table.reloadData()
    }

    private func controls() {
        let ready = job == nil && result?.cancelled == false && result?.stale == false
        let limit = DiscoveryScan.markerLimit
        let first = result?.firstBatch(in: bulk) ?? []
        nextBatch = result?.firstBatch(in: selected) ?? []
        let full = includesBatch(first)
        selectAll.isEnabled = ready && (!bulk.isEmpty || !selected.isEmpty)
        if full {
            selectAll.title = "Clear \(selected.count) choices"
        } else if bulk.count > limit {
            selectAll.title = "Select First Batch (\(first.count))"
        } else {
            selectAll.title = "Select Verified (\(bulk.count))"
        }
        selectAll.state = selected.isEmpty ? .off : full ? .on : .mixed
        selectEvery.isHidden = bulk.count <= limit
        selectEvery.isEnabled = ready && !bulk.isSubset(of: selected)
        selectEvery.title = "Select All (\(bulk.count))"
        register.title = selected.isEmpty ? "Register Selected" :
            nextBatch == selected ? "Register Selected (\(selected.count))" :
            "Register Next (\(nextBatch.count) of \(selected.count))"
        register.isEnabled = ready && !selected.isEmpty && (nextBatch == selected || onBatch != nil)
        let previous = catalog.scanRoots ?? []
        remember.isEnabled = ready && selected.isEmpty && result?.roots.contains(where: { !previous.contains($0) }) == true
        continueScan.isEnabled = ready && result?.canContinue == true
        continueScan.isHidden = !continueScan.isEnabled
        continueScan.title = "Continue (\(min(limit, result?.remaining ?? 0)))"
        restart.isEnabled = job == nil && result != nil
        restart.isHidden = !restart.isEnabled
        updateReview()
    }

    func start() { run(nil) }

    @objc private func startOver() {
        guard job == nil else { return }
        selected.removeAll()
        bulk.removeAll()
        completed = 0
        singleBatch = false
        result = nil
        run(nil)
    }

    @objc private func more() {
        guard job == nil, let result, result.canContinue else { return }
        run(result)
    }

    private func run(_ prior: DiscoveryScan?) {
        let control = ScanControl()
        let choices = Set(selected.compactMap { prior?.rows[$0].path }.map { Data($0.utf8) })
        busy(control)
        summary.stringValue = prior == nil ? "Checking the selected folders…" : "Rechecking the previous search…"
        summary.textColor = .labelColor
        detail.stringValue = ""
        fullPath.stringValue = ""
        message("Each step checks up to 100 Git markers. Registered worktrees and rejected markers also count.")
        let roots = self.roots
        let initial = catalog
        let known = self.known
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            func update(_ status: String, _ path: String) {
                DispatchQueue.main.async {
                    guard let self, self.job === control, !control.stopped else { return }
                    self.summary.stringValue = status
                    self.fullPath.stringValue = path
                }
            }
            let review: DiscoveryScan
            if var scan = prior {
                scan.resume(state: initial, known: known, control: control, progress: update)
                review = scan
            } else {
                review = DiscoveryScan(requested: roots, state: initial, known: known, control: control, progress: update)
            }
            DispatchQueue.main.async {
                guard let self, self.job === control else { return }
                var scan = review
                scan.recordStop(control)
                self.present(scan, choices: choices, prior: prior)
                self.settled()
            }
        }
    }

    private func present(_ scan: DiscoveryScan, choices: Set<Data>, prior: DiscoveryScan?) {
        result = scan
        // A group shortcut must never undo an explicit Forget. The user
        // can still check such a row individually to register it again.
        let forgotten = Set((catalog.forgotten ?? []).map { Data($0.path.utf8) })
        bulk = IndexSet(scan.rows.indices.filter { index in
            let row = scan.rows[index]
            return row.selectable && !forgotten.contains(Data(row.path.utf8))
        })
        // New rows can sort above old ones. A checked index would approve a
        // different checkout after continuing, so restore exact paths only.
        selected = IndexSet(scan.rows.indices.filter { i in
            scan.rows[i].selectable && choices.contains(Data(scan.rows[i].path.utf8))
        })
        busy(nil)
        let added = scan.rows.filter { $0.status == "New" }.count
        let renewing = scan.rows.filter { $0.status == "Reconfirm" }.count
        let existing = scan.rows.filter { $0.status == "Registered" }.count
        let partial = scan.partial == nil ? "" : "Partial  ·  "
        let pending = scan.remaining == 0 ? "" : "  ·  \(scan.remaining) pending"
        let extra = scan.rows.filter(\.needsReview).count
        let families = Set(scan.rows.compactMap { row -> [String]? in
            guard let place = row.entry?.location, let instance = place.instance else { return nil }
            return [place.family, instance]
        })
        let grouped = families.count == 1 ? "1 family" : "\(families.count) families"
        var counts = ["\(added) new", "\(existing) registered", grouped]
        if extra > 0 { counts.append(extra == 1 ? "1 needs review" : "\(extra) need review") }
        if renewing > 0 { counts.append("\(renewing) to reconfirm") }
        counts.append("\(scan.issues) skipped")
        counts.append("\(scan.markers) checked")
        summary.stringValue = partial + counts.joined(separator: "  ·  ") + pending
        summary.toolTip = "\(scan.directories) folders searched. \(scan.lastBatch) Git checks this step. " + summary.stringValue
        summary.textColor = scan.partial == nil ? .labelColor : .systemOrange
        fullPath.stringValue = ""
        let saved = completed > 0 ? "Earlier batches remain saved." : "Nothing was saved."
        if scan.cancelled {
            message("Search stopped. " + saved + " Restart to search again.", warning: true)
        } else if scan.stale {
            message("Search folders or Git markers changed. " + saved + " Restart Search to review them again.", warning: true)
        } else if scan.canContinue {
            message("Continue to check the next Git markers. Registered and rejected markers count toward 100. Your choices stay checked.")
        } else if let partial = scan.partial {
            message(partial + ". Registration is limited to verified matches. Try a narrower folder.", warning: true)
        } else if extra > 0 {
            message("Choose a Needs Review row to inspect it. Select All includes only verified checkouts.")
        } else if added + renewing > DiscoveryScan.markerLimit {
            message("Select All to queue verified worktrees. Review each batch of up to 100 without searching again.")
        } else {
            message("Only checked worktrees will be registered. Roots are kept for manual rescans. Open Tabs and Work Target stay unchanged.")
        }
        if !scan.cancelled && !scan.stale && scan.rows.filter(\.selectable).count > bulk.count {
            message("Previously forgotten worktrees require individual selection. " + note.stringValue)
        }
        if scan.issues > 100 && !scan.cancelled && !scan.stale {
            message(note.stringValue + " Showing the first 100 issues.", warning: true)
        }
        if !scan.rows.isEmpty {
            let previous = Set((prior?.rows ?? []).filter(\.selectable).map { Data($0.path.utf8) })
            let row = scan.rows.firstIndex { $0.selectable && !previous.contains(Data($0.path.utf8)) }
                ?? nextBatch.first ?? 0
            table.selectRowIndexes([row], byExtendingSelection: false)
            table.scrollRowToVisible(row)
            tableViewSelectionDidChange(Notification(name: NSTableView.selectionDidChangeNotification))
        } else {
            updateReview()
            detail.stringValue = "No worktrees found within this search."
        }
    }

    private func updateReview() {
        let i = table.selectedRow
        let show = job == nil && result?.cancelled == false && result?.stale == false &&
            result?.rows.indices.contains(i) == true && result?.rows[i].needsReview == true
        review.isHidden = !show
        review.isEnabled = show
        let ready = job == nil && result?.cancelled == false && result?.stale == false
        let entry = highlighted
        let group = highlightedFamily
        selectFamily.isHidden = entry == nil || group.isEmpty
        selectFamily.isEnabled = ready && !selectFamily.isHidden
        let verb = group.isSubset(of: selected) ? "Clear" : "Select"
        selectFamily.title = "\(verb) Family (\(group.count))"
        let forgotten = entry.map { catalog.isForgotten($0.location.path) } ?? false
        trackFamily.isHidden = entry == nil || onFamily == nil
        trackFamily.isEnabled = ready && !trackFamily.isHidden && selected.isEmpty && !forgotten
        trackFamily.toolTip = forgotten ? "Register this forgotten checkout again before tracking its family." :
            "Review this family's scope separately. Clear any pending choices first."
    }

    private var highlighted: RepoEntry? {
        guard let result, result.rows.indices.contains(table.selectedRow),
              let entry = result.rows[table.selectedRow].entry, entry.available,
              !entry.location.family.isEmpty, entry.location.instance?.isEmpty == false else { return nil }
        return entry
    }

    private var highlightedFamily: IndexSet {
        guard let entry = highlighted, let result else { return [] }
        return result.members(of: entry, in: bulk)
    }

    @objc private func track() {
        guard trackFamily.isEnabled, job == nil, selected.isEmpty, let entry = highlighted else { return }
        onFamily?(entry)
    }

    // Capture the reviewed row before leaving this screen. Only the exact
    // anchor is covered here. Sibling trust is decided by family review.
    func preparingFamily(_ entry: RepoEntry) -> ((ScanControl) throws -> RepoManagerState)? {
        let index = table.selectedRow
        guard trackFamily.isEnabled, selected.isEmpty, job == nil, let result,
              let current = highlighted, current.location.sameWorktree(as: entry.location),
              current == entry else { return nil }
        let state = catalog
        if result.rows[index].selectable {
            return { try result.applying([index], to: state, control: $0) }
        }
        guard let saved = state.entry(entry.location.path), saved.location.sameWorktree(as: entry.location) else {
            return nil
        }
        return { _ in state }
    }

    @objc private func reviewRow(_ sender: NSButton) {
        guard job == nil, let result, result.rows.indices.contains(sender.tag),
              result.rows[sender.tag].needsReview else { return }
        table.selectRowIndexes([sender.tag], byExtendingSelection: false)
        reviewSelected()
    }

    @objc private func reviewSelected() {
        let index = table.selectedRow
        guard job == nil, confirmation == nil, let result, result.rows.indices.contains(index),
              result.rows[index].needsReview, review.isEnabled else { return }
        let path = result.rows[index].path
        confirmation = CatalogReview(
            window: window, title: "Verify this checkout only?",
            action: "Verify This Checkout",
            description: "Unknown local metadata was found. Only continue if you trust this folder and its source.",
            lines: [path,
                    "Git reads local settings during verification. A repository from an untrusted source can contain unsafe instructions.",
                    "Only the selected checkout will be checked. Settings that can run commands or redirect Git remain blocked.",
                    "This check does not open or register any folder. To register it, check the verified row and choose Register Selected."],
            destructive: false
        ) { [weak self] accepted in
            guard let self else { return }
            self.confirmation = nil
            self.window.makeFirstResponder(self.table)
            if accepted { self.verify(index, in: result) }
        }
    }

    private func verify(_ index: Int, in prior: DiscoveryScan) {
        let control = ScanControl()
        let path = prior.rows[index].path
        let choices = Set(selected.map { Data(prior.rows[$0].path.utf8) })
        let initial = catalog
        let known = self.known
        busy(control)
        summary.stringValue = "Verifying one checkout…"
        message("No siblings will be added. Nothing is registered until you confirm your selection.")
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let outcome = Result { () -> DiscoveryScan in
                var copy = prior
                try copy.review(index, state: initial, known: known, control: control)
                return copy
            }
            DispatchQueue.main.async {
                guard let self, self.job === control else { return }
                defer { self.settled() }
                if control.stopped {
                    var stopped = prior
                    stopped.recordStop(control)
                    self.present(stopped, choices: choices, prior: prior)
                    return
                }
                do {
                    let scan = try outcome.get()
                    self.present(scan, choices: choices, prior: prior)
                    if let i = scan.rows.firstIndex(where: { $0.path.utf8.elementsEqual(path.utf8) }) {
                        self.table.selectRowIndexes([i], byExtendingSelection: false)
                        self.table.scrollRowToVisible(i)
                        self.message(scan.rows[i].selectable ?
                            "Verified this checkout only. Check its row to include it in Register Selected." :
                            "This verified checkout is already registered.")
                    }
                } catch {
                    self.busy(nil)
                    self.summary.stringValue = "Checkout not verified"
                    self.message(error.localizedDescription, warning: true)
                }
            }
        }
    }

    @objc private func cancel() {
        job?.cancel()
        stop.isEnabled = false
        summary.stringValue = "Stopping…"
    }

    private func includesBatch(_ first: IndexSet) -> Bool {
        !selected.isEmpty && (first.isSubset(of: selected) || selected.count >= DiscoveryScan.markerLimit)
    }

    @objc private func toggleAll() {
        guard let result, selectAll.isEnabled else { return }
        let first = result.firstBatch(in: bulk)
        if includesBatch(first) {
            selected.removeAll()
            singleBatch = false
        } else {
            selected.formUnion(first)
            singleBatch = selected.count <= DiscoveryScan.markerLimit
        }
        selectionChanged()
    }

    @objc private func toggleEvery() {
        guard selectEvery.isEnabled else { return }
        singleBatch = false
        selected.formUnion(bulk)
        selectionChanged()
        // Continue focuses newly checked markers, often in a later batch.
        // Show exactly where the next approval starts instead.
        if let row = nextBatch.first {
            table.selectRowIndexes([row], byExtendingSelection: false)
            table.scrollRowToVisible(row)
        }
    }

    @objc private func toggleFamily() {
        guard selectFamily.isEnabled else { return }
        let group = highlightedFamily
        singleBatch = false
        if group.isSubset(of: selected) { selected.subtract(group) }
        else { selected.formUnion(group) }
        selectionChanged()
    }

    @objc private func toggle(_ sender: NSButton) {
        guard let result, job == nil, result.rows.indices.contains(sender.tag),
              result.rows[sender.tag].selectable, !result.cancelled, !result.stale else { return }
        if sender.state == .on && singleBatch && selected.count >= DiscoveryScan.markerLimit {
            sender.state = .off
            message("First batch full. Use Select All or Select Family to queue more worktrees.", warning: true)
            return
        }
        if sender.state == .on { selected.insert(sender.tag) } else { selected.remove(sender.tag) }
        if selected.isEmpty { singleBatch = false }
        table.selectRowIndexes([sender.tag], byExtendingSelection: false)
        selectionChanged()
    }

    private func selectionChanged() {
        controls()
        table.reloadData()
        if selected.count > nextBatch.count {
            message("Rows marked Next will be rechecked and saved together. Later rows need a separate approval.")
        } else if singleBatch && bulk.count > DiscoveryScan.markerLimit {
            message("Register only these choices or use Select All to continue here with the remaining batches.")
        } else if !selected.isEmpty {
            message("Registration covers only checked worktrees. Tracking new siblings requires a separate family review.")
        } else {
            message("Select verified worktrees to register or highlight one checkout to review family tracking.")
        }
    }

    @objc private func closePanel() {
        guard job == nil else { return }
        try? onFinish(nil, nil)
    }

    func restoreManager() {
        window.contentView = manager
        window.title = "Repo Manager"
    }

    @objc private func save(_ sender: NSButton) {
        guard job == nil, sender.isEnabled, let result else { return }
        let picks = nextBatch
        let remaining = selected.subtracting(picks)
        let control = ScanControl()
        let state = catalog
        busy(control)
        summary.stringValue = "Rechecking folders before saving…"
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let outcome = Result { try result.applying(picks, to: state, control: control) }
            DispatchQueue.main.async {
                guard let self, self.job === control else { return }
                self.busy(nil)
                do {
                    let next = try outcome.get()
                    guard !control.stopped else { throw ReaderError(message: "Verification stopped.") }
                    if remaining.isEmpty {
                        try self.onFinish(next, picks.first.map { result.rows[$0].path })
                    } else if let save = self.onBatch {
                        // Advance the review only after the profile write.
                        // Already published choices must never be retried.
                        try save(next)
                        self.catalog = next
                        self.completed += picks.count
                        let paths = Set(remaining.map { Data(result.rows[$0].path.utf8) })
                        var updated = result
                        updated.registered(picks)
                        self.present(updated, choices: paths, prior: result)
                        self.message("Saved \(self.completed) so far. \(remaining.count) still selected. Review the next batch or go back to keep only the saved worktrees.")
                        self.settled()
                    }
                } catch {
                    self.summary.stringValue = self.completed == 0 ? "Nothing saved" :
                        "\(self.completed) saved earlier  ·  Current batch not saved"
                    let retry = picks.isEmpty ? "" : " Uncheck changed rows to retry the rest."
                    self.message(error.localizedDescription + retry, warning: true)
                    self.settled()
                }
            }
        }
    }

    func numberOfRows(in tableView: NSTableView) -> Int { result?.rows.count ?? 0 }

    func tableViewSelectionDidChange(_ notification: Notification) {
        updateReview()
        let i = table.selectedRow
        guard let rows = result?.rows, rows.indices.contains(i) else { return }
        let row = rows[i]
        fullPath.stringValue = row.path
        fullPath.toolTip = row.path
        detail.stringValue = row.status + "  ·  " + row.detail
        detail.toolTip = detail.stringValue
    }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        guard let item = result?.rows[row] else { return nil }
        switch column?.identifier.rawValue {
        case "State":
            if item.selectable {
                var title = item.status == "Reconfirm" ? "Reconfirm" : "Register"
                if !bulk.contains(row) { title = "Restore" }
                if selected.count > nextBatch.count && selected.contains(row) {
                    title += nextBatch.contains(row) ? " · Next" : " · Later"
                }
                let box = NSButton(checkboxWithTitle: title, target: self, action: #selector(toggle(_:)))
                box.tag = row
                box.state = selected.contains(row) ? .on : .off
                box.isEnabled = job == nil && result?.cancelled == false && result?.stale == false
                box.setAccessibilityLabel(title + " " + item.path)
                if !bulk.contains(row) {
                    box.toolTip = "Previously forgotten. Check this row to register it again."
                }
                return box
            }
            if item.needsReview {
                let button = NSButton(title: "Needs Review…", target: self, action: #selector(reviewRow(_:)))
                button.tag = row
                button.isEnabled = job == nil && result?.cancelled == false && result?.stale == false
                button.setAccessibilityLabel("Review " + item.path)
                return button
            }
            let badge = label(item.status, weight: .medium,
                              color: item.status == "Registered" ? .secondaryLabelColor : .systemOrange)
            return badge
        case "Folder":
            var caption = (item.path as NSString).lastPathComponent
            if let entry = item.entry, !entry.main {
                caption = "↳ " + entry.location.name + " / " + caption
            }
            let title = label(caption, size: 14, weight: .semibold)
            let path = label(item.path, size: 11, color: .secondaryLabelColor)
            path.lineBreakMode = .byTruncatingHead
            let cell = NSStackView(views: [title, path])
            cell.alignment = .leading
            cell.orientation = .vertical
            cell.spacing = 2
            for field in [title, path] { field.widthAnchor.constraint(equalTo: cell.widthAnchor).isActive = true }
            cell.toolTip = item.path
            return cell
        default:
            let text = label(item.detail, color: item.entry == nil ? .secondaryLabelColor : .systemBlue)
            text.toolTip = item.detail
            text.lineBreakMode = .byTruncatingTail
            return text
        }
    }
}

private extension DiscoveryScan {
    // A display name, parent folder or matching SHA cannot establish a
    // family. Include only exact members of this verified local instance.
    func members(of entry: RepoEntry, in candidates: IndexSet) -> IndexSet {
        let family = entry.location.family
        guard !family.isEmpty, let instance = entry.location.instance, !instance.isEmpty else { return [] }
        return IndexSet(candidates.filter { i in
            guard let other = rows[i].entry?.location else { return false }
            return other.family == family && other.instance == instance
        })
    }

    func firstBatch(in choices: IndexSet) -> IndexSet {
        guard choices.count > Self.markerLimit else { return choices }
        // Discovery orders a family's eligible rows together. Move a family
        // crossing the cutoff into the next approval unless it exceeds the
        // limit on its own, when a split is the only way to make progress.
        let first = IndexSet(choices.prefix(Self.markerLimit))
        guard let last = first.last, let boundary = rows[last].entry else { return first }
        let group = members(of: boundary, in: choices)
        if group.isSubset(of: first) || first.isSubset(of: group) { return first }
        return first.subtracting(group)
    }
}
