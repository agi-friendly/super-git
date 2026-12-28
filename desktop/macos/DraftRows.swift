import Foundation

enum DraftRow {
    case file(Change, depth: Int)
    case folder(path: String, depth: Int, eligible: [Change])

    // Tree and Flat can place the same item at completely different rows.
    // Compare raw Git names even when Swift considers their Unicode equal.
    func matches(_ other: DraftRow) -> Bool {
        switch (self, other) {
        case (.file(let lhs, _), .file(let rhs, _)):
            return lhs.pathKey == rhs.pathKey
        case (.folder(let lhs, _, _), .folder(let rhs, _, _)):
            return lhs.utf8.elementsEqual(rhs.utf8)
        default:
            return false
        }
    }

    static func tree(_ matches: [Change], eligible: Set<Data>, collapsed: Set<Data>) -> [DraftRow] {
        var result = [DraftRow]()

        // Group the filtered Git paths, without touching the filesystem. A deleted
        // file still belongs to its folder, even if the folder no longer exists.
        func append(_ changes: [Change], prefixLength: Int, depth: Int) {
            var folders = [Data: [Change]]()
            var leaves = [Change]()
            for change in changes {
                let path = change.path.utf8
                if let slash = path.dropFirst(prefixLength).firstIndex(of: UInt8(ascii: "/")) {
                    folders[Data(path[..<slash]), default: []].append(change)
                } else {
                    leaves.append(change)
                }
            }

            for (key, children) in folders.sorted(by: { $0.key.lexicographicallyPrecedes($1.key) }) {
                // Collapsing only hides rows. Bulk selection still covers every
                // matching descendant, including files inside nested folders.
                let members = children.filter { eligible.contains($0.pathKey) }
                result.append(.folder(path: String(decoding: key, as: UTF8.self), depth: depth, eligible: members))
                if !collapsed.contains(key) {
                    append(children, prefixLength: key.count + 1, depth: depth + 1)
                }
            }
            for change in leaves { result.append(.file(change, depth: depth)) }
        }

        append(matches, prefixLength: 0, depth: 0)
        return result
    }
}
