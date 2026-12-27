import Darwin
import Foundation

struct ScanRoot: Codable, Equatable {
    let path: String
    let identity: String

    static func == (lhs: ScanRoot, rhs: ScanRoot) -> Bool {
        lhs.identity == rhs.identity && lhs.path.utf8.elementsEqual(rhs.path.utf8)
    }
}

enum FolderKind {
    case checkout
    case folder
    case blocked(String)
}

enum DiscoveryWalker {
    private static let depthLimit = 5
    private static let directoryLimit = 2_000
    private static let entryLimit = 20_000
    private static let directoryFlags = O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK
    private static let excluded: Set<String> = [
        "build", "target", "out", "dist", "deriveddata", "bin", "obj", "coverage", "artifacts",
        "cache", "caches", "__pycache__", "node_modules", "bower_components", "vendor", "pods",
        "carthage", "venv", "site-packages", "packages", "dependencies", "third_party",
    ]

    private struct Failure: LocalizedError {
        let reason: String
        init(_ reason: String) { self.reason = reason }
        var errorDescription: String? { reason }
    }

    private static func identity(_ info: stat) -> String {
        let birth = info.st_birthtimespec
        return "\(info.st_dev):\(info.st_ino):\(birth.tv_sec):\(birth.tv_nsec)"
    }

    private static func metadata(_ parent: Int32, _ name: String) throws -> stat? {
        var info = stat()
        if fstatat(parent, name, &info, AT_SYMLINK_NOFOLLOW) == 0 { return info }
        if errno == ENOENT { return nil }
        throw Failure("Cannot inspect this entry. Check read permissions.")
    }

    private static func directory(_ parent: Int32, _ name: String, _ info: stat) throws -> Int32 {
        let type = info.st_mode & S_IFMT
        guard type != S_IFLNK else { throw Failure("Symbolic links are not followed.") }
        guard type == S_IFDIR else { throw Failure("Choose a directory.") }
        let fd = openat(parent, name, directoryFlags)
        guard fd >= 0 else { throw Failure("Cannot open this folder. Check read permissions.") }
        // A rename between enumeration and open must not redirect the visit.
        var opened = stat()
        guard fstat(fd, &opened) == 0, identity(opened) == identity(info) else {
            close(fd)
            throw Failure("Folder changed during discovery.")
        }
        return fd
    }

    private static func path(of fd: Int32) throws -> String {
        var bytes = [CChar](repeating: 0, count: Int(MAXPATHLEN))
        let result = bytes.withUnsafeMutableBufferPointer { fcntl(fd, F_GETPATH, $0.baseAddress!) }
        guard result == 0, let path = String(validatingUTF8: bytes), path.hasPrefix("/") else {
            throw Failure("Folder path is too long, unavailable or not UTF-8.")
        }
        return path
    }

    private static func skip(_ name: String, _ info: stat) -> Bool {
        let lower = name.lowercased()
        return lower.hasPrefix(".") || (info.st_flags & UInt32(UF_HIDDEN)) != 0 || excluded.contains(lower) ||
            lower.hasSuffix(".app") || lower.hasSuffix(".xcodeproj") || lower.hasSuffix(".xcworkspace")
    }

    private static func kind(_ fd: Int32, _ info: stat) throws -> FolderKind {
        // A gitfile may refer to a linked worktree or submodule. Its contents
        // belong to the catalog verifier. Never descend through a broken marker.
        if let marker = try metadata(fd, ".git") {
            guard marker.st_dev == info.st_dev else { return .blocked("Git marker crosses a volume boundary.") }
            switch marker.st_mode & S_IFMT {
            case S_IFDIR, S_IFREG: return .checkout
            case S_IFLNK: return .blocked("Symbolic .git links are not followed.")
            default: return .blocked("Unsupported .git marker.")
            }
        }
        if try metadata(fd, "HEAD") != nil {
            for name in ["objects", "refs", "packed-refs", "commondir"] {
                if try metadata(fd, name) != nil {
                    return .blocked("Bare repositories and Git administrative folders are skipped.")
                }
            }
        }
        return .folder
    }

    private static func withRoot<T>(_ path: String, subfolder: ((ScanRoot) -> T)? = nil,
                                    _ body: (Int32, ScanRoot, stat, FolderKind) throws -> T) throws -> T {
        guard path.hasPrefix("/"), !path.utf8.contains(0), path.utf8.count < Int(MAXPATHLEN) else {
            throw Failure("Choose an absolute local folder path.")
        }
        // Split on the actual slash bytes. Each openat receives exactly one
        // component, so O_NOFOLLOW applies to every ancestor, not just the leaf.
        let parts = path.utf8.split(separator: 47).map { String(decoding: $0, as: UTF8.self) }
        guard !parts.isEmpty, !parts.contains("."), !parts.contains("..") else {
            throw Failure("Choose a narrower folder without relative components.")
        }
        var fd = Darwin.open("/", directoryFlags)
        guard fd >= 0 else { throw Failure("Cannot access the filesystem root.") }
        defer { close(fd) }
        var info = stat()
        var excludedRoot = false
        var insideRepository = false
        var enclosing: ScanRoot?
        for (index, name) in parts.enumerated() {
            guard name.lowercased() != ".git" else { throw Failure("Git administrative paths are not scanned.") }
            guard let item = try metadata(fd, name) else { throw Failure("Folder missing. Reconnect the original folder.") }
            let child = try directory(fd, name, item)
            close(fd)
            fd = child
            info = item
            var filesystem = statfs()
            guard fstatfs(fd, &filesystem) == 0,
                  filesystem.f_flags & UInt32(MNT_LOCAL) != 0 else {
                throw Failure("Search is limited to locally mounted folders.")
            }
            if skip(name, item) { excludedRoot = true }
            if index + 1 < parts.count && (!insideRepository || subfolder != nil) {
                // Discovery stops at the first marker. Open Folder needs
                // the nearest one, even when a broken inner .git would
                // make Git fall through to a working outer repository.
                switch try kind(fd, item) {
                case .folder: break
                case .checkout:
                    insideRepository = true
                    if subfolder != nil {
                        enclosing = ScanRoot(path: try self.path(of: fd), identity: identity(item))
                    }
                case .blocked(let reason):
                    if subfolder != nil { throw Failure(reason) }
                    insideRepository = true
                }
            }
        }
        let actual = try self.path(of: fd)
        guard actual == "/" + parts.joined(separator: "/") else {
            throw Failure("The selected folder moved or has a different spelling. Choose it again.")
        }
        let root = ScanRoot(path: actual, identity: identity(info))
        let wide = ["/", "/Users", "/Volumes", "/private", "/private/tmp", "/Library", "/System", "/Applications"]
        if wide.contains(actual) || (parts.count == 2 && ["users", "volumes"].contains(parts[0].lowercased())) {
            return try body(fd, root, info, .blocked("Choose a specific project folder, not a home or volume root."))
        }
        let type = try kind(fd, info)
        if case .folder = type {
            if insideRepository {
                if let subfolder, let enclosing { return subfolder(enclosing) }
                return try body(fd, root, info, .blocked("This folder is inside a repository. Choose the checkout itself."))
            }
            if excludedRoot {
                return try body(fd, root, info, .blocked("Hidden, build, cache and dependency folders are skipped."))
            }
        }
        return try body(fd, root, info, type)
    }

    static func inspect(_ path: String) throws -> (ScanRoot, FolderKind) {
        try withRoot(path) { _, root, _, kind in (root, kind) }
    }

    // An ordinary subdirectory can open its enclosing checkout, but
    // must never become a search root or a separate registration.
    static func inspectForOpening(_ path: String) throws -> (ScanRoot, FolderKind) {
        try withRoot(path, subfolder: { ($0, .checkout) }) { _, root, _, kind in (root, kind) }
    }

    // A continuation may verify only candidates from the original bounded
    // walk. Directory changes invalidate that list, including a new sibling
    // under a previously empty parent. No files or pointers are read here.
    struct Stamp: Equatable {
        let node: ScanRoot
        let revision: String
        let marker: String?
    }

    private static func revision(_ info: stat) -> String {
        let changed = info.st_ctimespec
        return "\(identity(info)):\(changed.tv_sec):\(changed.tv_nsec):\(info.st_size)"
    }

    private static func stamp(_ fd: Int32, _ node: ScanRoot, _ info: stat, _ type: FolderKind) throws -> Stamp {
        var marker: String?
        if case .checkout = type {
            guard let item = try metadata(fd, ".git"), item.st_dev == info.st_dev,
                  [S_IFDIR, S_IFREG].contains(item.st_mode & S_IFMT) else {
                throw Failure("Git marker changed during discovery.")
            }
            marker = revision(item)
        }
        return Stamp(node: node, revision: revision(info), marker: marker)
    }

    static func matches(_ prior: Stamp) throws -> Bool {
        try withRoot(prior.node.path) { fd, node, info, type in
            if case .blocked = type { return false }
            return try stamp(fd, node, info, type) == prior
        }
    }

    // A later verification in a batch may take seconds. Keep a lightweight
    // witness of the earlier checkout, its admin directory and branch pointer.
    // Walk the exact, already verified relative path without following links.
    static func approvalStamp(_ node: ScanRoot, root: ScanRoot, admin: String) throws -> [String] {
        let prefix = (root.path + "/").utf8
        guard admin.utf8.starts(with: prefix), !admin.utf8.contains(0) else {
            throw Failure("Git metadata is outside the approved root.")
        }
        let marker = try withRoot(node.path) { fd, actual, info, type in
            guard node == actual, case .checkout = type else {
                throw Failure("The checkout changed during verification.")
            }
            return try stamp(fd, node, info, type)
        }
        return try withRoot(root.path) { fd, actual, info, _ in
            guard actual == root else { throw Failure("The search root changed.") }
            var parent = fd
            defer { if parent != fd { close(parent) } }
            var result = [marker.revision, marker.marker ?? ""]
            for component in admin.utf8.dropFirst(prefix.count).split(separator: 47) {
                let name = String(decoding: component, as: UTF8.self)
                guard name != ".", name != "..", let item = try metadata(parent, name), item.st_dev == info.st_dev else {
                    throw Failure("Cannot verify the Git administrative path.")
                }
                let child = try directory(parent, name, item)
                if parent != fd { close(parent) }
                parent = child
                result.append(revision(item))
                if name == ".git" {
                    // Linked worktrees also inherit settings from the common directory.
                    for file in ["config", "config.worktree"] {
                        result.append(try metadata(child, file).map(revision) ?? "")
                    }
                }
            }
            guard try path(of: parent).utf8.elementsEqual(admin.utf8) else {
                throw Failure("Git metadata moved during verification.")
            }
            for name in ["HEAD", "commondir", "gitdir", "config.worktree"] {
                result.append(try metadata(parent, name).map(revision) ?? "")
            }
            return result
        }
    }

    static func walk(_ root: ScanRoot, stop: () -> Bool, record: (Stamp) -> Void,
                     visit: (ScanRoot) -> Void, issue: (String, String) -> Void,
                     progress: (Int) -> Void) -> Int {
        var directories = 0
        var entries = 0

        // Depth-first traversal bounds the number of live descriptors. A
        // false return propagates cancellation or a global limit to the root.
        func descend(_ fd: Int32, _ node: ScanRoot, _ info: stat, _ type: FolderKind, _ depth: Int) -> Bool {
            guard !stop() else { return false }
            directories += 1
            progress(directories)
            if case .blocked(let reason) = type {
                issue(node.path, reason)
                return true
            }
            do {
                record(try stamp(fd, node, info, type))
            } catch {
                issue(node.path, error.localizedDescription)
                return true
            }
            if case .checkout = type {
                visit(node)
                return true
            }

            let copy = fcntl(fd, F_DUPFD_CLOEXEC, 0)
            guard copy >= 0, let stream = fdopendir(copy) else {
                if copy >= 0 { close(copy) }
                issue(node.path, "Cannot list this folder. Check read permissions.")
                return true
            }
            defer { closedir(stream) }
            while !stop() {
                errno = 0
                guard let entry = readdir(stream) else {
                    if errno != 0 { issue(node.path, "Folder listing was interrupted.") }
                    return true
                }
                let length = Int(entry.pointee.d_namlen)
                let name = withUnsafeBytes(of: &entry.pointee.d_name) {
                    String(bytes: $0.prefix(length), encoding: .utf8)
                }
                if name == "." || name == ".." { continue }
                guard entries < entryLimit else {
                    issue(node.path, "Stopped at the \(entryLimit) entry limit.")
                    return false
                }
                entries += 1
                guard let name else {
                    issue(node.path, "Skipped a filename that is not UTF-8.")
                    continue
                }
                let path = node.path + "/" + name
                do {
                    guard let item = try metadata(fd, name) else {
                        issue(path, "Entry disappeared during discovery.")
                        continue
                    }
                    let type = item.st_mode & S_IFMT
                    if type == S_IFLNK {
                        issue(path, "Symbolic links are not followed.")
                        continue
                    }
                    guard type == S_IFDIR, !skip(name, item) else { continue }
                    guard item.st_dev == info.st_dev else {
                        issue(path, "Skipped a different volume.")
                        continue
                    }
                    guard depth < depthLimit else {
                        issue(path, "Skipped beyond the depth limit of \(depthLimit).")
                        continue
                    }
                    guard directories < directoryLimit else {
                        issue(path, "Stopped at the \(directoryLimit) directory limit.")
                        return false
                    }
                    let child = try directory(fd, name, item)
                    defer { close(child) }
                    let actual = try self.path(of: child)
                    // readdir and F_GETPATH can spell a Korean name using
                    // different normalization forms. Use the descriptor's
                    // spelling only for the exact same filesystem object.
                    guard actual == path, let current = try metadata(fd, name),
                          identity(current) == identity(item) else {
                        issue(path, "Folder moved during discovery.")
                        continue
                    }
                    let next = ScanRoot(path: actual, identity: identity(item))
                    let childKind = try kind(child, item)
                    if !descend(child, next, item, childKind, depth + 1) { return false }
                } catch {
                    issue(path, error.localizedDescription)
                }
            }
            return false
        }

        guard !stop() else { return 0 }
        do {
            try withRoot(root.path) { fd, actual, info, type in
                guard actual == root else { throw Failure("The selected folder changed. Choose it again.") }
                _ = descend(fd, root, info, type, 0)
            }
        } catch {
            issue(root.path, error.localizedDescription)
        }
        return directories
    }
}
