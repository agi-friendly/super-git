import AppKit

// This review is local to Manager. Previewing paths is not approval to
// keep reading them, and cancelling a slow helper must not commit a grant.
@MainActor
final class FamilyReview: NSObject {
    typealias Prepare = (ScanControl) throws -> RepoManagerState
    typealias Finish = (RepoManagerState?, String) throws -> Void

    let preview = NSButton(title: "Preview Family", target: nil, action: nil)
    let approve = NSButton(title: "Track Family", target: nil, action: nil)
    let cancel = NSButton(title: "Cancel", target: nil, action: nil)
    let pause = NSButton(title: "Pause Updates", target: nil, action: nil)
    let limited = NSButton(checkboxWithTitle: "Exclude worktrees outside these folders", target: nil, action: nil)
    let status = label("", weight: .medium)
    private let add = NSButton(title: "Add Linked Folder…", target: nil, action: nil)
    private let reset = NSButton(title: "Reset Folders", target: nil, action: nil)
    private let list = NSTextView()
    private let anchor: RepoEntry
    private let state: RepoManagerState
    private let known: [Location]
    private let window: NSWindow
    private let previous: NSView
    private let title: String
    private let prepare: Prepare
    private let finish: Finish
    private let settled: () -> Void
    private var job: ScanControl?
    private let required: [String]
    private(set) var roots: [String]
    private(set) var snapshot: FamilySnapshot?
    var busy: Bool { job != nil }

    init(window: NSWindow, entry: RepoEntry, state: RepoManagerState, known: [Location],
         prepare: @escaping Prepare, finish: @escaping Finish, settled: @escaping () -> Void) {
        self.window = window
        previous = window.contentView!
        title = window.title
        self.state = state
        self.anchor = entry
        self.known = known
        self.prepare = prepare
        self.finish = finish
        self.settled = settled
        let place = entry.location
        let parent = (place.path as NSString).deletingLastPathComponent
        let admin = URL(fileURLWithPath: place.gitDir, isDirectory: true)
        let common = entry.main ? admin : admin.deletingLastPathComponent().deletingLastPathComponent()
        let primaryParent = common.deletingLastPathComponent().deletingLastPathComponent().path
        required = primaryParent.utf8.elementsEqual(parent.utf8) ? [parent] : [primaryParent, parent]
        roots = required
        super.init()
        let grant = state.tracking(place)
        let prior = state.entries.filter {
            $0.location.family == place.family && $0.location.instance == place.instance
        }
        let candidates = grant?.parents.map(\.path) ?? prior.map { ($0.location.path as NSString).deletingLastPathComponent }
        for path in candidates where !roots.containsPath(path) { roots.append(path) }
        limited.state = grant?.includedOnly == true ? .on : .off
        pause.isHidden = grant == nil || grant?.paused == true
        if let grant { approve.title = grant.paused ? "Resume Tracking" : "Update Tracking" }
        build()
        explain("Review the folders, then preview this family. Nothing has been saved.")
        render()
    }

    private func build() {
        for (button, action) in [(add, #selector(choose)), (preview, #selector(inspect)), (reset, #selector(clear)),
                                 (cancel, #selector(dismiss)), (approve, #selector(save)), (pause, #selector(suspend))] {
            button.target = self
            button.action = action
        }
        cancel.keyEquivalent = "\u{1b}"
        approve.bezelColor = .systemBlue
        let heading = label("Track Git Family   /   " + anchor.location.name, size: 19, weight: .semibold)
        let anchorPath = label(anchor.location.path, color: .secondaryLabelColor)
        anchorPath.toolTip = anchor.location.path
        let help = NSTextField(wrappingLabelWithString:
            "Include the direct parent of each linked checkout. Preview checks this Git family only, without searching subfolders. " +
            "After approval, Manager and Refresh can add verified worktrees in these folders to the catalog. " +
            "Tabs, spaces, work target and drafts stay unchanged. Forgotten checkouts stay hidden.")
        limited.target = self
        limited.action = #selector(scopeChanged)
        limited.toolTip = "Use individual checkout verification when other linked folders lie outside this catalog scope."
        let folders = NSStackView(views: [add, reset, NSView(), limited, preview])
        let actions = NSStackView(views: [pause, NSView(), cancel, approve])
        list.isEditable = false
        list.isSelectable = true
        list.isRichText = false
        list.textContainerInset = NSSize(width: 12, height: 10)
        list.textContainer?.widthTracksTextView = true
        list.autoresizingMask = [.width]
        list.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
        list.setAccessibilityLabel("Proposed folders and family members")
        let scroll = NSScrollView()
        scroll.documentView = list
        scroll.hasVerticalScroller = true
        scroll.borderType = .bezelBorder
        let body = Surface(views: [heading, anchorPath, help, folders, scroll, status, actions])
        body.orientation = .vertical
        body.alignment = .leading
        body.distribution = .fill
        body.spacing = 12
        body.edgeInsets = NSEdgeInsets(top: 24, left: 30, bottom: 22, right: 30)
        for view in body.arrangedSubviews { view.widthAnchor.constraint(equalTo: body.widthAnchor, constant: -60).isActive = true }
        window.title = "Track Git Family"
        window.contentView = body
        window.makeFirstResponder(preview)
    }

    private func explain(_ text: String, warning: Bool = false) {
        status.stringValue = text
        status.toolTip = text
        status.textColor = warning ? .systemOrange : .labelColor
    }

    private func render() {
        add.isEnabled = !busy && roots.count < RepoManagerState.limit
        reset.isEnabled = !busy && roots.count > required.count
        preview.isEnabled = !busy
        limited.isEnabled = !busy
        pause.isEnabled = !busy
        approve.isEnabled = !busy && snapshot != nil
        var lines = ["DIRECT PARENT FOLDERS  ·  \(roots.count)"]
        lines += roots.map { "  " + $0 }
        if let snapshot {
            if snapshot.excluded > 0 {
                lines += ["", "EXCLUDED  ·  \(snapshot.excluded) outside scope. Included checkouts verified individually."]
            }
            lines += ["", "WORKTREES  ·  \(snapshot.entries.count)"]
            for row in snapshot.entries {
                var labels = [row.main ? "Main" : "Linked", row.branch]
                if row.locked { labels.append("Locked") }
                if !row.available { labels.append(row.status.capitalized) }
                if state.isForgotten(row.path) { labels.append("Forgotten · excluded") }
                else if state.entry(row.path) != nil { labels.append("Registered") }
                else if row.available { labels.append("New") }
                lines += ["", labels.joined(separator: "  ·  "), "  " + row.path]
            }
        }
        list.string = lines.joined(separator: "\n")
        list.scrollToBeginningOfDocument(nil)
    }

    @objc private func scopeChanged() {
        snapshot = nil
        explain("Scope changed. Preview again before saving.")
        render()
    }

    @objc private func choose() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.resolvesAliases = false
        panel.allowsMultipleSelection = true
        panel.prompt = "Include Parent Folders"
        panel.message = "Choose folders containing linked worktrees. No recursive search will run."
        panel.beginSheetModal(for: window) { [weak self] answer in
            if answer == .OK { self?.addParents(panel.urls.map(\.path)) }
        }
    }

    func addParents(_ paths: [String]) {
        guard !busy else { return }
        snapshot = nil
        var proposed = roots
        for path in paths where !proposed.containsPath(path) { proposed.append(path) }
        if proposed.count <= RepoManagerState.limit {
            roots = proposed
            explain("Preview again to check the proposed folders.")
        } else {
            explain("Include up to 32 direct parent folders.", warning: true)
        }
        render()
    }

    @objc private func clear() {
        roots = required
        addParents([])
    }

    @objc private func dismiss() {
        job?.cancel()
        job = nil
        try? finish(nil, "")
    }

    func restore() {
        window.contentView = previous
        window.title = title
    }

    @objc private func suspend() {
        guard !busy, !pause.isHidden else { return }
        var next = state
        guard let index = next.trackedFamilies?.firstIndex(where: { $0.matches(anchor.location) }) else { return }
        next.trackedFamilies?[index].paused = true
        do {
            try finish(next, "Updates paused. Saved members stay visible and are checked when opened.")
        } catch { explain("Could not save. Tracking is unchanged.", warning: true) }
    }

    @objc private func inspect() { request(approval: nil) }
    @objc private func save() {
        if let snapshot { request(approval: snapshot) }
    }

    private func request(approval: FamilySnapshot?) {
        guard !busy else { return }
        let control = ScanControl()
        job = control
        let proposed = roots
        let includedOnly: Bool? = limited.state == .on ? true : nil
        let place = anchor.location
        let prior = known
        let prepare = prepare
        snapshot = nil
        render()
        explain(approval == nil ? "Checking the proposed family…" : "Rechecking the reviewed members…")
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let result = Result { () throws -> (FamilySnapshot, RepoManagerState?) in
                // Recheck a selected scan row under its original search
                // boundary before any wider family operation.
                var next = try prepare(control)
                let live = try FamilySnapshot.read(place, roots: approval == nil ? proposed : nil,
                                                   parents: approval?.parents, proof: approval?.proof,
                                                   includedOnly: includedOnly, control: control)
                guard approval != nil else { return (live, nil) }
                try next.enroll(live, includedOnly: includedOnly, known: prior, control: control)
                return (live, next)
            }
            DispatchQueue.main.async { [weak self] in
                guard let self, self.job === control else { return }
                self.job = nil
                do {
                    let (live, next) = try result.get()
                    guard !control.stopped else { throw FamilySnapshot.changed }
                    if let next {
                        try self.finish(next, "Family tracking saved. Refresh checks new members in the approved folders.")
                        return
                    }
                    self.snapshot = live
                    let available = live.entries.filter { $0.available && !self.state.isForgotten($0.path) }.count
                    self.explain("\(available) verified worktrees included · \(live.excluded) outside. Review all paths before confirming.")
                } catch {
                    let message = (error as? ReaderError)?.message ?? "Could not verify or save this family. Review and try again."
                    self.explain(message, warning: true)
                }
                self.render()
                self.settled()
            }
        }
    }
}
