import AppKit

// Both operations publish a private session update. There is deliberately
// no filesystem or Git action associated with a confirmation.
@MainActor
final class CatalogReview: NSObject {
    let confirm = NSButton(title: "", target: nil, action: nil)
    let keep = NSButton(title: "Cancel", target: nil, action: nil)
    let prompt: String
    private let window: NSWindow
    private let previous: NSView
    private let finish: (Bool) -> Void

    init(window: NSWindow, title: String, action: String, description: String,
         lines: [String], blocked: Bool = false, destructive: Bool = true, finish: @escaping (Bool) -> Void) {
        self.window = window
        self.previous = window.contentView!
        self.finish = finish
        self.prompt = ([title, description] + lines).joined(separator: "\n")
        super.init()
        confirm.title = action
        confirm.isEnabled = !blocked
        confirm.target = self
        confirm.action = #selector(accept)
        confirm.bezelColor = destructive ? .systemRed : .controlAccentColor
        keep.target = self
        keep.action = #selector(cancel)
        keep.keyEquivalent = "\u{1b}"
        let title = label(title, size: 22, weight: .semibold)
        let info = NSTextField(wrappingLabelWithString: description)
        info.font = .systemFont(ofSize: 14)
        info.textColor = blocked ? .systemOrange : .labelColor
        let list = NSTextView()
        list.isEditable = false
        list.isSelectable = true
        list.isRichText = false
        list.font = .systemFont(ofSize: 14)
        list.textContainerInset = NSSize(width: 12, height: 12)
        list.textContainer?.widthTracksTextView = true
        list.autoresizingMask = [.width]
        list.string = lines.joined(separator: "\n\n")
        let scroll = NSScrollView()
        scroll.documentView = list
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.borderType = .bezelBorder
        let buttons = NSStackView(views: [NSView(), keep, confirm])
        buttons.distribution = .fill
        let body = Surface(views: [title, info, scroll, buttons])
        body.orientation = .vertical
        body.alignment = .leading
        body.spacing = 18
        body.edgeInsets = NSEdgeInsets(top: 32, left: 34, bottom: 26, right: 34)
        for view in body.arrangedSubviews {
            view.widthAnchor.constraint(equalTo: body.widthAnchor, constant: -68).isActive = true
        }
        window.contentView = body
        window.makeFirstResponder(keep)
    }

    @objc private func accept() {
        guard confirm.isEnabled else { return }
        window.contentView = previous
        finish(true)
    }

    @objc private func cancel() {
        window.contentView = previous
        finish(false)
    }
}

struct CatalogProtection {
    let target: String?
    let drafts: [String]

    func references(to path: String, state: RepoManagerState, tabs: [String]) -> [String] {
        var reasons = [String]()
        if target?.utf8.elementsEqual(path.utf8) == true { reasons.append("Work Target") }
        if drafts.containsPath(path) { reasons.append("Draft") }
        if tabs.containsPath(path) { reasons.append("Open Tabs") }
        if state.viewing?.utf8.elementsEqual(path.utf8) == true { reasons.append("Viewing") }
        if state.favorites?.containsPath(path) == true { reasons.append("Favorite") }
        for space in state.spaces where space.paths.containsPath(path) {
            reasons.append("Space “\(space.name)”")
        }
        return reasons
    }
}
