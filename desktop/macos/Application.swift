import AppKit

@MainActor
final class Application: NSObject, NSApplicationDelegate, NSWindowDelegate, NSMenuItemValidation, NSPopoverDelegate {
    let ui = HistoryWindow()
    private lazy var logCopy = LogCopy(ui: ui)
    private var resetSelection = false
    private var session = Session()
    private var lock: SessionLock?
    private(set) var cueSheet: CueSheet?
    private(set) var tabChooser: TabChooser?
    private(set) var aliasEditor: RepositoryAliasEditor?
    private(set) var filesViewer: FilesViewer?
    private var closedTabs = [ClosedTab]()
    private var tabPopover: NSPopover?
    private(set) var tabPreview: NSWindow?
    private(set) var spacePicker: SpacePicker?
    private lazy var managerView = SpacePicker(window: ui.window, store: { [weak self] state, paths in
        try self?.persistLayout(state, tabs: paths)
    }, finish: { [weak self] apply in self?.closeSpace(apply: apply) })
    private(set) var commitSheet: CommitSheet?
    private var reviewing = false
    private var executing = false
    private var primary: Timeline?
    private var secondary: Timeline?
    private(set) lazy var checkpoints = CheckpointController(ui: ui, offscreen: check)
    private(set) lazy var references = ReferenceNavigation(ui: ui, offscreen: check)
    private var openAllOnLaunch = false
    var checkout: Page? { page }
    private var page: Page? { primary?.page }
    private var verifiedTarget: Page?
    private var query: String { ui.search.stringValue.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var exploring: Bool { secondary != nil || !query.isEmpty }
    private var paging: LogPaging { ui.paging }
    private var visibleWindow: LogWindow? { exploring ? nil : paging.window }
    private var capped: Bool {
        if let window = visibleWindow { return window.commits.count >= LogPaging.rowLimit }
        if let log = references.log { return log.commits.count >= LogPaging.rowLimit }
        return max(primary?.commits.count ?? 0, secondary?.commits.count ?? 0) >= LogPaging.rowLimit
    }
    private var hasMore: Bool {
        if let window = visibleWindow { return window.nextSha != nil }
        if let ref = references.log { return ref.next != nil }
        return page?.next != nil || secondary?.page.next != nil
    }
    private var destinations = [Request]()
    private var tabPaths = [String]()
    // Keep a failed tab visible. A retry or close must never use the
    // preceding successful log as a substitute for the requested folder.
    private var requestedPath: String?
    private(set) var folderIssue: OpenFolderSheet?
    private var generation = 0 {
        didSet { paging.cancel() }
    }
    private var savingEnabled = true
    private(set) var savePending = false
    private var unsavedCommit = false
    private(set) var exitPrompt: NSAlert?
    private(set) var headPrompt: NSAlert?
    private var loading = false
    #if UI_TESTS
    var readingMore: Bool { loading }
    private(set) var beforeAppend: LogViewport?
    var managerState: RepoManagerState? { session.manager }
    var openPaths: [String] { tabPaths }
    #endif
    private let historyMenu = NSMenu(title: "History")
    private let check = CommandLine.arguments.dropFirst().first == "--check"
    private(set) lazy var links = LinkController(ui: ui, offscreen: check)
    private(set) lazy var work = WorkController(ui: ui, links: links, offscreen: check)
    private(set) lazy var past = HistoryController(ui: ui, links: links, work: work, offscreen: check)
    private var reloadAfterWork = false
    private var publishedWhileOpen = [Location]()
    private var headProposal: (page: Page, draft: Draft)?
    private var groupAfterReload: UUID?
    private(set) lazy var overview = OverviewController(ui: ui, offscreen: check)
    private var openOverviewOnLaunch = false
    private var openHistoryOnLaunch = false

    private var chooser: TrialChooser?

    func applicationDidFinishLaunching(_ notification: Notification) {
        let args = CommandLine.arguments.dropFirst(check ? 2 : 1).filter { !$0.hasPrefix("-psn_") }
        let env = ProcessInfo.processInfo.environment
        let legacy = env["SUPER_GIT_DEMO_ROOT"] != nil
        if legacy && (env["SUPER_GIT_DEMO_ROOT"]?.hasPrefix("/") != true ||
                      env["SUPER_GIT_DESKTOP_HOME"]?.hasPrefix("/") != true) {
            FileHandle.standardError.write(Data("Use the demo launcher with an isolated state directory.\n".utf8))
            exit(2)
        }
        let direct = args.first == "--workspace"
        let sessionArgs = args.dropFirst(direct ? 1 : 0)
        if (legacy || !args.isEmpty), !(direct && legacy), Trial.validSession(sessionArgs, demo: legacy) {
            startSession(sessionArgs)
            return
        }
        let example = args == ["--example"] || (check && args == ["--trial", "--example"])
        let workspace = check && args == ["--trial", "--workspace"]
        let invalid = legacy || !(args.isEmpty || args == ["--trial"] || example || workspace)
        if invalid && (check || legacy) {
            FileHandle.standardError.write(Data("Choose --example or --workspace [folder].\n".utf8))
            exit(2)
        }

        let welcome = TrialChooser()
        chooser = welcome
        if invalid { welcome.showError("Unknown launch options. Choose a profile to continue.") }
        welcome.example.target = self
        welcome.example.action = #selector(openExample)
        welcome.workspace.target = self
        welcome.workspace.action = #selector(openWorkspace)
        let appMenu = NSMenu()
        appMenu.addItem(withTitle: "Quit Super Git", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        let main = NSMenu()
        main.addItem(NSMenuItem())
        main.items[0].submenu = appMenu
        NSApp.mainMenu = main
        if !check {
            welcome.window.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
        }
        #if UI_TESTS
        if check { Probe.capture(welcome) }
        #endif
        if example {
            welcome.example.performClick(nil)
        } else if workspace {
            welcome.workspace.performClick(nil)
        } else if check {
            print("Welcome", welcome.example.title, welcome.workspace.title)
            NSApp.terminate(nil)
        }
    }

    @objc private func openExample() {
        chooser?.setBusy("Preparing Example Space… The first setup creates local Git histories.")
        DispatchQueue.global(qos: .userInitiated).async {
            let prepared = try? ExampleSpace.prepare()
            DispatchQueue.main.async {
                guard let prepared else {
                    let message = "Example unavailable. Check the external data folder and developer tools. Existing files were kept."
                    if self.check {
                        FileHandle.standardError.write(Data((message + "\n").utf8))
                        exit(1)
                    }
                    self.chooser?.showError(message)
                    return
                }
                Trial.example = prepared
                self.startSession([])
            }
        }
    }

    @objc private func openWorkspace() {
        startSession([])
    }

    private func startSession(_ arguments: ArraySlice<String>) {
        chooser?.window.orderOut(nil)
        chooser = nil
        if Trial.demoRoot != nil {
            ui.profile.stringValue = Trial.example == nil ? "DEMO" : "EXAMPLE SPACE"
            ui.profile.textColor = .systemOrange
            ui.open.isEnabled = false
            ui.open.title = "Demo folders only"
            ui.open.toolTip = "Use My Workspace to open your own folders. Your demo will be kept."
        }
        ui.window.title = ui.title
        if check && ProcessInfo.processInfo.environment["SUPER_GIT_DEMO_ROOT"] == nil { print("Profile", ui.profile.stringValue) }
        let catalogState = { [weak self] in self?.session.historyCatalog() }
        checkpoints.catalogState = catalogState
        references.catalogState = catalogState
        past.catalogState = catalogState
        logCopy.catalogState = catalogState
        links.catalogState = catalogState
        ui.history.cues.catalogState = catalogState
        checkpoints.settled = { [weak self] in self?.finished() }
        checkpoints.update = { [weak self] in self?.controls() }
        checkpoints.more = { [weak self] in self?.advance(searchBudget: 0) }
        references.refreshed = { [weak self] in self?.refreshRowLabels() }
        references.displayName = { [weak self] place in self?.layoutState.displayFolder(for: place) ?? place.folder }
        references.settled = { [weak self] in self?.finished() }
        references.restoreStatus = { [weak self] in
            guard let self else { return }
            if let error = self.references.log?.error, !error.isEmpty {
                self.ui.showStatus(error, warning: true)
            } else {
                self.count()
            }
        }
        references.update = { [weak self] in self?.controls() }
        references.showHead = { [weak self] in self?.showHead() }
        references.choose = { [weak self] scope, expected in self?.showReference(scope, expected: expected) }
        ui.history.cues.configure.target = self
        ui.history.cues.configure.action = #selector(configureCues)
        ui.history.cues.configure.isEnabled = false
        overview.editCues = { [weak self] in self?.configureCues() }
        overview.settled = { [weak self] in self?.finished() }
        overview.update = { [weak self] in self?.controls() }
        overview.openLog = { [weak self] location in
            guard let self else { return }
            let prior = self.session.visits.first { $0.location.sameWorktree(as: location) }
            self.open(Request(path: location.path, visit: prior ?? Visit(location: location)), forceHead: true)
        }
        ui.fetch.target = self
        ui.fetch.action = #selector(reviewFetch)
        ui.overview.target = self
        ui.overview.action = #selector(showOverview)
        past.settled = { [weak self] in self?.finished() }
        past.update = { [weak self] in self?.controls() }
        past.resume = { [weak self] in self?.showWork() }
        past.openLog = { [weak self] endpoint in
            let visit = Visit(location: endpoint.location, selection: endpoint.sha)
            self?.open(Request(path: endpoint.location.path, visit: visit), forceHead: true)
        }
        installMenus()
        ui.work.isEnabled = false
        ui.work.target = self
        ui.work.action = #selector(showWork)
        work.settled = { [weak self] in self?.finished() }
        work.consume = { [weak self] target, fresh in try self?.recordWorkResult(target, fresh: fresh) }
        work.dismissed = { [weak self] group, original in self?.dismissedWork(group: group, original: original) }
        links.navigate = { [weak self] endpoint in
            guard let self else { return }
            let place = endpoint.location
            let prior = self.session.visits.first { $0.location.sameWorktree(as: place) }
            let destination = Visit(location: place, selection: endpoint.scope == nil ? endpoint.sha : prior?.selection)
            self.open(Request(path: place.path, visit: destination), forceHead: endpoint.scope == nil,
                      destination: endpoint)
        }
        links.settled = { [weak self] in self?.finished() }
        logCopy.settled = { [weak self] in self?.finished() }
        ui.history.onClear = { [weak self] in
            guard let self else { return }
            self.links.select(nil)
            self.ui.inspect.isEnabled = false
            self.updateFilesMenu()
            self.logCopy.update(enabled: false)
            self.ui.showDetails(nil)
            if !self.loading && self.page != nil { self.count() }
        }
        ui.history.onMultiple = { [weak self] in self?.selectedGroup($0) }
        ui.modes.target = self
        ui.modes.action = #selector(changeMode)
        ui.window.delegate = self
        ui.retrySave.target = self
        ui.retrySave.action = #selector(retrySave)
        ui.panel.reviewHead.target = self
        ui.panel.reviewHead.action = #selector(reviewHead)
        ui.panel.useStaged.target = self
        ui.panel.useStaged.action = #selector(chooseStaged)
        ui.panel.stage.target = self
        ui.panel.stage.action = #selector(reviewStage)
        ui.panel.review.target = self
        ui.panel.review.action = #selector(reviewCommit)
        ui.spaces.target = self
        ui.spaces.action = #selector(switchSpace)
        ui.addTab.target = self
        ui.addTab.action = #selector(chooseTab)
        ui.tabs.onNumber = { [weak self] index in self?.selectNumberedTab(index) == true }
        ui.tabs.onCycle = { [weak self] step in self?.cycleTab(step) == true }
        ui.tabs.onClose = { [weak self] in self?.closeTab(at: $0) }
        ui.tabs.onReopen = { [weak self] in self?.reopenTab() }
        ui.tabs.canAlias = { [weak self] in self?.aliasLocation(at: $0) != nil }
        ui.tabs.onAlias = { [weak self] in self?.editAlias(at: $0) }
        ui.tabs.onReorder = { [weak self] from, to in self?.reorderTab(from: from, to: to) }
        ui.closeTab.target = self
        ui.closeTab.action = #selector(closeCurrentTab)
        ui.tabs.target = self
        ui.tabs.action = #selector(selectTab)
        ui.open.target = self
        ui.open.action = #selector(chooseFolder)
        paging.run = { [weak self] action in self?.navigateHistory(action) }
        ui.history.onNearEnd = { [weak self] step in self?.nearEnd(step: step) == true }
        ui.history.onJump = { [weak self] oldest in
            guard let self, self.canJump else { return false }
            self.navigateHistory(oldest ? .oldest : .newest)
            return true
        }
        ui.history.observePaging()
        ui.pin.target = self
        ui.pin.action = #selector(pinViewed)
        ui.combined.target = self
        ui.combined.action = #selector(toggleCombined)
        ui.search.target = self
        ui.search.action = #selector(searchChanged)
        ui.panel.changesButton.target = self
        ui.panel.changesButton.action = #selector(toggleChanges)
        ui.changes.refresh.target = self
        ui.changes.refresh.action = #selector(refreshChanges)
        ui.changes.catalog = catalogState
        ui.changes.settled = { [weak self] in
            if self?.check == true { self?.finished() }
        }
        ui.panel.onInspection = { [weak self] change, side in
            guard let self else { return }
            self.ui.changes.inspect(change, requested: side, draft: self.ui.panel.draft)
        }
        ui.panel.showLog.target = self
        ui.panel.showLog.action = #selector(returnToTarget)
        ui.panel.onLayoutChange = { [weak self] tree in
            self?.session.treeLayout = tree
            self?.save()
        }
        ui.panel.onUpdate = { [weak self] draft in
            self?.session.update(draft)
            if self?.ui.changes.visible == true { self?.ui.changes.showDraft(draft) }
            self?.controls()
            self?.save()
        }
        let selectedFiles = NSMenuItem(title: "At Selected Commit…", action: #selector(browseSelectedFiles), keyEquivalent: "")
        let checkoutFiles = NSMenuItem(title: "At Viewed Checkout HEAD…", action: #selector(browseHeadFiles), keyEquivalent: "")
        for item in [selectedFiles, checkoutFiles] {
            item.target = self
            ui.files.menu?.addItem(item)
        }
        ui.history.onSelect = { [weak self] commit in self?.selected(commit) }
        if !check {
            ui.window.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
        }

        do {
            lock = try SessionLock()
            session = try Session.load()
            ui.history.restoreLayout(session.logColumns)
            ui.history.onLayoutChange = { [weak self] layout in
                guard let self, self.savingEnabled else { return }
                self.session.logColumns = layout
                self.save()
            }
            checkpoints.load()
            links.load()
            work.load()
            ui.work.isEnabled = true
            ui.past.isEnabled = true
            ui.panel.layout.selectedSegment = session.treeLayout == true ? 1 : 0
        } catch {
            // A corrupt or unreadable file must never be silently replaced.
            savingEnabled = false
            ui.showStatus("Saving paused. " + error.localizedDescription, warning: true)
            finished()
            return
        }
        let pending = session.commitReview
        let run = work.run
        // A crash can fall between a successful journal write and its
        // session update, before any sessionError event could be written.
        let recorded = run?.targets.filter { $0.status == .succeeded && session.hasOriginal($0.draft) } ?? []
        guard pending != nil || !recorded.isEmpty else {
            openSession(arguments)
            return
        }
        // A previous Git success and its session save are separate facts.
        // Only read completed receipts, and never start another Git write.
        let snapshot = session
        loading = true
        controls()
        ui.showStatus("Checking previous commit receipts…")
        DispatchQueue.global(qos: .userInitiated).async {
            let results = snapshot.recover(review: pending, run: run, recorded: recorded)
            DispatchQueue.main.async {
                self.loading = false
                for result in results { self.session.consume(result) }
                if !results.isEmpty {
                    self.save(committed: true)
                }
                self.openSession(arguments)
            }
        }
    }

    private func openSession(_ arguments: ArraySlice<String>) {
        var args = arguments
        if args.first == "--https-demo" {
            // The generated fixture login is supplied once through a pipe.
            // Loading it never attaches it to a review or starts a connection.
            let env = ProcessInfo.processInfo.environment
            guard env["SUPER_GIT_DEMO_ROOT"] != nil, env["SUPER_GIT_TEST_CA"] != nil,
                  env["SUPER_GIT_TEST_ORIGIN"]?.hasPrefix("https://127.0.0.1:") == true,
                  let bytes = try? FileHandle.standardInput.read(upToCount: 4096),
                  let login = try? JSONDecoder().decode(FetchCredential.self, from: bytes) else {
                ui.showStatus("Start the local HTTPS example with its launcher.", warning: true)
                finished()
                return
            }
            overview.fetch.demoAccount = login
            args = args.dropFirst()
        }
        if args.first == "--all" {
            openAllOnLaunch = true
            args = args.dropFirst()
        }
        if args.first == "--overview" {
            openOverviewOnLaunch = true
            args = args.dropFirst()
        } else if args.first == "--history" {
            openHistoryOnLaunch = true
            args = args.dropFirst()
        }
        // The overview reads all tabs only on request. Shortcuts never change
        // the startup selection or pin of an existing session.
        if let configured = session.space {
            tabPaths = session.manager == nil ? configured.map(RepoManagerState.shortcut) : configured
        } else if let marker = args.firstIndex(of: "--tabs") {
            for name in args.suffix(from: marker + 1) {
                let path = RepoManagerState.shortcut(URL(fileURLWithPath: name).standardizedFileURL.path)
                if !tabPaths.containsPath(path) { tabPaths.append(path) }
            }
        }
        if session.space == nil && tabPaths.isEmpty {
            for visit in session.visits.prefix(RepoManagerState.limit).reversed() {
                if !tabPaths.containsPath(visit.location.path) { tabPaths.append(visit.location.path) }
            }
        }
        rebuildSwitcher()
        if session.manager?.entries.isEmpty == false {
            // Let the first Work read proceed while AppKit prepares the
            // other mode's empty controls. This never reads a checkout.
            DispatchQueue.main.async { [weak self] in
                self?.managerView.prepareControls()
            }
        }
        if let folder = args.first, folder != "--tabs", !folder.hasPrefix("-psn_") {
            openFolder(URL(fileURLWithPath: folder).standardizedFileURL.path)
        } else if let manager = session.manager, let path = manager.viewing {
            openFolder(path)
        } else if session.manager != nil && tabPaths.isEmpty {
            showEmptyTabs()
        } else if let last = session.visits.first {
            open(Request(path: last.location.path, visit: last))
        } else if let first = tabPaths.first {
            openFolder(first)
        } else {
            finished()
        }
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        if executing || work.busy || overview.fetch.running || checkpoints.saving { return .terminateCancel }
        if !check && savePending { return confirmExit() ? .terminateNow : .terminateCancel }
        return .terminateNow
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    private func installMenus() {
        let main = NSMenu()
        let app = NSMenu()
        app.addItem(withTitle: "Quit Super Git", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        let file = NSMenu(title: "File")
        if Trial.demoRoot == nil {
            file.addItem(withTitle: "Open Folder…", action: #selector(chooseFolder), keyEquivalent: "o").target = self
        }
        file.addItem(withTitle: "Repo Manager…", action: #selector(editSpace as () -> Void), keyEquivalent: "M").target = self
        file.addItem(withTitle: "Open Tab…", action: #selector(chooseTab), keyEquivalent: "t").target = self
        file.addItem(withTitle: "Close Tab", action: #selector(closeCurrentTab), keyEquivalent: "w").target = self
        file.addItem(withTitle: "Reopen Closed Tab", action: #selector(reopenTab), keyEquivalent: "T").target = self
        file.addItem(withTitle: "Set Repository Alias…", action: #selector(aliasCurrentTab), keyEquivalent: "").target = self
        file.addItem(.separator())
        file.addItem(withTitle: "Previous Tab", action: #selector(previousTab), keyEquivalent: "{").target = self
        file.addItem(withTitle: "Next Tab", action: #selector(nextTab), keyEquivalent: "}").target = self
        file.addItem(withTitle: "Close Window", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "")
        let edit = NSMenu(title: "Edit")
        edit.addItem(withTitle: "Undo", action: Selector(("undo:")), keyEquivalent: "z")
        edit.addItem(withTitle: "Redo", action: Selector(("redo:")), keyEquivalent: "Z")
        edit.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        edit.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        edit.addItem(withTitle: "Toggle Changes", action: #selector(toggleChanges), keyEquivalent: "D").target = self
        edit.addItem(withTitle: "Edit Draft", action: #selector(editDraft), keyEquivalent: "d").target = self
        edit.addItem(withTitle: "Find in Log", action: #selector(find), keyEquivalent: "f").target = self
        edit.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        edit.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        for menu in [app, file, edit, historyMenu] {
            let item = NSMenuItem()
            main.addItem(item)
            item.submenu = menu
        }
        NSApp.mainMenu = main
        rebuildSwitcher()
    }

    // History commands previously went straight to separate controllers.
    // Route them through the owner of the active window so a Files shortcut
    // cannot mark a different commit in the background Work window.
    @objc private func menuReferences() {
        if filesViewer?.window.isKeyWindow != true { references.browse() }
    }

    @objc private func menuHistory() {
        if filesViewer?.window.isKeyWindow != true { past.browse() }
    }

    @objc private func menuMark() {
        if filesViewer?.window.isKeyWindow != true { links.mark() }
    }

    @objc private func menuLinks() {
        if filesViewer?.window.isKeyWindow != true { links.browse() }
    }

    private func rebuildSwitcher() {
        historyMenu.removeAllItems()
        historyMenu.addItem(withTitle: "Branches & Tags…", action: #selector(menuReferences),
                            keyEquivalent: "B").target = self
        historyMenu.addItem(withTitle: "Review Fetch for Open Tabs…", action: #selector(reviewFetch),
                            keyEquivalent: "").target = self
        historyMenu.addItem(withTitle: "Space Overview…", action: #selector(showOverview), keyEquivalent: "O").target = self
        historyMenu.addItem(withTitle: "Work History…", action: #selector(menuHistory), keyEquivalent: "y").target = self
        historyMenu.addItem(withTitle: "Mark or Link Commit", action: #selector(menuMark), keyEquivalent: "k").target = self
        historyMenu.addItem(withTitle: "Linked Work…", action: #selector(menuLinks), keyEquivalent: "K").target = self
        historyMenu.addItem(.separator())
        let targetLog = historyMenu.addItem(withTitle: "Show Target Log", action: #selector(returnToTarget), keyEquivalent: "t")
        targetLog.keyEquivalentModifierMask = [.command, .option]
        targetLog.target = self
        ui.panel.showLog.toolTip = "Show the work target’s HEAD history (⌥⌘T)"
        historyMenu.addItem(withTitle: "Continue Reading", action: #selector(continueReading), keyEquivalent: "l").target = self
        historyMenu.addItem(withTitle: "Reload", action: #selector(reload), keyEquivalent: "r").target = self
        historyMenu.addItem(.separator())
        ui.switcher.removeAllItems()
        ui.switcher.addItem(withTitle: "Switch Log")
        destinations.removeAll()
        func add(_ title: String, _ request: Request) {
            let index = destinations.count
            // History can include unopened siblings. Number keys belong
            // exclusively to the current visual tab order.
            let item = NSMenuItem(title: title, action: #selector(switchLog(_:)), keyEquivalent: "")
            item.tag = index
            item.target = self
            item.toolTip = request.path
            item.state = request.path == page?.path ? .on : .off
            historyMenu.addItem(item)
            ui.switcher.menu?.addItem(item.copy() as! NSMenuItem)
            destinations.append(request)
        }
        for visit in session.visits where session.manager?.isForgotten(visit.location.path) != true {
            let place = visit.location
            add(layoutState.title(for: place) + "    —    " + place.path, Request(path: place.path, visit: visit))
        }
        if let page {
            for tree in page.worktrees where !tree.bare && session.manager?.isForgotten(tree.path) != true && !destinations.contains(where: { $0.path == tree.path }) {
                // A tracked family's log picker only suggests members the
                // catalog can verify, even if a normal Git log lists others.
                if layoutState.tracking(page.location) != nil {
                    guard let entry = layoutState.entry(tree.path), entry.member != nil, entry.available else { continue }
                }
                let folder = URL(fileURLWithPath: tree.path).lastPathComponent
                let title = "\(folder)    ·    \(tree.branch ?? "Detached HEAD")    —    \(tree.path)"
                add(title, Request(path: tree.path, family: page.family))
            }
        }
        ui.switcher.isEnabled = !destinations.isEmpty
        rebuildTabs()
    }

    private func rebuildTabs() {
        let active = session.manager?.current
        ui.spaces.removeAllItems()
        ui.spaces.addItem(withTitle: "Open Tabs")
        for item in session.manager?.spaces ?? [] {
            let modified = item.id == active?.id && !item.paths.samePaths(tabPaths)
            let menu = NSMenuItem(title: item.name + (modified ? "  •" : ""), action: nil, keyEquivalent: "")
            menu.toolTip = modified ? "Temporary tab changes. Choose again to restore saved tabs." : item.name
            ui.spaces.menu?.addItem(menu)
        }
        if let i = session.manager?.spaces.firstIndex(where: { $0.id == active?.id }) {
            ui.spaces.selectItem(at: i + 1)
        } else {
            ui.spaces.selectItem(at: 0)
        }
        ui.spaces.toolTip = "Switch spaces. A dot marks temporary changes. Use Repo Manager to update a saved space."
        let titles = tabLabels()
        let width = CGFloat(titles.count) * WorkTabs.slotWidth
        ui.tabsWidth.constant = width
        ui.tabs.segmentCount = titles.count
        ui.tabs.isHidden = titles.isEmpty
        ui.tabs.setFrameSize(NSSize(width: width, height: 26))
        for (index, title) in titles.enumerated() {
            let path = tabPaths[index]
            let missing = session.manager?.entry(path)?.available == false || !FileManager.default.fileExists(atPath: path)
            let identity = tabLocation(path).map { place in
                let alias = layoutState.alias(for: place).map { $0 + "    ·    " } ?? ""
                let id = place.canAlias ? "    ·    " + place.shortIdentity : ""
                return alias + place.title + id + "\n"
            } ?? ""
            ui.tabs.setLabel((missing ? "⚠ " : "") + title, forSegment: index)
            ui.tabs.setToolTip((missing ? "Unavailable · " : "") + identity + path, forSegment: index)
            ui.tabs.setWidth(WorkTabs.slotWidth, forSegment: index)
        }
        let viewed = page?.path ?? requestedPath ?? session.manager?.viewing
        let selected = viewed.flatMap { tabPaths.indexOfPath($0) } ?? -1
        ui.tabs.selectedSegment = selected
        if selected >= 0 {
            ui.tabs.scrollToVisible(NSRect(x: CGFloat(selected) * WorkTabs.slotWidth, y: 0,
                                           width: WorkTabs.slotWidth, height: 26))
        }
        ui.panel.targetHeading.stringValue = targetHeading
        ui.panel.targetHeading.textColor = outside ? .systemOrange : .systemTeal
        ui.panel.targetHeading.toolTip = outside ? "The work target stays pinned to " + (session.target?.path ?? "") : nil
        controls()
    }

    private var outside: Bool { targetHeading != "WORK TARGET" }

    private var targetHeading: String {
        if let path = session.target?.path {
            if let saved = session.manager?.current, !saved.paths.containsPath(path) {
                return "WORK TARGET · OUTSIDE SPACE"
            }
            if !tabPaths.containsPath(path) { return "WORK TARGET · OUTSIDE TABS" }
        }
        return "WORK TARGET"
    }

    private var layoutState: RepoManagerState {
        if let current = session.manager { return current }
        return RepoManagerState(viewing: page?.path ?? requestedPath ?? session.visits.first?.location.path)
    }

    private func persistLayout(_ state: RepoManagerState, tabs: [String]) throws {
        // Publish the layout and the current draft in one atomic session save.
        guard savingEnabled, !ui.panel.message.hasMarkedText() else {
            throw ReaderError(message: "Finish editing before changing tabs.")
        }
        try state.validate(tabs: tabs)
        var updated = session
        updated.manager = state
        updated.space = tabs
        try updated.save()
        if session.manager?.active != state.active { closedTabs.removeAll() }
        closedTabs.removeAll { tabs.containsPath($0.path) || state.isForgotten($0.path) }
        session = updated
        sessionSaved()
        tabPaths = tabs
    }

    private func navigate(_ state: RepoManagerState, tabs: [String]) {
        do {
            try persistLayout(state, tabs: tabs)
            closedTabs.removeAll()
            showLayout()
        } catch {
            rebuildTabs()
            ui.showStatus("Could not change tabs. " + error.localizedDescription, warning: true)
            finished()
        }
    }

    private func showLayout() {
        if let path = session.manager?.viewing {
            openFolder(path)
        } else {
            showEmptyTabs()
        }
    }

    private func showEmptyTabs() {
        closeChanges()
        requestedPath = nil
        generation += 1
        paging.reset()
        primary = nil
        secondary = nil
        ui.search.stringValue = ""
        ui.combined.state = .off
        ui.history.cues.invalidate()
        checkpoints.reset()
        references.reset(nil)
        links.select(nil)
        resetSelection = resetSelection || ui.history.table.numberOfSelectedRows > 1
        ui.history.display([], graph: true)
        ui.showDetails(nil)
        ui.viewing.stringValue = "Open a Git folder"
        ui.viewing.toolTip = nil
        ui.window.title = ui.title
        ui.showStatus("Choose a folder with ⌘O or open Repo Manager.")
        rebuildSwitcher()
        guard let target = session.target else { finished(); return }
        refreshEditor(target)
    }

    private func refreshEditor(_ target: Location) {
        let ticket = generation
        loading = true
        controls()
        let catalog = session.manager
        DispatchQueue.global(qos: .userInitiated).async {
            var request = Request(path: target.path, visit: Visit(location: target))
            request.metadataOnly = true
            request.includeChanges = true
            let verified = try? { () throws -> Page in
                try catalog?.verifyStored(target.path)
                let fresh = try request.read()
                try catalog?.verifyStored(target.path)
                return fresh
            }()
            DispatchQueue.main.async {
                guard ticket == self.generation else { return }
                self.loading = false
                self.displayTarget(verified)
                if self.ui.changes.visible && self.secondary != nil, let verified {
                    self.showCombinedTitle(verified.location)
                }
                self.controls()
                self.finished()
            }
        }
    }

    @objc private func switchSpace() {
        guard ui.spaces.isEnabled else { return }
        var state = layoutState
        let i = ui.spaces.indexOfSelectedItem - 1
        if i < 0 {
            // Detach the current layout so subsequent edits stay temporary.
            state.active = nil
            navigate(state, tabs: tabPaths)
        } else if state.spaces.indices.contains(i) {
            let space = state.spaces[i]
            state.active = space.id
            state.remember(space.destination)
            navigate(state, tabs: space.paths)
        }
    }

    private func reorderTab(from: Int, to: Int) {
        guard ui.tabs.canReorder, from != to, tabPaths.indices.contains(from),
              tabPaths.indices.contains(to) else { return }
        var updated = tabPaths
        updated.insert(updated.remove(at: from), at: to)
        do {
            // Do not reopen the log. Reordering a shortcut must preserve
            // its transient selection, search and the active work target.
            try persistLayout(layoutState, tabs: updated)
            rebuildTabs()
        } catch {
            ui.showStatus("Cannot reorder tabs. " + error.localizedDescription, warning: true)
        }
    }

    @objc private func chooseTab() {
        guard ui.addTab.isEnabled, navigationReady else { return }
        let layout = layoutState
        var entries = layout.entries
        for visit in session.visits where !layout.isForgotten(visit.location.path) &&
            !entries.contains(where: { $0.location.path.utf8.elementsEqual(visit.location.path.utf8) }) {
            let location = visit.location
            entries.append(RepoEntry(location: location, main: location.gitDir == location.path + "/.git",
                                     available: FileManager.default.fileExists(atPath: location.path)))
        }
        let picker = TabChooser(entries: entries, tabs: tabPaths, viewing: requestedPath, manager: layout,
                                onOpen: { [weak self] path in
            guard let self else { return }
            self.closeTabChooser()
            if let viewed = self.page, viewed.path.utf8.elementsEqual(path.utf8) {
                self.finished()
                return
            }
            // A cached shortcut can disappear while the chooser is open.
            // Keep the original search and selection until Git confirms it.
            let prior = self.session.visits.first { $0.location.path.utf8.elementsEqual(path.utf8) }
            let saved = prior ?? self.session.manager?.entry(path).map { Visit(location: $0.location) }
            self.open(Request(path: path, visit: saved), origin: .tabPicker)
        }, onManager: { [weak self] in
            self?.closeTabChooser()
            self?.editSpace()
        }, onCancel: { [weak self] in
            self?.closeTabChooser()
            self?.finished()
        })
        tabChooser = picker
        if check {
            let window = NSWindow(contentRect: picker.view.frame, styleMask: .titled, backing: .buffered, defer: false)
            window.contentView = picker.view
            tabPreview = window
        } else {
            let popover = NSPopover()
            let controller = NSViewController()
            controller.view = picker.view
            popover.contentViewController = controller
            popover.contentSize = picker.view.frame.size
            popover.behavior = .transient
            popover.delegate = self
            tabPopover = popover
            popover.show(relativeTo: ui.addTab.bounds, of: ui.addTab, preferredEdge: .maxY)
        }
        picker.view.window?.makeFirstResponder(picker.search)
        finished()
    }

    private func closeTabChooser() {
        tabPreview = nil
        tabPopover?.delegate = nil
        tabPopover?.close()
        tabPopover = nil
        tabChooser = nil
    }

    func popoverDidClose(_ notification: Notification) {
        if notification.object as? NSPopover === tabPopover { closeTabChooser() }
    }

    @objc private func closeCurrentTab() {
        // The modeless snapshot must not close the tab behind it.
        if let viewer = filesViewer, viewer.window.isKeyWindow {
            viewer.window.performClose(nil)
            return
        }
        closeTab(at: ui.tabs.selectedSegment)
    }

    @objc private func selectTab() {
        let index = ui.tabs.selectedSegment
        guard tabPaths.indices.contains(index), aliasEditor == nil else { return }
        if composing { rebuildTabs(); return }
        if page?.path.utf8.elementsEqual(tabPaths[index].utf8) == true && !loading {
            closeChanges()
            finished()
            return
        }
        openFolder(tabPaths[index])
    }

    @objc private func chooseFolder() {
        guard spacePicker == nil, navigationReady, !loading else { return }
        guard !checkpoints.active, references.picker == nil, cueSheet == nil, !overview.active else { return }
        guard Trial.demoRoot == nil else { return }
        let dialog = NSOpenPanel()
        dialog.canChooseDirectories = true
        dialog.canChooseFiles = false
        dialog.allowsMultipleSelection = false
        if let page {
            dialog.directoryURL = URL(fileURLWithPath: page.path).deletingLastPathComponent()
        }
        dialog.resolvesAliases = false
        dialog.prompt = "Open Log"
        dialog.message = "Choose a Git checkout, or a parent folder to find repositories."
        dialog.beginSheetModal(for: ui.window) { [weak self] result in
            if result == .OK, let path = dialog.url?.path { self?.openSelectedFolder(path) }
        }
    }

    func openSelectedFolder(_ path: String) {
        guard Trial.demoRoot == nil, navigationReady, !loading else { return }
        open(folderRequest(path), origin: .folderPicker)
    }

    private func explainFolder(_ path: String, error: Error) {
        // Git diagnostics can include credentials, arguments or arbitrary
        // repository content. Only expose the reader's fixed description.
        let diagnostic = (error as? ReaderError)?.diagnostic ??
            "The selected checkout or its history could not be verified. Your saved paths were kept."
        let issue = error as? FolderIssue ?? .checkout(diagnostic)
        let sheet = OpenFolderSheet(path: path, issue: issue) { [weak self] choice in
            guard let self else { return }
            self.folderIssue = nil
            self.controls()
            switch choice {
            case .search(let root): self.editSpace(search: root)
            case .another: self.chooseFolder()
            case .cancel: self.finished()
            }
        }
        folderIssue = sheet
        if !check { sheet.present(on: ui.window) }
        finished()
    }

    func openFolder(_ path: String) {
        open(folderRequest(path))
    }

    private func folderRequest(_ path: String) -> Request {
        let visit = session.visits.first { $0.location.path.utf8.elementsEqual(path.utf8) }
        let registered = session.manager?.entry(path)?.location
        let saved = visit ?? registered.map { Visit(location: $0) }
        return Request(path: path, visit: saved)
    }

    @objc private func switchLog(_ sender: NSMenuItem) {
        guard destinations.indices.contains(sender.tag) else { return }
        let destination = destinations[sender.tag]
        // A menu can outlive dozens of selections in the current table.
        if destination.gitDir != nil {
            openFolder(destination.path)
        } else {
            open(destination)
        }
    }

    @objc private func reload() {
        if ui.changes.visible { refreshChanges(); return }
        if let path = requestedPath { openFolder(path) }
        else if tabPaths.isEmpty, let target = session.target, !loading { refreshEditor(target) }
    }

    @objc private func returnToTarget() {
        guard let target = session.target else { return }
        let visit = session.visits.first { $0.location.sameWorktree(as: target) }
        open(Request(path: target.path, visit: visit ?? Visit(location: target)), forceHead: true)
    }

    @objc private func pinViewed() {
        guard !checkpoints.active, let page, !references.active, !loading, secondary == nil else { return }
        // Recheck the worktree before assigning the editor to a new location.
        open(Request(path: page.path, visit: session.visits.first), pinOnSuccess: true)
    }

    private func checkoutTitle(_ place: Location) -> String {
        // A folder opened from the command line can share its name with
        // another tab before either checkout is registered in Manager.
        let siblings = tabPaths.filter { URL(fileURLWithPath: $0).lastPathComponent == place.folder }
        guard siblings.count > 1 else { return layoutState.title(for: place) }
        let parent = URL(fileURLWithPath: place.path).deletingLastPathComponent().lastPathComponent
        let matches = siblings.filter { URL(fileURLWithPath: $0).deletingLastPathComponent().lastPathComponent == parent }
        let name = matches.count > 1 ? place.shortIdentity : parent + "/" + place.folder
        return (layoutState.alias(for: place).map { $0 + "    ·    " } ?? "") + name + "    ·    " + place.branch
    }

    private func displayTarget(_ verified: Page?) {
        // Upgrade the pin only after a fresh read. An old draft keeps its
        // original evidence and must be reviewed separately before use.
        if let location = verified?.location, let prior = session.target,
           prior.memberId == nil, prior.sameWorktree(as: location) {
            session.target = location
        }
        verifiedTarget = verified
        links.lastCommit(nil)
        guard let pin = session.target else { return }
        ui.target.stringValue = verified.map { checkoutTitle($0.location) } ?? "Unavailable  ·  " + checkoutTitle(pin)
        if let viewed = page?.location {
            ui.viewing.stringValue = checkoutTitle(viewed)
            if let place = verified?.location, !viewed.sameWorktree(as: place),
               ui.viewing.stringValue == ui.target.stringValue {
                ui.viewing.stringValue += "    " + viewed.shortIdentity
                ui.target.stringValue += "    " + place.shortIdentity
            }
        }
        if references.active { references.display() }
        ui.target.toolTip = pin.path + "\n" + pin.family
        if ui.changes.visible { ui.changes.bind(verified, pinned: pin) }
        ui.panel.present(verified, pinned: pin, existing: session.draft(for: pin), draftEnabled: savingEnabled)
        if let last = session.lastCommit, session.lastTarget?.sameWorktree(as: pin) == true,
           verified?.head == last.commit,
           verified?.branch == last.branch, ui.panel.notice.stringValue.isEmpty {
            ui.panel.notice.stringValue = "Committed locally  ·  " + last.commit.prefix(12)
            ui.panel.notice.toolTip = last.commit
            ui.panel.notice.textColor = .systemGreen
            links.lastCommit(LinkEndpoint(location: pin, sha: last.commit))
        }
    }

    private func controls() {
        let different = session.target.map { page?.location.sameWorktree(as: $0) == false } ?? false
        ui.tabs.isEnabled = !checkpoints.active
        ui.open.isEnabled = Trial.demoRoot == nil && !checkpoints.active && !loading
        ui.panel.showLog.isEnabled = !checkpoints.active && verifiedTarget != nil
        ui.pin.isEnabled = !checkpoints.active && different && secondary == nil && !loading && !references.active
        ui.combined.isEnabled = !checkpoints.active && different && verifiedTarget != nil && !loading && !references.active
        let joining = ui.combined.state == .on && secondary == nil
        ui.search.isEnabled = !checkpoints.active && page != nil && !joining && references.picker == nil &&
            (!references.active || (!loading && references.log?.error.isEmpty == true)) && (!loading || !ui.history.entries.isEmpty || !query.isEmpty)
        let available = aliasEditor == nil && savingEnabled && !checkpoints.active && cueSheet == nil && references.picker == nil && !loading &&
            !reviewing && !executing && work.dashboard == nil && !overview.active && !past.active
        checkpoints.interactive = available && commitSheet == nil && spacePicker == nil && links.sheet == nil
        ui.refs.enable(!ui.changes.visible && available && commitSheet == nil && spacePicker == nil && links.sheet == nil && page != nil)
        ui.past.isEnabled = available && commitSheet == nil && spacePicker == nil
        ui.history.cues.configure.isEnabled = available && commitSheet == nil && spacePicker == nil
        ui.history.cues.interactive = ui.history.cues.configure.isEnabled && links.sheet == nil
        ui.overview.isEnabled = ui.past.isEnabled && !tabPaths.isEmpty
        ui.fetch.isEnabled = ui.overview.isEnabled && links.sheet == nil
        updateFilesMenu()
        ui.fetch.toolTip = tabPaths.isEmpty ? "Open a worktree tab before reviewing a fetch." :
            "Review upstreams for \(tabPaths.count) Open Tabs. No remote contact until you approve."
        ui.inspect.isEnabled = ui.past.isEnabled && ui.history.table.numberOfSelectedRows == 1
        logCopy.update(enabled: ui.past.isEnabled && links.sheet == nil)
        ui.work.isEnabled = available && commitSheet == nil && spacePicker == nil
        let canChange = available && spacePicker == nil && commitSheet == nil && links.sheet == nil
        ui.panel.changesButton.isEnabled = canChange && session.target != nil
        ui.changes.refresh.isEnabled = canChange && ui.changes.visible
        ui.modes.isEnabled = canChange
        // A user can change their mind during a local lookup. The generation
        // check in open() rejects late pages without granting any write.
        let switching = loading && (primary == nil || paging.task != nil) && savingEnabled && !reviewing && !executing &&
            !checkpoints.active && !overview.active && !past.active && work.dashboard == nil &&
            links.sheet == nil && spacePicker == nil && commitSheet == nil && cueSheet == nil &&
            references.picker == nil
        ui.spaces.isEnabled = (canChange || switching) && !(session.manager?.spaces.isEmpty ?? true)
        ui.addTab.isEnabled = canChange
        ui.tabs.canSelectByNumber = canChange || switching
        ui.tabs.canReorder = canChange && tabPaths.count > 1
        ui.tabs.canClose = canChange && !tabPaths.isEmpty
        ui.tabs.canReopen = canChange && !closedTabs.isEmpty && tabPaths.count < RepoManagerState.limit
        ui.history.columnsButton.isEnabled = canChange && !ui.changes.visible
        paging.update(enabled: canChange, single: canJump, more: hasMore, search: !query.isEmpty, capped: capped)
        ui.closeTab.isEnabled = canChange && tabPaths.indices.contains(ui.tabs.selectedSegment)
        let uncertain = verifiedTarget.map { work.unresolved($0.location) } ?? false
        ui.panel.reviewHead.isEnabled = canChange && !uncertain && !ui.panel.reviewHead.isHidden && ui.panel.needsHeadReview
        let ready = available && !uncertain && verifiedTarget?.changes != nil && !ui.panel.needsHeadReview
        let needsStage = ui.panel.draft?.workingPaths.isEmpty == false
        links.enable(!ui.changes.visible && available && commitSheet == nil && spacePicker == nil)
        ui.panel.stage.isEnabled = ready && needsStage
        ui.panel.review.isEnabled = ready && !needsStage
    }

    private func beginViewing(_ source: Request) {
        closeChanges()
        requestedPath = source.path
        paging.reset()
        primary = nil
        checkpoints.reset()
        references.reset(nil)
        secondary = nil
        ui.combined.state = .off
        ui.search.stringValue = ""
        controls()
        links.select(nil)
        ui.history.cues.invalidate()
        resetSelection = resetSelection || ui.history.table.numberOfSelectedRows > 1
        ui.history.display([], graph: true)
        ui.showDetails(nil)
        // Publish the destination after clearing the old page, before the
        // first async hop. A shared checkout may occupy a different index.
        let folder = URL(fileURLWithPath: source.path).lastPathComponent
        if let state = session.manager, let item = state.entry(source.path) {
            ui.viewing.stringValue = state.title(for: item.location)
        } else {
            ui.viewing.stringValue = folder
        }
        ui.window.title = ui.title + "  ·  " + ui.viewing.stringValue + "  ·  Loading"
        ui.viewing.toolTip = source.path
        ui.showStatus("Reading history…")
        rebuildTabs()
    }

    // An existing tab owns its unavailable state. A proposed tab or
    // folder has no right to replace the current view until verified.
    private enum OpenOrigin { case navigation, tabPicker, folderPicker }

    private func open(_ source: Request, pinOnSuccess: Bool = false, forceHead: Bool = false,
                      destination: LinkEndpoint? = nil, origin: OpenOrigin = .navigation, reopeningAt: Int? = nil) {
        guard aliasEditor == nil else { return }
        guard !checkpoints.active, references.picker == nil, cueSheet == nil, !overview.active, !past.active, work.dashboard == nil, commitSheet == nil, spacePicker == nil, links.sheet == nil, !executing else { return }
        guard tabPaths.count < RepoManagerState.limit || tabPaths.containsPath(source.path) else {
            ui.showStatus("Close a tab before opening another folder (32 tabs maximum).", warning: true)
            finished()
            return
        }
        if tabChooser != nil { closeTabChooser() }
        // A previous lookup must never replace a newer navigation choice.
        generation += 1
        let ticket = generation
        loading = true
        if origin == .navigation {
            beginViewing(source)
        } else {
            controls()
            if origin == .tabPicker { ui.showStatus("Verifying the selected tab…") }
        }
        let target = session.target
        let catalog = session.manager
        let registered = catalog?.entries ?? []
        // A saved named history needs checkout identity, never a speculative
        // page of HEAD commits. A real HEAD request still restores its cursor.
        let savedScope = session.refHistory?.first { $0.location.path.utf8.elementsEqual(source.path.utf8) }?.current
        let scopeOnly = openAllOnLaunch || destination?.scope != nil ||
            (!pinOnSuccess && !forceHead && destination == nil && savedScope != nil && source.gitDir != nil)
        DispatchQueue.global(qos: .userInitiated).async {
            func checkScope(_ path: String) throws { try catalog?.verifyStored(path) }
            var request = source
            request.metadataOnly = scopeOnly
            request.includeChanges = target == nil || pinOnSuccess || target?.path == source.path
            let result = Result { () throws -> Page in
                let picked = origin == .folderPicker ? try FolderIssue.inspect(request) : nil
                try checkScope(picked?.path ?? request.path)
                if let picked { request.expectedCheckout = picked.path }
                let viewed = try request.read()
                // A broken checkout inside another repository must not
                // silently open the parent that Git happened to locate.
                if let picked {
                    guard picked.path.utf8.elementsEqual(viewed.path.utf8),
                          (try? FolderIssue.inspect(request)) == picked else {
                        throw FolderIssue.checkout("The selected checkout changed during verification.")
                    }
                }
                if !request.path.utf8.elementsEqual(viewed.path.utf8) { try checkScope(viewed.path) }
                // A menu, subfolder or symlink can resolve to a registered
                // path even if the original request did not name it directly.
                for entry in registered where !entry.location.gitDir.isEmpty &&
                    entry.location.path.utf8.elementsEqual(viewed.path.utf8) {
                    guard viewed.location.sameWorktree(as: entry.location) else {
                        throw ReaderError(message: "Repository identity changed. Saved tabs were kept.")
                    }
                }
                return viewed
            }
            var verified: Page?
            let opened = try? result.get()
            if let viewed = opened, pinOnSuccess || target == nil ||
                (request.includeChanges && target?.sameWorktree(as: viewed.location) == true) {
                verified = viewed
            } else if let target, origin == .navigation || opened != nil {
                var lookup = Request(path: target.path, visit: Visit(location: target))
                lookup.metadataOnly = true
                lookup.includeChanges = true
                if (try? checkScope(target.path)) != nil { verified = try? lookup.read() }
            }
            DispatchQueue.main.async { [verified] in
                guard ticket == self.generation else { return }
                switch result {
                case .success(let page):
                    // Resolve aliases and subfolders before restoring a saved SHA.
                    if source.gitDir == nil, let prior = self.session.visits.first(where: {
                        $0.location.sameWorktree(as: page.location) && $0.selection != nil
                    }) {
                        self.open(Request(path: page.path, visit: prior), forceHead: forceHead, destination: destination,
                                  origin: origin, reopeningAt: reopeningAt)
                        return
                    }
                    if origin != .navigation { self.beginViewing(source) }
                    self.requestedPath = page.path
                    // Explicit shortcut paths can arrive in decomposed macOS
                    // spelling. Only the verified reader can canonicalize them.
                    if source.gitDir == nil, let i = self.tabPaths.indexOfPath(source.path),
                       !source.path.utf8.elementsEqual(page.path.utf8) {
                        if self.tabPaths.containsPath(page.path) { self.tabPaths.remove(at: i) }
                        else { self.tabPaths[i] = page.path }
                    }
                    if !self.tabPaths.containsPath(page.path) && self.tabPaths.count < RepoManagerState.limit {
                        let slot = min(reopeningAt ?? self.tabPaths.count, self.tabPaths.count)
                        self.tabPaths.insert(page.path, at: slot)
                    }
                    self.closedTabs.removeAll { $0.path.utf8.elementsEqual(page.path.utf8) }
                    if self.session.manager?.isForgotten(page.path) == true {
                        // Opening a forgotten folder explicitly is registration
                        // intent. An automatic sibling lookup never clears it.
                        self.session.manager?.forgotten?.removeAll { $0.path.utf8.elementsEqual(page.path.utf8) }
                    }
                    self.session.space = self.tabPaths
                    self.session.manager?.remember(page.path)
                    if let i = self.session.manager?.entries.firstIndex(where: {
                        $0.location.path.utf8.elementsEqual(page.path.utf8)
                    }) {
                        self.session.manager?.entries[i].available = true
                        self.session.manager?.entries[i].location = page.location
                    }
                    self.primary = Timeline(page)
                    self.ui.viewing.toolTip = page.path + "\n" + page.family
                    let heading = self.checkoutTitle(page.location)
                    self.ui.window.title = self.ui.title + "  ·  " + heading
                    self.session.show(Visit(location: page.location, selection: source.selection))
                    if pinOnSuccess { self.session.target = page.location }
                    self.displayTarget(verified)
                    self.rebuildSwitcher()
                    self.references.reset(page)
                    let remembered = self.session.currentRef(page.location)
                    let scope = self.openAllOnLaunch ? RefScope.all : destination?.scope ?? remembered
                    self.openAllOnLaunch = false
                    if !forceHead, let scope {
                        self.showReference(scope, selected: destination?.sha)
                    } else {
                        if forceHead { self.session.remember(nil, in: page.location) }
                        self.references.catalog()
                        self.restore(source.selection, available: page.selectionAvailable)
                    }
                case .failure(let error):
                    if origin != .navigation {
                        self.loading = false
                        self.controls()
                        if origin == .folderPicker {
                            self.explainFolder(source.path, error: error)
                            return
                        }
                        self.ui.showStatus("Tab not opened. " + error.localizedDescription, warning: true)
                        self.finished()
                        return
                    }
                    if self.tabPaths.containsPath(source.path), self.session.manager != nil {
                        self.session.manager?.remember(source.path)
                        if let i = self.session.manager?.entries.firstIndex(where: {
                            $0.location.path.utf8.elementsEqual(source.path.utf8)
                        }) {
                            self.session.manager?.entries[i].available = false
                        }
                        self.save()
                    }
                    self.displayTarget(verified)
                    self.ui.window.title = self.ui.title + "  ·  Log unavailable"
                    self.rebuildSwitcher()
                    if !FileManager.default.fileExists(atPath: source.path) {
                        self.failed(ReaderError(message: "Folder missing. Reconnect it or choose Open Folder."))
                    } else {
                        self.failed(error)
                    }
                }
            }
        }
    }

    private func restore(_ sha: String?, available: Bool) {
        guard let primary else { return }
        if let sha, available, !primary.commits.contains(where: { $0.sha == sha }),
           let request = primary.nextRequest() {
            // Keep nearby bookmarks in their original scrolling context.
            // Deeper bookmarks need one compact walk, not thousands of readers.
            if primary.commits.count >= 200 || primary.page.next?.nextSha != sha {
                seek(.selection(sha))
                return
            }
            ui.showStatus("Locating saved commit…")
            read([request]) { pages in
                do { try self.primary?.validateContinuation(pages[0]) }
                catch { self.failed(error); return }
                self.primary?.append(pages[0])
                self.restore(sha, available: true)
            }
            return
        }
        loading = false
        controls()
        render()
        if ui.history.table.selectedRow < 0 { save() }
        focusHistoryUnlessEditing()
        finished()
    }

    @objc private func toggleCombined() {
        guard !checkpoints.active, !references.active, !loading, let target = verifiedTarget else { return }
        if ui.combined.state == .off {
            secondary = nil
            if let location = page?.location {
                ui.viewing.stringValue = checkoutTitle(location)
                ui.window.title = ui.title + "  ·  " + ui.viewing.stringValue
            }
            searchChanged()
            return
        }
        let request = Request(path: target.path, visit: Visit(location: target.location))
        read([request]) { pages in
            self.secondary = Timeline(pages[0])
            self.loading = false
            self.showCombinedTitle(target.location)
            self.searchChanged()
        }
    }

    private func showCombinedTitle(_ target: Location) {
        guard let viewed = page?.location else { return }
        let name = layoutState.sourceLabel(for: viewed, comparedTo: target)
        let other = layoutState.sourceLabel(for: target, comparedTo: viewed)
        ui.viewing.stringValue = "\(name)  +  \(other)"
        ui.window.title = ui.title + "  ·  " + ui.viewing.stringValue
    }

    @objc private func editDraft() {
        guard spacePicker == nil, navigationReady else { return }
        guard !checkpoints.active, references.picker == nil, cueSheet == nil, !overview.active else { return }
        if ui.panel.message.isEditable { ui.window.makeFirstResponder(ui.panel.message) }
    }

    @objc private func find() {
        guard aliasEditor == nil, tabChooser == nil, !composing else { return }
        if let picker = spacePicker {
            guard picker.discovery == nil, picker.familyReview == nil, picker.review == nil, picker.aliasEditor == nil else { return }
            ui.window.makeFirstResponder(picker.repositories.search)
            return
        }
        if checkpoints.active || overview.fetch.active || cueSheet != nil || references.picker != nil { return }
        if let panel = overview.panel {
            panel.window.makeFirstResponder(panel.search)
            return
        }
        if ui.changes.visible {
            if ui.panel.filter.isEnabled { ui.window.makeFirstResponder(ui.panel.filter) }
        } else if ui.search.isEnabled { ui.window.makeFirstResponder(ui.search) }
    }

    @objc private func searchChanged() {
        // A field editor can still deliver a delayed change as its view
        // leaves the window. Never run that search over the next worktree.
        guard !ui.changes.visible, spacePicker == nil, aliasEditor == nil, !composing,
              !checkpoints.active, primary != nil, !(loading && !ui.search.isEnabled) else { return }
        generation += 1
        loading = false
        controls()
        render()
        searchOlder(remaining: 10)
    }

    private func searchOlder(remaining: Int) {
        // A sparse query may leave no rows to scroll. Keep a finite
        // automatic budget and allow an explicit continuation with ⌘L.
        if !query.isEmpty, remaining > 0, hasMore, !capped, ui.history.entries.count < 100 {
            advance(searchBudget: remaining - 1)
        } else {
            finished()
        }
    }

    @objc private func continueReading() { navigateHistory(.resume) }

    private func advance(searchBudget: Int) {
        guard !loading, hasMore, !capped else { return }
        if visibleWindow != nil {
            seek(.forward(append: true))
            return
        }
        if references.active {
            readReference(first: false, searchBudget: searchBudget)
            return
        }
        let first = primary?.nextRequest()
        let second = secondary?.nextRequest()
        ui.showStatus(query.isEmpty ? "Loading older commits…" : "Searching older commits…")
        read([first, second].compactMap { $0 }) { pages in
            // Validate both sources before publishing either half of a
            // combined page. One stale response invalidates this batch.
            do {
                if first != nil { try self.primary?.validateContinuation(pages[0]) }
                if second != nil, let last = pages.last { try self.secondary?.validateContinuation(last) }
            } catch {
                self.failed(error)
                return
            }
            if first != nil { self.primary?.append(pages[0]) }
            if second != nil, let last = pages.last { self.secondary?.append(last) }
            self.loading = false
            self.controls()
            self.render(extending: true)
            self.searchOlder(remaining: searchBudget)
        }
    }

    private func read(_ requests: [Request], then apply: @escaping ([Page]) -> Void) {
        let ticket = generation
        let control = requests.contains { $0.cursor != nil } ? paging.begin() : nil
        loading = true
        controls()
        let catalog = session.manager
        LogPaging.reads.async {
            let result = Result {
                // A Git cursor cannot vouch for the parent directory or
                // settings approved during discovery. Recheck every source
                // after the slowest read, before publishing a combined page.
                let pages = try requests.map { request in
                    if control?.stopped == true { throw ReaderError(message: "History lookup stopped.") }
                    try catalog?.verifyStored(request.path)
                    return try request.read(control: control)
                }
                for (request, page) in zip(requests, pages) {
                    try catalog?.verifyStored(request.path)
                    guard catalog?.entry(request.path)?.location.sameWorktree(as: page.location) != false else {
                        throw ReaderError(message: "Checkout identity changed. Reopen the log.")
                    }
                }
                return pages
            }
            DispatchQueue.main.async {
                guard self.generation == ticket else { return }
                self.paging.finish()
                if control?.stopped == true {
                    self.failed(ReaderError(message: "Page read stopped. Retry with ⌘L."))
                    return
                }
                switch result {
                case .success(let pages): apply(pages)
                case .failure(let error): self.failed(error)
                }
            }
        }
    }

    private func render(extending: Bool = false) {
        guard let primary else { return }
        let previous = ui.history.selection
        let anchor = extending ? ui.history.captureViewport() : nil
        #if UI_TESTS
        beforeAppend = anchor
        #endif
        let keep = extending ? Set(previous.map(\.rowKey)) : []
        let keepEmpty = extending && !ui.history.entries.isEmpty && previous.isEmpty
        if !extending && previous.count > 1 { resetSelection = true }
        let rows = logRows(primary)
        links.select(nil)
        ui.history.display(rows, graph: !exploring, initialLanes: visibleWindow?.lanes ?? [])
        showLogCues()
        let headScope = RefScope(kind: "head", snapshot: primary.page.snapshot)
        checkpoints.display(page: primary.page, scope: references.log?.scope ?? headScope,
                            combined: secondary != nil, filtered: !query.isEmpty, hasMore: hasMore && !capped)
        ui.showDetails(nil)
        // A combined page may insert rows between earlier results. Never
        // restore a multi-selection by index or by SHA alone.
        let step = paging.stepFrom
        paging.stepFrom = nil
        if keepEmpty {
            ui.history.restoreViewport(anchor)
            count()
            return
        }
        if !keep.isEmpty {
            let indexes = IndexSet(rows.indices.filter { keep.contains(rows[$0].rowKey) })
            guard indexes.count == keep.count else {
                ui.showStatus("Selection cleared. A worktree or commit left this view.", warning: true)
                return
            }
            // A queued Down belongs only to the same single selection.
            // Ordinary appends preserve the visible document, even when
            // the selected commits are nowhere near the current viewport.
            if let step, keep.count == 1, keep.contains(step), let index = indexes.first, rows.indices.contains(index + 1) {
                ui.history.table.selectRowIndexes([index + 1], byExtendingSelection: false)
                ui.history.restoreViewport(anchor)
                ui.history.table.scrollRowToVisible(index + 1)
            } else {
                ui.history.table.selectRowIndexes(indexes, byExtendingSelection: false)
                ui.history.restoreViewport(anchor)
            }
            return
        }
        let saved = references.active ? references.log?.selected : session.visits.first?.selection
        if !exploring, let saved {
            guard let index = rows.firstIndex(where: { $0.commit.sha == saved }) else {
                let scope = references.log?.scope.title ?? "HEAD"
                ui.showStatus("Saved commit \(saved) unavailable in this \(scope) history. Select a commit.", warning: true)
                return
            }
            select(index)
        } else if !rows.isEmpty {
            select(0)
        } else if !query.isEmpty {
            if capped && hasMore { ui.showStatus("No matches in the first \(LogPaging.rowLimit) rows. Choose a narrower scope.") }
            else { ui.showStatus(hasMore ? "No matches in loaded history. Continue Search with ⌘L." : "No matching commits.") }
        } else {
            ui.showStatus("No commits yet on this branch.")
        }
    }

    private func select(_ index: Int) {
        let table = ui.history.table
        table.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
        if index > 0 {
            // A reused table can still be clamped to the old page's bottom
            // edge. Lay out the appended rows before centering a restored SHA.
            table.layoutSubtreeIfNeeded()
            let y = table.rect(ofRow: index).midY - table.visibleRect.height / 2
            if y > 0 {
                table.scroll(NSPoint(x: 0, y: y))
            } else {
                // The native header sits above row zero and has a negative
                // scroll origin. Keep a new commit visible above a saved row.
                table.scrollRowToVisible(0)
            }
        }
        table.scrollRowToVisible(index)
    }

    private func selectedGroup(_ rows: [LogEntry]) {
        // The stored cursor is the last deliberate single commit. A group
        // cannot become the source of a patch, a work target or a link.
        ui.inspect.isEnabled = false
        updateFilesMenu()
        logCopy.update(enabled: ui.past.isEnabled && links.sheet == nil)
        links.select(nil)
        ui.showDetails(nil)
        let groups = Dictionary(grouping: rows) { Data($0.source.path.utf8) }
        let locations = groups.values.compactMap { group -> String? in
            guard let first = group.first else { return nil }
            return "\(first.label) (\(group.count))"
        }.sorted()
        ui.subject.stringValue = "\(rows.count) commits selected"
        ui.details.stringValue = locations.joined(separator: "    ·    ")
        ui.details.toolTip = groups.keys.compactMap { String(data: $0, encoding: .utf8) }.sorted().joined(separator: "\n")
        ui.sha.stringValue = "⌘C copies the visible text columns. Use Copy for full IDs or worktree paths."
        ui.parents.stringValue = "Select one commit for its message, parents, details and links."
        count()
    }

    private func selected(_ entry: LogEntry) {
        guard page != nil else { return }
        ui.inspect.isEnabled = ui.past.isEnabled
        updateFilesMenu()
        logCopy.update(enabled: ui.past.isEnabled && links.sheet == nil)
        links.select(entry)
        ui.showDetails(entry.commit)
        showReferences(entry)
        if exploring {
            ui.details.stringValue = entry.label + "  ·  " + ui.details.stringValue
            ui.details.toolTip = entry.source.path + "\n" + entry.commit.sha
        }
        count()
        // Searching and comparing are temporary. Neither moves a saved cursor.
        if !exploring {
            if let scope = entry.reference?.scope {
                references.select(entry.commit.sha)
                session.remember(RefBookmark(scope: scope, selection: entry.commit.sha), in: entry.source)
            } else {
                session.visits[0].selection = entry.commit.sha
            }
            save()
        }
    }

    private func count() {
        let total = ui.history.entries.count
        let shallow = visibleWindow?.shallow ?? references.log?.shallow ??
            (page?.shallow == true || secondary?.page.shallow == true)
        let end = shallow ? "Shallow boundary · local history only" : "End of history"
        let suffix: String
        if capped && hasMore {
            suffix = exploring ? "Local reading limit · narrow the scope" : "Jump → Next History Window"
        } else if let deep = visibleWindow {
            suffix = "Rows \(deep.offset + 1)–\(deep.end)" + (hasMore ? "" : " · " + end)
        } else if !query.isEmpty && hasMore {
            suffix = "Continue Search ⌘L"
        } else {
            suffix = hasMore ? "Scroll for older commits" : end
        }
        let index = ui.history.table.selectedRow
        let selected = ui.history.table.numberOfSelectedRows
        let position = selected > 1 ? "\(selected) selected of " : (index < 0 ? "" : "Selected \(index + 1) of ")
        let unit = total == 1 ? "commit" : "commits"
        let reset = resetSelection && selected > 0 ? "Selection reset   ·   " : ""
        if selected > 0 { resetSelection = false }
        if let window = visibleWindow {
            let location = selected == 1 ? "Commit \(window.offset + index + 1)" : "\(selected) selected"
            let length = window.total.map { " of \($0)" } ?? ""
            ui.showStatus("\(reset)\(location)\(length)    ·    \(suffix)")
        } else {
            ui.showStatus("\(reset)\(position)\(total) \(unit)    ·    \(suffix)")
        }
    }

    // A later status update must not hide unsaved edits or imply the user
    // should repeat a successful commit. Retry only the current session.
    private func persistSession(committed: Bool = false) throws {
        do {
            try session.save()
            sessionSaved()
        } catch {
            savePending = true
            unsavedCommit = unsavedCommit || committed
            ui.panel.saved.stringValue = "Save failed"
            ui.saveWarning.stringValue = unsavedCommit ?
                "Commit verified · Session not saved. Retry saving only." :
                "Session not saved · Keep this window open and retry."
            ui.saveWarning.toolTip = error.localizedDescription
            ui.retrySave.isEnabled = true
            ui.saveBar.isHidden = false
            throw error
        }
    }

    private func sessionSaved() {
        savePending = false
        unsavedCommit = false
        ui.saveWarning.stringValue = ""
        ui.saveBar.isHidden = true
        ui.retrySave.isEnabled = false
        ui.panel.saved.stringValue = ui.panel.message.isEditable ? "Saved locally" : "Read only"
    }

    private func save(committed: Bool = false) {
        guard savingEnabled else {
            ui.showStatus("Session unavailable. Changes will not be saved.", warning: true)
            return
        }
        do { try persistSession(committed: committed) }
        catch { ui.showStatus("Could not save session. " + error.localizedDescription, warning: true) }
    }

    @objc func retrySave() {
        guard savePending, !composing, !executing, !work.busy else { return }
        save()
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        guard !executing, !work.busy, !overview.fetch.running, !checkpoints.saving else { return false }
        guard !savePending || confirmExit() else { return false }
        filesViewer?.window.close()
        return true
    }

    func confirmExit() -> Bool {
        guard savePending else { return true }
        guard exitPrompt == nil else { return false }
        let alert = NSAlert()
        alert.messageText = "Session changes have not been saved"
        alert.informativeText = "Retry saving, or stay to copy your draft. Quitting loses unsaved edits. Git operations will not be repeated."
        alert.addButton(withTitle: "Stay")
        alert.addButton(withTitle: "Retry Save")
        alert.addButton(withTitle: "Quit Without Saving")
        exitPrompt = alert
        if check { return false }
        return resolveExit(alert.runModal())
    }

    func resolveExit(_ choice: NSApplication.ModalResponse) -> Bool {
        guard exitPrompt != nil else { return false }
        exitPrompt = nil
        if choice == .alertSecondButtonReturn { retrySave() }
        if choice == .alertThirdButtonReturn {
            savePending = false
            return true
        }
        return !savePending
    }

    @objc func reviewHead() {
        guard ui.panel.reviewHead.isEnabled, navigationReady, let page = verifiedTarget,
              let draft = ui.panel.draft, let alert = ui.panel.headReviewAlert(for: page) else { return }
        headProposal = (page, draft)
        headPrompt = alert
        if !check {
            alert.beginSheetModal(for: ui.window) { [weak self] answer in
                self?.resolveHead(accept: answer == .alertSecondButtonReturn)
            }
        }
        finished()
    }

    func resolveHead(accept: Bool) {
        guard let (expected, prior) = headProposal else { return }
        headPrompt = nil
        headProposal = nil
        guard accept else { finished(); return }
        guard session.hasOriginal(prior), !composing, !reviewing, !loading,
              session.target?.sameWorktree(as: expected.location) == true else {
            ui.showStatus("Draft or work target changed. Reload and review again.", warning: true)
            finished()
            return
        }
        let place = expected.location
        let catalog = session.manager
        reviewing = true
        controls()
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result { () throws -> Page in
                try catalog?.verifyStored(place.path)
                var request = Request(path: place.path, visit: Visit(location: place))
                request.metadataOnly = true
                request.includeChanges = true
                return try request.read()
            }
            DispatchQueue.main.async {
                self.reviewing = false
                defer { self.controls(); self.finished() }
                do {
                    let fresh = try result.get()
                    guard fresh.head == expected.head, fresh.location.branch.utf8.elementsEqual(place.branch.utf8),
                          fresh.location.sameWorktree(as: place), self.session.target?.sameWorktree(as: place) == true,
                          self.session.hasOriginal(prior), let revised = prior.reviewingNewHead(fresh) else {
                        throw ReaderError(message: "Work target changed again. Reload and review the current HEAD.")
                    }
                    var next = self.session
                    next.target = fresh.location
                    next.update(revised)
                    try next.save()
                    self.session = next
                    self.sessionSaved()
                    self.displayTarget(fresh)
                    self.ui.showStatus("Message kept. Select the file versions to review.")
                } catch {
                    self.ui.showStatus(error.localizedDescription, warning: true)
                }
            }
        }
    }

    private func failed(_ error: Error) {
        paging.finish()
        paging.blocked = true
        paging.stepFrom = nil
        // Never leave a copyable batch spanning an unverified page boundary.
        let cleared = ui.history.table.numberOfSelectedRows > 1
        if cleared { ui.history.table.deselectAll(nil) }
        checkpoints.unavailable(combined: secondary != nil)
        loading = false
        ui.combined.state = secondary == nil ? .off : .on
        controls()
        let prefix = cleared ? "Selection cleared. Cannot read log. " : "Cannot read log. "
        ui.showStatus(prefix + error.localizedDescription, warning: true)
        finished()
    }

    private func finished() {
        checkpoints.finishPageJump()
        if openOverviewOnLaunch {
            openOverviewOnLaunch = false
            if ui.overview.isEnabled {
                showOverview()
                return
            }
        }
        if openHistoryOnLaunch {
            openHistoryOnLaunch = false
            if ui.past.isEnabled {
                past.browse()
                return
            }
        }
        if let id = groupAfterReload {
            groupAfterReload = nil
            if links.openWork(id) { return }
            ui.showStatus("The saved work group is unavailable. Check Linked Work.", warning: true)
        }
        guard check else { return }
        #if UI_TESTS
        let step = Probe.sequence
        Probe.workReady()
        #endif
        // Offscreen fixtures wait for the same async evidence shown on
        // screen. Normal users can read and navigate while it loads.
        if ui.changes.pending || filesViewer?.pending == true || checkpoints.pending || references.catalogPending || ui.history.cues.pending > 0 || (overview.panel?.cues.pending ?? 0) > 0 {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.01) {
                #if UI_TESTS
                guard step == Probe.sequence else { return }
                #endif
                self.finished()
            }
            return
        }
        DispatchQueue.main.async {
            self.ui.window.contentView?.layoutSubtreeIfNeeded()
            self.ui.window.displayIfNeeded()
            #if UI_TESTS
            if step == Probe.sequence { Probe.step(self) }
            #else
            if self.checkpoints.saved != nil {
                if ["current", "new"].contains(self.checkpoints.state) {
                    print("Checkpoint", self.checkpoints.state, self.checkpoints.count, "new")
                } else {
                    print("Checkpoint", self.checkpoints.state, "count unavailable")
                }
            }
            if let log = self.references.log {
                print("Viewing", log.scope.key, "Checked out", log.checkout.branch ?? "Detached",
                      log.commits.count, "loaded", log.error)
            }
            if let panel = self.overview.panel {
                let loaded = panel.rows.compactMap(\.snapshot)
                if panel.cues.enabled {
                    print("Interest Cues", panel.cues.marked.count, "of", panel.matches.count,
                          "rows", panel.cues.unknown, "unverified")
                }
                print("Space Overview", loaded.count, "of", panel.rows.count, "worktrees",
                      loaded.reduce(0) { $0 + $1.incoming.count }, "incoming", panel.matches.count, "matches")
            } else if let browser = self.past.browser {
                print("Work History", browser.matches.count, "records")
            } else {
                print(self.ui.viewing.stringValue, self.ui.status.stringValue, self.ui.sha.stringValue)
            }
            NSApp.terminate(nil)
            #endif
        }
    }
}

extension Application {
    private func showHead() {
        guard let page else { return }
        let saved = session.visits.first { $0.location.sameWorktree(as: page.location) }
        open(Request(path: page.path, visit: saved ?? Visit(location: page.location)), forceHead: true)
    }

    private func showReference(_ scope: RefScope, expected: Reference? = nil, selected: String? = nil) {
        guard let page else { return }
        guard scope.validLink else {
            references.begin(scope, selection: nil)
            let error = ReaderError(message: "Saved history scope is invalid. Choose HEAD or another reference.")
            references.failed(error)
            failed(error)
            return
        }
        paging.reset()
        let prior = session.bookmark(scope, in: page.location)
        generation += 1
        secondary = nil
        ui.combined.state = .off
        ui.search.stringValue = ""
        ui.history.cues.invalidate()
        resetSelection = resetSelection || ui.history.table.numberOfSelectedRows > 1
        ui.history.display([], graph: true)
        ui.showDetails(nil)
        links.select(nil)
        checkpoints.reset()
        references.begin(prior?.scope ?? scope, selection: selected ?? prior?.selection)
        readReference(first: true, expected: expected)
    }

    private func readReference(first: Bool, expected: Reference? = nil, searchBudget: Int? = nil) {
        guard let log = references.log else { return }
        let ticket = generation
        loading = true
        ui.showStatus("Reading \(log.scope.title) from local objects…")
        let control = first ? nil : paging.begin()
        controls()
        references.readPage(first: first, expected: expected, control: control) { result in
            guard self.generation == ticket else { return }
            self.paging.finish()
            switch result {
            case .failure(let error):
                self.references.failed(error)
                self.failed(error)
            case .success(let data):
                do { try self.references.append(data) }
                catch {
                    self.references.failed(error)
                    self.failed(error)
                    return
                }
                guard let current = self.references.log else { return }
                if first {
                    let bookmark = RefBookmark(scope: current.scope, selection: current.selected)
                    self.session.remember(bookmark, in: current.checkout.location)
                    self.save()
                }
                // Restore the precise saved commit even when it moved
                // past a page boundary. A missing commit stays unselected.
                if searchBudget == nil, let sha = current.selected, current.next != nil,
                   (data.selectionAvailable || !first), !current.commits.contains(where: { $0.sha == sha }) {
                    if current.commits.count >= 200 {
                        self.seek(.selection(sha))
                    } else {
                        self.readReference(first: false)
                    }
                    return
                }
                self.loading = false
                self.controls()
                self.render(extending: !first && searchBudget != nil)
                if let searchBudget {
                    self.searchOlder(remaining: searchBudget)
                } else {
                    self.focusHistoryUnlessEditing()
                    self.finished()
                }
            }
        }
    }

    private func showLogCues() {
        let settings = session.cues ?? CueSettings()
        ui.history.cues.display(settings.enabled ? ui.history.entries.map(CueItem.init) : [], settings: settings)
    }

    @objc private func configureCues() {
        let panel = overview.panel
        guard !checkpoints.active, cueSheet == nil, !loading, !executing, !reviewing, !overview.fetch.active,
              overview.detail == nil, links.sheet == nil, !past.active,
              panel?.cues.configure.isEnabled ?? ui.history.cues.configure.isEnabled else { return }
        let current = panel?.rows.compactMap { $0.snapshot?.location } ?? []
        let selected = panel?.change?.checkout.location ?? page?.location
        let places = current + session.visits.map(\.location)
        let sheet = CueSheet(settings: session.cues ?? CueSettings(), places: places, selected: selected)
        sheet.cancel.target = self
        sheet.cancel.action = #selector(cancelCues)
        sheet.apply.target = self
        sheet.apply.action = #selector(applyCues)
        cueSheet = sheet
        controls()
        if !check { (panel?.window ?? ui.window).beginSheet(sheet.window) }
        finished()
    }

    @objc private func applyCues() {
        guard let sheet = cueSheet else { return }
        do {
            let value = try sheet.value()
            var copy = session
            copy.cues = value == CueSettings() ? nil : value
            try copy.save()
            session = copy
            sessionSaved()
            // Updating interest cues must not re-run navigation or alter
            // the saved AND filter, selected row, draft or work target.
            // Git distinguishes byte-different Unicode spellings even if
            // Swift considers the old and new settings canonically equal.
            ui.history.cues.invalidate()
            overview.panel?.cues.invalidate()
            showLogCues()
            overview.panel?.cueSettings = value
            overview.panel?.showCues()
            cancelCues()
        } catch {
            sheet.message(error.localizedDescription)
            finished()
        }
    }

    @objc private func cancelCues() {
        if let sheet = cueSheet, !check { (overview.panel?.window ?? ui.window).endSheet(sheet.window) }
        cueSheet = nil
        controls()
        finished()
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        guard folderIssue == nil, aliasEditor == nil, spacePicker?.aliasEditor == nil, !composing else { return false }
        if filesViewer?.window.isKeyWindow == true { return item.action == #selector(closeCurrentTab) }
        switch item.action {
        case #selector(toggleChanges): return ui.panel.changesButton.isEnabled && navigationReady
        case #selector(menuReferences): return ui.refs.browse.isEnabled
        case #selector(menuHistory): return ui.past.isEnabled
        case #selector(menuMark): return ui.mark.isEnabled
        case #selector(menuLinks): return ui.linkedWork.isEnabled
        case #selector(browseSelectedFiles): return ui.files.isEnabled && ui.history.selection.count == 1
        case #selector(browseHeadFiles): return ui.files.isEnabled && page?.head != nil
        case #selector(continueReading): return canRead && hasMore && (!capped || canJump)
        case #selector(chooseTab): return ui.addTab.isEnabled && navigationReady
        case #selector(closeCurrentTab): return ui.closeTab.isEnabled && navigationReady
        case #selector(reopenTab): return ui.tabs.canReopen && navigationReady
        case #selector(aliasCurrentTab): return aliasLocation(at: ui.tabs.selectedSegment) != nil
        case #selector(previousTab), #selector(nextTab): return ui.tabs.canReorder && navigationReady
        case #selector(reviewFetch): return ui.fetch.isEnabled
        case #selector(returnToTarget): return ui.panel.showLog.isEnabled && navigationReady
        default: return true
        }
    }

    @objc private func reviewFetch() {
        guard ui.fetch.isEnabled else { return }
        presentOverview(reviewFetch: true)
    }

    @objc private func showOverview() { presentOverview(reviewFetch: false) }

    private func presentOverview(reviewFetch: Bool) {
        guard ui.overview.isEnabled, links.sheet == nil, !overview.active else { return }
        overview.present(paths: tabPaths, viewed: page?.location, session: session,
                         reviewFetch: reviewFetch) { [weak self] watch in
            guard let self else { return }
            // Keep an unsuccessful save out of the next automatic draft save.
            var next = self.session
            next.watch = watch == SpaceWatch() ? nil : watch
            try next.save()
            self.session = next
            self.sessionSaved()
        }
    }

    @objc private func showWork() {
        guard !checkpoints.active, references.picker == nil, cueSheet == nil, !overview.active, !past.active, ui.work.isEnabled, savingEnabled, !loading, !executing, !reviewing,
              work.dashboard == nil, spacePicker == nil, commitSheet == nil, links.sheet == nil else { return }
        guard !ui.panel.message.hasMarkedText() else {
            ui.showStatus("Finish typing the message before preparing a review.", warning: true)
            return
        }
        do { try persistSession() }
        catch { ui.showStatus(error.localizedDescription, warning: true); return }
        // Restrict this operation to the user's active space and tab order.
        // A recently visited but unrelated checkout must never join implicitly.
        let candidates = tabPaths.compactMap { path in
            session.drafts?.first { $0.location.path.utf8.elementsEqual(path.utf8) }
        }
        work.show(drafts: candidates, allDrafts: session.drafts ?? [], catalog: session.manager)
        controls()
    }

    private func recordWorkResult(_ target: WorkTarget, fresh: Bool) throws {
        guard let receipt = target.receipt else { return }
        reloadAfterWork = true
        if fresh { publishedWhileOpen.append(target.location) }
        session.lastTarget = target.location
        session.lastCommit = receipt
        if session.hasOriginal(target.draft) {
            // A shared message may replace the individual one for this
            // commit only. Keep unsent text, but consume the committed picks.
            let original = target.draft.message
            let keep = original.utf8.elementsEqual(target.message.utf8) ? "" : original
            session.update(Draft(location: target.location, head: receipt.commit, message: keep))
        }
        if fresh, let i = session.visits.firstIndex(where: { $0.location.sameWorktree(as: target.location) }) {
            session.visits[i].selection = receipt.commit
        }
        try persistSession(committed: true)
    }

    private func dismissedWork(group: UUID?, original: WorkTarget?) {
        groupAfterReload = group
        controls()
        let refresh = reloadAfterWork
        let published = publishedWhileOpen
        publishedWhileOpen.removeAll()
        reloadAfterWork = false
        if let original {
            guard session.hasOriginal(original.draft), original.location.memberId != nil else {
                ui.showStatus("The original draft changed. Check its checkout before resuming.", warning: true)
                finished()
                return
            }
            let cursor = session.visits.first { $0.location.sameWorktree(as: original.location) }?.selection
            let visit = Visit(location: original.location, selection: cursor)
            var request = Request(path: original.location.path, visit: visit)
            request.expectedCheckout = original.location.path
            open(request, origin: .tabPicker)
        } else if refresh, tabPaths.isEmpty {
            showEmptyTabs()
        } else if refresh, let active = page?.location, tabPaths.containsPath(active.path),
                  published.contains(where: { $0.sameWorktree(as: active) }) {
            openFolder(active.path)
        } else if refresh, let target = session.target {
            // A commit elsewhere does not own the current log or selection.
            refreshEditor(target)
        } else { finished() }
    }

    @objc private func changeMode() {
        guard ui.modes.selectedSegment == 1 else { return }
        ui.modes.selectedSegment = 0
        editSpace()
    }

    @objc private func editSpace() { editSpace(search: nil) }

    private func editSpace(search: ScanRoot?) {
        guard !checkpoints.active, references.picker == nil, cueSheet == nil, !overview.active, !past.active, work.dashboard == nil, !loading, !reviewing, spacePicker == nil, commitSheet == nil, links.sheet == nil else { return }
        guard ui.modes.isEnabled, navigationReady else {
            ui.showStatus("Finish editing before opening Repo Manager.", warning: true)
            return
        }
        var known = session.visits.map(\.location) + (session.drafts?.map(\.location) ?? [])
        if let target = session.target { known.append(target) }
        let protection = CatalogProtection(target: session.target?.path,
                                           drafts: (session.drafts ?? []).map { $0.location.path })
        closeChanges()
        let picker = managerView
        picker.present(state: layoutState, tabs: tabPaths, known: known,
                       recent: session.visits.map(\.location.path), protection: protection)
        spacePicker = picker
        picker.settled = { [weak self] in self?.finished() }
        controls()
        // Do not route history shortcuts to an editor hidden by Manager.
        historyMenu.supermenu?.items.first { $0.submenu === historyMenu }?.isHidden = true
        if let search { picker.showDiscovery([search]) }
        else { picker.load() }
    }

    private func closeSpace(apply: Bool) {
        spacePicker?.restoreWork()
        spacePicker = nil
        historyMenu.supermenu?.items.first { $0.submenu === historyMenu }?.isHidden = false
        ui.window.makeFirstResponder(ui.history.table)
        // Editing an unrelated saved layout must not reset the current
        // search, mixed history or multiple selection.
        let sameView = page?.path.utf8.elementsEqual((session.manager?.viewing ?? "").utf8) == true
        if let pin = session.target, let row = session.manager?.entry(pin.path),
           !row.available {
            displayTarget(nil)
        }
        if apply && !sameView {
            showLayout()
        } else {
            refreshNames()
            finished()
        }
    }

    @objc private func toggleChanges() {
        guard ui.panel.changesButton.isEnabled, navigationReady else { return }
        if ui.changes.visible {
            closeChanges()
            focusHistoryUnlessEditing()
            finished()
        } else {
            ui.window.makeFirstResponder(ui.panel.table)
            ui.showChanges(true)
            refreshChanges()
        }
    }

    @objc private func refreshChanges() {
        guard ui.changes.visible, let target = session.target, !loading, !reviewing,
              !executing, commitSheet == nil, navigationReady else { return }
        // Reload the pin alone. The displayed log may belong to a different
        // checkout, a named reference or a temporary search.
        ui.changes.refreshing(target)
        refreshEditor(target)
    }

    private func closeChanges() {
        guard ui.changes.visible else { return }
        ui.changes.close()
        ui.showChanges(false)
        controls()
    }

    @objc private func chooseStaged() {
        guard let verifiedTarget, !executing, savingEnabled else { return }
        ui.panel.chooseStaged(verifiedTarget)
    }

    private func liveInput() throws -> CommitInput {
        guard let page = verifiedTarget, let draft = ui.panel.draft,
              session.target?.memberId == page.memberId,
              session.target?.sameWorktree(as: page.location) == true,
              ui.panel.message.string == draft.message, !ui.panel.message.hasMarkedText() else {
            throw ReaderError(message: "Finish editing the message and reload the work target.")
        }
        return try CommitInput(page: page, draft: draft)
    }

    @objc private func reviewCommit() { reviewSelection(staging: false) }
    @objc private func reviewStage() { reviewSelection(staging: true) }

    private func reviewSelection(staging: Bool) {
        guard !checkpoints.active, references.picker == nil, cueSheet == nil, !overview.active, !past.active, let target = verifiedTarget, !work.unresolved(target.location), work.dashboard == nil,
              !loading, !reviewing, savingEnabled,
              commitSheet == nil, spacePicker == nil, links.sheet == nil else { return }
        let input: CommitInput
        do {
            input = try liveInput()
            try persistSession()
        } catch {
            ui.showStatus(error.localizedDescription, warning: true)
            finished()
            return
        }
        reviewing = true
        controls()
        ui.showStatus("Reviewing changes on " + target.location.title)
        let ticket = generation
        let catalog = session.manager
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result {
                try catalog?.verifyStored(input.path)
                return try ReviewPlan(input: input, staging: staging)
            }
            DispatchQueue.main.async {
                self.reviewing = false
                self.controls()
                guard ticket == self.generation else { return }
                do {
                    let preview = try result.get()
                    guard try self.liveInput() == input else {
                        throw ReaderError(message: "Draft changed. Review again.")
                    }
                    if case .commit(let plan) = preview, plan.review.blockers.isEmpty {
                        guard let draft = self.ui.panel.draft, self.session.hasOriginal(draft) else {
                            throw ReaderError(message: "Draft changed. Review again.")
                        }
                        // Record only the reviewed draft and receipt lookup
                        // key. A restart can verify it but cannot execute it.
                        var reviewed = self.session
                        reviewed.commitReview = CommitReviewRecord(draft: draft, planId: plan.planId)
                        try reviewed.save()
                        self.session = reviewed
                        self.sessionSaved()
                    }
                    let sheet = preview.sheet(location: target.location, message: input.message,
                        onCancel: { [weak owner = self] in owner?.cancelReview() },
                        onConfirm: { [weak owner = self] in owner?.execute(input, plan: preview) })
                    sheet.targetName.stringValue = self.checkoutTitle(target.location)
                    if self.outside {
                        sheet.targetHeading.stringValue = self.targetHeading
                        sheet.targetHeading.textColor = .systemOrange
                    }
                    self.commitSheet = sheet
                    self.links.enable(false)
                    self.count()
                    if !self.check { self.ui.window.beginSheet(sheet.window) }
                } catch {
                    self.ui.showStatus(error.localizedDescription, warning: true)
                }
                self.finished()
            }
        }
    }

    private func cancelReview() {
        guard !executing else { return }
        if let sheet = commitSheet, !check { ui.window.endSheet(sheet.window) }
        commitSheet = nil
        if session.commitReview != nil {
            session.commitReview = nil
            save()
        }
        controls()
        finished()
    }

    private func execute(_ input: CommitInput, plan: ReviewPlan) {
        guard !executing, let sheet = commitSheet, sheet.acknowledge.state == .on else { return }
        let replace = sheet.acknowledgeOverwrite.state == .on
        guard let target = verifiedTarget?.location, (try? liveInput()) == input, !loading else {
            sheet.showFailure("Your draft or work target changed. Close and review again.")
            finished()
            return
        }
        executing = true
        let includeLog = secondary != nil
        let catalog = session.manager
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result {
                try catalog?.verifyStored(input.path)
                return try plan.execute(input, replace: replace)
            }
            var refresh: Page?
            if case .success = result {
                var request = Request(path: target.path, visit: Visit(location: target))
                request.includeChanges = true
                request.metadataOnly = !includeLog
                if let catalog, (try? catalog.verifyStored(target.path)) == nil { refresh = nil }
                else { refresh = try? request.read() }
            }
            DispatchQueue.main.async { [refresh] in
                self.executing = false
                switch result {
                case .failure(let error):
                    if self.ui.changes.visible { self.ui.changes.invalidate() }
                    sheet.showFailure(error.localizedDescription)
                    self.finished()
                case .success(let receipt):
                    if !self.check { self.ui.window.endSheet(sheet.window) }
                    self.commitSheet = nil
                    switch receipt {
                    case .stage(let stage):
                        self.didStage(stage, input: input, target: target, refresh: refresh)
                    case .commit(let commit):
                        self.didCommit(commit, target: target, refresh: refresh)
                    }
                }
            }
        }
    }

    private func didStage(_ receipt: StageReceipt, input: CommitInput, target: Location, refresh: Page?) {
        // A successful stage changes the index only. Preserve the message,
        // selection, log scopes and the commit the user was reading.
        guard let refresh, refresh.location.sameWorktree(as: target),
              refresh.branch == input.branch, refresh.head == input.head,
              let changes = refresh.changes else {
            displayTarget(nil)
            controls()
            ui.showStatus("Index updated. Reload to verify the work target before continuing.", warning: true)
            finished()
            return
        }
        let files = changes.filter { change in
            input.selected.contains { $0.utf8.elementsEqual(change.path.utf8) }
        }
        let complete = files.count == input.selected.count && files.allSatisfy { $0.staged }
        if complete {
            session.update(Draft(location: refresh.location, head: refresh.head, message: input.message, files: files))
        }
        displayTarget(refresh)
        if secondary != nil { showCombinedTitle(refresh.location) }
        controls()
        if complete {
            links.lastCommit(nil)
            ui.panel.notice.textColor = .systemTeal
            ui.panel.notice.stringValue = "Staged \(receipt.paths.count)  ·  Review the commit next"
            ui.panel.notice.toolTip = receipt.paths.joined(separator: "\n")
            ui.showStatus("Index updated. Other staged paths were preserved.")
        } else {
            ui.showStatus("Index updated. Some paths changed again. Review the selection.", warning: true)
        }
        save()
        finished()
    }

    private func didCommit(_ receipt: LocalCommit, target: Location, refresh: Page?) {
        // The helper has verified the new tip. Only the committed checkout
        // loses its draft. Browsing another repository must keep its cursor.
        session.lastCommit = receipt
        session.lastTarget = target
        if let reviewed = session.commitReview, reviewed.planId == receipt.planId,
           session.hasOriginal(reviewed.draft) {
            session.update(Draft(location: target, head: receipt.commit))
        }
        session.commitReview = nil
        if let index = session.visits.firstIndex(where: { $0.location.sameWorktree(as: target) }) {
            session.visits[index].selection = receipt.commit
        }
        save(committed: true)
        displayTarget(refresh)
        controls()
        guard refresh?.head == receipt.commit, refresh?.branch == receipt.branch else {
            ui.showStatus("Committed \(receipt.commit). Reload to verify the current target.", warning: true)
            finished()
            return
        }
        if page?.location.sameWorktree(as: target) == true {
            // A commit changes the real HEAD, invalidating every previous
            // snapshot. Reopen the user's chosen view on the fresh checkout.
            if references.active { openFolder(target.path) } else { returnToTarget() }
            return
        }
        if secondary != nil, let refresh {
            secondary = Timeline(refresh)
            showCombinedTitle(refresh.location)
            render(extending: true)
        }
        ui.showStatus("Committed locally  ·  " + receipt.commit)
        finished()
    }
}

// Only the open layout owns the short-lived undo stack. A stored space
// changes solely through Manager's explicit save/update actions.
private struct ClosedTab {
    let path: String
    let index: Int
    let location: Location?
}

extension Application {
    private var composing: Bool {
        ui.panel.message.hasMarkedText() || (ui.window.firstResponder as? NSTextView)?.hasMarkedText() == true
    }

    private var navigationReady: Bool {
        headPrompt == nil && exitPrompt == nil && folderIssue == nil && aliasEditor == nil && spacePicker == nil && tabChooser == nil && !composing &&
            ui.window.attachedSheet == nil
    }

    func tabLocation(_ path: String) -> Location? {
        if let page, page.path.utf8.elementsEqual(path.utf8) { return page.location }
        return session.manager?.entry(path)?.location ??
            session.visits.first { $0.location.path.utf8.elementsEqual(path.utf8) }?.location
    }

    private func tabLabels() -> [String] {
        let places = tabPaths.map(tabLocation)
        let aliases = places.map { $0.flatMap { layoutState.alias(for: $0) } }
        let folders = tabPaths.map { URL(fileURLWithPath: $0, isDirectory: true) }
        let names = folders.indices.map { aliases[$0] ?? folders[$0].lastPathComponent }
        let branches = places.map { $0?.branch.split(separator: "/").last.map(String.init) }
        let parents = folders.map { $0.deletingLastPathComponent().lastPathComponent }
        let titles = names.enumerated().map { i, name -> String in
            let group = names.indices.filter { names[$0] == name }
            guard group.count > 1 else { return name }
            guard aliases[i] != nil else { return parents[i] + "/" + name }
            // A lone worktree needs only its alias. Prefer a short branch
            // when siblings share that alias, then a folder for equal refs.
            let peers = group.filter { branches[$0] == branches[i] }
            let detail: String
            if peers.count == 1, let branch = branches[i] { detail = branch }
            else if peers.filter({ parents[$0] == parents[i] }).count == 1 { detail = parents[i] }
            else { detail = folders[i].lastPathComponent }
            return ui.tabs.distinguish(name, by: detail, index: i)
        }
        // Extremely similar checkouts can share even the parent name. Put
        // the differentiator at the front so truncation cannot conceal it.
        return titles.enumerated().map { i, name in
            titles.filter { $0 == name }.count > 1 ? "\(i + 1) · " + name : name
        }
    }

    private func closeTab(at index: Int) {
        guard navigationReady, ui.tabs.canClose, tabPaths.indices.contains(index) else { return }
        var paths = tabPaths
        let path = paths.remove(at: index)
        let location = tabLocation(path)
        let active = ui.tabs.selectedSegment == index
        var state = layoutState
        if active { state.remember(paths.isEmpty ? nil : paths[min(index, paths.count - 1)]) }
        do {
            try persistLayout(state, tabs: paths)
            closedTabs.append(ClosedTab(path: path, index: index, location: location))
            if closedTabs.count > RepoManagerState.limit { closedTabs.removeFirst() }
            if active {
                showLayout()
            } else {
                // Closing a background tab must not reload the current
                // history, replace a multi-selection or lose a search.
                refreshNames()
                finished()
            }
        } catch {
            ui.showStatus("Could not close the tab. " + error.localizedDescription, warning: true)
            finished()
        }
    }

    @objc private func reopenTab() {
        guard navigationReady, ui.tabs.canReopen, let tab = closedTabs.last else { return }
        // Keep the current log and the closed shortcut until the checkout
        // passes the same identity checks as an ordinary tab switch.
        let saved = session.visits.first { $0.location.path.utf8.elementsEqual(tab.path.utf8) }
        let place = tab.location ?? tabLocation(tab.path)
        let visit = place.map { location in
            Visit(location: location, selection: saved?.location.sameWorktree(as: location) == true ? saved?.selection : nil)
        }
        open(Request(path: tab.path, visit: visit), origin: .tabPicker, reopeningAt: tab.index)
    }

    @objc private func previousTab() { cycleTab(-1) }
    @objc private func nextTab() { cycleTab(1) }

    private func selectNumberedTab(_ index: Int) -> Bool {
        guard navigationReady, ui.tabs.canSelectByNumber, tabPaths.indices.contains(index) else { return false }
        if ui.tabs.selectedSegment == index { return true }
        // A number can select only this existing slot. An unresolved
        // shortcut must never select an ancestor or append a different tab.
        let path = tabPaths[index]
        var request = folderRequest(path)
        request.expectedCheckout = path
        open(request)
        return true
    }

    @discardableResult
    private func cycleTab(_ step: Int) -> Bool {
        guard navigationReady, ui.tabs.canReorder, tabPaths.indices.contains(ui.tabs.selectedSegment) else { return false }
        let index = (ui.tabs.selectedSegment + step + tabPaths.count) % tabPaths.count
        openFolder(tabPaths[index])
        return true
    }

    private func aliasLocation(at index: Int) -> Location? {
        guard navigationReady, ui.tabs.canClose, tabPaths.indices.contains(index),
              session.manager?.entry(tabPaths[index])?.available != false,
              let place = tabLocation(tabPaths[index]), place.canAlias else { return nil }
        return place
    }

    @objc private func aliasCurrentTab() { editAlias(at: ui.tabs.selectedSegment) }

    private func editAlias(at index: Int) {
        guard let place = aliasLocation(at: index) else { return }
        aliasEditor = RepositoryAliasEditor(window: ui.window, place: place, current: layoutState.alias(for: place),
                                           save: { [weak self] name in
            guard let self else { return }
            var state = self.layoutState
            try state.setAlias(name, for: place)
            try self.persistLayout(state, tabs: self.tabPaths)
        }, finish: { [weak self] _ in
            guard let self else { return }
            self.aliasEditor = nil
            self.historyMenu.supermenu?.items.first { $0.submenu === self.historyMenu }?.isHidden = false
            self.ui.window.makeFirstResponder(self.ui.history.table)
            self.refreshNames()
            self.finished()
        })
        historyMenu.supermenu?.items.first { $0.submenu === historyMenu }?.isHidden = true
        controls()
    }

    private func refreshNames() {
        rebuildSwitcher()
        if let target = session.target {
            ui.target.stringValue = verifiedTarget.map { checkoutTitle($0.location) } ?? "Unavailable  ·  " + checkoutTitle(target)
        }
        if references.active {
            references.display()
        } else if let secondary {
            showCombinedTitle(secondary.page.location)
        } else if let page {
            ui.viewing.stringValue = checkoutTitle(page.location)
            ui.window.title = ui.title + "  ·  " + ui.viewing.stringValue
        }
        refreshRowLabels()
    }

    private func logRows(_ primary: Timeline) -> [LogEntry] {
        let manager = layoutState
        if let window = visibleWindow {
            return window.rows(checkout: primary.page, scope: references.log?.scope,
                               name: manager.displayFolder(for: primary.page.location),
                               labels: references.log?.labels ?? references.headLabels)
        }
        return references.log?.rows(matching: query, manager: manager) ??
            primary.rows(including: secondary, matching: query, manager: manager, labels: references.headLabels)
    }

    private func refreshRowLabels() {
        guard let primary, !loading else { return }
        let rows = logRows(primary)
        if rows.map(\.rowKey) != ui.history.entries.map(\.rowKey) {
            // A newly arrived ref or renamed source can affect an active
            // search. Carry only selections still backed by the same rows.
            render(extending: true)
            return
        }
        ui.history.relabel(rows)
        let selected = ui.history.selection
        if selected.count == 1 {
            showReferences(selected[0])
        } else if selected.count > 1 {
            selectedGroup(selected)
        }
    }

    private func showReferences(_ entry: LogEntry) {
        ui.refNames.removeAllItems()
        ui.refNames.isEnabled = !entry.names.isEmpty
        ui.refNames.addItem(withTitle: "Refs")
        ui.refNames.toolTip = nil
        var lines = ["Author   \(entry.commit.author)   \(entry.commit.authoredAt ?? "Unknown")",
                     "Committer   \(entry.commit.committer ?? "Unknown")   \(entry.commit.committedAt ?? "Unknown")"]
        guard !entry.names.isEmpty else {
            ui.details.toolTip = lines.joined(separator: "\n")
            return
        }
        let refs = references.log?.refs ?? ui.refs.refs
        let count = entry.extraLabels + 1
        ui.refNames.item(at: 0)?.title = count == 1 ? "1 ref" : "\(count) refs"
        ui.refNames.menu?.autoenablesItems = false
        for name in entry.names {
            let ref = refs.first { $0.name.utf8.elementsEqual(name.utf8) && $0.tip == entry.commit.sha }
            let title = name + (ref?.symbolic.map { " → " + $0 } ?? "")
            let item = NSMenuItem(title: title, action: #selector(viewRef(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = name
            item.isEnabled = page?.location.sameWorktree(as: entry.source) == true
            item.toolTip = entry.commit.sha
            ui.refNames.menu?.addItem(item)
            lines.append(title)
        }
        ui.refNames.toolTip = lines.dropFirst(2).joined(separator: "\n")
        ui.details.toolTip = lines.joined(separator: "\n")
    }

    @objc private func viewRef(_ item: NSMenuItem) {
        guard navigationReady, ui.refs.browse.isEnabled, item.menu === ui.refNames.menu,
              let name = item.representedObject as? String,
              ui.history.selection.count == 1, let entry = ui.history.selection.first,
              page?.location.sameWorktree(as: entry.source) == true,
              entry.names.containsPath(name) else { return }
        if name.hasPrefix("HEAD ") {
            showHead()
        } else if let ref = (references.log?.refs ?? ui.refs.refs).first(where: {
            $0.name.utf8.elementsEqual(name.utf8) && $0.tip == entry.commit.sha
        }) {
            showReference(RefScope(kind: "ref", name: ref.name), expected: ref)
        }
    }
}

// All navigation here is read-only. In particular, a jump never replaces
// the checkout page used by the editor or grants a write target.
extension Application {
    private var canRead: Bool {
        !ui.changes.visible && page != nil && navigationReady && !loading && !checkpoints.active && !reviewing &&
            !executing && references.picker == nil && cueSheet == nil && !overview.active &&
            !past.active && work.dashboard == nil && links.sheet == nil && commitSheet == nil
    }

    private var canJump: Bool {
        canRead && !exploring && (references.log?.error.isEmpty ?? true) &&
            !(references.log?.commits.isEmpty ?? primary?.commits.isEmpty ?? true)
    }

    private func nearEnd(step: Bool) -> Bool {
        guard !capped, !paging.blocked, hasMore, navigationReady else { return false }
        guard paging.task != nil || canRead else { return false }
        if step && ui.history.selection.count == 1 {
            paging.stepFrom = ui.history.selection.first?.rowKey
        }
        if paging.task != nil { return true }
        advance(searchBudget: 0)
        return true
    }

    private func navigateHistory(_ action: LogAction) {
        if action == .stop, paging.task != nil {
            generation += 1
            loading = false
            controls()
            if ui.history.entries.isEmpty, !exploring, page != nil { render() }
            ui.showStatus("Stopped. Showing the verified rows already read.")
            finished()
            return
        }
        guard canRead else { return }
        if action == .resume {
            guard hasMore else { return }
            if !capped { advance(searchBudget: 9) }
            else if canJump { seek(.forward(append: false)) }
            return
        }
        guard canJump else { return }
        switch action {
        case .oldest: seek(.oldest)
        case .newer:
            if let offset = visibleWindow?.offset, offset >= 100 { seek(.page(offset - 100)) }
        case .back:
            guard let position = paging.origin else { return }
            paging.origin = nil
            displayPosition(position)
        case .newest:
            let first = references.log?.commits.first ?? primary?.commits.first
            guard let first else { return }
            paging.origin = readingPosition()
            displayPosition(ReadingPosition(window: nil, viewport: nil, selected: [], saved: first.sha))
        default: break
        }
    }

    private func readingPosition() -> ReadingPosition {
        ReadingPosition(window: visibleWindow, viewport: ui.history.captureViewport(),
                        selected: Set(ui.history.selection.map(\.rowKey)),
                        saved: references.active ? references.log?.selected : session.visits.first?.selection)
    }

    private func displayPosition(_ position: ReadingPosition) {
        paging.window = position.window
        if references.active { references.select(position.saved) }
        else { session.visits[0].selection = position.saved }
        controls()
        render()
        if let viewport = position.viewport {
            let rows = ui.history.entries
            let indexes = IndexSet(rows.indices.filter { position.selected.contains(rows[$0].rowKey) })
            ui.history.table.selectRowIndexes(indexes, byExtendingSelection: false)
            ui.history.restoreViewport(viewport)
        }
        focusHistoryUnlessEditing()
        finished()
    }

    private func focusHistoryUnlessEditing() {
        if !(ui.window.firstResponder is NSTextView) && !composing {
            ui.window.makeFirstResponder(ui.history.table)
        }
    }

    private enum Seek {
        case oldest
        case selection(String)
        case page(Int)
        case forward(append: Bool)
    }

    private func seek(_ destination: Seek) {
        guard let checkout = page else { return }
        let scope = references.log?.scope ?? RefScope(kind: "head", snapshot: checkout.snapshot)
        var request = RefQuery(page: checkout, scope: scope)
        var edge: LogBoundary?
        switch destination {
        case .oldest:
            request.window = WindowRequest(memberId: checkout.memberId, kind: .oldest)
        case .selection(let sha):
            request.window = WindowRequest(memberId: checkout.memberId, kind: .selection)
            request.selection = sha
        case .page(let start):
            request.window = WindowRequest(memberId: checkout.memberId, kind: .page)
            request.offset = start
        case .forward:
            let sha = visibleWindow?.nextSha ?? references.log?.nextSha ?? checkout.next?.nextSha
            let parents = visibleWindow?.nextParents ?? references.log?.nextParents ?? checkout.next?.nextParents
            guard let sha, let parents else { return }
            request.offset = visibleWindow?.end ?? ui.history.entries.count
            edge = LogBoundary(offset: request.offset, lanes: ui.history.outgoingLanes,
                               sha: sha, parents: parents, total: visibleWindow?.total)
        }
        let boundary = edge
        let ticket = generation
        let catalog = session.manager
        let query = request
        let selectionRevision = ui.history.revision
        let control = paging.begin()
        loading = true
        controls()
        ui.showStatus("Locating commits in the current local history…")
        LogPaging.reads.async {
            let result = Result {
                guard !control.stopped else { throw ReaderError(message: "History lookup stopped.") }
                return try LogWindow(page: query.read(in: catalog, control: control), request: query,
                                     continuing: boundary)
            }
            DispatchQueue.main.async {
                guard self.generation == ticket, self.paging.task === control else { return }
                self.paging.finish()
                self.loading = false
                // A deliberate selection made during the walk supersedes a
                // jump. A scroll append always keeps the latest selection.
                if self.ui.history.revision != selectionRevision {
                    switch destination {
                    case .forward(true): break
                    default:
                        self.controls()
                        self.count()
                        self.finished()
                        return
                    }
                }
                do {
                    if control.stopped { throw ReaderError(message: "History lookup stopped.") }
                    let window = try result.get()
                    switch destination {
                    case .forward(true):
                        try self.paging.window?.append(window)
                        self.references.acceptLabels(window.refs)
                        self.controls()
                        self.render(extending: true)
                        self.finished()
                    case .oldest, .page, .selection, .forward(false):
                        self.references.acceptLabels(window.refs)
                        if query.window?.kind == .oldest || boundary != nil {
                            self.paging.origin = self.readingPosition()
                        }
                        let anchor = boundary != nil ? window.commits.first : window.commits.last
                        self.displayPosition(ReadingPosition(window: window, viewport: nil, selected: [],
                                                             saved: query.selection ?? anchor?.sha))
                    }
                } catch {
                    // Keep the previous rows and the saved full ID if an
                    // explicit seek fails. A retry must verify the same scope.
                    self.paging.blocked = boundary != nil
                    self.paging.stepFrom = nil
                    self.controls()
                    if case .selection = destination { self.render() }
                    self.ui.showStatus("Could not locate this page. Reload or retry. " + error.localizedDescription,
                                       warning: true)
                    self.finished()
                }
            }
        }
    }
}

extension Application {
    private func updateFilesMenu() {
        ui.files.isEnabled = !ui.changes.visible && ui.past.isEnabled && links.sheet == nil &&
            (page?.head != nil || ui.history.table.numberOfSelectedRows == 1)
    }

    @objc private func browseSelectedFiles() {
        guard canRead, ui.files.isEnabled, ui.history.selection.count == 1,
              let row = ui.history.selection.first else { return }
        if let reference = row.reference {
            presentFiles(reference, fromHead: false)
            return
        }
        // In a combined log, an identical SHA can come from two different
        // checkouts. Use the row's source, never the pin or current tab.
        guard let origin = [primary, secondary].compactMap({ $0?.page }).first(where: {
            $0.location.sameWorktree(as: row.source) && $0.memberId == row.source.memberId && $0.head == row.head
        }), let snapshot = origin.snapshot else {
            ui.showStatus("Cannot verify the source of this row. Reload the history.", warning: true)
            finished()
            return
        }
        presentFiles(RefQuery(page: origin, scope: RefScope(kind: "head", snapshot: snapshot),
                              offset: row.offset, selection: row.commit.sha), fromHead: false)
    }

    @objc private func browseHeadFiles() {
        guard canRead, ui.files.isEnabled, let page, let head = page.head else { return }
        // Viewing a named ref may have loaded only the checkout identity.
        // The viewer resolves a missing HEAD snapshot against that exact tip.
        presentFiles(RefQuery(page: page, scope: RefScope(kind: "head", snapshot: page.snapshot),
                              selection: head), fromHead: true)
    }

    private func presentFiles(_ query: RefQuery, fromHead: Bool) {
        filesViewer?.window.close()
        let viewer = FilesViewer(query: query, fromHead: fromHead,
                                 catalog: { [weak self] in self?.session.historyCatalog() },
                                 offscreen: check)
        filesViewer = viewer
        viewer.closed = { [weak self, weak viewer] in
            guard let self, self.filesViewer === viewer else { return }
            self.filesViewer = nil
        }
        viewer.settled = { [weak self, weak viewer] in
            guard let self, self.check, let viewer, self.filesViewer === viewer else { return }
            self.finished()
        }
        viewer.present()
    }
}
