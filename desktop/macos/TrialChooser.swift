import AppKit

@MainActor
final class TrialChooser: NSObject {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 832, height: 490),
                          styleMask: [.titled, .closable, .miniaturizable], backing: .buffered, defer: false)
    let example = NSButton(title: "Open Example Space", target: nil, action: nil)
    let workspace = NSButton(title: "Open My Workspace", target: nil, action: nil)
    let status = NSTextField(wrappingLabelWithString: "The first example setup may take a moment.")
    private let progress = NSProgressIndicator()

    override init() {
        super.init()
        window.title = "Super Git"
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        let title = label("Welcome to Super Git", size: 28, weight: .bold)
        let subtitle = label("Choose where to start. Each profile keeps its own tabs and drafts.",
                             size: 15, color: .secondaryLabelColor)
        let heading = NSStackView(views: [title, subtitle])
        heading.orientation = .vertical
        heading.alignment = .leading
        heading.spacing = 5
        let hero = NSStackView(views: [symbol("arrow.triangle.branch", size: 46, color: .controlAccentColor),
                                       heading, NSView()])
        hero.distribution = .fill
        hero.spacing = 16

        let sample = choice("Example Space", key: "1", button: example,
                            intro: "Practice with real Git histories in disposable local repositories.",
                            features: [
                                ("list.bullet", "Browse branches, tags and diffs."),
                                ("link", "Find new commits and linked work."),
                                ("arrow.down.circle", "Try a commit or a local fetch."),
                            ])
        let personal = choice("My Workspace", key: "2", button: workspace,
                              intro: "Start empty or return to the folders you opened last time.",
                              features: [
                                  ("folder", "Group repositories and worktrees."),
                                  ("checkmark.shield", "Review changes before writing."),
                                  ("hand.raised", "Fetch only when you choose."),
                              ])
        let choices = NSStackView(views: [sample, personal])
        choices.distribution = .fillEqually
        choices.alignment = .top
        choices.spacing = 18
        for panel in [sample, personal] {
            panel.heightAnchor.constraint(equalTo: choices.heightAnchor).isActive = true
        }

        progress.style = .spinning
        progress.controlSize = .small
        progress.isIndeterminate = true
        progress.isDisplayedWhenStopped = false
        status.font = .systemFont(ofSize: 13, weight: .medium)
        status.textColor = .secondaryLabelColor
        status.maximumNumberOfLines = 2
        status.lineBreakMode = .byTruncatingTail
        status.setContentHuggingPriority(.defaultLow, for: .horizontal)
        status.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let footer = NSStackView(views: [progress, status])
        footer.distribution = .fill
        footer.heightAnchor.constraint(equalToConstant: 36).isActive = true

        let content = Surface(views: [hero, choices, footer])
        content.orientation = .vertical
        content.distribution = .fill
        content.alignment = .leading
        content.spacing = 18
        content.edgeInsets = NSEdgeInsets(top: 30, left: 28, bottom: 16, right: 28)
        for item in content.arrangedSubviews {
            item.widthAnchor.constraint(equalTo: content.widthAnchor, constant: -56).isActive = true
        }
        window.contentView = content
        window.setContentSize(NSSize(width: 832, height: 490))
        window.center()
        window.initialFirstResponder = example
        example.nextKeyView = workspace
        workspace.nextKeyView = example
    }

    private func symbol(_ name: String, size: CGFloat, color: NSColor) -> NSImageView {
        let icon = NSImageView()
        icon.image = NSImage(systemSymbolName: name, accessibilityDescription: nil)
        icon.symbolConfiguration = NSImage.SymbolConfiguration(pointSize: size, weight: .medium)
        icon.contentTintColor = color
        icon.widthAnchor.constraint(equalToConstant: size + 6).isActive = true
        icon.heightAnchor.constraint(equalToConstant: size + 4).isActive = true
        icon.setAccessibilityElement(false)
        return icon
    }

    private func choice(_ title: String, key: String, button: NSButton, intro: String,
                        features: [(String, String)]) -> NSBox {
        let box = NSBox()
        box.boxType = .custom
        box.titlePosition = .noTitle
        box.cornerRadius = 14
        box.borderWidth = 1
        box.borderColor = .separatorColor
        box.fillColor = .controlBackgroundColor
        box.contentViewMargins = .zero

        let name = label(title, size: 20, weight: .semibold)
        name.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let keyHint = label("⌘" + key, size: 13, weight: .medium, color: .secondaryLabelColor)
        let header = NSStackView(views: [name, keyHint])
        header.distribution = .fill
        let description = NSTextField(wrappingLabelWithString: intro)
        description.font = .systemFont(ofSize: 14)
        description.heightAnchor.constraint(equalToConstant: 54).isActive = true
        let divider = NSBox()
        divider.boxType = .separator
        let stack = NSStackView(views: [header, description, divider])
        stack.orientation = .vertical
        stack.distribution = .fill
        stack.alignment = .leading
        stack.spacing = 12
        stack.edgeInsets = NSEdgeInsets(top: 20, left: 20, bottom: 20, right: 20)
        for (image, text) in features {
            let detail = label(text, size: 13)
            detail.setContentHuggingPriority(.defaultLow, for: .horizontal)
            let icon = symbol(image, size: 15, color: .controlAccentColor)
            let row = NSStackView(views: [icon, detail])
            row.distribution = .fill
            row.spacing = 9
            stack.addArrangedSubview(row)
        }
        button.controlSize = .large
        button.keyEquivalent = key
        button.keyEquivalentModifierMask = .command
        button.setAccessibilityHelp(intro)
        stack.addArrangedSubview(NSView())
        stack.addArrangedSubview(button)
        for item in stack.arrangedSubviews {
            item.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -40).isActive = true
        }
        // A replacement NSBox content view can keep the stack's intrinsic
        // width and truncate labels even when both cards have room.
        let host = box.contentView!
        host.addSubview(stack)
        stack.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: host.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: host.trailingAnchor),
            stack.topAnchor.constraint(equalTo: host.topAnchor),
            stack.bottomAnchor.constraint(equalTo: host.bottomAnchor),
        ])
        return box
    }

    func setBusy(_ text: String) {
        example.isEnabled = false
        workspace.isEnabled = false
        progress.startAnimation(nil)
        show(text, fallback: "Preparing your workspace…", color: .labelColor)
    }

    func showError(_ text: String) {
        progress.stopAnimation(nil)
        example.isEnabled = true
        workspace.isEnabled = true
        show(text, fallback: "Setup could not finish. Try again or choose another workspace.", color: .systemRed)
    }

    private func show(_ text: String, fallback: String, color: NSColor) {
        // File and process errors can contain personal locations. Keep the
        // welcome window safe to share, including its accessibility labels.
        let safe = !text.isEmpty && !text.contains("/") && !text.contains("\\") && !text.contains("\n")
        status.stringValue = safe ? text : fallback
        status.textColor = color
        NSAccessibility.post(element: status, notification: .valueChanged)
    }
}
