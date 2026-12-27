import AppKit

@MainActor
enum ReferenceProbe {
    static func record(_ app: Application, into data: inout [String: Any]) {
        let nav = app.references
        let bar = app.ui.refs
        data["refScope"] = nav.log?.scope.key ?? "head"
        data["refSnapshot"] = nav.log?.scope.snapshot ?? app.checkout?.snapshot ?? ""
        data["refNames"] = (nav.picker?.matches ?? bar.refs).map(\.name)
        data["refCaption"] = app.ui.viewing.stringValue + "   " + bar.caption.stringValue
        data["actualBranch"] = app.checkout?.branch ?? ""
        data["actualHead"] = app.checkout?.head ?? ""
        data["refQuick"] = !bar.quick.isHidden
        data["refError"] = nav.log?.error ?? ""
        data["refDecorations"] = app.ui.history.entries.map(\.names)
        data["refCanPin"] = app.ui.pin.isEnabled
        data["refCanOpen"] = nav.picker?.open.isEnabled ?? false
    }

    static func handle(_ action: String, in app: Application, next: () -> Void) -> Bool {
        func click(_ button: NSButton) {
            precondition(button.isEnabled && !button.isHidden, "Reference control disabled: \(action)")
            button.performClick(nil)
        }
        let bar = app.ui.refs
        let words = action.split(separator: " ", maxSplits: 1)
        let value = words.count > 1 ? String(words[1]) : ""
        if let picker = app.references.picker {
            switch words.first {
            case "ref-cancel": click(picker.close)
            case "ref-filter":
                picker.search.stringValue = value
                picker.search.sendAction(picker.search.action!, to: picker.search.target)
                next()
            case "ref-kind":
                picker.kind.selectedSegment = Int(value)!
                picker.kind.sendAction(picker.kind.action!, to: picker.kind.target)
                next()
            case "ref-choose", "ref-pick":
                let index = picker.matches.firstIndex { $0.name.utf8.elementsEqual(value.utf8) }!
                picker.table.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
                picker.table.scrollRowToVisible(index)
                if words.first == "ref-pick" { next() } else { click(picker.open) }
            default: fatalError("Unexpected reference action: \(action)")
            }
            return true
        }
        switch action {
        case "refs": click(bar.browse)
        case "ref-head": click(bar.head)
        case "ref-all": click(bar.all)
        case "ref-quick": click(bar.quick)
        case "ref-drift-more", "ref-drift-details":
            let root = URL(fileURLWithPath: ProcessInfo.processInfo.environment["EVIDENCE"]!)
            let gate = root.appendingPathComponent("continue")
            let deadline = Date().addingTimeInterval(10)
            while !FileManager.default.fileExists(atPath: gate.path) {
                precondition(Date() < deadline, "The synthetic ref did not move.")
                Thread.sleep(forTimeInterval: 0.01)
            }
            if action == "ref-drift-more" { Probe.navigate(.resume, in: app.ui) }
            else { click(app.ui.inspect) }
        case "ref-reload":
            let command = NSApp.mainMenu!.items.compactMap(\.submenu)
                .compactMap { $0.item(withTitle: "Reload") }.first!
            NSApp.sendAction(command.action!, to: command.target, from: command)
        default: return false
        }
        return true
    }
}
