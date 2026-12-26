import AppKit

@MainActor
final class CredentialSheet: NSObject, NSTextFieldDelegate {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 700, height: 416),
                          styleMask: [.titled, .resizable], backing: .buffered, defer: false)
    let username = NSTextField()
    let token = NSSecureTextField()
    let cancel = NSButton(title: "Cancel", target: nil, action: nil)
    let accept = NSButton(title: "Use Credential Once", target: nil, action: nil)
    let useDemo = NSButton(title: "Use Demo Account Once", target: nil, action: nil)
    let status = label("", weight: .medium)
    private let demo: Bool

    init(destination: String, demo: Bool) {
        self.demo = demo
        super.init()
        window.title = "One-time HTTPS credential"
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        let height: CGFloat = demo ? 328 : 416
        window.contentMinSize = NSSize(width: 660, height: height)
        cancel.keyEquivalent = "\u{1b}"
        accept.isEnabled = false
        accept.isHidden = demo
        useDemo.isEnabled = demo
        useDemo.isHidden = !demo
        let action = demo ? useDemo : accept
        action.bezelColor = .systemBlue

        let title = label("Confirm HTTPS destination", size: 20, weight: .semibold)
        let address = NSTextView()
        address.isEditable = false
        address.isSelectable = true
        address.isRichText = false
        address.isAutomaticLinkDetectionEnabled = false
        address.font = .monospacedSystemFont(ofSize: 13, weight: .medium)
        address.autoresizingMask = [.width]
        address.textContainer?.widthTracksTextView = true
        address.textContainerInset = NSSize(width: 8, height: 9)
        address.string = destination
        address.setAccessibilityLabel("HTTPS destination")
        let destinationBox = NSScrollView()
        destinationBox.hasVerticalScroller = true
        destinationBox.autohidesScrollers = true
        destinationBox.borderType = .bezelBorder
        destinationBox.documentView = address
        destinationBox.setContentHuggingPriority(.defaultLow, for: .vertical)

        let scope = label("Used only for this fetch’s GET and POST requests to the origin above.", weight: .medium)
        let privacy = label("No Keychain access or saved login. Credentials stay out of the activity log.",
                            color: .secondaryLabelColor)
        let hint = label("You’ll return to review. Only Fetch Selected starts the fetch.", color: .secondaryLabelColor)
        var items: [NSView] = [title, destinationBox, scope, privacy]
        username.placeholderString = "HTTPS username"
        token.placeholderString = "Read-only access token"
        (token.cell as? NSSecureTextFieldCell)?.echosBullets = true
        // The synthetic demo has no editable credential controls in its view tree.
        for (title, field) in [("Username", username), ("Token", token)] {
            field.isEnabled = !demo
            field.isEditable = !demo
            field.isHidden = demo
            field.contentType = nil
            field.usesSingleLineMode = true
            field.delegate = self
            field.setAccessibilityLabel(title)
            guard !demo else { continue }
            let caption = label(title, weight: .medium)
            caption.widthAnchor.constraint(equalToConstant: 94).isActive = true
            field.setContentHuggingPriority(.defaultLow, for: .horizontal)
            field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
            let row = NSStackView(views: [caption, field])
            row.distribution = .fill
            items.append(row)
        }

        let actions = NSStackView(views: [NSView(), cancel, action])
        actions.distribution = .fill
        items += [status, hint, actions]
        let content = Surface(views: items)
        content.orientation = .vertical
        content.alignment = .leading
        content.distribution = .fill
        content.spacing = 12
        content.edgeInsets = NSEdgeInsets(top: 18, left: 20, bottom: 18, right: 20)
        for item in items {
            item.widthAnchor.constraint(equalTo: content.widthAnchor, constant: -40).isActive = true
        }
        window.contentView = content
        window.setContentSize(NSSize(width: 700, height: height))
        window.initialFirstResponder = demo ? cancel : username
        validate()
    }

    func controlTextDidBeginEditing(_ notification: Notification) {
        guard let field = notification.object as? NSTextField,
              let editor = field.currentEditor() as? NSTextView else { return }
        // Keep pasted credentials out of field-editor undo and input suggestions.
        editor.allowsUndo = false
        editor.contentType = nil
        editor.isAutomaticTextCompletionEnabled = false
        editor.isAutomaticTextReplacementEnabled = false
        editor.isAutomaticQuoteSubstitutionEnabled = false
        editor.isAutomaticDashSubstitutionEnabled = false
        editor.isAutomaticSpellingCorrectionEnabled = false
        editor.isContinuousSpellCheckingEnabled = false
        editor.isAutomaticLinkDetectionEnabled = false
        editor.isAutomaticDataDetectionEnabled = false
    }

    func controlTextDidChange(_ notification: Notification) { validate() }

    @discardableResult
    func validate() -> Bool {
        accept.isEnabled = false
        status.textColor = .labelColor
        guard !demo else {
            status.stringValue = "Demo mode uses only the generated test account."
            return false
        }
        guard !username.stringValue.isEmpty, !token.stringValue.isEmpty else {
            status.stringValue = "Enter both fields to attach a credential."
            return false
        }
        let letters = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
        let usernames = CharacterSet(charactersIn: letters + "-_.@")
        let tokens = CharacterSet(charactersIn: letters + "-_./=+~")
        guard username.stringValue.utf8.count <= 128,
              username.stringValue.unicodeScalars.allSatisfy(usernames.contains) else {
            showError("Use up to 128 ASCII letters, digits or -_.@ for the username.")
            return false
        }
        guard token.stringValue.utf8.count <= 1024,
              token.stringValue.unicodeScalars.allSatisfy(tokens.contains) else {
            showError("Use up to 1024 ASCII letters, digits or -_./=+~ for the token.")
            return false
        }
        status.stringValue = "Check the destination before attaching your credential."
        accept.isEnabled = true
        return true
    }

    // Validation labels must never interpolate either field or a server error.
    private func showError(_ message: StaticString) {
        status.stringValue = String(describing: message)
        status.textColor = .systemOrange
        accept.isEnabled = false
    }

    func clear() {
        for field in [username, token] {
            field.currentEditor()?.string = ""
            field.abortEditing()
            field.stringValue = ""
        }
        validate()
    }
}
