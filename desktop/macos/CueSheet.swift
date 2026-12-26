import AppKit

@MainActor
final class CueSheet: NSObject, NSTextViewDelegate, NSTextFieldDelegate {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 740, height: 568),
                          styleMask: [.titled, .resizable], backing: .buffered, defer: false)
    let enabled = NSButton(checkboxWithTitle: "Enable cues", target: nil, action: nil)
    let authors = NSTextField()
    let subjects = NSTextField()
    let noKey = NSButton(checkboxWithTitle: "No issue key", target: nil, action: nil)
    let repository = NSPopUpButton(frame: .zero, pullsDown: false)
    let paths = NSTextView()
    let cancel = NSButton(title: "Cancel", target: nil, action: nil)
    let apply = NSButton(title: "Apply", target: nil, action: nil)
    let status = label("", weight: .medium)
    private let count = label("", size: 12, color: .secondaryLabelColor)
    private let pathUndo = UndoManager()
    private let original: CueSettings
    private let families: [Location]
    private var activeKey: String?
    private var edits = [String: String]()

    init(settings: CueSettings, places: [Location], selected: Location?) {
        original = settings
        var seen = Set<String>()
        families = places.filter { !$0.cueKey.isEmpty && seen.insert($0.cueKey).inserted }
        super.init()

        window.title = "Interest Cues"
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        window.contentMinSize = NSSize(width: 680, height: 520)
        enabled.state = settings.enabled ? .on : .off
        authors.stringValue = settings.authors
        subjects.stringValue = settings.subjects
        noKey.state = settings.noKey ? .on : .off
        for button in [enabled, noKey] {
            button.target = self
            button.action = #selector(updateHint)
        }
        cancel.keyEquivalent = "\u{1b}"
        apply.keyEquivalent = "\r"
        apply.keyEquivalentModifierMask = .command
        apply.bezelColor = .systemBlue
        apply.toolTip = "Apply interest cues (⌘Return)"

        repository.setAccessibilityLabel("Repository for path cues")
        repository.target = self
        repository.action = #selector(switchRepository)
        for (index, place) in families.enumerated() {
            repository.addItem(withTitle: "\(index + 1)    \(place.name)    ·    \(place.family.suffix(8))")
            repository.lastItem?.toolTip = place.path
        }
        if let index = families.firstIndex(where: { $0.cueKey == selected?.cueKey }) {
            repository.selectItem(at: index)
        }
        if families.isEmpty { repository.addItem(withTitle: "Open a repository to set path cues") }
        repository.isEnabled = !families.isEmpty
        paths.isEditable = !families.isEmpty
        paths.isRichText = false
        paths.importsGraphics = false
        paths.isAutomaticQuoteSubstitutionEnabled = false
        paths.isAutomaticDashSubstitutionEnabled = false
        paths.isAutomaticTextReplacementEnabled = false
        paths.isAutomaticSpellingCorrectionEnabled = false
        paths.allowsUndo = true
        paths.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
        paths.autoresizingMask = [.width]
        paths.textContainer?.widthTracksTextView = true
        paths.textContainerInset = NSSize(width: 6, height: 8)
        paths.setAccessibilityLabel("Repository-relative files and directories, one path per line")
        paths.delegate = self
        let editor = NSScrollView()
        editor.hasVerticalScroller = true
        editor.autohidesScrollers = true
        editor.borderType = .bezelBorder
        editor.documentView = paths
        editor.setContentHuggingPriority(.defaultLow, for: .vertical)

        let title = label("Interest cues", size: 20, weight: .semibold)
        let hint = label("Each cue marks matches independently. Cues never filter or reorder the log.")
        let matching = label("Separate terms with commas. Any term can match part of a name or subject, ignoring case.",
                             color: .secondaryLabelColor)
        let issueHint = label("Highlight subjects without a key such as #123 or MAP-123.", color: .secondaryLabelColor)
        let scope = label("Use exact paths from the repository root. Linked worktrees share this list.")
        let example = label("One per line, up to 256 UTF-8 bytes each. Match a file like docs/guide.md or a directory like src/maps.",
                            size: 12, color: .secondaryLabelColor)
        let section = label("Repository paths", size: 15, weight: .semibold)
        let divider = NSBox()
        divider.boxType = .separator
        for field in [title, section, issueHint, status] {
            field.setContentHuggingPriority(.defaultLow, for: .horizontal)
        }
        authors.placeholderString = "Mira, Taylor"
        subjects.placeholderString = "route, fix, station"
        for field in [authors, subjects] {
            field.delegate = self
            field.usesSingleLineMode = true
        }
        let content = Surface()
        content.orientation = .vertical
        content.alignment = .leading
        content.distribution = .fill
        content.spacing = 10
        content.edgeInsets = NSEdgeInsets(top: 18, left: 20, bottom: 16, right: 20)
        let items: [NSView] = [
            line([title, enabled]), hint, matching,
            fieldLine("Authors", authors), fieldLine("Subjects", subjects), line([noKey, issueHint]),
            divider, line([section, count]), fieldLine("Repository", repository), scope, editor, example,
            line([status, cancel, apply]),
        ]
        for item in items {
            content.addArrangedSubview(item)
            item.widthAnchor.constraint(equalTo: content.widthAnchor, constant: -40).isActive = true
        }
        window.contentView = content
        window.setContentSize(NSSize(width: 740, height: 568))
        window.initialFirstResponder = authors
        switchRepository()
    }

    private func line(_ controls: [NSView]) -> NSStackView {
        let stack = NSStackView(views: controls)
        stack.distribution = .fill
        stack.spacing = 12
        return stack
    }

    private func fieldLine(_ title: String, _ field: NSControl) -> NSStackView {
        let caption = label(title, weight: .medium)
        caption.widthAnchor.constraint(equalToConstant: 88).isActive = true
        field.setContentHuggingPriority(.defaultLow, for: .horizontal)
        field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        field.setAccessibilityLabel(title)
        return line([caption, field])
    }

    @objc private func switchRepository() {
        let index = repository.indexOfSelectedItem
        if families.indices.contains(index) {
            if let activeKey { edits[activeKey] = paths.string }
            let key = families[index].cueKey
            activeKey = key
            paths.string = edits[key] ?? original.paths[key]?.joined(separator: "\n") ?? ""
            // Undo from a different repository must never replace this family's paths.
            pathUndo.removeAllActions()
            paths.scrollToBeginningOfDocument(nil)
        }
        updateHint()
    }

    private func entries(_ input: String) -> [String] {
        input.split(whereSeparator: \.isNewline).map(String.init)
    }

    @objc private func updateHint() {
        let lines = entries(paths.string)
        count.stringValue = "\(lines.count) of 16 paths"
        count.textColor = lines.count > 16 ? .systemOrange : .secondaryLabelColor
        if lines.count > 16 || lines.contains(where: { $0.utf8.count > 256 }) {
            message("Use at most 16 paths of up to 256 UTF-8 bytes each.")
            return
        }
        status.textColor = .secondaryLabelColor
        status.stringValue = enabled.state == .on ? "Settings stay on this Mac." : "Cues are off. You can still save settings."
        status.toolTip = nil
    }

    func undoManager(for view: NSTextView) -> UndoManager? { pathUndo }
    func textDidChange(_ notification: Notification) { updateHint() }
    func controlTextDidChange(_ notification: Notification) { updateHint() }

    func textView(_ textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        switch selector {
        case #selector(NSResponder.insertTab(_:)): window.selectNextKeyView(textView)
        case #selector(NSResponder.insertBacktab(_:)): window.selectPreviousKeyView(textView)
        default: return false
        }
        return true
    }

    func value() throws -> CueSettings {
        var result = original
        result.enabled = enabled.state == .on
        result.authors = authors.stringValue
        result.subjects = subjects.stringValue
        result.noKey = noKey.state == .on
        if let activeKey { edits[activeKey] = paths.string }
        // Update only editors visited in this sheet. Other spaces may have
        // independent settings for families absent from the current menu.
        for (key, input) in edits {
            let lines = entries(input)
            result.paths[key] = lines.isEmpty ? nil : lines
        }
        return try result.validated()
    }

    func message(_ text: String) {
        status.stringValue = text
        status.toolTip = text
        status.textColor = .systemOrange
    }
}
