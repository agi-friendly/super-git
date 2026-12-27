import AppKit

struct LogViewport: Equatable {
    let rowKey: LogEntry.RowKey
    let x: CGFloat
    let y: CGFloat
}

extension HistoryTable {
    func observePaging() {
        table.history = self
        (table.enclosingScrollView as? LogScrollView)?.observeLiveScroll()
    }

    func captureViewport() -> LogViewport? {
        guard let clip = table.enclosingScrollView?.contentView else { return nil }
        // The clip's origin can be negative. The first readable row starts
        // below the floating header, not at the top of the clip.
        let top = clip.bounds.minY + clip.contentInsets.top
        let point = table.convert(NSPoint(x: clip.bounds.midX, y: top), from: clip)
        let index = table.row(at: NSPoint(x: point.x, y: max(0, point.y)))
        guard entries.indices.contains(index) else { return nil }
        return LogViewport(rowKey: entries[index].rowKey, x: clip.bounds.minX,
                           y: point.y - table.rect(ofRow: index).minY)
    }

    func restoreViewport(_ anchor: LogViewport?) {
        // Combined histories can insert rows above the visible commit. An
        // identical SHA in another checkout must not take its place.
        guard let anchor, let scroll = table.enclosingScrollView,
              let index = entries.firstIndex(where: {
                  $0.commit.sha == anchor.rowKey.id.sha && $0.rowKey == anchor.rowKey
              }) else { return }
        scroll.layoutSubtreeIfNeeded()
        let clip = scroll.contentView
        let row = clip.convert(table.rect(ofRow: index), from: table)
        var bounds = clip.bounds
        bounds.origin = NSPoint(x: anchor.x, y: row.minY + anchor.y - clip.contentInsets.top)
        clip.scroll(to: clip.constrainBoundsRect(bounds).origin)
        scroll.reflectScrolledClipView(clip)
    }

    func pageIfNearEnd() {
        guard table.acceptsNavigation else { return }
        let visible = table.rows(in: table.visibleRect)
        // Sparse searches may have too few hits to fill the viewport.
        if entries.count <= 25 || (visible.length > 0 && NSMaxRange(visible) >= entries.count - 25) {
            _ = onNearEnd(false)
        }
    }
}

extension LogTableView {
    var acceptsNavigation: Bool {
        guard let window, window.attachedSheet == nil, NSApp.modalWindow == nil else { return false }
        return isEnabled && !isHiddenOrHasHiddenAncestor
    }

    func jump(with event: NSEvent) -> Bool {
        guard event.type == .keyDown, acceptsNavigation, window?.firstResponder === self,
              let history else { return false }
        let modifiers = event.modifierFlags.intersection([.command, .control, .option, .shift])
        switch (modifiers, event.keyCode) {
        case (.command, 125), ([], 119): return history.onJump(true)
        case (.command, 126), ([], 115): return history.onJump(false)
        default: return false
        }
    }
}

final class LogScrollView: NSScrollView {
    private var liveY: CGFloat?
    private var handlingWheel = false

    // Bounds also change during layout, selection restoration and jumps.
    // Only live scrolling (including dragging the scroller) is a request.
    func observeLiveScroll() {
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(started), name: NSScrollView.willStartLiveScrollNotification, object: self)
        center.addObserver(self, selector: #selector(moved), name: NSScrollView.didLiveScrollNotification, object: self)
        center.addObserver(self, selector: #selector(ended), name: NSScrollView.didEndLiveScrollNotification, object: self)
    }

    @objc private func started(_ notification: Notification) { liveY = contentView.bounds.minY }
    @objc private func ended(_ notification: Notification) { liveY = nil }

    @objc private func moved(_ notification: Notification) {
        guard let previous = liveY else { return }
        let y = contentView.bounds.minY
        liveY = y
        if !handlingWheel, y > previous {
            (documentView as? LogTableView)?.history?.pageIfNearEnd()
        }
    }

    override func scrollWheel(with event: NSEvent) {
        let before = contentView.bounds.minY
        handlingWheel = true
        super.scrollWheel(with: event)
        handlingWheel = false
        // An explicit wheel step at the bottom changes no bounds. Momentum
        // alone must not keep requesting pages of sparse search results.
        if event.scrollingDeltaY < 0, abs(event.scrollingDeltaY) >= abs(event.scrollingDeltaX),
           event.momentumPhase.isEmpty || contentView.bounds.minY > before {
            (documentView as? LogTableView)?.history?.pageIfNearEnd()
        }
    }
}
