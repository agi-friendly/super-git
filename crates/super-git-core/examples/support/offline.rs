//! Process-local defaults for a single-threaded read-only desktop helper.
pub fn prepare() {
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") && key != "GIT_CONFIG_NOSYSTEM" {
            std::env::remove_var(key);
        }
    }
    #[cfg(windows)]
    {
        // Browser-only native adapter does not evaluate machine Git settings.
        // Working-tree conversion remains unavailable on this platform.
        std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
        std::env::set_var("GIT_CONFIG_GLOBAL", "NUL");
        std::env::set_var("GIT_ATTR_NOSYSTEM", "1");
    }
    std::env::set_var("GIT_ALLOW_PROTOCOL", "");
    std::env::set_var("GIT_TERMINAL_PROMPT", "0");
    std::env::set_var("GIT_PAGER", "cat");
    std::env::set_var("GIT_NO_LAZY_FETCH", "1");
    std::env::set_var("GIT_NO_REPLACE_OBJECTS", "1");
    std::env::set_var("GIT_OPTIONAL_LOCKS", "0");
    // A configured Trace2 target may write to a file even for read commands.
    for key in ["GIT_TRACE2", "GIT_TRACE2_EVENT", "GIT_TRACE2_PERF"] {
        std::env::set_var(key, "0");
    }
}
