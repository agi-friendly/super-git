import AppKit

// Each lane waits for a specific parent. Carry it across pages, including
// parents that have no visible row yet. Topological order puts children first.
struct GraphRow {
    let node: Int
    let incoming: Int
    let continuing: [(from: Int, to: Int)]
    let parents: [Int]

    init(commit: Commit, lanes: inout [String]) {
        let before = lanes
        let column = before.firstIndex(of: commit.sha) ?? before.count
        node = column
        incoming = before.count
        if column < lanes.count { lanes.remove(at: column) }
        var insertAt = column
        for parent in commit.parents where !lanes.contains(parent) {
            lanes.insert(parent, at: insertAt)
            insertAt += 1
        }
        continuing = before.enumerated().compactMap { index, sha in
            guard index != column, let next = lanes.firstIndex(of: sha) else { return nil }
            return (index, next)
        }
        parents = commit.parents.compactMap { lanes.firstIndex(of: $0) }
    }
}

final class GraphCell: NSView {
    var graph: GraphRow? { didSet { needsDisplay = true } }
    override var isFlipped: Bool { true }

    override func draw(_ dirtyRect: NSRect) {
        guard let row = graph else { return }
        let colors: [NSColor] = [.systemBlue, .systemOrange, .systemGreen, .systemPurple]
        let mid = bounds.midY
        func x(_ lane: Int) -> CGFloat { 16 + CGFloat(lane) * 16 }
        func line(_ from: Int, _ top: CGFloat, _ to: Int, _ bottom: CGFloat, color: Int) {
            let path = NSBezierPath()
            path.move(to: NSPoint(x: x(from), y: top))
            let center = (top + bottom) / 2
            path.curve(to: NSPoint(x: x(to), y: bottom),
                       controlPoint1: NSPoint(x: x(from), y: center),
                       controlPoint2: NSPoint(x: x(to), y: center))
            path.lineWidth = 2
            colors[color % colors.count].setStroke()
            path.stroke()
        }
        for lane in 0..<row.incoming {
            line(lane, 0, lane, mid, color: lane)
        }
        for segment in row.continuing {
            line(segment.from, mid, segment.to, bounds.height, color: segment.from)
        }
        for parent in row.parents {
            line(row.node, mid, parent, bounds.height, color: parent)
        }

        let radius: CGFloat = row.parents.count > 1 ? 6 : 4
        let circle = NSBezierPath(ovalIn: NSRect(x: x(row.node) - radius, y: mid - radius,
                                                 width: radius * 2, height: radius * 2))
        colors[row.node % colors.count].setFill()
        circle.fill()
        NSColor.textBackgroundColor.setStroke()
        circle.lineWidth = 1.5
        circle.stroke()
    }
}

// Keep scrolled graph lines and subjects out of the column labels.
final class HistoryHeader: NSTableHeaderView {
    override var isOpaque: Bool { true }

    override func draw(_ dirtyRect: NSRect) {
        NSColor.windowBackgroundColor.setFill()
        dirtyRect.fill()
        super.draw(dirtyRect)
    }
}

// Preserve the exact caption as text for copy and accessibility. Selected
// rows follow the system contrast instead of painting blue on blue.
private final class SubjectCell: NSTableCellView {
    private var caption = ""
    private var ref = NSRange()
    private var color = NSColor.labelColor

    override var backgroundStyle: NSView.BackgroundStyle {
        didSet { if oldValue != backgroundStyle { render() } }
    }

    func display(_ text: String, first: String?, subject: String) {
        caption = text
        let length = first == nil ? 0 : (text as NSString).length - (subject as NSString).length
        ref = NSRange(location: 0, length: length)
        color = first?.hasPrefix("HEAD") == true ? .systemTeal :
            (first?.hasPrefix("refs/tags/") == true ? .systemOrange : .systemBlue)
        render()
    }

    private func render() {
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineBreakMode = .byTruncatingTail
        let value = NSMutableAttributedString(string: caption, attributes: [
            .font: NSFont.systemFont(ofSize: 14), .paragraphStyle: paragraph,
        ])
        if ref.length > 0 {
            value.addAttribute(.font, value: NSFont.systemFont(ofSize: 13, weight: .semibold), range: ref)
            if backgroundStyle != .emphasized {
                value.addAttribute(.foregroundColor, value: color, range: ref)
            }
        }
        textField?.attributedStringValue = value
    }
}

@MainActor
final class HistoryTable: NSObject, NSTableViewDataSource, NSTableViewDelegate {
    let table = LogTableView()
    private(set) var revision = 0
    var selection: [LogEntry] {
        table.selectedRowIndexes.compactMap { entries.indices.contains($0) ? entries[$0] : nil }
    }
    var onMultiple: ([LogEntry]) -> Void = { _ in }
    let cues = CueBoard()
    let checks = CheckpointBar()
    private lazy var columns = LogColumns(table: table, cues: cues, checks: checks)
    var columnsButton: NSPopUpButton { columns.button }
    var onLayoutChange: (LogColumnLayout?) -> Void = { _ in }
    func restoreLayout(_ layout: LogColumnLayout?) { columns.restore(layout) }
    private(set) var entries = [LogEntry]()
    private var drawsGraph = true
    private(set) var graphs = [GraphRow]()
    private(set) var outgoingLanes = [String]()
    var commits: [Commit] { entries.map(\.commit) }
    var linked = Set<LogEntry.ID>() {
        didSet {
            guard oldValue != linked else { return }
            let visible = table.rows(in: table.visibleRect)
            let index = table.column(withIdentifier: NSUserInterfaceItemIdentifier("Subject"))
            guard visible.length > 0, index >= 0 else { return }
            table.reloadData(forRowIndexes: IndexSet(integersIn: visible.location..<(visible.location + visible.length)),
                             columnIndexes: IndexSet(integer: index))
        }
    }
    var onClear: () -> Void = {}
    var onSelect: (LogEntry) -> Void = { _ in }
    var onNearEnd: (_ stepPastLast: Bool) -> Bool = { _ in false }
    var onJump: (_ oldest: Bool) -> Bool = { _ in false }

    override init() {
        super.init()
        table.headerView = HistoryHeader(frame: NSRect(x: 0, y: 0, width: 0, height: 28))
        table.rowHeight = 30
        table.intercellSpacing = NSSize(width: 8, height: 0)
        table.usesAlternatingRowBackgroundColors = true
        table.allowsColumnReordering = true
        table.allowsMultipleSelection = true
        table.setAccessibilityHelp("Scroll down for older commits. Command-Down and Command-Up jump to the oldest and newest ends. Command-click to toggle rows. Shift selects a range. Command-C copies the visible text columns.")
        table.setAccessibilityLabel("Commit history")
        columns.onChange = { [weak self] layout in self?.onLayoutChange(layout) }
        table.delegate = self
        table.dataSource = self
    }

    func display(_ rows: [LogEntry], graph: Bool, initialLanes: [String] = []) {
        revision += 1
        table.deselectAll(nil)
        entries = rows
        drawsGraph = graph
        graphs.removeAll(keepingCapacity: true)
        var lanes = initialLanes
        var width: CGFloat = graph ? 62 : 125
        if graph {
            for row in rows {
                let graph = GraphRow(commit: row.commit, lanes: &lanes)
                graphs.append(graph)
                width = max(width, 18 + 16 * CGFloat(max(graph.incoming, lanes.count, graph.node + 1)))
            }
        }
        outgoingLanes = lanes
        columns.display(graph: graph, width: width)
        table.reloadData()
    }

    func tableViewColumnDidMove(_ notification: Notification) { columns.moved() }

    func tableViewColumnDidResize(_ notification: Notification) {
        if let column = notification.userInfo?["NSTableColumn"] as? NSTableColumn {
            columns.resized(column)
        }
    }

    // Labels can arrive after the user has scrolled or selected a range.
    // Repainting those cells must not trigger another selection or Git read.
    func relabel(_ rows: [LogEntry]) {
        guard rows.map(\.rowKey) == entries.map(\.rowKey) else { return }
        entries = rows
        let visible = table.rows(in: table.visibleRect)
        guard visible.length > 0, visible.location < rows.count else { return }
        let indexes = table.tableColumns.indices.filter { i in
            let column = table.tableColumns[i]
            let key = column.identifier.rawValue
            return !column.isHidden && (key == "Subject" || key == "Source" || (key == "Graph" && !drawsGraph))
        }
        guard !indexes.isEmpty else { return }
        let end = min(rows.count, visible.location + visible.length)
        table.reloadData(forRowIndexes: IndexSet(integersIn: visible.location..<end),
                         columnIndexes: IndexSet(indexes))
    }

    func numberOfRows(in tableView: NSTableView) -> Int { entries.count }

    func tableViewSelectionDidChange(_ notification: Notification) {
        revision += 1
        cues.selectionChanged()
        if table.numberOfSelectedRows > 1 {
            onMultiple(selection)
        } else if entries.indices.contains(table.selectedRow) {
            onSelect(entries[table.selectedRow])
        } else {
            onClear()
        }
    }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        guard var key = column?.identifier else { return nil }
        if key.rawValue == "Since" { return checks.cell(at: row) }
        if key.rawValue == "Cues" { return cues.cell(at: row) }
        let entry = entries[row]
        let commit = entry.commit
        if key.rawValue == "Graph" && !drawsGraph { key = NSUserInterfaceItemIdentifier("Source") }
        let view = table.makeView(withIdentifier: key, owner: self)
        if key.rawValue == "Graph" && drawsGraph {
            let graph = view as? GraphCell ?? GraphCell()
            graph.identifier = key
            graph.graph = graphs[row]
            graph.setAccessibilityElement(true)
            graph.setAccessibilityRole(.staticText)
            graph.setAccessibilityLabel("\(commit.parents.count) parents")
            return graph
        }

        let cell = view as? NSTableCellView ?? (key.rawValue == "Subject" ? SubjectCell() : NSTableCellView())
        if cell.textField == nil {
            cell.identifier = key
            let label = NSTextField(labelWithString: "")
            label.lineBreakMode = .byTruncatingTail
            label.font = key.rawValue == "Commit" ? .monospacedSystemFont(ofSize: 12, weight: .regular) :
                .systemFont(ofSize: key.rawValue == "Subject" ? 14 : 13)
            cell.addSubview(label)
            cell.textField = label
            label.translatesAutoresizingMaskIntoConstraints = false
            NSLayoutConstraint.activate([
                label.leadingAnchor.constraint(equalTo: cell.leadingAnchor),
                label.trailingAnchor.constraint(equalTo: cell.trailingAnchor),
                label.centerYAnchor.constraint(equalTo: cell.centerYAnchor),
            ])
        }
        let value = text(for: key.rawValue, row: row)
        cell.textField?.stringValue = value
        cell.toolTip = value
        if key.rawValue == "Source" {
            cell.textField?.font = .systemFont(ofSize: 13, weight: .semibold)
            cell.textField?.lineBreakMode = .byTruncatingMiddle
            cell.toolTip = entry.source.path + "\n" + commit.sha
        }
        if key.rawValue == "Commit" { cell.toolTip = commit.sha }
        if let subject = cell as? SubjectCell {
            let title = commit.subject.isEmpty ? "(No subject)" : commit.subject
            subject.display(value, first: entry.names.first, subject: title)
            cell.toolTip = ([title] + entry.names).joined(separator: "\n")
            let prefix = linked.contains(entry.id) ? "Linked commit, " : ""
            cell.textField?.setAccessibilityLabel(prefix + (cell.toolTip ?? value))
        }
        return cell
    }

    // A drawing has no textual column. When it turns into Source in a
    // combined or filtered view, that column is part of the copied rows.
    var textColumns: [String] {
        table.tableColumns.compactMap { column in
            if column.isHidden { return nil }
            if column.identifier.rawValue == "Graph" { return drawsGraph ? nil : "Source" }
            return column.identifier.rawValue
        }
    }

    func text(for key: String, row: Int) -> String {
        let entry = entries[row]
        let commit = entry.commit
        switch key {
        case "Source": return entry.label
        case "Commit": return String(commit.sha.prefix(10))
        case "Subject":
            let subject = commit.subject.isEmpty ? "(No subject)" : commit.subject
            let decoration = entry.names.first.map { first -> String in
                let extra = entry.extraLabels > 0 ? " +\(entry.extraLabels)" : ""
                return "[" + Reference.title(first) + extra + "]  "
            } ?? ""
            return (linked.contains(entry.id) ? "↗  " : "") + decoration + subject
        case "Since": return checks.text(at: row)
        case "Cues": return cues.evidence.indices.contains(row) ? cues.evidence[row].summary : ""
        case "Author": return commit.author
        case "Date": return commit.date
        case "Committer": return commit.committer ?? "—"
        case "AuthorTime": return commit.authoredAt ?? "—"
        case "CommitTime": return commit.committedAt ?? "—"
        default: return ""
        }
    }
}
