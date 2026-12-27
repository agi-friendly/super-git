import AppKit

// This belongs to the profile alongside the log cursor. AppKit's global
// autosave would mix practice data with a personal workspace.
struct LogColumnLayout: Codable, Equatable {
    var order: [String] = []
    var visible = ["Graph", "Commit", "Subject", "Author", "Date"]
    var widths: [String: CGFloat] = [:]

    init() {}

    enum CodingKeys: String, CodingKey { case order, visible, widths }

    init(from decoder: Decoder) throws {
        // A damaged display preference must never prevent restoring a draft.
        self.init()
        guard let values = try? decoder.container(keyedBy: CodingKeys.self) else { return }
        order = (try? values.decode([String].self, forKey: .order)) ?? order
        visible = (try? values.decode([String].self, forKey: .visible)) ?? visible
        widths = (try? values.decode([String: CGFloat].self, forKey: .widths)) ?? widths
    }
}

@MainActor
final class LogColumns: NSObject, NSMenuDelegate {
    let button = NSPopUpButton(frame: .zero, pullsDown: true)
    var onChange: (LogColumnLayout?) -> Void = { _ in }

    private unowned let table: NSTableView
    private var layout = LogColumnLayout()
    private var defaults = [NSTableColumn]()
    private var defaultWidths = [String: CGFloat]()
    private var graph = true
    private var graphWidth: CGFloat = 62
    private var applying = false
    private weak var viewport: NSClipView?
    private var observers = [NSKeyValueObservation]()

    private static let fields: [(id: String, title: String, width: CGFloat, minimum: CGFloat)] = [
        ("Graph", "Graph", 62, 62),
        ("Commit", "Commit", 98, 88),
        ("Subject", "Subject", 410, 175),
        ("Author", "Author", 116, 75),
        ("Date", "Commit Date", 112, 104),
        ("Committer", "Committer", 140, 88),
        ("AuthorTime", "Author Date & Time", 206, 140),
        ("CommitTime", "Commit Date & Time", 206, 140),
        ("Source", "Source", 140, 88),
    ]

    init(table: LogTableView, cues: CueBoard, checks: CheckpointBar) {
        self.table = table
        super.init()
        // Let Subject fill unused space only until explicitly sized. Native
        // autoresizing also emits width changes when a cue column appears.
        table.style = .plain
        table.columnAutoresizingStyle = .noColumnAutoresizing
        table.allowsColumnResizing = true
        for field in Self.fields {
            let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(field.id))
            column.title = field.title
            column.minWidth = field.minimum
            column.maxWidth = field.id == "Subject" || field.id == "Graph" ? 4000 : 1600
            column.width = field.width
            column.resizingMask = .userResizingMask
            column.isHidden = !layout.visible.contains(field.id)
            if field.id == "Date" { column.headerToolTip = "Commit date in the committer’s recorded time zone" }
            table.addTableColumn(column)
        }
        cues.install(in: table, after: 2)
        checks.install(in: table)
        defaults = table.tableColumns
        for column in defaults {
            let id = column.identifier.rawValue
            defaultWidths[id] = column.width
            if id == "Since" || id == "Cues" {
                // Their owners decide availability, independent of the user's
                // layout. Their width and position still belong to this table.
                observers.append(column.observe(\.isHidden) { [weak self] _, _ in
                    MainActor.assumeIsolated { self?.fitSubject() }
                })
            }
        }
        button.addItem(withTitle: "Columns")
        button.setAccessibilityLabel("Choose visible log columns")
        button.toolTip = "Choose columns or restore defaults. Drag headers and dividers to arrange the log."
        button.menu?.delegate = self
        let headerMenu = NSMenu()
        headerMenu.delegate = self
        table.headerView?.menu = headerMenu
    }

    private var order: [String] { table.tableColumns.map { $0.identifier.rawValue } }

    func restore(_ saved: LogColumnLayout?) {
        layout = LogColumnLayout()
        var columns = defaults
        if let saved {
            var arranged = [NSTableColumn]()
            for id in saved.order {
                if let index = columns.firstIndex(where: { $0.identifier.rawValue == id }) {
                    arranged.append(columns.remove(at: index))
                }
            }
            columns = arranged + columns
            let visible = Self.fields.map(\.id).filter(saved.visible.contains)
            if visible.contains(where: Self.informative) { layout.visible = visible }
            for column in defaults {
                let id = column.identifier.rawValue
                if let value = saved.widths[id], value.isFinite,
                   value >= column.minWidth, value <= min(column.maxWidth, 4000) {
                    layout.widths[id] = value
                }
            }
        }
        applying = true
        for (index, column) in columns.enumerated() {
            let from = table.column(withIdentifier: column.identifier)
            if from != index { table.moveColumn(from, toColumn: index) }
            let id = column.identifier.rawValue
            column.width = layout.widths[id] ?? defaultWidths[id]!
        }
        layout.order = order
        applying = false
        update()
    }

    func display(graph: Bool, width: CGFloat) {
        self.graph = graph
        graphWidth = width
        update()
    }

    private func update() {
        let separateSource = layout.visible.contains("Source")
        applying = true
        for column in defaults {
            let id = column.identifier.rawValue
            if id == "Graph" {
                // Preserve provenance even if the graph was hidden. In a
                // combined log the drawing gives way to exactly one Source.
                column.title = graph ? "Graph" : "Source"
                // A wider merge still needs room for every parent lane.
                column.maxWidth = graph ? 4000 : 1600
                column.minWidth = graph ? min(column.maxWidth, graphWidth) : 88
                column.isHidden = graph ? !layout.visible.contains(id) : separateSource
                let preferred = graph ? max(layout.widths[id] ?? 62, graphWidth) :
                    (layout.widths["Source"] ?? defaultWidths["Source"]!)
                column.width = min(column.maxWidth, preferred)
            } else if id != "Cues" && id != "Since" {
                column.isHidden = !layout.visible.contains(id)
                if id == "Source" { column.width = layout.widths[id] ?? defaultWidths[id]! }
            }
        }
        applying = false
        if let clip = table.enclosingScrollView?.contentView, clip !== viewport {
            NotificationCenter.default.removeObserver(self, name: NSView.frameDidChangeNotification, object: viewport)
            viewport = clip
            clip.postsFrameChangedNotifications = true
            NotificationCenter.default.addObserver(self, selector: #selector(fitSubject(_:)),
                                                   name: NSView.frameDidChangeNotification, object: clip)
        }
        fitSubject()
    }

    @objc private func fitSubject(_ notification: Notification? = nil) {
        guard !applying, let viewport, viewport.bounds.width > 0 else { return }
        applying = true
        defer { applying = false }
        let visible = defaults.filter { !$0.isHidden }
        let gaps = CGFloat(visible.count) * table.intercellSpacing.width
        if layout.widths["Subject"] == nil, let subject = visible.first(where: { $0.identifier.rawValue == "Subject" }) {
            let others = visible.filter { $0 !== subject }.reduce(CGFloat.zero) { $0 + $1.width }
            let available = floor(viewport.bounds.width - others - gaps)
            let width = max(subject.minWidth, min(subject.maxWidth, available))
            if subject.width != width { subject.width = width }
        }
        // NSTableView keeps its old document width when a column is hidden.
        // Reclaim it so resetting from a wide layout cannot leave an empty viewport.
        let width = max(viewport.bounds.width, visible.reduce(gaps) { $0 + $1.width })
        if table.frame.width != width {
            table.setFrameSize(NSSize(width: width, height: table.frame.height))
        }
    }

    func moved() {
        guard !applying else { return }
        layout.order = order
        onChange(layout)
    }

    func resized(_ column: NSTableColumn) {
        guard !applying, !column.isHidden else { return }
        let id = column.identifier.rawValue
        let key = id == "Graph" && !graph ? "Source" : id
        guard layout.widths[key] != column.width else { return }
        layout.widths[key] = column.width
        fitSubject()
        onChange(layout)
    }

    private static func informative(_ id: String) -> Bool {
        id != "Source" && id != "Graph"
    }

    private func canToggle(_ id: String) -> Bool {
        !layout.visible.contains(id) || layout.visible.contains { $0 != id && Self.informative($0) }
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        menu.autoenablesItems = false
        if menu === button.menu { menu.addItem(withTitle: "Columns", action: nil, keyEquivalent: "") }
        for field in Self.fields {
            let item = menu.addItem(withTitle: field.title, action: #selector(toggle(_:)), keyEquivalent: "")
            item.identifier = NSUserInterfaceItemIdentifier(field.id)
            item.state = layout.visible.contains(field.id) ? .on : .off
            if !graph && field.id == "Source" {
                item.title = "Source in All Views"
                item.toolTip = "Sources always appear in filtered and combined logs."
                if item.state == .off { item.state = .mixed }
            }
            if !graph && field.id == "Graph" {
                item.title = "Graph in Full History"
            }
            item.isEnabled = canToggle(field.id)
            item.target = self
        }
        menu.addItem(.separator())
        let reset = menu.addItem(withTitle: "Restore Default Columns", action: #selector(resetLayout), keyEquivalent: "")
        reset.identifier = NSUserInterfaceItemIdentifier("RestoreColumns")
        reset.target = self
    }

    @objc private func toggle(_ sender: NSMenuItem) {
        guard let id = sender.identifier?.rawValue, canToggle(id) else { return }
        if let index = layout.visible.firstIndex(of: id) {
            layout.visible.remove(at: index)
        } else {
            layout.visible.append(id)
        }
        update()
        if layout.visible.contains(id), let index = order.firstIndex(of: id), !table.tableColumns[index].isHidden {
            table.scrollColumnToVisible(index)
        }
        onChange(layout)
    }

    @objc private func resetLayout() {
        restore(nil)
        onChange(nil)
    }
}
