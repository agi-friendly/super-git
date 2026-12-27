import AppKit

class CommitList: NSTableView {
    var openDetails: () -> Void = {}
    var moveCue: (Int) -> Void = { _ in }

    override func keyDown(with event: NSEvent) {
        if event.keyCode == 36 || event.keyCode == 76 {
            if selectedRow >= 0 { openDetails() }
            return
        }
        if event.modifierFlags.contains(.command), let key = event.charactersIgnoringModifiers,
           key == "[" || key == "]" {
            moveCue(key == "[" ? -1 : 1)
            return
        }
        super.keyDown(with: event)
    }
}

// A cue changes only its own column. Async replies must never rebuild
// the history, change its selection or reorder the rows underneath a user.
@MainActor
final class CueBoard: NSObject {
    let configure = NSButton(title: "Cues…", target: nil, action: nil)
    let jumpKind = NSPopUpButton(frame: .zero, pullsDown: false)
    let previous = NSButton(title: "Previous", target: nil, action: nil)
    let next = NSButton(title: "Next", target: nil, action: nil)
    let reason = NSTextField(wrappingLabelWithString: "")
    let count = label("", size: 12, weight: .semibold)
    let strip = NSStackView()
    private(set) var evidence = [CueEvidence]()
    private(set) var enabled = false
    private(set) var pending = 0
    private(set) var marked = [Int]()
    private(set) var unknown = 0
    private(set) var batches = 0
    private var destinations = [Int]()
    private var generation = 0
    private weak var table: CommitList?
    private let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("Cues"))
    private var cache = [CuePage: [String: PathEvidence]]()
    private var settings = CueSettings()
    private let queue = OperationQueue()
    var onUpdate: () -> Void = {}
    var catalogState: () -> RepoManagerState? = { nil }
    var interactive = true { didSet { selectionChanged() } }

    var focused: CueEvidence? {
        guard let table, table.numberOfSelectedRows == 1, let row = table.selectedRowIndexes.first, evidence.indices.contains(row) else { return nil }
        return evidence[row]
    }

    override init() {
        super.init()
        queue.maxConcurrentOperationCount = 2
        queue.qualityOfService = .userInitiated
        configure.toolTip = "Highlight matching authors, titles or changed paths without filtering"
        jumpKind.addItems(withTitles: ["Any cue", "Author", "Title", "No key", "Path", "Unverified"])
        jumpKind.setAccessibilityLabel("Choose a cue for Previous and Next")
        jumpKind.toolTip = "Choose where to jump. All rows stay visible."
        jumpKind.target = self
        jumpKind.action = #selector(chooseKind)
        jumpKind.widthAnchor.constraint(equalToConstant: 112).isActive = true
        reason.isSelectable = true
        reason.font = .systemFont(ofSize: 12, weight: .medium)
        reason.maximumNumberOfLines = 2
        reason.lineBreakMode = .byTruncatingTail
        reason.heightAnchor.constraint(equalToConstant: 32).isActive = true
        reason.setContentHuggingPriority(.defaultLow, for: .horizontal)
        reason.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        count.setContentCompressionResistancePriority(.required, for: .horizontal)
        for (button, key, direction) in [(previous, "[", -1), (next, "]", 1)] {
            button.widthAnchor.constraint(equalToConstant: 80).isActive = true
            button.target = self
            button.action = #selector(navigate(_:))
            button.tag = direction
            button.keyEquivalent = key
            button.keyEquivalentModifierMask = .command
            button.toolTip = "\(button.title) matching row   ⌘\(key)"
            button.setAccessibilityLabel("\(button.title) commit with a cue")
        }
        strip.orientation = .horizontal
        strip.alignment = .centerY
        strip.distribution = .fill
        strip.spacing = 12
        strip.detachesHiddenViews = false
        for view in [count, reason, jumpKind, previous, next] as [NSView] { strip.addArrangedSubview(view) }
        strip.isHidden = true
    }

    func install(in table: CommitList, after subject: Int) {
        self.table = table
        table.moveCue = { [weak self] delta in self?.move(delta) }
        column.title = "Cues"
        column.width = 184
        column.minWidth = 150
        column.maxWidth = 300
        column.resizingMask = .userResizingMask
        column.isHidden = true
        table.addTableColumn(column)
        table.moveColumn(table.numberOfColumns - 1, toColumn: subject + 1)
    }

    func cell(at index: Int) -> NSView? {
        guard evidence.indices.contains(index) else { return nil }
        let row = evidence[index]
        let text = label(row.summary, size: 12, weight: .semibold,
                         color: row.kinds.isEmpty || row.kinds == ["No key"] ? .secondaryLabelColor : .systemTeal)
        text.toolTip = ([row.reason] + row.paths).joined(separator: "\n")
        text.setAccessibilityLabel(row.reason)
        return text
    }

    func invalidate() {
        generation += 1
        queue.cancelAllOperations()
        cache.removeAll()
        pending = 0
        evidence.removeAll()
        batches = 0
        update()
    }

    func display(_ items: [CueItem], settings new: CueSettings) {
        if new != settings {
            jumpKind.selectItem(at: 0)
            invalidate()
        }
        settings = new
        generation += 1
        let ticket = generation
        queue.cancelAllOperations()
        enabled = settings.enabled
        strip.isHidden = !enabled
        column.isHidden = !enabled
        configure.title = enabled ? "Cues On…" : "Cues…"
        evidence = []
        pending = 0
        guard enabled else { update(); return }

        let authors = CueSettings.terms(settings.authors)
        let subjects = CueSettings.terms(settings.subjects)
        var groups = [CuePage: [Int]]()
        for (index, item) in items.enumerated() {
            var row = CueEvidence(item, authorTerms: authors, subjectTerms: subjects, noKey: settings.noKey)
            if settings.paths[item.page.location.cueKey]?.isEmpty == false {
                if let prior = cache[item.page]?[item.commit.sha] {
                    row.attach(prior)
                } else {
                    row.pending = true
                    groups[item.page, default: []].append(index)
                }
            }
            evidence.append(row)
        }
        pending = groups.count
        update()
        // Run one bounded request per source page, never one process per
        // commit. Prefer the earliest displayed groups on long histories.
        let catalog = catalogState()
        for (page, indices) in groups.sorted(by: { $0.value[0] < $1.value[0] }) {
            let shas = indices.map { items[$0].commit.sha }
            let prefixes = settings.paths[page.location.cueKey] ?? []
            batches += 1
            queue.addOperation { [weak self] in
                let result = PathEvidence.read(page, shas: shas, prefixes: prefixes, catalog: catalog)
                DispatchQueue.main.async { [weak self] in
                    guard let self, self.generation == ticket else { return }
                    for (index, hit) in zip(indices, result) {
                        self.evidence[index].attach(hit)
                        self.cache[page, default: [:]][hit.sha] = hit
                    }
                    self.pending -= 1
                    self.update()
                }
            }
        }
    }

    private func update() {
        marked = evidence.indices.filter { !evidence[$0].kinds.isEmpty }
        unknown = evidence.filter(\.unknown).count
        chooseKind()
        var status = "\(marked.count) of \(evidence.count) with cues"
        if pending > 0 { status += "   ·   Checking paths…" }
        if unknown > 0 { status += "   ·   \(unknown) unverified" }
        count.stringValue = status
        count.toolTip = status
        onUpdate()
        guard enabled, let table else { return }
        let index = table.column(withIdentifier: column.identifier)
        let visible = table.rows(in: table.visibleRect)
        guard index >= 0, visible.length > 0 else { return }
        let last = min(table.numberOfRows, visible.location + visible.length)
        if visible.location < last {
            table.reloadData(forRowIndexes: IndexSet(integersIn: visible.location..<last),
                             columnIndexes: IndexSet(integer: index))
        }
    }

    @objc private func chooseKind() {
        let kind = jumpKind.titleOfSelectedItem ?? "Any cue"
        switch kind {
        case "Any cue": destinations = marked
        case "Unverified": destinations = evidence.indices.filter { evidence[$0].unknown }
        default: destinations = marked.filter { evidence[$0].kinds.contains(kind) }
        }
        selectionChanged()
    }

    func selectionChanged() {
        jumpKind.isEnabled = enabled && interactive
        let canMove = enabled && interactive && !destinations.isEmpty
        previous.isEnabled = canMove
        next.isEnabled = canMove
        reason.stringValue = (table?.numberOfSelectedRows ?? 0) > 1 ?
            "Select one commit to inspect its cues." : focused?.reason ?? "Select a row to see the reasons."
        reason.toolTip = ([reason.stringValue] + (focused?.paths ?? [])).joined(separator: "\n")
    }

    @objc private func navigate(_ sender: NSButton) { move(sender.tag) }

    private func move(_ direction: Int) {
        guard enabled, interactive, let table, let first = destinations.first, let last = destinations.last else { return }
        let current = table.selectedRow
        let index = direction > 0 ? (destinations.first { $0 > current } ?? first) :
                                    (destinations.last { $0 < current } ?? last)
        table.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
        table.scrollRowToVisible(index)
        table.window?.makeFirstResponder(table)
    }
}
