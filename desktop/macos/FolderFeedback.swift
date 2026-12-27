import AppKit

/// Keep the batch visible after the file panel closes. Registration failures
/// must not disappear behind a later successful selection or a long path.
@MainActor
final class FolderFeedback: NSObject {
    let view = NSStackView()
    let summary = label("", weight: .semibold)
    let details = NSButton(title: "Details", target: nil, action: nil)
    let retry = NSButton(title: "Choose Again…", target: nil, action: nil)
    let scan = NSButton(title: "Find Repositories…", target: nil, action: nil)
    let dismiss = NSButton(title: "Dismiss", target: nil, action: nil)
    let report = NSTextView()
    private let scroll = NSScrollView()
    private(set) var results = [FolderResult]()

    override init() {
        super.init()
        view.orientation = .vertical
        view.alignment = .leading
        view.spacing = 4
        view.detachesHiddenViews = true
        let bar = NSStackView(views: [summary, NSView(), details, retry, scan, dismiss])
        bar.detachesHiddenViews = true
        scan.bezelColor = .controlAccentColor
        bar.distribution = .fill
        details.target = self
        details.action = #selector(toggle)
        dismiss.target = self
        dismiss.action = #selector(hide)
        report.isEditable = false
        report.isRichText = false
        report.isSelectable = true
        report.isVerticallyResizable = true
        report.autoresizingMask = [.width]
        report.textContainer?.widthTracksTextView = true
        report.textContainerInset = NSSize(width: 4, height: 5)
        report.font = .systemFont(ofSize: 12)
        report.setAccessibilityLabel("Folder results and retry instructions")
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.borderType = .bezelBorder
        scroll.documentView = report
        scroll.heightAnchor.constraint(equalToConstant: 140).isActive = true
        for part in [bar, scroll] {
            view.addArrangedSubview(part)
            part.widthAnchor.constraint(equalTo: view.widthAnchor).isActive = true
        }
        view.isHidden = true
    }

    func show(_ outcomes: [FolderResult]) {
        results = outcomes
        let parents = outcomes.filter { $0.searchRoot != nil }
        let failures = outcomes.filter { $0.selected == nil && $0.searchRoot == nil }
        let existing = outcomes.filter(\.existing).count
        let added = outcomes.count - failures.count - existing - parents.count
        let search = parents.isEmpty ? "" : "    ·    \(parents.count) to search"
        summary.stringValue = "\(outcomes.count) selected    ·    \(added) added    ·    \(existing) already registered" + search + "    ·    \(failures.count) failed"
        summary.textColor = failures.isEmpty ? .systemGreen : .systemOrange
        summary.toolTip = summary.stringValue
        report.string = (failures + parents + outcomes.filter { $0.selected != nil }).map { item in
            let status = item.searchRoot != nil ? "Folder" :
                (item.selected == nil ? "Failed" : (item.existing ? "Existing" : "Added"))
            let folder = URL(fileURLWithPath: item.path).lastPathComponent
            return "\(status)   \(folder)  —  \(item.reason)\n\(item.path)"
        }.joined(separator: "\n\n")
        report.scrollToBeginningOfDocument(nil)
        scan.isHidden = parents.isEmpty
        retry.isHidden = failures.isEmpty
        view.isHidden = outcomes.isEmpty
        scroll.isHidden = failures.isEmpty && parents.isEmpty
        details.title = scroll.isHidden ? "Details" : "Hide Details"
        NSAccessibility.post(element: summary, notification: .valueChanged)
    }

    @objc private func toggle() {
        scroll.isHidden.toggle()
        details.title = scroll.isHidden ? "Details" : "Hide Details"
    }

    func reset() {
        results = []
        summary.stringValue = ""
        summary.toolTip = nil
        report.string = ""
        scan.isHidden = true
        hide()
    }

    @objc func hide() { view.isHidden = true }
}
