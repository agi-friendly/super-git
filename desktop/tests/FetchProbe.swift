import AppKit

@MainActor
enum FetchProbe {
    static func record(_ app: Application, into data: inout [String: Any]) {
        let fetch = app.overview.fetch
        guard let sheet = fetch.sheet else { return }
        data["authOpen"] = fetch.auth != nil
        data["authDemo"] = fetch.auth?.useDemo.isEnabled == true
        data["authEditable"] = fetch.auth?.token.isEditable == true
        data["authDestination"] = fetch.authDestination
        data["fetchCredentials"] = fetch.rows.map(\.hasCredential)
        data["fetchMode"] = fetch.mode
        data["fetchSummary"] = sheet.summary.stringValue
        data["fetchNote"] = sheet.note.stringValue
        data["fetchStates"] = fetch.rows.map(\.status)
        data["fetchChecked"] = fetch.rows.map(\.checked)
        data["fetchTransfers"] = try! JSONSerialization.jsonObject(with: JSONEncoder().encode(fetch.rows.map(\.transfer)))
        data["fetchIncremental"] = fetch.rows.map { $0.preview?.incremental == true }
        data["fetchTimes"] = fetch.rows.map(\.time)
        data["fetchDetails"] = fetch.rows.map(\.detail)
        data["fetchChanges"] = fetch.rows.map { $0.changes.map(\.commit.sha) }
        data["fetchCanExecute"] = sheet.execute.isEnabled
    }

    static func handle(_ action: String, in app: Application, next: () -> Void) -> Bool {
        func click(_ button: NSButton) {
            precondition(button.isEnabled && !button.isHidden, "Inactive fetch control: \(action)")
            button.performClick(nil)
        }
        if action == "fetch", let panel = app.overview.panel {
            click(panel.fetch)
            return true
        }
        let fetch = app.overview.fetch
        guard let sheet = fetch.sheet, fetch.detail == nil else { return false }
        let parts = action.split(separator: " ", maxSplits: 1)
        switch parts.first {
        case "auth":
            // Exercise the ordinary editor without ever sending test input
            // to the UI or transport of a real repository.
            let editor = CredentialSheet(destination: fetch.rows[0].path, demo: false)
            precondition(editor.token.isEditable && !editor.accept.isEnabled)
            editor.username.stringValue = "test-user"
            editor.token.stringValue = "test token"
            precondition(!editor.validate())
            editor.token.stringValue = "test-value"
            precondition(editor.validate() && editor.accept.isEnabled)
            editor.clear()
            precondition(editor.username.stringValue.isEmpty && editor.token.stringValue.isEmpty)
            click(sheet.credential)
        case "auth-cancel": click(fetch.auth!.cancel)
        case "auth-demo": click(fetch.auth!.useDemo)
        case "auth-remove": click(sheet.removeCredential)
        case "fetch-close": click(sheet.close)
        case "fetch-retry": click(sheet.retry)
        case "fetch-execute": click(sheet.execute)
        case "fetch-lost": fetch.loseNextResponse = true; click(sheet.execute)
        case "fetch-stop": click(sheet.execute); click(sheet.stop)
        case "fetch-details": click(sheet.inspect)
        case "fetch-toggle":
            let row = Int(parts[1])!
            let group = sheet.table.view(atColumn: 0, row: row, makeIfNecessary: true) as! NSStackView
            click(group.arrangedSubviews.first as! NSButton)
            next()
        case "fetch-row":
            let row = Int(parts[1])!
            sheet.table.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
            next()
        default: fatalError("Unexpected fetch action: \(action)")
        }
        return true
    }
}
