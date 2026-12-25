import AppKit

@MainActor
final class Application: NSObject, NSApplicationDelegate {
    let ui = HistoryWindow()
    private var session = Session()
    private var page: Page?
    private var destinations = [Request]()
    private var generation = 0
    private var savingEnabled = true
    private var loading = false
    private let historyMenu = NSMenu(title: "History")
    private let check = CommandLine.arguments.dropFirst().first == "--check"

    func applicationDidFinishLaunching(_ notification: Notification) {
        installMenus()
        ui.open.target = self
        ui.open.action = #selector(chooseFolder)
        ui.more.target = self
        ui.more.action = #selector(loadMore)
        ui.pin.target = self
        ui.pin.action = #selector(pinViewed)
        ui.history.onSelect = { [weak self] commit in self?.selected(commit) }
        if !check {
            ui.window.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
        }

        do {
            session = try Session.load()
        } catch {
            // A corrupt or unreadable file must never be silently replaced.
            savingEnabled = false
            ui.showStatus("Cannot read session. Saving paused. " + error.localizedDescription, warning: true)
            finished()
            return
        }
        let args = CommandLine.arguments.dropFirst(check ? 2 : 1)
        if let folder = args.first, !folder.hasPrefix("-psn_") {
            openFolder(URL(fileURLWithPath: folder).standardizedFileURL.path)
        } else if let last = session.visits.first {
            open(Request(path: last.location.path, visit: last))
        } else {
            finished()
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    private func installMenus() {
        let main = NSMenu()
        let app = NSMenu()
        app.addItem(withTitle: "Quit Super Git", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        let file = NSMenu(title: "File")
        file.addItem(withTitle: "Open Folder…", action: #selector(chooseFolder), keyEquivalent: "o").target = self
        file.addItem(withTitle: "Close", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        let edit = NSMenu(title: "Edit")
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

    private func rebuildSwitcher() {
        historyMenu.removeAllItems()
        historyMenu.addItem(withTitle: "Load More", action: #selector(loadMore), keyEquivalent: "l").target = self
        historyMenu.addItem(withTitle: "Reload", action: #selector(reload), keyEquivalent: "r").target = self
        historyMenu.addItem(.separator())
        ui.switcher.removeAllItems()
        ui.switcher.addItem(withTitle: "Switch Log")
        destinations.removeAll()
        func add(_ title: String, _ request: Request) {
            let index = destinations.count
            let item = NSMenuItem(title: title, action: #selector(switchLog(_:)),
                                  keyEquivalent: index < 9 ? String(index + 1) : "")
            item.tag = index
            item.target = self
            item.toolTip = request.path
            item.state = request.path == page?.path ? .on : .off
            historyMenu.addItem(item)
            ui.switcher.menu?.addItem(item.copy() as! NSMenuItem)
            destinations.append(request)
        }
        for visit in session.visits {
            let place = visit.location
            add(place.title + "    —    " + place.path, Request(path: place.path, visit: visit))
        }
        if let page {
            for tree in page.worktrees where !tree.bare && !destinations.contains(where: { $0.path == tree.path }) {
                let folder = URL(fileURLWithPath: tree.path).lastPathComponent
                let title = "\(folder)    ·    \(tree.branch ?? "Detached HEAD")    —    \(tree.path)"
                add(title, Request(path: tree.path, family: page.family))
            }
        }
        ui.switcher.isEnabled = !destinations.isEmpty
    }

    @objc private func chooseFolder() {
        let dialog = NSOpenPanel()
        dialog.canChooseDirectories = true
        dialog.canChooseFiles = false
        dialog.allowsMultipleSelection = false
        if let page {
            dialog.directoryURL = URL(fileURLWithPath: page.path).deletingLastPathComponent()
        }
        dialog.prompt = "Open Log"
        dialog.beginSheetModal(for: ui.window) { [weak self] result in
            if result == .OK, let path = dialog.url?.path { self?.open(Request(path: path)) }
        }
    }

    func openFolder(_ path: String) {
        let visit = session.visits.first { $0.location.path == path }
        open(Request(path: path, visit: visit))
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
        if let path = session.visits.first?.location.path { openFolder(path) }
    }

    @objc private func pinViewed() {
        guard let page, !loading else { return }
        session.target = page.location
        displayTarget(page.location)
        save()
    }

    private func displayTarget(_ verified: Location?) {
        guard let pin = session.target else { return }
        ui.target.stringValue = verified?.title ?? "Unavailable  ·  \(pin.title)"
        if let viewed = page?.location {
            ui.viewing.stringValue = viewed.title
            if let verified, viewed.title == verified.title, viewed != verified {
                // Same-named clones can both be on main. Keep the difference visible.
                ui.viewing.stringValue += "    " + viewed.shortIdentity
                ui.target.stringValue += "    " + verified.shortIdentity
            }
        }
        ui.target.toolTip = pin.path + "\n" + pin.family
        ui.pin.isEnabled = page != nil && page?.location != verified
    }

    private func open(_ request: Request) {
        // A slower lookup from a previous switch cannot replace a newer choice.
        generation += 1
        let ticket = generation
        loading = true
        page = nil
        ui.history.reset()
        ui.showDetails(nil)
        ui.viewing.stringValue = URL(fileURLWithPath: request.path).lastPathComponent
        ui.viewing.toolTip = request.path
        ui.pin.isEnabled = false
        ui.more.isEnabled = false
        ui.showStatus("Reading history…")
        let target = session.target
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result { try request.read() }
            var verified: Location?
            if let target {
                var lookup = Request(path: target.path, visit: Visit(location: target))
                lookup.metadataOnly = true
                if let page = try? result.get(), page.path == target.path,
                   page.family == target.family, page.gitDir == target.gitDir {
                    verified = page.location
                } else if request.path != target.path {
                    verified = try? lookup.read().location
                }
            }
            DispatchQueue.main.async { [verified] in
                guard ticket == self.generation else { return }
                switch result {
                case .success(let page):
                    // An explicit folder may be a subdirectory or alias of a
                    // known tree. Resolve identity before restoring its cursor.
                    if request.gitDir == nil, let prior = self.session.visits.first(where: {
                        $0.location.path == page.path && $0.location.family == page.family &&
                        $0.location.gitDir == page.gitDir && $0.selection != nil
                    }) {
                        self.open(Request(path: page.path, visit: prior))
                        return
                    }
                    self.page = page
                    self.ui.viewing.toolTip = page.path + "\n" + page.family
                    self.ui.window.title = "Super Git  ·  \(page.location.title)  ·  Read Only"
                    self.session.show(Visit(location: page.location, selection: request.selection))
                    self.displayTarget(verified ?? (target == nil ? page.location : nil))
                    self.rebuildSwitcher()
                    self.receive(page, restoring: request.selection, first: true)
                case .failure(let error):
                    self.displayTarget(verified)
                    self.ui.window.title = "Super Git  ·  Log unavailable  ·  Read Only"
                    self.rebuildSwitcher()
                    if !FileManager.default.fileExists(atPath: request.path) {
                        self.failed(ReaderError(message: "Folder missing. Reconnect it or choose Open Folder."))
                    } else {
                        self.failed(error)
                    }
                }
            }
        }
    }

    private func receive(_ result: Page, restoring sha: String?, first: Bool) {
        page = result
        ui.history.append(result.commits)
        let commits = ui.history.commits
        let table = ui.history.table
        if let sha, result.selectionAvailable, !commits.contains(where: { $0.sha == sha }), result.next != nil {
            ui.showStatus("Locating saved commit…")
            nextPage(restoring: sha)
            return
        }
        loading = false
        ui.more.isEnabled = result.next != nil
        if first || sha != nil {
            if let sha, let index = commits.firstIndex(where: { $0.sha == sha }) {
                select(index)
            } else if let sha {
                ui.showStatus("Saved commit \(sha) unavailable in this HEAD history. Select a commit.", warning: true)
                save()
            } else if commits.isEmpty {
                ui.showStatus("No commits yet on this branch.")
                save()
            } else {
                select(0)
            }
        } else {
            count()
        }
        ui.window.makeFirstResponder(table)
        finished()
    }

    @objc private func loadMore() {
        guard !loading else { return }
        nextPage(restoring: nil)
    }

    private func nextPage(restoring sha: String?) {
        guard let page, let cursor = page.next else { return }
        loading = true
        ui.more.isEnabled = false
        let ticket = generation
        var request = Request(path: page.path, visit: Visit(location: page.location))
        request.cursor = cursor
        DispatchQueue.global(qos: .userInitiated).async { [request] in
            let result = Result { try request.read() }
            DispatchQueue.main.async {
                guard ticket == self.generation else { return }
                switch result {
                case .success(let page):
                    // A user selection made during a deep restore takes priority.
                    let pending = self.ui.history.table.selectedRow < 0 ? sha : nil
                    self.receive(page, restoring: pending, first: false)
                case .failure(let error): self.failed(error)
                }
            }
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
            table.scroll(NSPoint(x: 0, y: max(0, y)))
        }
        table.scrollRowToVisible(index)
    }

    private func selected(_ commit: Commit) {
        guard page != nil else { return }
        ui.showDetails(commit)
        session.visits[0].selection = commit.sha
        count()
        save()
    }

    private func count() {
        let total = ui.history.commits.count
        let suffix = page?.next == nil ? "End of history" : "More available"
        let index = ui.history.table.selectedRow
        let position = index < 0 ? "" : "Selected \(index + 1) of "
        ui.showStatus("\(position)\(total) commits    ·    \(suffix)")
    }

    private func save() {
        guard savingEnabled else {
            ui.showStatus("Session unreadable. Changes will not be saved.", warning: true)
            return
        }
        do { try session.save() }
        catch { ui.showStatus("Could not save session. " + error.localizedDescription, warning: true) }
    }

    private func failed(_ error: Error) {
        loading = false
        ui.showStatus("Cannot read log. " + error.localizedDescription, warning: true)
        finished()
    }

    private func finished() {
        guard check else { return }
        DispatchQueue.main.async {
            self.ui.window.contentView?.layoutSubtreeIfNeeded()
            self.ui.window.displayIfNeeded()
            #if UI_TESTS
            Probe.step(self)
            #else
            print(self.ui.viewing.stringValue, self.ui.status.stringValue, self.ui.sha.stringValue)
            NSApp.terminate(nil)
            #endif
        }
    }
}
