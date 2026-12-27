import AppKit

@MainActor
final class ReferenceNavigation: NSObject {
    private let ui: HistoryWindow
    private let offscreen: Bool
    private var catalogTicket = 0
    private var checkout: Page?
    private(set) var catalogPending = false
    private(set) var headLabels = [String: [String]]()
    var refreshed: () -> Void = {}
    var catalogState: () -> RepoManagerState? = { nil }
    var displayName: (Location) -> String = { $0.folder }
    private(set) var picker: ReferencePicker?
    private(set) var log: ReferenceLog?
    var active: Bool { log != nil }
    var update: () -> Void = {}
    var settled: () -> Void = {}
    var restoreStatus: () -> Void = {}
    var showHead: () -> Void = {}
    var choose: (RefScope, Reference?) -> Void = { _, _ in }

    init(ui: HistoryWindow, offscreen: Bool) {
        self.ui = ui
        self.offscreen = offscreen
        super.init()
        for (button, action) in [(ui.refs.head, #selector(head)), (ui.refs.all, #selector(all)),
                                 (ui.refs.browse, #selector(browse)), (ui.refs.quick, #selector(quick))] {
            button.target = self
            button.action = action
        }
    }

    func reset(_ page: Page?) {
        catalogTicket += 1
        catalogPending = false
        checkout = page
        headLabels = page.map { Reference.labels(for: $0, scope: .head, refs: []) } ?? [:]
        log = nil
        ui.refs.reset(page)
    }

    @objc private func head() {
        guard ui.refs.head.isEnabled else { return }
        showHead()
    }

    @objc private func all() {
        guard ui.refs.all.isEnabled else { return }
        choose(.all, nil)
    }

    @objc private func quick() {
        guard ui.refs.quick.isEnabled, let ref = ui.refs.shortcut else { return }
        choose(RefScope(kind: "ref", name: ref.name), ref)
    }

    // Read a fresh catalog before offering names for selection. The quick
    // shortcut is checked against its displayed object on every open.
    @objc func browse() {
        guard ui.refs.browse.isEnabled, picker == nil else { return }
        catalog(open: true)
    }

    func catalog(open: Bool = false) {
        guard let checkout else { return }
        catalogTicket += 1
        let ticket = catalogTicket
        catalogPending = true
        if open { ui.showStatus("Reading local branches and tags…") }
        var request = RefQuery(page: checkout, scope: .head)
        request.catalogOnly = true
        let query = request
        let state = catalogState()
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result { try query.read(in: state) }
            DispatchQueue.main.async {
                guard self.catalogTicket == ticket else { return }
                self.catalogPending = false
                switch result {
                case .success(let data):
                    self.ui.refs.catalog(data.refs)
                    self.headLabels = Reference.labels(for: checkout, scope: .head, refs: data.refs)
                    self.ui.refs.select(self.log?.scope, moved: self.log?.moved == true,
                                        unavailable: self.log?.error.isEmpty == false)
                    if open && self.ui.refs.browse.isEnabled {
                        self.present(data.refs, checkout: checkout.location)
                    }
                case .failure(let error):
                    self.ui.refs.catalog(nil)
                    self.headLabels = Reference.labels(for: checkout, scope: .head, refs: [])
                    if open {
                        self.ui.showStatus("Cannot list refs. Reload the checkout. " + error.localizedDescription, warning: true)
                    }
                }
                if self.log == nil { self.refreshed() }
                if open { self.settled() }
            }
        }
    }

    private func present(_ refs: [Reference], checkout: Location) {
        let sheet = ReferencePicker(refs: refs, selected: log?.scope, checkout: checkout)
        picker = sheet
        sheet.close.target = self
        sheet.close.action = #selector(cancel)
        sheet.open.target = self
        sheet.open.action = #selector(openSelected)
        sheet.onOpen = { [weak self] in self?.openSelected() }
        update()
        if !offscreen { ui.window.beginSheet(sheet.window) }
        sheet.window.contentView?.layoutSubtreeIfNeeded()
    }

    @objc private func cancel() {
        close()
        restoreStatus()
        settled()
    }

    private func close() {
        if let picker, !offscreen { ui.window.endSheet(picker.window) }
        picker = nil
        update()
    }

    @objc private func openSelected() {
        guard let item = picker?.selected, item.tip != nil else { return }
        close()
        choose(RefScope(kind: "ref", name: item.name), item)
    }

    func begin(_ scope: RefScope, selection: String?) {
        guard let checkout else { return }
        catalogTicket += 1
        catalogPending = false
        log = ReferenceLog(checkout: checkout, scope: scope, selected: selection)
        display()
    }

    func display() {
        guard let log else { return }
        ui.refs.select(log.scope, moved: log.moved, unavailable: !log.error.isEmpty)
        ui.viewing.stringValue = displayName(log.checkout.location) + "   ·   " + log.scope.title
        ui.viewing.toolTip = log.checkout.path + "\nViewing " + log.scope.key
        ui.window.title = ui.title + "  ·  " + ui.viewing.stringValue
    }

    func select(_ sha: String?) { log?.selected = sha }

    func failed(_ error: Error) {
        guard log != nil else { return }
        // A failed page can retry only against the original snapshot.
        log?.error = "Cannot read this history. " + error.localizedDescription
        display()
        if ui.refs.refs.isEmpty { catalog() }
    }

    func readPage(first: Bool, expected: Reference? = nil, control: ScanControl? = nil,
                  then complete: @escaping (Result<RefPage, Error>) -> Void) {
        guard let log, let offset = first ? 0 : log.next else { return }
        let query = RefQuery(page: log.checkout, scope: first ? log.scope.live : log.scope,
                             offset: offset, selection: first ? log.selected : nil)
        let state = catalogState()
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result { () -> RefPage in
                let page = try query.read(in: state, control: control)
                if control?.stopped == true { throw ReaderError(message: "Page read stopped. Retry with ⌘L.") }
                if let expected, !page.refs.contains(where: { $0.identifies(expected) }) {
                    throw ReaderError(message: "The reference moved after it was listed. Choose it again.")
                }
                return page
            }
            DispatchQueue.main.async { complete(result) }
        }
    }

    func acceptLabels(_ refs: [Reference]) {
        guard let checkout else { return }
        // A delayed launch-time catalog must not replace this newer result.
        catalogTicket += 1
        catalogPending = false
        ui.refs.catalog(refs)
        headLabels = Reference.labels(for: checkout, scope: .head, refs: refs)
        log?.refreshLabels(refs)
        if log != nil { display() } else { ui.refs.select(nil, moved: false, unavailable: false) }
    }

    func append(_ page: RefPage) throws {
        try log?.append(page)
        ui.refs.catalog(page.refs)
        display()
    }
}
