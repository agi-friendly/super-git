import Foundation

struct Change: Codable, Equatable {
    let path: String
    let original: String?
    let index: String
    let worktree: String
    let conflict: Bool

    var untracked: Bool { index == "?" && worktree == "?" }
    var staged: Bool { !conflict && !untracked && index != " " }
    var unstaged: Bool { !conflict && !untracked && worktree != " " }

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

struct Draft: Codable {
    let location: Location
    let head: String?
    var message = ""
    var files: [Change] = []

    // A path is a private reminder, never permission to stage either version.
    // Keep stale picks visible until explicitly removed, even after a rename.
    func has(_ path: String) -> Bool {
        files.contains { $0.path.utf8.elementsEqual(path.utf8) }
    }

    mutating func toggle(_ file: Change) {
        if has(file.path) {
            files.removeAll { $0.path.utf8.elementsEqual(file.path.utf8) }
        } else if !file.conflict {
            files.append(file)
        }
    }
}
