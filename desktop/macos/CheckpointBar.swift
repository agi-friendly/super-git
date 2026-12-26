import AppKit

@MainActor
final class CheckpointBar {
    let review = NSButton(title: "Set Checkpoint…", target: nil, action: nil)
    let previous = NSButton(title: "Previous New", target: nil, action: nil)
    let next = NSButton(title: "Next New", target: nil, action: nil)
    let cued = NSButton(checkboxWithTitle: "Cued only", target: nil, action: nil)
    let status = label("", size: 12, weight: .medium)
    private weak var table: NSTableView?
    private let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("Since"))
    private var additions = IndexSet()
    private var tips = IndexSet()

    init() {
        for (button, key) in [(previous, "p"), (next, "n")] {
            button.keyEquivalent = key
            button.keyEquivalentModifierMask = [.command, .option]
            button.toolTip = button.title + "   ⌥⌘" + key.uppercased()
            button.isEnabled = false
        }
        cued.toolTip = "Jump only to new commits with interest cues. The list stays complete."
        review.toolTip = "Review the complete scope before marking its current history as checked"
        status.isSelectable = true
        status.setContentHuggingPriority(NSLayoutConstraint.Priority(100), for: .horizontal)
        status.lineBreakMode = .byTruncatingTail
        review.isEnabled = false
        cued.isHidden = true
    }

    func install(in table: NSTableView) {
        self.table = table
        column.title = "Review"
        column.width = 74
        column.minWidth = 70
        column.resizingMask = .userResizingMask
        column.isHidden = true
        table.addTableColumn(column)
        table.moveColumn(table.numberOfColumns - 1, toColumn: 3)
    }

    func apply(new: [Int], prior: [Int], verified: Bool) {
        guard let table else { return }
        let newRows = IndexSet(new)
        let oldTips = IndexSet(prior)
        guard additions != newRows || tips != oldTips || column.isHidden == verified else { return }
        additions = newRows
        tips = oldTips
        column.isHidden = !verified
        guard verified else { return }
        let index = table.column(withIdentifier: column.identifier)
        let range = table.rows(in: table.visibleRect)
        guard index >= 0, range.length > 0 else { return }
        let end = min(range.location + range.length, table.numberOfRows)
        if range.location < end {
            table.reloadData(forRowIndexes: IndexSet(integersIn: range.location..<end),
                             columnIndexes: IndexSet(integer: index))
        }
    }

    func text(at row: Int) -> String {
        if additions.contains(row) { return "New" }
        return tips.contains(row) ? "Prior tip" : "Prior"
    }

    func cell(at row: Int) -> NSView {
        let text = text(at: row)
        let hint: String
        let color: NSColor
        if additions.contains(row) {
            hint = "Newly reachable since the saved checkpoint"
            color = .systemBlue
        } else if tips.contains(row) {
            hint = "A tip in the saved checkpoint"
            color = .systemTeal
        } else {
            hint = "Already reachable at the saved checkpoint"
            color = .secondaryLabelColor
        }
        let field = label(text, size: 12, weight: .semibold, color: color)
        field.setAccessibilityLabel(hint)
        field.toolTip = hint
        return field
    }
}
