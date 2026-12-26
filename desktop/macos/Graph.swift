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
    private let graphColumn = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("Graph"))
    private(set) var entries = [LogEntry]()
    private var drawsGraph = true
    private(set) var graphs = [GraphRow]()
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

    override init() {
        super.init()
        table.headerView = HistoryHeader(frame: NSRect(x: 0, y: 0, width: 0, height: 28))
        table.rowHeight = 30
        table.intercellSpacing = NSSize(width: 8, height: 0)
        table.usesAlternatingRowBackgroundColors = true
        table.allowsColumnReordering = true
        table.allowsMultipleSelection = true
        table.setAccessibilityHelp("Command-click to toggle rows. Shift selects a range. Command-C copies the visible text columns.")
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.setAccessibilityLabel("Commit history")
        for (title, width) in [("Graph", 62), ("Commit", 98), ("Subject", 410),
                               ("Author", 116), ("Date", 94)] {
            let column = title == "Graph" ? graphColumn :
                NSTableColumn(identifier: NSUserInterfaceItemIdentifier(title))
            column.title = title
            column.width = CGFloat(width)
            column.minWidth = title == "Subject" ? 175 : CGFloat(width)
            column.maxWidth = title == "Subject" || title == "Graph" ? 4000 : CGFloat(width)
            column.resizingMask = title == "Subject" ? [.autoresizingMask] : []
            table.addTableColumn(column)
        }
        cues.install(in: table, after: 2)
        checks.install(in: table)
        table.delegate = self
        table.dataSource = self
    }

    func display(_ rows: [LogEntry], graph: Bool) {
        revision += 1
        table.deselectAll(nil)
        entries = rows
        drawsGraph = graph
        graphs.removeAll(keepingCapacity: true)
        graphColumn.title = graph ? "Graph" : "Source"
        var lanes = [String]()
        var width: CGFloat = graph ? 62 : 125
        if graph {
            for row in rows {
                let graph = GraphRow(commit: row.commit, lanes: &lanes)
                graphs.append(graph)
                width = max(width, 18 + 16 * CGFloat(max(lanes.count, graph.node + 1)))
            }
        }
        if let subject = table.tableColumns.first(where: { $0.identifier.rawValue == "Subject" }) {
            subject.width += graphColumn.width - width
        }
        graphColumn.width = width
        table.reloadData()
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
        if column == graphColumn && !drawsGraph { key = NSUserInterfaceItemIdentifier("Source") }
        let view = table.makeView(withIdentifier: key, owner: self)
        if column == graphColumn && drawsGraph {
            let graph = view as? GraphCell ?? GraphCell()
            graph.identifier = key
            graph.graph = graphs[row]
            graph.setAccessibilityElement(true)
            graph.setAccessibilityRole(.staticText)
            graph.setAccessibilityLabel("\(commit.parents.count) parents")
            return graph
        }

        let cell = view as? NSTableCellView ?? NSTableCellView()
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
        if key.rawValue == "Subject" {
            let prefix = linked.contains(entry.id) ? "Linked commit, " : ""
            cell.textField?.setAccessibilityLabel(prefix + value)
        }
        if key.rawValue == "Subject", !entry.names.isEmpty {
            cell.toolTip = ([commit.subject] + entry.names).joined(separator: "\n")
            cell.textField?.setAccessibilityLabel(cell.toolTip)
        }
        return cell
    }

    // A drawing has no textual column. When it turns into Source in a
    // combined or filtered view, that column is part of the copied rows.
    var textColumns: [String] {
        table.tableColumns.compactMap { column in
            if column.isHidden { return nil }
            if column == graphColumn { return drawsGraph ? nil : "Source" }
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
                let extra = entry.names.count > 1 ? " +\(entry.names.count - 1)" : ""
                return "[" + Reference.title(first) + extra + "]  "
            } ?? ""
            return (linked.contains(entry.id) ? "↗  " : "") + decoration + subject
        case "Since": return checks.text(at: row)
        case "Cues": return cues.evidence.indices.contains(row) ? cues.evidence[row].summary : ""
        case "Author": return commit.author
        case "Date": return commit.date
        default: return ""
        }
    }
}
