import AppKit

// Share the same editor between Work tabs and Manager. Keeping the old
// content view alive preserves the user's draft, selection and scroll.
@MainActor
final class RepositoryAliasEditor: NSObject, NSTextFieldDelegate {
    let input = NSTextField()
    let saveButton = NSButton(title: "Save Alias", target: nil, action: nil)
    let cancel = NSButton(title: "Cancel", target: nil, action: nil)
    let clear = NSButton(title: "Clear", target: nil, action: nil)
    private let hint = label("", color: .secondaryLabelColor)
    private let window: NSWindow
    private let previous: NSView
    private let originalTitle: String
    private let current: String?
    private let save: (String?) throws -> Void
    private let finish: (Bool) -> Void

    init(window: NSWindow, place: Location, current: String?,
         save: @escaping (String?) throws -> Void, finish: @escaping (Bool) -> Void) {
        self.window = window
        self.previous = window.contentView!
        self.originalTitle = window.title
        self.current = current
        self.save = save
        self.finish = finish
        super.init()

        let heading = label("Repository Alias", size: 22, weight: .semibold)
        let description = label("This private name applies to the repository and all its linked worktrees.")
        let repository = label(place.title, size: 15, weight: .semibold)
        repository.toolTip = place.title
        let path = label(place.path, color: .secondaryLabelColor)
        path.lineBreakMode = .byTruncatingHead
        path.isSelectable = true
        path.toolTip = place.path
        input.placeholderString = "Display name"
        input.setAccessibilityLabel("Repository alias")
        input.stringValue = current ?? ""
        input.usesSingleLineMode = true
        input.delegate = self
        input.target = self
        input.action = #selector(apply)
        input.setContentHuggingPriority(.defaultLow, for: .horizontal)
        saveButton.target = self
        saveButton.action = #selector(apply)
        saveButton.bezelColor = .controlAccentColor
        cancel.target = self
        cancel.action = #selector(dismiss)
        cancel.keyEquivalent = "\u{1b}"
        clear.target = self
        clear.action = #selector(clearInput)
        clear.toolTip = "Clear the name, then save to remove the alias."
        hint.setAccessibilityLabel("Alias validation")
        let form = NSStackView(views: [input, clear])
        let footer = NSStackView(views: [NSView(), cancel, saveButton])
        let body = Surface(views: [heading, description, repository, path, form, hint, footer, NSView()])
        body.orientation = .vertical
        body.alignment = .centerX
        body.distribution = .fill
        body.spacing = 14
        body.edgeInsets = NSEdgeInsets(top: 60, left: 32, bottom: 32, right: 32)
        for item in body.arrangedSubviews {
            item.widthAnchor.constraint(equalToConstant: 640).isActive = true
        }
        update()
        window.makeFirstResponder(nil)
        window.title = heading.stringValue
        window.contentView = body
        window.makeFirstResponder(input)
        input.selectText(nil)
    }

    func controlTextDidChange(_ notification: Notification) { update() }

    private var composing: Bool { (input.currentEditor() as? NSTextView)?.hasMarkedText() == true }

    private func update() {
        clear.isEnabled = !input.stringValue.isEmpty
        do {
            let name = try RepositoryAlias.normalized(input.stringValue)
            hint.toolTip = nil
            saveButton.isEnabled = name != current
            hint.stringValue = name == nil && current != nil ?
                "Save to remove this alias from every worktree in this repository." :
                "Up to 64 characters. Git settings, folder names and branches stay unchanged."
            hint.textColor = .secondaryLabelColor
        } catch {
            saveButton.isEnabled = false
            showError(error)
        }
    }

    private func showError(_ error: Error) {
        hint.stringValue = error.localizedDescription
        hint.toolTip = hint.stringValue
        hint.textColor = .systemRed
    }

    @objc private func clearInput() {
        guard !composing else { return }
        input.stringValue = ""
        update()
        window.makeFirstResponder(input)
    }

    @objc private func apply() {
        guard !composing, window.contentView !== previous else { return }
        do {
            let name = try RepositoryAlias.normalized(input.stringValue)
            guard name != current else { return }
            try save(name)
            close(saved: true)
        } catch {
            showError(error)
        }
    }

    @objc private func dismiss() {
        guard !composing else { return }
        close(saved: false)
    }

    private func close(saved: Bool) {
        window.makeFirstResponder(nil)
        window.contentView = previous
        window.title = originalTitle
        finish(saved)
    }
}
