import AppKit

@MainActor
final class SpaceRows: NSObject, NSTableViewDelegate, NSTableViewDataSource {
    let table = NSTableView()
    let view = NSScrollView()
    var onSelect: (Int) -> Void = { _ in }
    var onOpen: () -> Void = {}

    private var rows = [SpaceRow]()
    private var updating = false
    private let localTime: DateFormatter = {
        let formatter = DateFormatter()
        formatter.dateFormat = "yyyy-MM-dd\nHH:mm:ss z"
        return formatter
    }()

    override init() {
        super.init()
        table.allowsEmptySelection = false
        table.rowHeight = 54
        table.intercellSpacing = NSSize(width: 10, height: 0)
        table.usesAlternatingRowBackgroundColors = true
        table.allowsColumnReordering = false
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.setAccessibilityLabel("Repo Space worktrees and local Git status")
        let columns = [("Worktree / Branch", 228), ("Local changes", 206), ("Operation", 92),
                       ("Ahead", 56), ("Behind", 62), ("Upstream", 142), ("Ref moved locally", 136)]
        for (title, width) in columns {
            let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(title))
            column.title = title
            column.width = CGFloat(width)
            column.minWidth = column.width
            column.resizingMask = ["Worktree / Branch", "Upstream", "Local changes"].contains(title) ?
                .autoresizingMask : []
            if title == "Ahead" || title == "Behind" { column.headerCell.alignment = .center }
            table.addTableColumn(column)
        }
        table.dataSource = self
        table.delegate = self
        table.target = self
        table.doubleAction = #selector(openRow)
        view.hasVerticalScroller = true
        view.autohidesScrollers = true
        view.borderType = .bezelBorder
        view.documentView = table
    }

    func display(_ rows: [SpaceRow], selecting index: Int) {
        // A background refresh must not turn a restored selection into navigation.
        // Loading another tab must not scroll someone inspecting later rows
        // back to the checkout selected when the overview opened.
        let changedSelection = table.selectedRow != index
        updating = true
        self.rows = rows
        table.deselectAll(nil)
        table.reloadData()
        if rows.indices.contains(index) {
            table.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
            if changedSelection { table.scrollRowToVisible(index) }
        }
        updating = false
    }

    func numberOfRows(in tableView: NSTableView) -> Int { rows.count }

    func tableViewSelectionDidChange(_ notification: Notification) {
        if !updating && rows.indices.contains(table.selectedRow) { onSelect(table.selectedRow) }
    }

    @objc private func openRow() {
        guard rows.indices.contains(table.clickedRow), table.clickedRow == table.selectedRow,
              rows[table.clickedRow].snapshot != nil else { return }
        onOpen()
    }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        let item = rows[row]
        let title = column?.title ?? ""
        if title == "Worktree / Branch" { return checkout(item, index: row) }
        guard let snapshot = item.snapshot else {
            if title == "Local changes" {
                return item.error == nil ? cell("Loading…") : cell("Unavailable", color: .systemRed)
            }
            return cell("—", color: .secondaryLabelColor, centered: title == "Ahead" || title == "Behind")
        }
        switch title {
        case "Local changes":
            return changes(snapshot)
        case "Operation":
            guard let operation = snapshot.operation else { return cell("None", color: .secondaryLabelColor) }
            let name = operation == "cherry-picking" ? "Cherry-pick" : operation.capitalized
            return cell(name, color: .labelColor, weight: .semibold)
        case "Ahead", "Behind":
            // Missing comparison data must never imply that two refs agree.
            let value = title == "Ahead" ? snapshot.ahead : snapshot.behind
            guard let count = value, snapshot.comparisonError == nil,
                  ["local", "remote"].contains(snapshot.tracking) else {
                return cell("—", color: .secondaryLabelColor, centered: true, hint: "\(title) unavailable")
            }
            return cell(String(count), weight: count > 0 ? .bold : .regular, centered: true,
                        hint: "\(title) by \(count) commits compared with the local upstream ref")
        case "Upstream":
            return upstream(snapshot)
        case "Ref moved locally":
            let hint = "Last upstream ref movement recorded by this checkout’s local reflog."
            guard let seconds = snapshot.refUpdatedAt else {
                return cell("—", color: .secondaryLabelColor, hint: "No local ref movement time available.")
            }
            let stamp = localTime.string(from: Date(timeIntervalSince1970: TimeInterval(seconds)))
            let parts = stamp.components(separatedBy: "\n")
            return cell(parts[0], parts.last, hint: stamp + "\n" + hint)
        default:
            return nil
        }
    }

    private func checkout(_ item: SpaceRow, index: Int) -> NSView {
        let branch: String
        if let snapshot = item.snapshot {
            switch snapshot.tracking {
            case "detached": branch = "Detached HEAD  ·  " + (snapshot.head.map { String($0.prefix(10)) } ?? "—")
            case "unborn": branch = (snapshot.branch ?? "HEAD") + "  ·  Unborn"
            default: branch = snapshot.branch ?? "Branch unknown"
            }
        } else {
            branch = item.error == nil ? "Reading checkout…" : "Checkout unavailable"
        }
        var roles = [String]()
        if item.viewed { roles.append("Viewing") }
        if item.pinned { roles.append("Target") }
        let name = label("\(index + 1)   " + item.folder, size: 14, weight: .semibold)
        name.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let heading = NSStackView(views: [name])
        heading.distribution = .fill
        heading.spacing = 6
        for role in roles {
            let badge = label(role, size: 11, weight: .bold, color: role == "Target" ? .systemTeal : .systemBlue)
            badge.setContentCompressionResistancePriority(.required, for: .horizontal)
            heading.addArrangedSubview(badge)
        }
        let text = ([item.folder, branch] + roles).joined(separator: "  ·  ")
        return lines(heading, branch, description: text, hint: text + "\n" + item.path)
    }

    private func changes(_ snapshot: SpaceSnapshot) -> NSView {
        guard snapshot.statusError == nil, let staged = snapshot.staged, let unstaged = snapshot.unstaged,
              let untracked = snapshot.untracked, let conflicts = snapshot.conflicts else {
            return cell("Status unavailable", "Changes unknown", color: .systemRed)
        }
        let counts = "\(staged) staged  ·  \(unstaged) unstaged  ·  \(untracked) new"
        if conflicts > 0 {
            return cell(conflicts == 1 ? "1 conflict" : "\(conflicts) conflicts", counts,
                        color: .systemRed, weight: .semibold)
        }
        let clean = staged == 0 && unstaged == 0 && untracked == 0
        return cell(clean ? "Clean" : "Uncommitted", counts, weight: clean ? .regular : .semibold)
    }

    private func upstream(_ snapshot: SpaceSnapshot) -> NSView {
        let ref = snapshot.upstream ?? ""
        let prefix = ["refs/remotes/", "refs/heads/"].first { ref.hasPrefix($0) } ?? ""
        let name = ref.isEmpty ? "—" : String(ref.dropFirst(prefix.count))
        switch snapshot.tracking {
        case "remote", "local":
            let kind = snapshot.tracking == "local" ? "Local branch" : "Remote-tracking"
            if snapshot.comparisonError != nil { return cell(name, "Compare failed", color: .systemRed) }
            return cell(name, kind, hint: kind + "\n" + ref + "\n" + (snapshot.upstreamTip ?? "—"))
        case "none": return cell("No upstream", color: .secondaryLabelColor)
        case "missing": return cell("Missing ref", name, color: .systemRed)
        case "detached": return cell("Detached HEAD", color: .secondaryLabelColor)
        case "unborn": return cell("Unborn branch", color: .secondaryLabelColor)
        default: return cell("Unknown", color: .secondaryLabelColor)
        }
    }

    private func cell(_ text: String, _ subtitle: String? = nil, color: NSColor = .labelColor,
                      weight: NSFont.Weight = .regular, centered: Bool = false, hint: String? = nil) -> NSView {
        let field = label(text, weight: weight, color: color)
        if centered {
            field.font = .monospacedDigitSystemFont(ofSize: 14, weight: weight)
            field.alignment = .center
        }
        let description = [text, subtitle].compactMap { $0 }.joined(separator: "  ·  ")
        let accessible = text == "—" ? (hint ?? "Unavailable") : description
        return lines(field, subtitle, description: accessible, hint: hint ?? description)
    }

    private func lines(_ top: NSView, _ subtitle: String?, description: String, hint: String) -> NSView {
        let cell = NSTableCellView()
        let stack = NSStackView(views: [top])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 3
        if let subtitle {
            stack.addArrangedSubview(label(subtitle, size: 12, color: .secondaryLabelColor))
        }
        cell.addSubview(stack)
        stack.translatesAutoresizingMaskIntoConstraints = false
        for item in stack.arrangedSubviews { item.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true }
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 4),
            stack.trailingAnchor.constraint(equalTo: cell.trailingAnchor, constant: -4),
            stack.centerYAnchor.constraint(equalTo: cell.centerYAnchor),
        ])
        cell.textField = top as? NSTextField
        cell.toolTip = hint
        cell.setAccessibilityElement(true)
        cell.setAccessibilityRole(.staticText)
        cell.setAccessibilityLabel(description)
        return cell
    }
}
