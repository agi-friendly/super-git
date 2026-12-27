import AppKit

// Keep the gesture inside this control. Dragging a tab must neither open
// its log nor start a system drag carrying a private checkout path.
@MainActor
final class WorkTabs: NSSegmentedControl {
    var onCycle: ((Int) -> Bool)?
    var onNumber: ((Int) -> Bool)?
    var canSelectByNumber = false
    var onClose: ((Int) -> Void)?
    var onReopen: (() -> Void)?
    var onAlias: ((Int) -> Void)?
    var canAlias: ((Int) -> Bool)?
    var canReopen = false
    var canClose = false {
        didSet {
            if canClose != oldValue {
                clearPress()
                updateMarks()
            }
        }
    }
    var onReorder: ((Int, Int) -> Void)?
    var canReorder = false {
        didSet { if canReorder != oldValue { clearPress() } }
    }
    private(set) var dropIndex: Int?
    private enum Press { case select, close, middle }
    private var press = Press.select
    private var source: Int?
    private var hovered: Int?
    private var overClose = false
    private var hoverArea: NSTrackingArea?
    private weak var tabMenu: NSMenu?
    private var anchor = NSPoint.zero
    private var pointer = NSPoint.zero
    private var dragging = false
    private var timer: Timer?

    override var segmentCount: Int {
        // A space switch can replace every path without changing the count.
        willSet {
            tabMenu = nil
            clearPress()
            hovered = nil
            overClose = false
        }
        didSet {
            for i in 0..<segmentCount {
                setAlignment(userInterfaceLayoutDirection == .rightToLeft ? .right : .left, forSegment: i)
            }
            updateMarks()
        }
    }

    override var selectedSegment: Int {
        didSet { if selectedSegment != oldValue { updateMarks() } }
    }

    override var isEnabled: Bool {
        didSet {
            if !isEnabled {
                tabMenu = nil
                clearPress()
                setHover(nil)
            }
            if isEnabled != oldValue { updateMarks() }
        }
    }

    override func viewWillMove(toWindow newWindow: NSWindow?) {
        clearPress()
        tabMenu = nil
        setHover(nil)
        if let window {
            NotificationCenter.default.removeObserver(self, name: NSWindow.didResignKeyNotification, object: window)
        }
        super.viewWillMove(toWindow: newWindow)
        if let newWindow {
            NotificationCenter.default.addObserver(self, selector: #selector(windowResigned(_:)),
                                                   name: NSWindow.didResignKeyNotification, object: newWindow)
        }
    }

    @objc private func windowResigned(_ notification: Notification) {
        clearPress()
        setHover(nil)
    }

    // Keep the same leading image slot on every segment. Native truncation,
    // accessible tab labels and drag coordinates stay stable during hover.
    static let slotWidth: CGFloat = 126
    private static let markSize = NSSize(width: 22, height: 16)
    private static let blank = NSImage(size: markSize)
    private static let closeMark = mark(highlighted: false)
    private static let hotMark = mark(highlighted: true)

    func distinguish(_ alias: String, by detail: String, index: Int) -> String {
        // Reserve the close button and segment padding. Prioritize the
        // distinguishing text when the native label would truncate it.
        let room = Self.slotWidth - Self.markSize.width - 18
        let attributes = [NSAttributedString.Key.font: font ?? NSFont.systemFont(ofSize: NSFont.systemFontSize)]
        let title = alias + " · " + detail
        if (title as NSString).size(withAttributes: attributes).width <= room { return title }
        if (detail as NSString).size(withAttributes: attributes).width <= room { return detail + " · " + alias }
        return "\(index + 1) · " + alias
    }

    private static func mark(highlighted: Bool) -> NSImage {
        let image = NSImage(size: markSize, flipped: false) { bounds in
            if highlighted {
                NSColor.black.withAlphaComponent(0.18).setFill()
                NSBezierPath(roundedRect: bounds.insetBy(dx: 3, dy: 0), xRadius: 4, yRadius: 4).fill()
            }
            NSColor.black.setStroke()
            let lines = NSBezierPath()
            lines.lineWidth = 1.5
            lines.lineCapStyle = .round
            for sign: CGFloat in [-1, 1] {
                lines.move(to: NSPoint(x: bounds.midX - 3.5, y: bounds.midY - sign * 3.5))
                lines.line(to: NSPoint(x: bounds.midX + 3.5, y: bounds.midY + sign * 3.5))
            }
            lines.stroke()
            return true
        }
        image.isTemplate = true
        return image
    }

    private func updateMarks() {
        for i in 0..<segmentCount {
            let visible = isEnabled && canClose && (i == selectedSegment || i == hovered)
            let icon = hovered == i && overClose ? Self.hotMark : Self.closeMark
            let image = visible ? icon : Self.blank
            if self.image(forSegment: i) !== image { setImage(image, forSegment: i) }
        }
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let hoverArea { removeTrackingArea(hoverArea) }
        let area = NSTrackingArea(rect: .zero, options: [.activeInKeyWindow, .inVisibleRect,
                                                        .mouseMoved, .mouseEnteredAndExited],
                                  owner: self, userInfo: nil)
        hoverArea = area
        addTrackingArea(area)
    }

    private func setHover(_ point: NSPoint?) {
        let i = point.flatMap { index(at: $0) }
        var close = false
        if let point, let i { close = closeRect(for: i).contains(point) }
        guard i != hovered || close != overClose else { return }
        hovered = i
        overClose = close
        updateMarks()
    }

    override func mouseEntered(with event: NSEvent) { mouseMoved(with: event) }
    override func mouseExited(with event: NSEvent) { setHover(nil) }

    override func mouseMoved(with event: NSEvent) {
        if isEnabled && source == nil { setHover(convert(event.locationInWindow, from: nil)) }
    }

    // Work lays out equal-width segments in the scroll view's document.
    private var tabWidth: CGFloat { bounds.width / CGFloat(max(segmentCount, 1)) }

    func closeRect(for index: Int) -> NSRect {
        guard (0..<segmentCount).contains(index) else { return .zero }
        let rtl = userInterfaceLayoutDirection == .rightToLeft
        let offset = rtl ? bounds.maxX - CGFloat(index) * tabWidth - Self.markSize.width :
                           bounds.minX + CGFloat(index) * tabWidth
        return NSRect(x: offset, y: bounds.midY - 11, width: Self.markSize.width, height: 22)
    }

    private func index(at point: NSPoint) -> Int? {
        guard segmentCount > 0, tabWidth > 0, visibleRect.intersection(bounds).contains(point) else { return nil }
        let column = min(segmentCount - 1, Int((point.x - bounds.minX) / tabWidth))
        return userInterfaceLayoutDirection == .rightToLeft ? segmentCount - 1 - column : column
    }

    override func mouseDown(with event: NSEvent) {
        clearPress()
        let point = convert(event.locationInWindow, from: nil)
        guard isEnabled, !event.modifierFlags.contains(.control), let i = index(at: point),
              isEnabled(forSegment: i) else { return }
        if canClose && closeRect(for: i).contains(point) {
            guard event.clickCount == 1 else { return }
            press = .close
            setHover(point)
        }
        // Native mouseDown tracks until release. Defer the selection so
        // ordinary clicks use the existing action exactly once, on mouseUp.
        source = i
        anchor = event.locationInWindow
    }

    override func mouseDragged(with event: NSEvent) {
        guard let source else { return }
        if press == .close {
            let point = convert(event.locationInWindow, from: nil)
            setHover(point)
            if !closeRect(for: source).contains(point) { clearPress() }
            return
        }
        guard press == .select else { return }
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
        let gesture = press
        let point = convert(event.locationInWindow, from: nil)
        let to = index(at: point)
        clearPress()
        guard isEnabled, !isHiddenOrHasHiddenAncestor, let from, let to else { return }
        if gesture == .close {
            if from == to && closeRect(for: from).contains(point) { perform(.close, at: from) }
        } else if wasDragging {
            // "to" is the final slot after removing the source. Only the
            // owner can persist the new order and reselect the viewed path.
            if canReorder && from != to { onReorder?(from, to) }
        } else if gesture == .select && from == to && isEnabled(forSegment: from) {
            selectedSegment = from
            sendAction(action, to: target)
        }
    }

    override func otherMouseDown(with event: NSEvent) {
        guard event.buttonNumber == 2 else { return super.otherMouseDown(with: event) }
        clearPress()
        guard isEnabled, canClose, event.clickCount == 1,
              let i = index(at: convert(event.locationInWindow, from: nil)),
              isEnabled(forSegment: i) else { return }
        source = i
        press = .middle
    }

    override func otherMouseDragged(with event: NSEvent) {
        guard event.buttonNumber == 2 else { return super.otherMouseDragged(with: event) }
        if press == .middle && index(at: convert(event.locationInWindow, from: nil)) != source { clearPress() }
    }

    override func otherMouseUp(with event: NSEvent) {
        guard event.buttonNumber == 2 else { return super.otherMouseUp(with: event) }
        guard press == .middle, let source else { return }
        clearPress()
        if index(at: convert(event.locationInWindow, from: nil)) == source { perform(.close, at: source) }
    }

    private enum Action: String, CaseIterable {
        case close = "Close Tab"
        case reopen = "Reopen Closed Tab"
        case alias = "Set Repository Alias…"
    }

    private func allowed(_ action: Action, at i: Int) -> Bool {
        guard isEnabled, !isHiddenOrHasHiddenAncestor, (0..<segmentCount).contains(i) else { return false }
        switch action {
        case .close: return canClose && isEnabled(forSegment: i) && onClose != nil
        case .reopen: return canReopen && onReopen != nil
        case .alias: return canAlias?(i) == true && onAlias != nil
        }
    }

    @discardableResult
    private func perform(_ action: Action, at i: Int) -> Bool {
        guard allowed(action, at: i) else { return false }
        switch action {
        case .close: onClose?(i)
        case .reopen: onReopen?()
        case .alias: onAlias?(i)
        }
        return true
    }

    // Right-clicking a background tab must not select it or load its log.
    // Ignore callbacks from an old menu if the owner has rebuilt the tabs.
    override func menu(for event: NSEvent) -> NSMenu? {
        clearPress()
        guard isEnabled, let i = index(at: convert(event.locationInWindow, from: nil)) else { return nil }
        let menu = NSMenu()
        menu.autoenablesItems = false
        for action in Action.allCases {
            if action == .alias { menu.addItem(.separator()) }
            let item = menu.addItem(withTitle: action.rawValue, action: #selector(invoke), keyEquivalent: "")
            item.target = self
            item.tag = i
            item.representedObject = action
            item.isEnabled = allowed(action, at: i)
        }
        tabMenu = menu
        return menu
    }

    @objc private func invoke(_ item: NSMenuItem) {
        guard item.isEnabled, tabMenu != nil, item.menu === tabMenu,
              let action = item.representedObject as? Action else { return }
        perform(action, at: item.tag)
    }

    override func accessibilityCustomActions() -> [NSAccessibilityCustomAction]? {
        Action.allCases.compactMap { action in
            guard allowed(action, at: selectedSegment) else { return nil }
            return NSAccessibilityCustomAction(name: action.rawValue) { [weak self] in
                guard let self else { return false }
                return self.perform(action, at: self.selectedSegment)
            }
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

    private func numberedSlot(_ event: NSEvent, flags: NSEvent.ModifierFlags) -> Int? {
        guard flags.subtracting(.numericPad) == .command,
              let key = event.charactersIgnoringModifiers, key.utf8.count == 1,
              let number = Int(key), (1...9).contains(number) else { return nil }
        return number - 1
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        // Ask only the visible Work control. Leave field editors, input
        // methods and sheet focus traversal to AppKit, including Backtab.
        if event.type == .keyDown {
            let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask).subtracting(.capsLock)
            let cycle = event.keyCode == 48 && (flags == .control || flags == [.control, .shift])
            let slot = numberedSlot(event, flags: flags)
            if cycle || slot != nil {
                guard let window, window.attachedSheet == nil, NSApp.modalWindow == nil,
                      !(window.firstResponder is NSText), !(window.firstResponder is NSTextField),
                      source == nil, isEnabled, !isHiddenOrHasHiddenAncestor else { return false }
                if let slot {
                    guard canSelectByNumber, slot < segmentCount else { return false }
                    return onNumber?(slot) == true
                }
                return canReorder && onCycle?(flags.contains(.shift) ? -1 : 1) == true
            }
        }
        if source != nil && event.keyCode == 53 {
            clearPress()
            return true
        }
        return super.performKeyEquivalent(with: event)
    }

    override func cancelOperation(_ sender: Any?) {
        clearPress()
    }

    @objc private func clearPress() {
        timer?.invalidate()
        timer = nil
        source = nil
        press = .select
        dragging = false
        dropIndex = nil
        needsDisplay = true
    }
}
