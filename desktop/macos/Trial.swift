import Foundation

// Choose exactly one profile before acquiring a session lock or reading any
// history. Never retarget a running editor, pending review or fetch approval.
enum Trial {
    static var example: ExampleSpace?

    static var demoRoot: URL? {
        if let example { return example.repositories }
        guard let path = ProcessInfo.processInfo.environment["SUPER_GIT_DEMO_ROOT"] else { return nil }
        return URL(fileURLWithPath: path).standardizedFileURL
    }

    // Invalid flags must never be interpreted as a folder or a request to
    // restore the personal session. Preserve the established shortcut order.
    static func validSession(_ args: ArraySlice<String>, demo: Bool) -> Bool {
        var rest = args
        if demo && rest.first == "--https-demo" { rest = rest.dropFirst() }
        if rest.first == "--all" { rest = rest.dropFirst() }
        if rest.first == "--overview" || rest.first == "--history" { rest = rest.dropFirst() }
        func folder(_ name: String) -> Bool { !name.isEmpty && !name.hasPrefix("-") }
        if let name = rest.first, folder(name) { rest = rest.dropFirst() }
        if rest.isEmpty { return true }
        return rest.first == "--tabs" && (2...(RepoManagerState.limit + 1)).contains(rest.count) && rest.dropFirst().allSatisfy(folder)
    }

    static var environment: [String: String] {
        example?.environment ?? ProcessInfo.processInfo.environment
    }
}

struct ExampleSpace {
    let profile: URL

    var repositories: URL { profile.appendingPathComponent("repos") }
    private static let path = "/usr/bin:/bin:/usr/sbin:/sbin"

    var environment: [String: String] {
        let home = repositories.appendingPathComponent(".home").path
        return [
            "PATH": Self.path, "HOME": home, "XDG_CONFIG_HOME": home,
            "GIT_CONFIG_GLOBAL": "/dev/null", "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_NO_LAZY_FETCH": "1", "GIT_CEILING_DIRECTORIES": repositories.path,
            "SUPER_GIT_HOME": profile.appendingPathComponent("cli").path,
            "SUPER_GIT_DESKTOP_HOME": profile.appendingPathComponent("state").path,
            "SUPER_GIT_DEMO_ROOT": repositories.path,
        ]
    }

    static func prepare() throws -> ExampleSpace {
        let helpers = Bundle.main.executableURL!.deletingLastPathComponent()
        #if UI_TESTS
        let resources = helpers
        #else
        let resources = helpers.deletingLastPathComponent().appendingPathComponent("Resources")
        #endif
        let script = resources.appendingPathComponent("Trial/trial_fixture.py")
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/python3")
        process.arguments = ["-E", "-s", "-S", "-B", script.path, helpers.path]
        process.currentDirectoryURL = resources
        // The same resolver serves the bundle, shell launchers and QA scripts.
        // No ambient Git selectors, Python modules or user config enter setup.
        let source = ProcessInfo.processInfo.environment
        var env = ["PATH": path, "HOME": source["HOME"] ?? NSHomeDirectory()]
        env["SUPER_GIT_DOGFOOD_ROOT"] = source["SUPER_GIT_DOGFOOD_ROOT"]
        process.environment = env
        process.standardInput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        let output = Pipe()
        process.standardOutput = output
        try process.run()
        let data = output.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationReason == .exit, process.terminationStatus == 0,
              let text = String(data: data, encoding: .utf8),
              text.hasPrefix("/"), text.hasSuffix("/trial/example\n"),
              !text.dropLast().contains("\n") else {
            throw ReaderError(message: "Example setup unavailable.")
        }
        return ExampleSpace(profile: URL(fileURLWithPath: String(text.dropLast())))
    }

    // Restored tabs, links and work receipts can also request a checkout.
    // Apply the same boundary at the helper entry point as at the folder picker.
    static func validate(_ data: Data, under repositories: URL, tool: String) throws {
        let error = ReaderError(message: "Open My Workspace to use folders outside Example Space.")
        guard let request = try JSONSerialization.jsonObject(with: data) as? [String: Any] else { throw error }
        let targets: [[String: Any]]
        if tool == "desktop-files" {
            // The files reader takes its repository only from the selected
            // query. A sibling top-level path cannot stand in for it.
            guard let query = request["query"] as? [String: Any] else { throw error }
            targets = [query]
        } else {
            targets = request["targets"] as? [[String: Any]] ??
                [request["input"] as? [String: Any] ?? request["request"] as? [String: Any] ?? request]
        }
        for target in targets {
            guard let name = target["path"] as? String, name.hasPrefix(repositories.path + "/") else { throw error }
            let folder = URL(fileURLWithPath: name).standardizedFileURL
            guard folder.path.hasPrefix(repositories.path + "/"),
                  folder.resolvingSymlinksInPath().path == name else { throw error }
            if let git = target["git_dir"] as? String {
                guard git.hasPrefix(repositories.path + "/"),
                      URL(fileURLWithPath: git).standardizedFileURL.path == git,
                      URL(fileURLWithPath: git).resolvingSymlinksInPath().path == git else { throw error }
            }
        }
    }
}
