import Foundation

struct Change: Codable, Equatable {
    let path: String
    let original: String?
    let index: String
    let worktree: String
    let conflict: Bool

    // Git paths with different UTF-8 bytes can compare equal as Swift strings.
    var pathKey: Data { Data(path.utf8) }
    var untracked: Bool { index == "?" && worktree == "?" }
    var staged: Bool { !conflict && !untracked && index != " " }
    var unstaged: Bool { !conflict && !untracked && worktree != " " }

    var mixed: Bool { staged && unstaged }

    var description: String {
        if conflict { return "Conflict  ·  \(index)\(worktree)" }
        if untracked { return "Untracked" }
        let names = ["A": "addition", "M": "edits", "R": "rename", "C": "copy",
                     "D": "deletion", "T": "type change"]
        var parts = [String]()
        if staged { parts.append("Staged \(names[index] ?? index)") }
        if unstaged { parts.append("Unstaged \(names[worktree] ?? worktree)") }
        return parts.joined(separator: "  ·  ")
    }
}

struct Draft: Codable, Equatable {
    let location: Location
    let head: String?
    var message = ""
    var files: [Change] = []

    // Existing drafts and newly checked mixed files keep the staged version.
    // Only an explicit change to Working may replace a partially staged file.
    private(set) var workingOverrides: [String]?

    func needsHeadReview(on page: Page) -> Bool {
        location.memberId == nil || head != page.head ||
            !location.branch.utf8.elementsEqual(page.location.branch.utf8)
    }

    // A legacy draft can supply text after confirmation, never evidence
    // for a file version. A known generation mismatch cannot be overridden.
    func reviewingNewHead(_ page: Page) -> Draft? {
        guard needsHeadReview(on: page), location.sameWorktree(as: page.location),
              !page.instance.isEmpty, !page.memberId.isEmpty, page.branch != nil,
              page.head != nil, page.changes != nil else { return nil }
        return Draft(location: page.location, head: page.head, message: message)
    }

    func usesWorking(_ file: Change) -> Bool {
        if file.mixed {
            return workingOverrides?.contains { $0.utf8.elementsEqual(file.path.utf8) } == true
        }
        return file.untracked || file.unstaged
    }

    var workingPaths: [String] {
        files.filter(usesWorking).map(\.path)
    }

    mutating func chooseWorking(_ working: Bool, for file: Change) {
        guard file.mixed, has(file.path) else { return }
        clearOverride(file.path)
        if working { workingOverrides = (workingOverrides ?? []) + [file.path] }
    }

    private mutating func clearOverride(_ path: String) {
        workingOverrides?.removeAll { $0.utf8.elementsEqual(path.utf8) }
        if workingOverrides?.isEmpty == true { workingOverrides = nil }
    }

    // Completing a partial selection must preserve the versions already chosen.
    // Only newly checked mixed files start on Staged.
    mutating func toggleGroup(_ eligible: [Change]) {
        let checked = Set(files.map(\.pathKey))
        let additions = eligible.filter { !checked.contains($0.pathKey) }
        let changed = Set((additions.isEmpty ? eligible : additions).map(\.pathKey))
        if additions.isEmpty {
            files.removeAll { changed.contains($0.pathKey) }
        } else {
            files.append(contentsOf: additions)
        }
        workingOverrides?.removeAll { changed.contains(Data($0.utf8)) }
        if workingOverrides?.isEmpty == true { workingOverrides = nil }
    }

    // A path is a private reminder, never permission to stage either version.
    // Keep stale picks visible until explicitly removed, even after a rename.
    func has(_ path: String) -> Bool {
        files.contains { $0.path.utf8.elementsEqual(path.utf8) }
    }

    mutating func toggle(_ file: Change) {
        clearOverride(file.path)
        if has(file.path) {
            files.removeAll { $0.path.utf8.elementsEqual(file.path.utf8) }
        } else if !file.conflict {
            files.append(file)
        }
    }
}
