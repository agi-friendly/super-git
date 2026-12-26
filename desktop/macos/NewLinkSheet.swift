import AppKit

@MainActor
final class NewLinkSheet: NSObject {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 680, height: 405),
                          styleMask: [.titled], backing: .buffered, defer: false)
    let name = NSTextField()
    let save = NSButton(title: "Create Link", target: nil, action: nil)
    let cancel = NSButton(title: "Cancel", target: nil, action: nil)
    let status = label("Local to this Mac. Git commits and messages stay unchanged.", size: 13,
                       color: .secondaryLabelColor)
    private let onCreate: (String) -> Void
    private let onCancel: () -> Void

    init(first: LinkEndpoint, second: LinkEndpoint, checks: [EndpointStatus],
         onCreate: @escaping (String) -> Void, onCancel: @escaping () -> Void) {
        self.onCreate = onCreate
        self.onCancel = onCancel
        super.init()
        window.title = "Link commits"
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        name.placeholderString = "Work name, for example Evening routes"
        name.setAccessibilityLabel("Name this work")
        name.font = .systemFont(ofSize: 15)
        save.target = self
        save.action = #selector(create)
        cancel.target = self
        cancel.action = #selector(dismiss)
        cancel.keyEquivalent = "\u{1b}"
        name.target = self
        name.action = #selector(create)
        let title = label("Link two commits", size: 20, weight: .semibold)
        let content = Surface(views: [title, name])
        content.orientation = .vertical
        content.alignment = .leading
        content.spacing = 10
        content.edgeInsets = NSEdgeInsets(top: 20, left: 20, bottom: 20, right: 20)
        for (endpoint, check) in zip([first, second], checks) {
            let subject = check.subject ?? ""
            let line = NSBox()
            line.boxType = .separator
            let location = label(endpoint.location.folder + "  ·  " + (endpoint.scope?.title ?? check.branchLabel) + "     " + endpoint.location.shortIdentity,
                                 size: 14, weight: .semibold, color: .systemTeal)
            location.toolTip = endpoint.location.path
            let message = label(subject.isEmpty ? "(No subject)" : subject, size: 14)
            message.toolTip = subject
            let sha = label(endpoint.sha)
            sha.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
            sha.isSelectable = true
            for item in [line, location, message, sha] { content.addArrangedSubview(item) }
        }
        content.addArrangedSubview(NSView())
        content.addArrangedSubview(status)
        let buttons = NSStackView(views: [NSView(), cancel, save])
        buttons.distribution = .fill
        content.addArrangedSubview(buttons)
        for view in content.arrangedSubviews {
            view.widthAnchor.constraint(equalTo: content.widthAnchor, constant: -40).isActive = true
        }
        window.contentView = content
        window.setContentSize(NSSize(width: 680, height: 405))
        window.initialFirstResponder = name
    }

    func showError(_ message: String) {
        status.stringValue = message
        status.toolTip = message
        status.textColor = .systemOrange
    }

    @objc private func create() {
        if save.isEnabled { onCreate(name.stringValue) }
    }

    @objc private func dismiss() {
        if cancel.isEnabled { onCancel() }
    }
}
