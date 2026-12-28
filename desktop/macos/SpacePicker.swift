import AppKit

@MainActor
final class SpacePicker: NSObject, NSTableViewDataSource, NSTableViewDelegate, NSTextFieldDelegate {
    let window: NSWindow
    private var protection = CatalogProtection(target: nil, drafts: [])
    private(set) var review: CatalogReview?
    private(set) var aliasEditor: RepositoryAliasEditor?
    let alias = NSButton(title: "Set Alias…", target: nil, action: nil)
    let order = NSSegmentedControl(labels: ["Manual", "Path"], trackingMode: .selectOne, target: nil, action: nil)
    private(set) var familyReview: FamilyReview?
    let track = NSButton(title: "Track Family…", target: nil, action: nil)
    let forget = NSButton(title: "Forget…", target: nil, action: nil)
    let deleteSpace = NSButton(title: "Delete Space…", target: nil, action: nil)
    private let catalogUp = NSButton(title: "↑", target: nil, action: nil)
    private let catalogDown = NSButton(title: "↓", target: nil, action: nil)
    private var catalogBar: NSStackView!
    private var panes: NSStackView!
    private var catalog: NSStackView!
    private var editorWidth: NSLayoutConstraint!
    private var catalogWidth: NSLayoutConstraint!
    private var dragSource: (NSTableView, Int)?
    private static let orderType = NSPasteboard.PasteboardType("com.agi-friendly.super-git.ordered-member")
    private let body = Surface()
    private var workView: NSView?
    private var workTitle = ""
    let modes = workModes(selected: 1)
    let feedback = FolderFeedback()
    let roots = NSPopUpButton()
    let rescan = NSButton(title: "Rescan", target: nil, action: nil)
    private(set) var discovery: DiscoveryPanel?
    let all = NSButton(title: "All Repositories", target: nil, action: nil)
    let favorites = NSButton(title: "Favorites", target: nil, action: nil)
    let recent = NSButton(title: "Recent", target: nil, action: nil)
    private let scope = label("All Repositories", size: 18, weight: .semibold)
    private let context = label("", weight: .medium, color: .secondaryLabelColor)
    private var editor: NSStackView!
    var showsEditor: Bool { !editor.isHidden }
    let repositories = RepositoryList()
    let spaces = NSTableView()
    let members = NSTableView()
    let name = NSTextField()
    let tabs = NSButton(title: "Open Tabs", target: nil, action: nil)
    let add = NSButton(title: "Add Folders…", target: nil, action: nil)
    let plus = NSButton(title: "+", target: nil, action: nil)
    let saveAs = NSButton(title: "Save Tabs as Repo Space…", target: nil, action: nil)
    let replace = NSButton(title: "Update Space…", target: nil, action: nil)
    let spaceUp = NSButton(title: "↑", target: nil, action: nil)
    let spaceDown = NSButton(title: "↓", target: nil, action: nil)
    let up = NSButton(title: "↑", target: nil, action: nil)
    let down = NSButton(title: "↓", target: nil, action: nil)
    let remove = NSButton(title: "Close Tab", target: nil, action: nil)
    let apply = NSButton(title: "Apply Tabs", target: nil, action: nil)
    let cancel = NSButton(title: "Cancel", target: nil, action: nil)
    private var validation: ScanControl?
    var checking: Bool { validation != nil }
    let checkStatus = label("", size: 12, weight: .medium, color: .secondaryLabelColor)
    let checkButton = NSButton(title: "Refresh", target: nil, action: nil)
    let status = label("", size: 13, weight: .medium)
    private let heading = label("", size: 15, weight: .semibold)
    private let count = label("", size: 12, weight: .medium, color: .secondaryLabelColor)
    private(set) var loading = false
    private var refreshing = false
    private var closed = true
    private(set) var state = RepoManagerState()
    private(set) var paths = [String]()
    private var original = [String]()
    private var known = [Location]()
    private let store: (RepoManagerState, [String]) throws -> Void
    private let finish: (Bool) -> Void
    var settled: () -> Void = {}

    // Member changes stay local until the labeled action. Saving
    // an order in the sidebar never publishes pending membership edits.
    private enum Mode: Equatable {
        case tabs, create, saved(UUID), update(UUID)
    }
    // Browse always leaves the editor. Keep a single draft in memory so
    // inspecting the catalog never writes or silently discards membership.
    private struct PausedEdit {
        let mode: Mode
        let paths: [String]
        let name: String
        let source: RepositoryBrowse
        let filter: String
        let row: Int
    }
    private var paused: PausedEdit?
    var hasPausedEdit: Bool { paused != nil }
    let resume = NSButton(title: "Resume Editing", target: nil, action: nil)
    let source = NSPopUpButton()
    let createOnly = NSButton(title: "Create Only", target: nil, action: nil)
    private let sources: [RepositoryBrowse] = [.all, .favorites, .recent, .tabs]
    private var mode = Mode.tabs
    private var selectedSpace: Int? {
        guard case .saved(let id) = mode else { return nil }
        return state.spaces.firstIndex { $0.id == id }
    }
    private var editing: Bool {
        if case .update = mode { return true }
        return mode == .create
    }
    private var proposedName: String { name.stringValue.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var pending: Bool {
        if let i = selectedSpace {
            return !paths.samePaths(state.spaces[i].paths) || proposedName != state.spaces[i].name
        }
        return editing || !paths.samePaths(original)
    }

    // Opening the new-space form alone leaves nothing to resume. An empty
    // tab list, on the other hand, can be a deliberate edit to existing tabs.
    private var hasEditsToKeep: Bool {
        if mode == .create { return !name.stringValue.isEmpty || !paths.isEmpty }
        return pending
    }

    init(window: NSWindow, store: @escaping (RepoManagerState, [String]) throws -> Void,
         finish: @escaping (Bool) -> Void) {
        self.window = window
        self.store = store
        self.finish = finish
        super.init()
        configure()
        repositories.onMoveFamily = { [weak self] from, to, after in
            self?.moveFamily(from: from, to: to, after: after)
        }
        repositories.onToggle = { [weak self] in self?.toggle($0) }
        repositories.onFavorite = { [weak self] in self?.favorite($0) }
        repositories.onOpen = { [weak self] in self?.openEntry($0) }
        repositories.onSelection = { [weak self] in self?.controls() }
        repositories.onMenu = { [weak self] in self?.repositoryMenu(forRow: $0) }
    }

    // Reuse the controls, never a previous permission or selection. In
    // particular, a draft or a new pin created in Work must protect Forget.
    func present(state: RepoManagerState, tabs: [String], known: [Location], recent: [String],
                 protection: CatalogProtection) {
        self.state = state
        self.protection = protection
        self.known = known
        paths = tabs
        original = tabs
        closed = false
        paused = nil
        mode = .tabs
        dragSource = nil
        modes.selectedSegment = 1
        feedback.reset()
        members.deselectAll(nil)
        name.stringValue = ""
        checkStatus.stringValue = "Cached"
        checkButton.title = "Refresh"
        repositories.reset(recent: recent)
        rebuildRoots()
        if state.entries.isEmpty {
            message(Trial.demoRoot == nil ? "Choose Add Folders to register a Git working folder." :
                "Quit and open My Workspace to add your own folders.")
        } else {
            message("Double-click to open a log. Press Space to select a worktree.")
        }
        workView = window.contentView
        workTitle = window.title
        window.makeFirstResponder(nil)
        refresh()
        window.title = "Repo Manager"
        window.contentView = body
        window.makeFirstResponder(repositories.search)
    }

    func prepareControls() {
        guard closed, let size = window.contentView?.bounds.size else { return }
        // Resolve the mode's fixed controls once. On entry AppKit only
        // needs to fit any size changes and the newly bound catalog rows.
        body.setFrameSize(size)
        controls()
        body.layoutSubtreeIfNeeded()
        repositories.prepareRows()
    }

    private func column(_ views: [NSView]) -> NSStackView {
        let stack = NSStackView(views: views)
        stack.orientation = .vertical
        stack.distribution = .fill
        stack.alignment = .leading
        stack.spacing = 10
        stack.detachesHiddenViews = true
        for view in views { view.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true }
        return stack
    }

    private func row(_ views: [NSView]) -> NSStackView {
        let stack = NSStackView(views: views)
        stack.distribution = .fill
        stack.spacing = 8
        stack.detachesHiddenViews = true
        return stack
    }

    private func list(_ table: NSTableView, _ title: String) -> NSScrollView {
        table.headerView = nil
        table.registerForDraggedTypes([Self.orderType])
        table.setDraggingSourceOperationMask(.move, forLocal: true)
        table.setDraggingSourceOperationMask([], forLocal: false)
        table.setAccessibilityLabel(title)
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(title))
        column.resizingMask = .autoresizingMask
        table.addTableColumn(column)
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.rowHeight = table === spaces ? 35 : 48
        table.usesAlternatingRowBackgroundColors = true
        table.delegate = self
        table.dataSource = self
        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.borderType = .bezelBorder
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.setContentHuggingPriority(.defaultLow, for: .vertical)
        return scroll
    }

    private func configure() {
        modes.target = self
        modes.action = #selector(switchMode)
        feedback.retry.target = self
        feedback.retry.action = #selector(chooseFolders)
        feedback.scan.target = self
        feedback.scan.action = #selector(discover)
        rescan.target = self
        rescan.action = #selector(scanAgain)
        rescan.toolTip = "Search the selected saved folder for additional worktrees"
        roots.setAccessibilityLabel("Saved search roots")
        roots.widthAnchor.constraint(equalToConstant: 218).isActive = true
        order.setAccessibilityLabel("Catalog order")
        order.toolTip = "Manual keeps your saved family order. Path sorts by the full working folder path."
        order.target = self
        order.action = #selector(sortCatalog)
        alias.toolTip = "Set a private display name for this repository and its linked worktrees."
        alias.setAccessibilityLabel("Set repository alias")
        forget.toolTip = "Highlight one or more rows to forget them. Checkboxes edit tabs and spaces."
        deleteSpace.toolTip = "Review removal of the saved space only"
        catalogUp.setAccessibilityLabel("Move repository family up")
        catalogDown.setAccessibilityLabel("Move repository family down")
        source.addItems(withTitles: ["All Repositories", "Favorites", "Recent", "Open Tabs"])
        source.setAccessibilityLabel("Worktrees to add from")
        source.target = self
        source.action = #selector(changeSource)
        checkButton.toolTip = "Recheck saved worktrees without searching for new repositories"
        checkButton.controlSize = .small
        let actions: [(NSButton, Selector)] = [
            (checkButton, #selector(checkNow)), (resume, #selector(resumeEditing)), (createOnly, #selector(createWithoutOpening)),
            (track, #selector(trackSelected)), (alias, #selector(editAlias)), (forget, #selector(reviewForget)), (deleteSpace, #selector(reviewDeletion)),
            (catalogUp, #selector(arrowFamily)), (catalogDown, #selector(arrowFamily)),
            (tabs, #selector(browse)), (plus, #selector(create)), (add, #selector(chooseFolders)),
             (saveAs, #selector(saveTabs)), (replace, #selector(updateSpace)),
            (spaceUp, #selector(moveSpace)), (spaceDown, #selector(moveSpace)),
            (up, #selector(movePath)), (down, #selector(movePath)), (remove, #selector(removePath)),
            (apply, #selector(commit)), (cancel, #selector(cancelled)),
        ]
        for (button, selector) in actions { button.target = self; button.action = selector }
        for (button, help) in [(spaceUp, "Move space up"), (spaceDown, "Move space down"),
                               (up, "Move worktree up"), (down, "Move worktree down"), (plus, "Create Repo Space")] {
            button.setAccessibilityLabel(help)
            button.toolTip = help
        }
        apply.bezelColor = .systemBlue
        plus.bezelColor = .controlAccentColor
        cancel.keyEquivalent = "\u{1b}"
        add.isHidden = Trial.demoRoot != nil
        name.placeholderString = "Repo Space name"
        name.setAccessibilityLabel("Repo Space name")
        name.delegate = self
        name.target = self
        name.action = #selector(acceptName)
        for (button, icon) in [(all, "folder"), (favorites, "star"), (recent, "clock"), (tabs, "rectangle.on.rectangle")] {
            button.target = self
            button.action = #selector(browse)
            button.image = NSImage(systemSymbolName: icon, accessibilityDescription: nil)
            button.imagePosition = .imageLeading
            button.alignment = .left
            button.isBordered = false
            button.wantsLayer = true
            button.layer?.cornerRadius = 6
            button.bezelStyle = .rounded
            button.heightAnchor.constraint(equalToConstant: 30).isActive = true
            button.setAccessibilityLabel(button.title)
        }
        let browseHeading = label("BROWSE", size: 11, weight: .semibold, color: .secondaryLabelColor)
        let groupHeading = label("REPO SPACES", size: 11, weight: .semibold, color: .secondaryLabelColor)
        let left = column([browseHeading, all, favorites, recent, tabs,
                           row([groupHeading, NSView(), plus]), list(spaces, "Repo Spaces"),
                           row([spaceUp, spaceDown, NSView()])])
        left.widthAnchor.constraint(equalToConstant: 180).isActive = true
        catalogBar = row([order, catalogUp, catalogDown, NSView(), track, alias, forget])
        catalog = column([row([scope, NSView(), source, roots, rescan, add]), feedback.view, repositories.view, catalogBar])
        editor = column([row([heading, NSView(), count]), name, list(members, "Ordered worktrees"),
                         row([up, down, NSView(), remove])])
        editorWidth = editor.widthAnchor.constraint(equalToConstant: 258)
        catalogWidth = catalog.widthAnchor.constraint(equalToConstant: 454)
        panes = row([left, catalog, editor])
        panes.spacing = 16
        panes.alignment = .top
        for pane in panes.arrangedSubviews {
            pane.heightAnchor.constraint(equalTo: panes.heightAnchor).isActive = true
        }
        let brand = label("Super Git", size: 18, weight: .bold)
        brand.setContentCompressionResistancePriority(.required, for: .horizontal)
        context.lineBreakMode = .byTruncatingTail
        context.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let demo = label("Demo folders only  ·  Add folders in My Workspace",
                         size: 12, weight: .medium, color: .secondaryLabelColor)
        demo.isHidden = Trial.demoRoot == nil
        demo.toolTip = "Quit and open My Workspace to add your own folders."
        demo.setContentCompressionResistancePriority(.required, for: .horizontal)
        let top = row([brand, context, NSView(), demo, checkStatus, checkButton, modes])
        let footer = row([status, NSView(), resume, createOnly, deleteSpace, replace, saveAs, cancel, apply])
        status.setContentHuggingPriority(.defaultLow, for: .horizontal)
        status.lineBreakMode = .byTruncatingTail
        body.addArrangedSubview(top)
        body.addArrangedSubview(panes)
        body.addArrangedSubview(footer)
        body.orientation = .vertical
        body.alignment = .leading
        body.distribution = .fill
        body.spacing = 14
        body.edgeInsets = NSEdgeInsets(top: 14, left: 18, bottom: 14, right: 18)
        for view in body.arrangedSubviews {
            view.widthAnchor.constraint(equalTo: body.widthAnchor, constant: -36).isActive = true
        }
    }

    func restoreWork() {
        stopChecking()
        closed = true
        window.makeFirstResponder(nil)
        window.contentView = workView
        workView = nil
        window.title = workTitle
    }

    @objc private func switchMode() {
        guard modes.selectedSegment == 0 else { return }
        modes.selectedSegment = 1
        guard !composing else { return }
        guard !hasEditsToKeep, paused == nil else {
            message("Save, apply or cancel the pending changes first.", warning: true)
            return
        }
        closed = true
        finish(false)
    }

    @objc private func browse(_ sender: NSButton) {
        guard !composing else { return }
        if hasEditsToKeep {
            paused = PausedEdit(mode: mode, paths: paths, name: name.stringValue, source: repositories.browse,
                                filter: repositories.search.stringValue, row: members.selectedRow)
        }
        mode = .tabs
        paths = original
        repositories.browse = sender === favorites ? .favorites :
            sender === recent ? .recent : sender === tabs ? .tabs : .all
        repositories.search.stringValue = ""
        feedback.hide()
        switch repositories.browse {
        case .favorites where state.favorites?.isEmpty != false:
            message("Use the star beside a main worktree in All Repositories to keep it here.")
        case .recent where repositories.recent.isEmpty:
            message("Open a log to add its worktree to Recent.")
        case .tabs where original.isEmpty:
            message("Open a worktree from All Repositories to start a tab.")
        default:
            message("Open a log or check worktrees to edit the ordered list.")
        }
        if paused != nil { explainPause() }
        refresh()
        window.makeFirstResponder(repositories.search)
    }

    private var composing: Bool { (window.firstResponder as? NSTextView)?.hasMarkedText() == true }

    private func explainPause() {
        message("Unsaved edits kept here. Resume to save or cancel before leaving.")
    }

    @objc private func resumeEditing() {
        guard let edit = paused, !composing else { return }
        paused = nil
        mode = edit.mode
        paths = edit.paths
        name.stringValue = edit.name
        repositories.browse = edit.source
        repositories.search.stringValue = edit.filter
        message("Edits restored. Your open tabs have not changed.")
        feedback.hide()
        refresh(member: edit.row)
    }

    @objc private func changeSource() {
        guard mode != .tabs, sources.indices.contains(source.indexOfSelectedItem) else { return }
        repositories.browse = sources[source.indexOfSelectedItem]
        refresh(member: members.selectedRow)
        window.makeFirstResponder(repositories.search)
    }

    @objc private func acceptName() {
        guard !composing, pending else { return }
        guard apply.isEnabled else {
            message("Use a unique name of 1–64 characters and at least one worktree.", warning: true)
            return
        }
        commit()
    }

    private func favorite(_ entry: RepoEntry) {
        guard entry.main, !loading, review == nil else { return }
        var next = state
        var saved = next.favorites ?? []
        if let i = saved.indexOfPath(entry.location.path) {
            saved.remove(at: i)
        } else {
            saved.append(entry.location.path)
        }
        next.favorites = saved.isEmpty ? nil : saved
        if persist(next, tabs: original) { message("Favorites saved for this profile.") }
        refresh()
    }

    @objc private func checkNow() {
        if checking { stopChecking() }
        else { load() }
    }

    private func stopChecking() {
        guard let job = validation else { return }
        job.cancel()
        validation = nil
        checkStatus.stringValue = "Cached · check stopped"
        checkButton.title = "Refresh"
    }

    // This is a read of known locations only. Keep browsing, searching
    // and editing available even if a helper or volume is slow.
    func load() {
        guard !checking, !closed, !loading else { return }
        let job = ScanControl(seconds: 60)
        validation = job
        checkStatus.toolTip = nil
        checkStatus.stringValue = "Cached · checking worktrees…"
        checkButton.title = "Stop"
        let snapshot = state
        let roots = original + snapshot.spaces.flatMap(\.paths)
        let prior = known
        DispatchQueue.global(qos: .utility).async { [weak self] in
            let result = RepoCatalog(state: snapshot, known: prior, requested: roots, adding: false, refresh: job)
            DispatchQueue.main.async { [weak self] in
                guard let self, self.validation === job, !self.closed else { return }
                self.validation = nil
                self.checkButton.title = "Refresh"
                if job.stopped {
                    self.checkStatus.stringValue = "Cached · timed out"
                } else {
                    self.mergeChecks(result)
                }
                self.settled()
            }
        }
    }

    private func mergeChecks(_ result: RepoCatalog) {
        // Add, discovery and Forget invalidate the job. Manual moves and
        // edits can race it: update only observations by exact path, in
        // today's order. Never assign the old layout, editor or saved spaces.
        var fresh = Dictionary(uniqueKeysWithValues: result.entries.map { (Data($0.location.path.utf8), $0) })
        var next = state
        for index in next.entries.indices {
            let key = Data(next.entries[index].location.path.utf8)
            if let row = fresh.removeValue(forKey: key) { next.entries[index] = row }
        }
        // Preserve the existing catalog's verified direct-family additions.
        next.entries += result.entries.filter { fresh[Data($0.location.path.utf8)] != nil }
        if next.entries != state.entries {
            guard persist(next, tabs: original) else {
                checkStatus.stringValue = "Cached · update not saved"
                return
            }
            refresh(member: members.selectedRow, preserveSelection: true)
        }
        let missing = next.entries.filter { !$0.available }.count
        let pausedCount = next.trackedFamilies?.filter(\.paused).count ?? 0
        checkStatus.stringValue = missing > 0 || result.refused > 0 ?
            "Check incomplete · \(missing) unavailable" : (pausedCount > 0 ? "Cached · \(pausedCount) paused" : "Checked · \(next.entries.count) worktrees")
        checkStatus.toolTip = result.familyWarnings.isEmpty ? "Opening a log always verifies its checkout again." :
            result.familyWarnings.joined(separator: "\n")
        if let reason = result.familyWarnings.first, !pending, paused == nil {
            message(reason, warning: true)
        }
    }

    @objc private func chooseFolders() {
        guard Trial.demoRoot == nil, !loading else { return }
        let dialog = NSOpenPanel()
        dialog.resolvesAliases = false
        dialog.canChooseDirectories = true
        dialog.canChooseFiles = false
        dialog.allowsMultipleSelection = true
        dialog.prompt = "Add Folders"
        dialog.message = "Choose a trusted worktree to register its verified Git family, including linked folders. Choose a parent to search and approve individual checkouts."
        dialog.beginSheetModal(for: window) { [weak self] response in
            if response == .OK { self?.addFolders(dialog.urls.map(\.path)) }
        }
    }

    private func rebuildRoots() {
        let saved = state.scanRoots ?? []
        let previous = roots.indexOfSelectedItem
        roots.removeAllItems()
        roots.addItem(withTitle: "All search roots (\(saved.count))")
        for root in saved {
            let folder = (root.path as NSString).lastPathComponent
            let item = NSMenuItem(title: folder + "   ·   " + root.path, action: nil, keyEquivalent: "")
            item.toolTip = root.path
            roots.menu?.addItem(item)
        }
        roots.selectItem(at: (0...saved.count).contains(previous) ? previous : 0)
        roots.toolTip = saved.map(\.path).joined(separator: "\n")
        roots.isHidden = saved.isEmpty || Trial.demoRoot != nil
        rescan.isHidden = roots.isHidden
    }

    @objc private func discover() {
        var requested = [ScanRoot]()
        for root in feedback.results.compactMap(\.searchRoot) where !requested.contains(root) {
            requested.append(root)
        }
        showDiscovery(requested)
    }

    @objc private func scanAgain() {
        let saved = state.scanRoots ?? []
        let i = roots.indexOfSelectedItem - 1
        if i == -1 { showDiscovery(saved) }
        else if saved.indices.contains(i) { showDiscovery([saved[i]]) }
    }

    func showDiscovery(_ requested: [ScanRoot]) {
        guard !loading, !closed, discovery == nil, !requested.isEmpty, Trial.demoRoot == nil else { return }
        guard requested.count <= RepoManagerState.limit else {
            message("Choose up to 32 search folders at a time.", warning: true)
            settled()
            return
        }
        stopChecking()
        let panel = DiscoveryPanel(window: window, roots: requested, state: state, known: known)
        discovery = panel
        panel.settled = { [weak self] in self?.settled() }
        panel.onBatch = { [weak self, weak panel] updated in
            guard let self, let panel, panel === self.discovery else { throw FamilySnapshot.changed }
            try self.store(updated, self.original)
            self.state = updated
            self.rebuildRoots()
            self.feedback.hide()
            self.checkStatus.stringValue = "Catalog updated"
        }
        panel.onFamily = { [weak self, weak panel] entry in
            guard let self, let panel, panel === self.discovery,
                  let prepare = panel.preparingFamily(entry) else { return }
            self.reviewFamily(entry, prepare: prepare)
        }
        panel.onFinish = { [weak self, weak panel] updated, reveal in
            guard let self, let panel, panel === self.discovery else { return }
            if let updated {
                // Registering folders cannot apply pending edits to tabs or
                // spaces. Only the separately reviewed catalog is published.
                try self.store(updated, self.original)
                let added = updated.entries.count - self.state.entries.count
                // Scope renewals keep the original row and its order.
                let renewed = zip(self.state.entries, updated.entries).filter {
                    $0.reviewProof != $1.reviewProof
                }.count
                self.state = updated
                self.checkStatus.stringValue = "Catalog updated"
                self.rebuildRoots()
                self.feedback.hide()
                self.repositories.browse = .all
                self.repositories.search.stringValue = ""
                var summary = [String]()
                if added > 0 { summary.append("Registered \(added) " + (added == 1 ? "worktree." : "worktrees.")) }
                if renewed > 0 { summary.append("Reconfirmed \(renewed) " + (renewed == 1 ? "worktree." : "worktrees.")) }
                if panel.completed > 0 { summary.append("Previously saved \(panel.completed) in this review.") }
                summary.append("Search roots saved. Tabs and work target unchanged.")
                self.message(summary.joined(separator: " "))
            }
            if updated == nil && panel.completed > 0 {
                self.message("Saved \(panel.completed) worktrees. Remaining choices were not registered.")
            }
            panel.restoreManager()
            self.discovery = nil
            self.refresh(reveal: reveal)
            self.window.makeFirstResponder(self.repositories.search)
            self.settled()
        }
        panel.start()
    }

    @objc private func trackSelected() {
        guard track.isEnabled, let entry = repositories.selected else { return }
        let current = state
        reviewFamily(entry) { _ in current }
    }

    private func reviewFamily(_ entry: RepoEntry, prepare: @escaping FamilyReview.Prepare) {
        guard !closed, !loading, familyReview == nil, review == nil, Trial.demoRoot == nil else { return }
        stopChecking()
        familyReview = FamilyReview(window: window, entry: entry, state: state, known: known,
                                    prepare: prepare, finish: { [weak self] updated, message in
            guard let self, let review = self.familyReview else { return }
            if let updated {
                try self.store(updated, self.original)
                self.state = updated
            }
            review.restore()
            self.familyReview = nil
            if let updated {
                self.discovery?.restoreManager()
                self.discovery = nil
                self.rebuildRoots()
                self.feedback.hide()
                self.repositories.browse = .all
                self.repositories.search.stringValue = ""
                self.checkStatus.stringValue = "Catalog updated"
                self.message(message)
                self.refresh(reveal: updated.tracking(entry.location)?.main.path)
            }
            self.settled()
        }, settled: { [weak self] in self?.settled() })
        settled()
    }

    func addFolders(_ roots: [String], approved: [RepoEntry]? = nil) {
        guard !loading, !closed else { return }
        stopChecking()
        loading = true
        feedback.hide()
        message("Checking local worktree identities…")
        controls()
        let snapshot = state
        let prior = known
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let catalog = RepoCatalog(state: snapshot, known: prior, requested: roots, adding: true)
            DispatchQueue.main.async { [weak self] in
                guard let self, !self.closed else { return }
                self.loading = false
                let additions = catalog.entries.filter { snapshot.entry($0.location.path) == nil }
                if let approved {
                    guard approved.count == additions.count,
                          zip(approved, additions).allSatisfy({ $0 == $1 && $0.location.sameWorktree(as: $1.location) }) else {
                        self.message("The proposed family changed. Choose the folders again.", warning: true)
                        self.controls()
                        self.settled()
                        return
                    }
                } else if !additions.isEmpty {
                    self.reviewSnapshot(additions, roots: roots)
                    return
                }
                var next = self.state
                next.entries = catalog.entries
                for result in catalog.results {
                    if let selected = result.selected {
                        next.forgotten?.removeAll { $0.path.utf8.elementsEqual(selected.utf8) }
                    }
                }
                if self.persist(next, tabs: self.original) {
                    self.checkStatus.stringValue = "Catalog updated"
                    self.repositories.browse = .all
                    self.repositories.search.stringValue = ""
                    self.feedback.show(catalog.results)
                    if catalog.results.contains(where: { $0.searchRoot != nil }) {
                        self.message("Choose Find Repositories to review worktrees inside the selected folders.")
                    } else {
                        self.message(catalog.refused > 0 ? "Check the folder results and choose again." :
                            "Open a log or check worktrees to edit the ordered list.", warning: catalog.refused > 0)
                    }
                }
                self.refresh(reveal: catalog.reveal)
                self.settled()
            }
        }
    }

    private func reviewSnapshot(_ additions: [RepoEntry], roots: [String]) {
        let blocked = additions.count > DiscoveryScan.markerLimit
        let detail = blocked ? "Choose fewer checkouts or use Find Repositories to review smaller batches." :
            "Add these verified folders once. Future worktrees stay out until you choose Track Family. Tabs and drafts stay unchanged."
        let lines = additions.map { entry in
            (entry.main ? "Main" : "Linked") + "  ·  " + entry.location.branch + "\n" + entry.location.path
        }
        let title = additions.count == 1 ? "Register this worktree?" : "Register \(additions.count) worktrees?"
        review = CatalogReview(window: window, title: title,
                               action: "Register Folders", description: detail, lines: lines,
                               blocked: blocked, destructive: false) { [weak self] accepted in
            guard let self else { return }
            self.review = nil
            if accepted && !blocked { self.addFolders(roots, approved: additions) }
            else {
                self.message("Nothing registered.")
                self.controls()
            }
        }
        controls()
        settled()
    }

    private func message(_ text: String, warning: Bool = false) {
        status.stringValue = text
        status.toolTip = text
        status.textColor = warning ? .systemOrange : .secondaryLabelColor
    }

    private func persist(_ next: RepoManagerState, tabs: [String]) -> Bool {
        do {
            try store(next, tabs)
            state = next
            original = tabs
            return true
        } catch {
            message("Could not save this change. " + error.localizedDescription, warning: true)
            return false
        }
    }

    private func refresh(reveal: String? = nil, member: Int? = nil, preserveSelection: Bool = false) {
        refreshing = true
        spaces.reloadData()
        if let i = selectedSpace { spaces.selectRowIndexes([i], byExtendingSelection: false) }
        else { spaces.deselectAll(nil) }
        members.reloadData()
        if let member, paths.indices.contains(member) {
            members.selectRowIndexes([member], byExtendingSelection: false)
            members.scrollRowToVisible(member)
        }
        // The ordered members are the subject when editing a named space.
        // Keep the same search field and filtered selection in the compact catalog.
        let compact = mode != .tabs
        if compact != repositories.compact {
            editorWidth.isActive = false
            catalogWidth.isActive = false
            panes.removeArrangedSubview(editor)
            panes.insertArrangedSubview(editor, at: compact ? 1 : 2)
            repositories.compact = compact
        }
        editorWidth.isActive = !compact && (pending || repositories.browse == .tabs)
        catalogWidth.isActive = compact
        repositories.manager = state
        repositories.pathOrder = state.pathOrder == true
        repositories.recent.removeAll(where: state.isForgotten)
        repositories.spaces = state.spaces
        repositories.favorites = state.favorites ?? []
        repositories.openTabs = original
        repositories.allowsEditing = paused == nil
        repositories.allowsOpening = mode == .tabs && paused == nil
        repositories.display(state.entries, checked: paths, reveal: reveal, preserveSelection: preserveSelection)
        refreshing = false
        controls()
    }

    private func controls() {
        let i = selectedSpace
        let row = members.selectedRow
        let unlocked = !loading && !closed && review == nil && aliasEditor == nil
        let browsing = repositories.browse
        let compact = mode != .tabs
        let editable = unlocked && paused == nil
        resume.isHidden = paused == nil
        resume.isEnabled = unlocked
        checkButton.isEnabled = unlocked && discovery == nil
        checkButton.toolTip = checking ? "Stop background verification. Cached entries stay visible." :
            "Recheck previously registered locations without a new folder search"
        source.isHidden = !compact
        source.isEnabled = unlocked
        if let index = sources.firstIndex(of: browsing) { source.selectItem(at: index) }
        let choices: [(NSButton, RepositoryBrowse, String, Int)] = [
            (all, .all, "All Repositories", Set(state.entries.map {
                $0.location.family.isEmpty ? $0.location.path : $0.location.family
            }).count),
            (favorites, .favorites, "Favorites", state.favorites?.count ?? 0),
            (recent, .recent, "Recent", repositories.recent.count),
            (tabs, .tabs, "Open Tabs", original.count),
        ]
        for (button, key, title, total) in choices {
            button.title = "  \(title)   \(total)"
            button.layer?.backgroundColor = !compact && key == browsing ?
                NSColor.controlAccentColor.withAlphaComponent(0.20).cgColor : nil
            button.contentTintColor = !compact && key == browsing ? .controlAccentColor : .labelColor
            button.isEnabled = unlocked
            if key == browsing { scope.stringValue = title }
        }
        let modified = state.current.map { !original.samePaths($0.paths) } ?? false
        if compact { scope.stringValue = "Add worktrees" }
        let managing = !compact && browsing == .all
        catalogBar.isHidden = !managing
        let selected = repositories.selectedEntries
        let canArrange = unlocked && managing && !pending && state.pathOrder != true &&
            repositories.search.stringValue.isEmpty && selected.count == 1 && selected.first?.main == true
        let parents = repositories.visible.filter(\.main)
        let position = parents.firstIndex { $0.location.path == selected.first?.location.path }
        catalogUp.isEnabled = canArrange && (position ?? 0) > 0
        catalogDown.isEnabled = canArrange && (position ?? parents.count) + 1 < parents.count
        order.selectedSegment = state.pathOrder == true ? 1 : 0
        order.isEnabled = unlocked && !pending
        alias.isEnabled = unlocked && !compact && !pending && selected.count == 1 &&
            selected[0].available && selected[0].location.canAlias
        alias.title = selected.count == 1 && state.alias(for: selected[0].location) != nil ? "Edit Alias…" : "Set Alias…"
        let grant = selected.first.flatMap { state.tracking($0.location) }
        track.isHidden = Trial.demoRoot != nil
        track.isEnabled = editable && !pending && managing && selected.count == 1 &&
            selected[0].location.canAlias && (selected[0].available || grant != nil)
        track.title = grant == nil ? "Track Family…" : (grant?.paused == true ? "Resume Family…" : "Family Settings…")
        forget.isEnabled = editable && managing && !pending && !selected.isEmpty
        forget.title = selected.count > 1 ? "Forget \(selected.count)…" : "Forget…"
        deleteSpace.isHidden = i == nil
        deleteSpace.isEnabled = unlocked && i != nil && !pending
        add.isHidden = compact || Trial.demoRoot != nil
        roots.isHidden = add.isHidden || (state.scanRoots ?? []).isEmpty
        rescan.isHidden = roots.isHidden
        context.stringValue = "  /  " + (state.current?.name ?? "Open Tabs") + (modified ? "  ·  Temporary changes" : "")
        context.toolTip = context.stringValue
        modes.isEnabled = editable
        editor.isHidden = mode == .tabs && !pending && browsing != .tabs
        spaces.isEnabled = editable && !pending
        plus.isEnabled = editable && !pending
        spaceUp.isEnabled = unlocked && (i ?? 0) > 0
        spaceDown.isEnabled = unlocked && (i ?? state.spaces.count) + 1 < state.spaces.count
        up.isEnabled = editable && row > 0
        down.isEnabled = editable && row >= 0 && row + 1 < paths.count
        remove.isEnabled = editable && paths.indices.contains(row)
        remove.title = mode == .tabs ? "Close Tab" : "Remove from Space"
        roots.isEnabled = unlocked
        rescan.isEnabled = unlocked
        add.isEnabled = unlocked
        saveAs.isEnabled = editable && mode == .tabs && !paths.isEmpty
        replace.isHidden = state.current == nil || compact || paused != nil
        saveAs.isHidden = compact || paused != nil
        replace.isEnabled = editable && mode == .tabs && !paths.isEmpty &&
            state.current?.paths.samePaths(paths) == false
        repositories.table.isEnabled = unlocked
        count.stringValue = "\(paths.count) / \(RepoManagerState.limit)"
        name.isHidden = mode != .create && i == nil
        apply.isHidden = paused != nil || (mode == .tabs && !pending && browsing != .tabs)
        let validName = !proposedName.isEmpty && proposedName.count <= 64 &&
            !state.spaces.indices.contains { index in
                index != i && state.spaces[index].name.localizedCaseInsensitiveCompare(proposedName) == .orderedSame
            }
        cancel.title = paused != nil ? "Discard Edits" : mode == .tabs && !pending ? "Done" : "Cancel"
        cancel.keyEquivalent = paused != nil ? "" : "\u{1b}"
        switch mode {
        case .tabs:
            heading.stringValue = "Open Tabs"
            apply.title = "Apply Tabs"
        case .saved:
            heading.stringValue = "Edit Repo Space"
            apply.title = pending ? "Save Changes" : "Open Space"
        case .create:
            heading.stringValue = "New Repo Space"
            apply.title = "Create & Open"
        case .update(let id):
            heading.stringValue = state.spaces.first { $0.id == id }?.name ?? ""
            apply.title = "Update Space"
        }
        apply.isEnabled = editable && (mode == .tabs || !paths.isEmpty) && (name.isHidden || validName)
        createOnly.isHidden = mode != .create
        createOnly.isEnabled = apply.isEnabled
    }

    func controlTextDidChange(_ obj: Notification) {
        controls()
        message("Choose a unique name up to 64 characters and at least one worktree.")
    }

    @objc private func create() { beginCreation([]) }
    @objc private func saveTabs() { beginCreation(paths) }
    private func beginCreation(_ initial: [String]) {
        mode = .create
        repositories.browse = .all
        feedback.hide()
        paths = initial
        name.stringValue = ""
        repositories.search.stringValue = ""
        message("Name the space and check worktrees. Changing the search keeps your choices.")
        refresh()
        window.makeFirstResponder(name)
    }

    @objc private func updateSpace() {
        guard let current = state.current else { return }
        mode = .update(current.id)
        message("Replace “\(current.name)” with this ordered list? Other spaces stay unchanged.")
        refresh()
    }

    @objc private func moveSpace(_ sender: NSButton) {
        guard let index = selectedSpace else { return }
        let destination = index + (sender === spaceUp ? -1 : 1)
        guard state.spaces.indices.contains(destination) else { return }
        _ = reorder(spaces, from: index, to: destination)
    }

    @objc private func movePath(_ sender: NSButton) {
        let row = members.selectedRow
        let destination = row + (sender === up ? -1 : 1)
        guard paths.indices.contains(row), paths.indices.contains(destination) else { return }
        _ = reorder(members, from: row, to: destination)
    }

    @objc private func sortCatalog() {
        guard order.isEnabled else { return }
        var next = state
        next.pathOrder = order.selectedSegment == 1
        if persist(next, tabs: original) {
            message(next.pathOrder == true ? "Sorted by path. Your manual order is saved." :
                    "Drag a main worktree or use the arrows to move its family.")
        }
        refresh()
    }

    @objc private func arrowFamily(_ button: NSButton) {
        let parents = repositories.visible.filter(\.main)
        guard button.isEnabled, let selected = repositories.selected,
              let index = parents.firstIndex(of: selected) else { return }
        let target = index + (button === catalogUp ? -1 : 1)
        guard parents.indices.contains(target) else { return }
        moveFamily(from: selected.location.path, to: parents[target].location.path, after: target > index)
    }

    private func moveFamily(from: String, to: String, after: Bool) {
        guard !pending, !loading, review == nil, !closed else { return }
        var next = state
        guard next.moveFamily(from, relativeTo: to, after: after) else { return }
        if persist(next, tabs: original) {
            message("Manual family order saved. Open Tabs and spaces are unchanged.")
            refresh(reveal: from)
        }
    }

    // Drop positions are local to this table. No URL, path or commit data
    // goes on the temporary drag pasteboard or into another application.
    func tableView(_ tableView: NSTableView, pasteboardWriterForRow row: Int) -> NSPasteboardWriting? {
        guard tableView.isEnabled, !loading, review == nil else { return nil }
        dragSource = (tableView, row)
        let item = NSPasteboardItem()
        item.setString("reorder", forType: Self.orderType)
        return item
    }

    private func drop(_ info: NSDraggingInfo, table: NSTableView, row: Int) -> (Int, Int)? {
        guard let (source, from) = dragSource, source === table, table.isEnabled,
              (info.draggingSource as? NSTableView) === table, (0...table.numberOfRows).contains(row),
              (0..<table.numberOfRows).contains(from) else { return nil }
        let to = row > from ? row - 1 : row
        return from == to ? nil : (from, to)
    }

    func tableView(_ tableView: NSTableView, validateDrop info: NSDraggingInfo, proposedRow row: Int,
                   proposedDropOperation operation: NSTableView.DropOperation) -> NSDragOperation {
        guard drop(info, table: tableView, row: row) != nil else { return [] }
        tableView.setDropRow(row, dropOperation: .above)
        return .move
    }

    func tableView(_ tableView: NSTableView, acceptDrop info: NSDraggingInfo, row: Int,
                   dropOperation operation: NSTableView.DropOperation) -> Bool {
        defer { dragSource = nil }
        guard let (from, to) = drop(info, table: tableView, row: row) else { return false }
        return reorder(tableView, from: from, to: to)
    }

    func reorder(_ table: NSTableView, from: Int, to: Int) -> Bool {
        guard !loading, !closed, paused == nil, review == nil, table.isEnabled, from != to else { return false }
        if table === spaces {
            guard !pending, state.spaces.indices.contains(from), state.spaces.indices.contains(to) else { return false }
            var next = state
            let moved = next.spaces.remove(at: from)
            next.spaces.insert(moved, at: to)
            guard persist(next, tabs: original) else { return false }
            message("Space order saved.")
            refresh()
            spaces.scrollRowToVisible(to)
        } else {
            guard table === members, showsEditor, paths.indices.contains(from), paths.indices.contains(to) else { return false }
            paths.insert(paths.remove(at: from), at: to)
            changed(row: to)
        }
        return true
    }

    // Right-click can target a single new row or the current highlighted
    // group. Membership checks belong only to the space and tab editors.
    func repositoryMenu(forRow row: Int) -> NSMenu? {
        let table = repositories.table
        guard mode == .tabs, !pending, !loading, !closed, review == nil, discovery == nil,
              aliasEditor == nil, table.isEnabled, repositories.visible.indices.contains(row),
              (window.firstResponder as? NSTextView)?.hasMarkedText() != true else { return nil }
        if !table.selectedRowIndexes.contains(row) {
            table.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
        }
        window.makeFirstResponder(table)
        let selected = repositories.selectedEntries
        guard !selected.isEmpty else { return nil }
        let menu = NSMenu()
        menu.autoenablesItems = false
        func add(_ title: String, id: String, enabled: Bool) {
            let item = NSMenuItem(title: title, action: #selector(repositoryAction(_:)), keyEquivalent: "")
            item.identifier = NSUserInterfaceItemIdentifier(id)
            item.target = self
            item.isEnabled = enabled
            item.representedObject = selected
            menu.addItem(item)
        }
        add("Open Log", id: "openLog", enabled: paused == nil && selected.count == 1 && selected[0].available)
        add("Set Repository Alias…", id: "setAlias", enabled: alias.isEnabled)
        if repositories.browse == .all {
            menu.addItem(.separator())
            if !track.isHidden { add(track.title, id: "track", enabled: track.isEnabled) }
            add(forget.title, id: "forget", enabled: forget.isEnabled)
        }
        return menu
    }

    @objc private func repositoryAction(_ item: NSMenuItem) {
        let selected = repositories.selectedEntries
        guard item.isEnabled, mode == .tabs, !pending, !loading, !closed, review == nil,
              discovery == nil, aliasEditor == nil, !selected.isEmpty,
              let highlighted = item.representedObject as? [RepoEntry],
              highlighted.elementsEqual(selected, by: { $0.location.sameWorktree(as: $1.location) }) else { return }
        switch item.identifier?.rawValue {
        case "openLog" where selected.count == 1: openEntry(selected[0])
        case "setAlias": editAlias()
        case "track": trackSelected()
        case "forget": reviewForget()
        default: break
        }
    }

    @objc private func editAlias() {
        guard alias.isEnabled, aliasEditor == nil, review == nil, discovery == nil,
              let place = repositories.selected?.location,
              (window.firstResponder as? NSTextView)?.hasMarkedText() != true else { return }
        aliasEditor = RepositoryAliasEditor(window: window, place: place, current: state.alias(for: place),
                                           save: { [weak self] text in
            guard let self else { return }
            var next = self.state
            try next.setAlias(text, for: place)
            try self.store(next, self.original)
            self.state = next
        }, finish: { [weak self] saved in
            guard let self else { return }
            self.aliasEditor = nil
            if saved {
                self.refresh()
                self.message(self.state.alias(for: place) == nil ? "Repository alias removed." :
                    "Alias saved for this repository and its linked worktrees.")
            } else {
                self.controls()
            }
            self.window.makeFirstResponder(self.repositories.table)
        })
        controls()
    }

    @objc private func reviewForget() {
        let rows = repositories.selectedEntries
        guard !pending, !rows.isEmpty, forget.isEnabled, review == nil else { return }
        let selected = rows.map { $0.location }
        let reasons = selected.map { protection.references(to: $0.path, state: state, tabs: original) }
        let blocked = reasons.contains { !$0.isEmpty }
        let lines = zip(selected, reasons).map { location, links in
            let status = links.isEmpty ? "No active references" : "In use: " + links.joined(separator: ", ")
            return state.title(for: location) + "    ·    " + status + "\n" + location.path
        }
        let hidingAnchor = selected.contains { state.tracking($0)?.main.sameWorktree(as: $0) == true }
        let description = blocked ?
            "No items will be forgotten. Close the listed tabs, move the Work Target, resolve drafts, or remove favorites and space references first. You can also select only unused rows." :
            "Remove only these highlighted checkouts from the catalog. Git files, branches and worktrees stay on disk. Add these folders explicitly to register them again." +
            (hidingAnchor ? " Forgetting the main checkout also pauses family updates." : "")
        let title = rows.count == 1 ? "Forget this checkout?" : "Forget \(rows.count) selected checkouts?"
        review = CatalogReview(window: window, title: title,
                               action: "Forget from Catalog", description: description, lines: lines,
                               blocked: blocked) { [weak self] accepted in
            guard let self else { return }
            self.review = nil
            guard accepted, !blocked else { return }
            var next = self.state
            self.stopChecking()
            let keys = Set(selected.map { Data($0.path.utf8) })
            next.entries.removeAll { keys.contains(Data($0.location.path.utf8)) }
            next.forgotten = (next.forgotten ?? []) + selected
            if var grants = next.trackedFamilies {
                grants.removeAll { grant in !next.entries.contains { grant.matches($0.location) } }
                for i in grants.indices where keys.contains(Data(grants[i].main.path.utf8)) {
                    grants[i].paused = true
                }
                next.trackedFamilies = grants.isEmpty ? nil : grants
            }
            guard self.persist(next, tabs: self.original) else { return }
            self.feedback.hide()
            self.checkStatus.stringValue = "Catalog updated"
            self.message("Forgot \(selected.count) checkouts. Files and Git history are unchanged.")
            self.refresh()
        }
    }

    @objc private func reviewDeletion() {
        guard !pending, let i = selectedSpace, deleteSpace.isEnabled, review == nil else { return }
        let item = state.spaces[i]
        let result = state.active == item.id ? "The current layout will become Open Tabs." :
            "Your current layout will stay open."
        review = CatalogReview(window: window, title: "Delete space “\(item.name)”?",
                               action: "Delete Space",
                               description: result + " Only this saved grouping will be removed. Its folders, other spaces, target and drafts are kept.",
                               lines: item.paths) { [weak self] accepted in
            guard let self else { return }
            self.review = nil
            guard accepted else { return }
            var next = self.state
            next.spaces.removeAll { $0.id == item.id }
            if next.active == item.id { next.active = nil }
            guard self.persist(next, tabs: self.original) else { return }
            self.mode = .tabs
            self.paths = self.original
            self.repositories.browse = .all
            self.repositories.search.stringValue = ""
            self.message("Space removed. All open tabs and checkouts were kept.")
            self.refresh()
        }
    }

    private func toggle(_ entry: RepoEntry) {
        guard paused == nil else { explainPause(); refresh(); return }
        guard !loading else { return }
        let path = entry.location.path
        if let i = paths.indexOfPath(path) {
            paths.remove(at: i)
        } else {
            guard entry.available else {
                message("This checkout is unavailable. Its saved identity was kept.", warning: true)
                refresh()
                return
            }
            guard paths.count < RepoManagerState.limit else {
                message("This trial displays up to \(RepoManagerState.limit) open tabs.", warning: true)
                refresh()
                return
            }
            paths.append(path)
        }
        changed(row: paths.count - 1)
    }

    @objc private func removePath() {
        let row = members.selectedRow
        guard paths.indices.contains(row) else { return }
        paths.remove(at: row)
        changed(row: min(row, paths.count - 1))
    }

    private func changed(row: Int) {
        message(mode == .tabs ? "Only Open Tabs will change. Saved spaces stay as they are." :
                "Only this space will change. Folders and other spaces stay as they are.")
        refresh(member: row)
    }

    private func openEntry(_ entry: RepoEntry) {
        guard paused == nil else { explainPause(); return }
        guard !loading, entry.available else {
            message("This checkout is unavailable. Reconnect the original folder.", warning: true)
            return
        }
        guard mode == .tabs else { toggle(entry); return }
        let path = entry.location.path
        if !paths.containsPath(path) {
            guard paths.count < RepoManagerState.limit else {
                message("Close a tab before opening another worktree.", warning: true)
                return
            }
            paths.append(path)
        }
        var next = state
        next.remember(path)
        complete(next, paths)
    }

    @objc private func createWithoutOpening() {
        guard mode == .create, createOnly.isEnabled, !composing else { return }
        var next = state
        next.spaces.append(RepoSpace(name: proposedName, paths: paths))
        complete(next, original, open: false)
    }

    @objc private func commit() {
        guard apply.isEnabled, !composing else { return }
        var next = state
        switch mode {
        case .tabs:
            if !paths.containsPath(state.viewing ?? "") { next.remember(paths.first) }
        case .create:
            let title = name.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
            let space = RepoSpace(name: title, paths: paths)
            next.spaces.append(space)
            next.active = space.id
            next.remember(paths.containsPath(state.viewing ?? "") ? state.viewing : paths.first)
        case .saved(let id), .update(let id):
            guard let index = state.spaces.firstIndex(where: { $0.id == id }) else { return }
            let prior = state.spaces[index]
            if mode == .saved(id) { next.spaces[index].name = proposedName }
            next.spaces[index].paths = paths
            if !paths.containsPath(prior.lastViewed ?? "") { next.spaces[index].lastViewed = nil }
            // Saving membership never navigates, even if the active tabs
            // happened to match the saved space before this edit.
            if pending {
                if mode == .update(id) { next.remember(state.viewing) }
                complete(next, original, open: false)
                return
            }
            next.active = id
            next.remember(next.spaces[index].destination)
        }
        complete(next, paths)
    }

    private func complete(_ next: RepoManagerState, _ result: [String], open: Bool = true) {
        guard persist(next, tabs: result) else { return }
        closed = true
        finish(open)
    }

    @objc private func cancelled() {
        if paused != nil {
            paused = nil
            message("Pending edits discarded.")
            refresh()
            return
        }
        if mode != .tabs || pending {
            mode = .tabs
            paths = original
            message("Pending changes discarded. Registered folders are still available.")
            refresh()
            return
        }
        closed = true
        finish(false)
    }

    func numberOfRows(in tableView: NSTableView) -> Int {
        tableView === spaces ? state.spaces.count : paths.count
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        guard !refreshing, let table = notification.object as? NSTableView else { return }
        guard table === spaces else { controls(); return }
        let i = table.selectedRow
        guard state.spaces.indices.contains(i), !pending, paused == nil else {
            refresh()
            return
        }
        let space = state.spaces[i]
        mode = .saved(space.id)
        name.stringValue = space.name
        repositories.browse = .all
        repositories.search.stringValue = ""
        feedback.hide()
        paths = space.paths
        message("Rename here, drag to reorder, or check worktrees on the right. Save Changes keeps your current tabs.")
        refresh()
    }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        if tableView === spaces {
            let item = state.spaces[row]
            let field = label(item.name, weight: .medium)
            field.toolTip = item.name
            let badge = label("\(item.paths.count)", color: .secondaryLabelColor)
            badge.setContentHuggingPriority(.required, for: .horizontal)
            return self.row([field, NSView(), badge])
        }
        let path = paths[row]
        let item = state.entry(path)
        let title = item.map { state.title(for: $0.location) } ?? (path as NSString).lastPathComponent
        let detail = item?.available == true ? title : title + "   ·   Unavailable"
        let field = label("\(row + 1). \(detail)", weight: .medium,
                          color: item?.available == true ? .labelColor : .systemRed)
        let line = label(path, size: 11, color: .secondaryLabelColor)
        line.lineBreakMode = .byTruncatingHead
        let stack = NSStackView(views: [field, line])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 2
        stack.toolTip = path
        return stack
    }
}
