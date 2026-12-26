import AppKit

// Scope controls are beside the log. The work target continues to describe
// a checked-out branch even when this bar points at another history.
@MainActor
final class ReferenceBar {
    let head = NSButton(title: "HEAD", target: nil, action: nil)
    let all = NSButton(title: "All Commits", target: nil, action: nil)
    let browse = NSButton(title: "Branches & Tags…", target: nil, action: nil)
    let quick = NSButton(title: "Cached tip", target: nil, action: nil)
    let caption = label("Open a worktree to browse its references.", size: 12, weight: .medium)
    private(set) var refs = [Reference]()
    private(set) var shortcut: Reference?
    private var checkout: Page?
    private var catalogError = false
    private var available = false
    private var active: RefScope?

    init() {
        head.setButtonType(.pushOnPushOff)
        all.setButtonType(.pushOnPushOff)
        head.toolTip = "Return to this checkout’s HEAD history and saved selection"
        all.toolTip = "HEAD and all local branches, remote-tracking refs and commit tags. No fetch."
        browse.toolTip = "Find a branch or tag without checking it out   ⇧⌘B"
        caption.setContentHuggingPriority(NSLayoutConstraint.Priority(100), for: .horizontal)
        caption.isSelectable = true
        quick.isHidden = true
        enable(false)
    }

    func enable(_ state: Bool) {
        available = state
        head.isEnabled = state && checkout != nil
        all.isEnabled = head.isEnabled
        browse.isEnabled = head.isEnabled
        quick.isEnabled = head.isEnabled && shortcut != nil
    }

    func reset(_ page: Page?) {
        checkout = page
        refs = []
        shortcut = nil
        active = nil
        catalogError = false
        quick.isHidden = true
        caption.stringValue = page == nil ? "Open a worktree to browse its references." : "Reading local references…"
        select(nil)
    }

    func catalog(_ list: [Reference]?) {
        refs = list ?? []
        catalogError = list == nil
        // Prefer Git's local origin/HEAD mapping, then a cached main tip.
        // This shortcut never guesses a ref from commit time or a substring.
        let defaultName = refs.first { $0.name == "refs/remotes/origin/HEAD" }?.symbolic
        shortcut = refs.first { ref in
            guard let defaultName else { return false }
            return ref.name.utf8.elementsEqual(defaultName.utf8) && ref.kind == "remote" && ref.tip != nil
        }
            ?? refs.first { $0.name == "refs/remotes/origin/main" && $0.tip != nil }
        if let shortcut {
            let day = shortcut.timestamp.map { value -> String in
                let format = DateFormatter()
                format.dateFormat = "yyyy-MM-dd"
                return "   ·   " + format.string(from: Date(timeIntervalSince1970: TimeInterval(value)))
            } ?? ""
            quick.title = "View " + String(shortcut.shortName.prefix(22)) + day
            quick.toolTip = "Cached locally   ·   \(shortcut.name)\n\(shortcut.tip ?? "")"
            quick.setAccessibilityLabel("View cached \(shortcut.name)")
        }
        select(active)
    }

    func select(_ scope: RefScope?, moved: Bool = false, unavailable: Bool = false) {
        active = scope
        head.state = scope == nil ? .on : .off
        all.state = scope?.kind == "all" ? .on : .off
        quick.isHidden = shortcut == nil || scope?.name.map { Data($0.utf8) } == shortcut?.name.data(using: .utf8) || shortcut?.tip == checkout?.head
        enable(available)
        guard let checkout else { return }
        let place = checkout.branch.map { "Checked out  \($0)" } ?? "Detached HEAD"
        let mode: String
        if unavailable {
            mode = "History unavailable"
        } else if catalogError {
            mode = "Refs unavailable · Reload"
        } else if let scope {
            switch scope.kind {
            case "all": mode = "\(refs.count) local refs"
            default: mode = scope.name?.hasPrefix("refs/remotes/") == true ? "Remote cache only" : "Viewing only"
            }
        } else if refs.isEmpty && checkout.head == nil {
            mode = "No commits here"
        } else {
            mode = refs.contains { $0.kind == "remote" } ? "HEAD only" : "HEAD only · No remote refs cached"
        }
        caption.stringValue = [place, mode, moved ? "Refs changed" : ""].filter { !$0.isEmpty }.joined(separator: "   ·   ")
        caption.textColor = unavailable || moved || catalogError ? .systemOrange : .secondaryLabelColor
        caption.toolTip = "\(place)    \(checkout.head ?? "Unborn")\nViewing \(scope?.key ?? "HEAD")\nLocal data only. No checkout or fetch."
        if let snapshot = scope?.snapshot { caption.toolTip? += "\nSnapshot  " + snapshot }
    }
}
