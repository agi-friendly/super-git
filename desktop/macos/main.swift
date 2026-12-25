import AppKit

@main
struct SuperGit {
    @MainActor
    static func main() {
        let app = NSApplication.shared
        let delegate = Application()
        app.delegate = delegate
        let check = CommandLine.arguments.dropFirst().first == "--check"
        app.setActivationPolicy(check ? .prohibited : .regular)
        withExtendedLifetime(delegate) { app.run() }
    }
}
