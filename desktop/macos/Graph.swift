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
private final class HistoryHeader: NSTableHeaderView {
    override var isOpaque: Bool { true }

    override func draw(_ dirtyRect: NSRect) {
        NSColor.windowBackgroundColor.setFill()
        dirtyRect.fill()
        super.draw(dirtyRect)
    }
}

final class HistoryTable: NSObject, NSTableViewDataSource, NSTableViewDelegate {
    let table = NSTableView()
    private let graphColumn = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("Graph"))
    private var lanes = [String]()
    private(set) var graphs = [GraphRow]()
    private(set) var commits = [Commit]()
    var onSelect: (Commit) -> Void = { _ in }

    override init() {
        super.init()
        table.headerView = HistoryHeader(frame: NSRect(x: 0, y: 0, width: 0, height: 28))
        table.rowHeight = 30
        table.intercellSpacing = NSSize(width: 8, height: 0)
        table.usesAlternatingRowBackgroundColors = true
        table.allowsColumnReordering = false
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.setAccessibilityLabel("Commit history")
        for (title, width) in [("Graph", 74), ("Commit", 112), ("Subject", 520),
                               ("Author", 152), ("Date", 110)] {
            let column = title == "Graph" ? graphColumn :
                NSTableColumn(identifier: NSUserInterfaceItemIdentifier(title))
            column.title = title
            column.width = CGFloat(width)
            column.minWidth = title == "Subject" ? 200 : CGFloat(width)
            column.maxWidth = title == "Subject" || title == "Graph" ? 4000 : CGFloat(width)
            column.resizingMask = title == "Subject" ? [.autoresizingMask] : []
            table.addTableColumn(column)
        }
        table.delegate = self
        table.dataSource = self
    }

    func reset() {
        table.deselectAll(nil)
        graphs.removeAll()
        commits.removeAll()
        lanes.removeAll()
        graphColumn.width = 74
        table.reloadData()
    }

    func append(_ rows: [Commit]) {
        for commit in rows {
            graphs.append(GraphRow(commit: commit, lanes: &lanes))
            graphColumn.width = max(graphColumn.width, 18 + 16 * CGFloat(lanes.count))
        }
        commits.append(contentsOf: rows)
        // Recompute the scroll range before restoring a row on a later page.
        // AppKit can clear the selected index when reloading the whole table.
        let selected = table.selectedRowIndexes
        table.reloadData()
        if !selected.isEmpty {
            table.selectRowIndexes(selected, byExtendingSelection: false)
        }
    }

    func numberOfRows(in tableView: NSTableView) -> Int { commits.count }

    func tableViewSelectionDidChange(_ notification: Notification) {
        if commits.indices.contains(table.selectedRow) { onSelect(commits[table.selectedRow]) }
    }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        guard let key = column?.identifier else { return nil }
        let commit = commits[row]
        let view = table.makeView(withIdentifier: key, owner: self)
        if column == graphColumn {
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
        let value: String
        switch key.rawValue {
        case "Commit": value = String(commit.sha.prefix(10))
        case "Subject": value = commit.subject.isEmpty ? "(No subject)" : commit.subject
        case "Author": value = commit.author
        default: value = commit.date
        }
        cell.textField?.stringValue = value
        cell.toolTip = key.rawValue == "Commit" ? commit.sha : value
        return cell
    }
}
