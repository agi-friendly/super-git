import AppKit

// This coordinates independent single-checkout approvals. Only the existing
// Rust helper may perform a write, and only the current sheet owns approvals.
@MainActor
final class WorkController {
    private let ui: HistoryWindow
    private let links: LinkController
    private let offscreen: Bool
    private var drafts = [Draft]()
    private var catalog: RepoManagerState?
    private var approvals = [Int: (CommitInput, String)]()
    private var storageError: String?
    private(set) var run: WorkRun?
    private(set) var dashboard: WorkDashboard?
    private(set) var sheet: CommitSheet?
    private(set) var busy = false
    var settled: () -> Void = {}
    var dismissed: (UUID?) -> Void = { _ in }
    var consume: (WorkTarget) throws -> Void = { _ in }

    init(ui: HistoryWindow, links: LinkController, offscreen: Bool) {
        self.ui = ui
        self.links = links
        self.offscreen = offscreen
    }

    func load() {
        do { run = try WorkRun.load() }
        catch { storageError = "Cannot read work-run.json. Check the local record before continuing." }
        updateTitle()
    }

    private func updateTitle() {
        if storageError != nil {
            ui.work.title = "Check Work…"
        } else if let run {
            let uncertain = run.targets.contains { $0.status == .uncertain }
            ui.work.title = uncertain ? "Check Receipt…" : "Work \(run.successes.count)/\(run.targets.count)…"
        } else {
            ui.work.title = "Work Commit…"
        }
    }

    func unresolved(_ location: Location) -> Bool {
        storageError != nil || run?.targets.contains { $0.location.sameWorktree(as: location) &&
            ($0.status == .uncertain || $0.status == .executing) } == true
    }

    func show(drafts: [Draft], catalog: RepoManagerState?) {
        guard dashboard == nil else { return }
        if let storageError {
            ui.showStatus(storageError, warning: true)
            settled()
            return
        }
        self.drafts = drafts
        self.catalog = catalog
        let panel = WorkDashboard(
            onClose: { [weak self] in self?.close() },
            onStart: { [weak self] in self?.start(name: $0, indices: $1, shared: $2) },
            onReview: { [weak self] in self?.review($0) },
            onExecute: { [weak self] in self?.execute() },
            onVerify: { [weak self] in self?.verify($0) },
            onLink: { [weak self] in self?.publish() },
            onNew: { [weak self] in self?.archive() })
        panel.onOpenLinks = { [weak self] in self?.close(opening: self?.run?.id) }
        dashboard = panel
        links.enable(false)
        if !offscreen { ui.window.beginSheet(panel.window) }
        display()
    }

    private func display(_ error: String? = nil, waiting: Bool = false) {
        busy = waiting
        updateTitle()
        guard let panel = dashboard else { return }
        var linkStatus = ""
        if let run {
            if let problem = run.linkError { linkStatus = problem }
            else if run.linkedCount >= 2 { linkStatus = "\(run.linkedCount) confirmed commits saved in Linked Work." }
            else if run.successes.count == 1 { linkStatus = "One commit saved. Linking starts at two verified results." }
        }
        panel.configure(drafts: drafts, run: run, linkStatus: linkStatus, busy: busy)
        if let message = error ?? storageError { panel.showError(message) }
        panel.window.contentView?.layoutSubtreeIfNeeded()
        if !waiting { settled() }
    }

    private func close(opening group: UUID? = nil) {
        guard !busy, sheet == nil else { return }
        revoke()
        if let dashboard, !offscreen { ui.window.endSheet(dashboard.window) }
        dashboard = nil
        dismissed(group)
    }

    private func revoke() {
        approvals.removeAll()
        run?.revokeApprovals()
    }

    private func archive() {
        guard !busy, storageError == nil, let run, run.canEnd else { return }
        do {
            try run.archive()
            self.run = nil
            close()
        } catch { display(error.localizedDescription) }
    }

    private func start(name: String, indices: [Int], shared: String) {
        guard !busy, storageError == nil, run == nil, indices.allSatisfy(drafts.indices.contains) else { return }
        do {
            let chosen = indices.map { drafts[$0] }
            let work = try WorkRun(name: name, drafts: chosen, shared: shared)
            try links.checkWorkName(work.name)
            try work.save()
            run = work
            display()
        } catch { display(error.localizedDescription) }
    }

    private func review(_ index: Int) {
        guard !busy, sheet == nil, storageError == nil, let run, run.targets.indices.contains(index),
              !run.targets.contains(where: { $0.status == .uncertain }),
              [.pending, .failed].contains(run.targets[index].status) else { return }
        let target = run.targets[index]
        // A changed draft is a different task. Never silently capture a new
        // selection while retrying an old target.
        guard drafts.contains(target.draft) else {
            display("This draft changed. End this work and prepare a new review.")
            return
        }
        display(waiting: true)
        let catalog = catalog
        DispatchQueue.global(qos: .userInitiated).async {
            let trace = CommandTrace()
            let result = Result {
                try catalog?.verifyStored(target.location.path)
                return try target.preview(workId: run.id, trace: trace)
            }
            DispatchQueue.main.async {
                guard let panel = self.dashboard else { return }
                switch result {
                case .success(let (input, preview)):
                    let blocked = !preview.review.blockers.isEmpty
                    self.run?.record(blocked ? .blocked : .reviewed, index: index,
                                     detail: preview.review.blockers.joined(separator: " "), commands: trace.commands)
                    guard self.persist() else { return }
                    let sheet = CommitSheet(work: run.name, preview: preview, location: target.location,
                                            message: target.message,
                                            onCancel: { [weak owner = self] in owner?.endReview() },
                                            onApprove: { [weak owner = self] in
                        guard preview.review.blockers.isEmpty else { return }
                        owner?.approve(index, input: input, plan: preview.planId)
                    })
                    self.sheet = sheet
                    self.busy = false
                    if !self.offscreen { panel.window.beginSheet(sheet.window) }
                    sheet.window.contentView?.layoutSubtreeIfNeeded()
                    self.settled()
                case .failure(let error):
                    self.run?.record(.blocked, index: index, detail: error.localizedDescription, commands: trace.commands)
                    self.run?.targets[index].status = .failed
                    self.run?.targets[index].detail = error.localizedDescription
                    if self.persist() { self.display(error.localizedDescription) }
                }
            }
        }
    }

    private func approve(_ index: Int, input: CommitInput, plan: String) {
        guard sheet?.acknowledge.state == .on, let target = run?.targets[index],
              [.pending, .failed].contains(target.status) else { return }
        run?.targets[index].status = .approved
        run?.targets[index].detail = "Approved for this session. " + target.message
        approvals[index] = (input, plan)
        endReview()
    }

    private func endReview() {
        if let sheet, !offscreen { dashboard?.window.endSheet(sheet.window) }
        sheet = nil
        display()
    }

    // Failure to record progress must halt the sequence. The last durable
    // executing state is intentionally uncertain on a subsequent launch.
    private func persist() -> Bool {
        do {
            try run?.save()
            return true
        } catch {
            storageError = "Cannot save progress. Stop and check the journal and Git receipts before continuing."
            revoke()
            display()
            return false
        }
    }

    private func execute() {
        guard !busy, storageError == nil, sheet == nil, let run, run.canExecute, !run.needsLink,
              run.targets.indices.allSatisfy({ run.targets[$0].status == .succeeded || approvals[$0] != nil })
        else { return }
        next()
    }

    private func next() {
        guard let index = run?.targets.firstIndex(where: { $0.status == .approved }),
              let (input, plan) = approvals.removeValue(forKey: index) else {
            finish()
            return
        }
        run?.record(.executing, index: index)
        run?.targets[index].status = .executing
        run?.targets[index].planId = plan
        run?.targets[index].detail = "Rechecking the approved plan and committing locally…"
        guard persist() else { return }
        display(waiting: true)
        let catalog = catalog
        DispatchQueue.global(qos: .userInitiated).async {
            let trace = CommandTrace()
            let result = Result {
                // Failure here precedes the existing write helper. It has
                // no uncertain receipt and cannot be recorded as success.
                do { try catalog?.verifyStored(input.path) }
                catch { throw ReaderError(message: error.localizedDescription, outcome: "not_applied") }
                return try input.executeConfirmed(plan, trace: trace)
            }
            DispatchQueue.main.async {
                switch result {
                case .success(let receipt):
                    #if UI_TESTS
                    WorkProbe.afterReceipt(index)
                    #endif
                    self.run?.record(.committed, index: index, detail: receipt.commit, commands: trace.commands)
                    self.succeeded(index, receipt: receipt, allowNext: true)
                case .failure(let error):
                    let refused = (error as? ReaderError)?.outcome == "not_applied"
                    self.run?.record(refused ? .failed : .uncertain, index: index,
                                     detail: error.localizedDescription, commands: trace.commands)
                    self.run?.targets[index].status = refused ? .failed : .uncertain
                    self.run?.targets[index].detail = error.localizedDescription
                    self.finish()
                }
            }
        }
    }

    private func succeeded(_ index: Int, receipt: LocalCommit, allowNext: Bool) {
        run?.targets[index].receipt = receipt
        run?.targets[index].status = .succeeded
        run?.targets[index].manualCheckRequired = nil
        run?.targets[index].detail = "Committed locally. This repository will not run again."
        guard persist(), let target = run?.targets[index] else { return }
        do {
            try consume(target)
            drafts.removeAll { $0 == target.draft }
        } catch {
            run?.record(.sessionError, index: index)
            run?.targets[index].detail = "Commit verified. Could not save the draft update. Inspect the session."
            finish()
            return
        }
        if allowNext { next() } else { finish() }
    }

    private func verify(_ index: Int) {
        guard !busy, storageError == nil, let run, run.targets.indices.contains(index),
              run.targets[index].status == .uncertain else { return }
        if run.events?.last(where: { $0.index == index })?.kind == .executing {
            self.run?.record(.uncertain, index: index, detail: "Interrupted. Checking for a completed receipt.")
        }
        display(waiting: true)
        DispatchQueue.global(qos: .userInitiated).async {
            let trace = CommandTrace()
            let result = Result { try run.targets[index].verifyReceipt(workId: run.id, trace: trace) }
            DispatchQueue.main.async {
                switch result {
                case .success(let receipt):
                    self.run?.record(.recovered, index: index, detail: receipt.commit, commands: trace.commands)
                    self.succeeded(index, receipt: receipt, allowNext: false)
                case .failure(let error):
                    self.run?.record(.unverified, index: index, detail: error.localizedDescription, commands: trace.commands)
                    self.run?.targets[index].detail = "Cannot verify the completed receipt. " + error.localizedDescription
                    self.run?.targets[index].manualCheckRequired = true
                    if self.persist() { self.display("No verified receipt. Do not retry. Check HEAD and the reflog.") }
                }
            }
        }
    }

    private func finish() {
        revoke()
        guard persist() else { return }
        busy = false
        if run?.needsLink == true { publish() } else { display() }
    }

    private func publish() {
        guard !busy, storageError == nil, let run, run.needsLink else { return }
        display(waiting: true)
        DispatchQueue.global(qos: .userInitiated).async {
            // Revalidate each successful receipt even after a restart. A
            // failed link save must never be serviced by another Git write.
            let trace = CommandTrace()
            let result = Result {
                try run.successes.map { target in
                    let receipt = try target.verifyReceipt(workId: run.id, trace: trace)
                    return LinkEndpoint(location: target.location, sha: receipt.commit)
                }
            }
            DispatchQueue.main.async {
                do {
                    let members = try result.get()
                    try self.links.publish(run, verified: members)
                    self.run?.record(.linked, detail: "\(members.count) confirmed commits", commands: trace.commands)
                    self.run?.linkedCount = members.count
                    self.run?.linkError = nil
                } catch {
                    self.run?.record(.linkFailed, detail: error.localizedDescription, commands: trace.commands)
                    self.run?.linkError = "Link save paused. " + error.localizedDescription
                }
                if self.persist() { self.display() }
            }
        }
    }
}
