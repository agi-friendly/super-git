import AppKit

// Keep the gesture inside this control. Dragging a tab must neither open
// its log nor start a system drag carrying a private checkout path.
@MainActor
final class WorkTabs: NSSegmentedControl {
    var onReorder: ((Int, Int) -> Void)?
    var canReorder = false {
        didSet { if canReorder != oldValue { clearPress() } }
    }
    private(set) var dropIndex: Int?
    private var source: Int?
    private var anchor = NSPoint.zero
    private var pointer = NSPoint.zero
    private var dragging = false
    private var timer: Timer?

    override var segmentCount: Int {
        // A space switch can replace every path without changing the count.
        willSet { clearPress() }
    }

    override var isEnabled: Bool {
        didSet { if !isEnabled { clearPress() } }
    }

    override func viewWillMove(toWindow newWindow: NSWindow?) {
        clearPress()
        if let window {
            NotificationCenter.default.removeObserver(self, name: NSWindow.didResignKeyNotification, object: window)
        }
        super.viewWillMove(toWindow: newWindow)
        if let newWindow {
            NotificationCenter.default.addObserver(self, selector: #selector(windowResigned(_:)),
                                                   name: NSWindow.didResignKeyNotification, object: newWindow)
        }
    }

    @objc private func windowResigned(_ notification: Notification) { clearPress() }

    // Work lays out equal-width segments in the scroll view's document.
    private var tabWidth: CGFloat { bounds.width / CGFloat(max(segmentCount, 1)) }

    private func index(at point: NSPoint) -> Int? {
        guard segmentCount > 0, tabWidth > 0, visibleRect.intersection(bounds).contains(point) else { return nil }
        let column = min(segmentCount - 1, Int((point.x - bounds.minX) / tabWidth))
        return userInterfaceLayoutDirection == .rightToLeft ? segmentCount - 1 - column : column
    }

    override func mouseDown(with event: NSEvent) {
        clearPress()
        guard isEnabled, let i = index(at: convert(event.locationInWindow, from: nil)),
              isEnabled(forSegment: i) else { return }
        // Native mouseDown tracks until release. Defer the selection so
        // ordinary clicks use the existing action exactly once, on mouseUp.
        source = i
        anchor = event.locationInWindow
    }

    override func mouseDragged(with event: NSEvent) {
        guard source != nil else { return }
        pointer = event.locationInWindow
        if !dragging {
            guard hypot(pointer.x - anchor.x, pointer.y - anchor.y) >= 5 else { return }
            guard canReorder, segmentCount > 1, onReorder != nil else { return clearPress() }
            dragging = true
        }
        updateDestination(nil)
    }

    override func mouseUp(with event: NSEvent) {
        let from = source
        let wasDragging = dragging
        let to = index(at: convert(event.locationInWindow, from: nil))
        clearPress()
        guard isEnabled, !isHiddenOrHasHiddenAncestor, let from, let to else { return }
        if wasDragging {
            // "to" is the final slot after removing the source. Only the
            // owner can persist the new order and reselect the viewed path.
            if canReorder && from != to { onReorder?(from, to) }
        } else if from == to && isEnabled(forSegment: from) {
            selectedSegment = from
            sendAction(action, to: target)
        }
    }

    @objc private func updateDestination(_ sender: Timer?) {
        guard dragging, isEnabled, canReorder, !isHiddenOrHasHiddenAncestor else { return clearPress() }
        let point = convert(pointer, from: nil)
        let visible = visibleRect.intersection(bounds)
        var distance: CGFloat = 0
        if visible.contains(point) {
            if point.x < visible.minX + 22 && visible.minX > bounds.minX {
                distance = -12
            } else if point.x > visible.maxX - 22 && visible.maxX < bounds.maxX {
                distance = 12
            }
        }
        if distance == 0 {
            timer?.invalidate()
            timer = nil
        } else {
            let x = max(bounds.minX, min(visible.minX + distance, bounds.maxX - visible.width))
            scroll(NSPoint(x: x, y: visible.minY))
            // Keep scrolling while held at an edge, even without new events.
            if timer == nil {
                let tick = Timer(timeInterval: 1.0 / 30, target: self, selector: #selector(updateDestination(_:)),
                                 userInfo: nil, repeats: true)
                timer = tick
                RunLoop.main.add(tick, forMode: .common)
            }
        }
        dropIndex = index(at: convert(pointer, from: nil))
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        guard let source, let dropIndex, source != dropIndex else { return }
        let rtl = userInterfaceLayoutDirection == .rightToLeft
        let column = rtl ? segmentCount - 1 - dropIndex : dropIndex
        let rect = NSRect(x: bounds.minX + CGFloat(column) * tabWidth, y: bounds.minY,
                          width: tabWidth, height: bounds.height)
        let color = NSColor.controlAccentColor
        color.withAlphaComponent(0.20).setFill()
        NSBezierPath(roundedRect: rect.insetBy(dx: 2, dy: 2), xRadius: 4, yRadius: 4).fill()
        let edge = (source < dropIndex) != rtl ? rect.maxX : rect.minX
        let x = min(visibleRect.maxX - 3, max(visibleRect.minX, edge - 1.5))
        color.setFill()
        NSRect(x: x, y: rect.minY + 1, width: 3, height: rect.height - 2).fill()
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if source != nil && event.keyCode == 53 {
            clearPress()
            return true
        }
        return super.performKeyEquivalent(with: event)
    }

    override func cancelOperation(_ sender: Any?) {
        if source != nil { clearPress() } else { super.cancelOperation(sender) }
    }

    @objc private func clearPress() {
        timer?.invalidate()
        timer = nil
        source = nil
        dragging = false
        dropIndex = nil
        needsDisplay = true
    }
}
