import AppKit

// Exercise the same mode switch and search field as a user. Waiting for
// Manager's ordinary settled callback would hide a locked initial view.
@MainActor
enum ManagerTimingProbe {
    private(set) static var holding = false
    private(set) static var allowChecking = false

    private static func wait(until condition: @escaping () -> Bool, then done: @escaping () -> Void) {
        let deadline = ProcessInfo.processInfo.systemUptime + 60
        func poll() {
            if condition() {
                holding = false
                done()
                return
            }
            precondition(ProcessInfo.processInfo.systemUptime < deadline, "Manager did not settle")
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.005) { poll() }
        }
        holding = true
        poll()
    }

    static func handle(_ action: String, in app: Application, output: URL, next: @escaping () -> Void) -> Bool {
        let words = action.split(separator: " ", maxSplits: 2)
        switch words.first {
        case "measure-manager":
            let name = String(words[1])
            let query = String(words[2])
            let modes = app.ui.modes
            precondition(modes.isEnabled && app.spacePicker == nil)
            holding = true
            // Isolate Manager calls from the real Work launch and return.
            let audit = output.appendingPathComponent("audit")
            if name.hasPrefix("audit") { try! Data(name.utf8).write(to: audit) }
            let clock = ProcessInfo.processInfo
            let start = clock.systemUptime
            func elapsed() -> Double { (clock.systemUptime - start) * 1000 }
            modes.selectedSegment = 1
            modes.sendAction(modes.action!, to: modes.target)
            let dispatched = elapsed()
            let picker = app.spacePicker!
            let view = picker.window.contentView!
            let list = picker.repositories
            view.layoutSubtreeIfNeeded()
            let layout = elapsed()
            precondition(list.table.numberOfRows > 0 && list.table.isEnabled && list.search.isEnabled)
            precondition(picker.modes.isEnabled && picker.all.isEnabled && picker.tabs.isEnabled)
            // Forced offscreen drawing is an extra test cost. Run it
            // separately so it cannot delay the measured first action.
            var metrics: [String: Any] = ["dispatch_ms": dispatched, "layout_ms": layout]
            let bitmap: NSBitmapImageRep?
            if name.hasPrefix("paint") {
                let image = view.bitmapImageRepForCachingDisplay(in: view.bounds)!
                view.cacheDisplay(in: view.bounds, to: image)
                bitmap = image
                metrics["drawn_ms"] = elapsed()
            } else {
                bitmap = nil
            }
            // Measure an actual search against the cache, not an enabled flag.
            list.search.stringValue = query
            list.search.sendAction(list.search.action!, to: list.search.target)
            view.layoutSubtreeIfNeeded()
            if bitmap == nil { metrics["search_ms"] = elapsed() }
            precondition(list.visible.count == 1 && list.visible[0].location.folder == query)
            let path = list.visible[0].location.path
            metrics["checkingDuringSearch"] = picker.checking
            wait(until: { !picker.checking }) {
                metrics["settled_ms"] = elapsed()
                precondition(list.search.stringValue == query && list.visible.count == 1)
                precondition(list.visible[0].location.path == path)
                if name.hasPrefix("audit") { try! FileManager.default.removeItem(at: audit) }
                let file = output.appendingPathComponent(name)
                try! JSONSerialization.data(withJSONObject: metrics).write(to: file.appendingPathExtension("json"))
                if let bitmap {
                    try! bitmap.representation(using: .png, properties: [:])!.write(to: file.appendingPathExtension("png"))
                }
                next()
            }
            return true
        case "delay-manager":
            let gate = output.appendingPathComponent("hold")
            try! Data().write(to: gate)
            let modes = app.ui.modes
            precondition(modes.isEnabled && app.spacePicker == nil)
            modes.selectedSegment = 1
            modes.sendAction(modes.action!, to: modes.target)
            allowChecking = true
            wait(until: { FileManager.default.fileExists(atPath: output.appendingPathComponent("buffered").path) }) {
                precondition(app.spacePicker?.checking == true, "Expected an outstanding check")
                next()
            }
            return true
        case "stop-manager":
            let picker = app.spacePicker!
            precondition(picker.checking && picker.checkButton.isEnabled)
            picker.checkButton.performClick(nil)
            precondition(!picker.checking && picker.checkButton.title == "Refresh")
            next()
            return true
        case "release-manager":
            // Let the real, already computed reply arrive after the edits.
            // Closing or forgetting can also terminate it before this point.
            allowChecking = false
            try! FileManager.default.removeItem(at: output.appendingPathComponent("hold"))
            holding = true
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) {
                wait(until: { app.spacePicker?.checking != true }, then: next)
            }
            return true
        default: return false
        }
    }
}
