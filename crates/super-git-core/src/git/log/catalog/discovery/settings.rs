//! Classify the local text before Git can evaluate includes or commands.
//! No key, subsection or value from the checkout belongs in a diagnostic.
use super::{Check, BARE, CONFIG, EXEC, INCLUDE, PRIVATE_CONFIG};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) struct Settings {
    pub(super) separate: bool,
    pub(super) review: bool,
}

fn section(header: &str, local: bool) -> Check<&'static str> {
    let kind = header
        .split([' ', '\t', '.'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match kind.as_str() {
        "include" | "includeif" => return Err(INCLUDE),
        "credential" | "alias" | "filter" | "difftool" | "mergetool" | "hook" => return Err(EXEC),
        _ => {}
    }
    if local && !header.eq_ignore_ascii_case("user") {
        return Err(PRIVATE_CONFIG);
    }
    if let Some((prefix, quoted)) = header.split_once(" \"") {
        if !prefix.eq_ignore_ascii_case(&kind) {
            return Err(CONFIG);
        }
        let label = quoted.strip_suffix('"').ok_or(CONFIG)?;
        if label.is_empty() || label.contains(['"', '\\']) || label.chars().any(char::is_control) {
            return Err(CONFIG);
        }
        // Subsections are case sensitive. Git writes notes.rewrite.amend
        // under [notes "rewrite"], not as a dotted key in [notes].
        return match kind.as_str() {
            "branch" => Ok("branch"),
            "remote" => Ok("remote"),
            "notes" if label == "rewrite" => Ok("notes.rewrite"),
            _ => Err(CONFIG),
        };
    }
    if !header.eq_ignore_ascii_case(&kind) {
        return Err(CONFIG);
    }
    match kind.as_str() {
        "core" => Ok("core"),
        "extensions" => Ok("extensions"),
        "worktree" => Ok("worktree"),
        "user" => Ok("user"),
        "pull" => Ok("pull"),
        "fetch" => Ok("fetch"),
        "push" => Ok("push"),
        "notes" => Ok("notes"),
        "submodule" => Ok("submodule"),
        // Never let a new Git key inherit a generic fallback. Only plain
        // project metadata can request review of this one checkout.
        "custom" | "demo" | "review" | "example" | "metadata" | "project" | "workspace" => {
            Ok("metadata")
        }
        _ => Err(CONFIG),
    }
}

fn literal_bool(value: &str) -> bool {
    value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("false")
}

fn boolean(value: &str) -> bool {
    matches!(
        value.to_ascii_lowercase().as_str(),
        "true" | "false" | "on" | "off" | "yes" | "no" | "1" | "0"
    )
}

fn whitespace(value: &str) -> bool {
    let mut width = false;
    let mut spaces = false;
    let mut tabs = false;
    for rule in value.split(',').map(str::trim_ascii) {
        if let Some(size) = rule.strip_prefix("tabwidth=") {
            if width
                || !size.bytes().all(|b| b.is_ascii_digit())
                || !matches!(size.parse::<u8>(), Ok(1..=63))
            {
                return false;
            }
            width = true;
            continue;
        }
        let enabled = !rule.starts_with('-');
        match rule.strip_prefix('-').unwrap_or(rule) {
            "blank-at-eol" | "blank-at-eof" | "space-before-tab" | "trailing-space"
            | "cr-at-eol" | "incomplete-line" => {}
            "indent-with-non-tab" => spaces = enabled,
            "tab-in-indent" => tabs = enabled,
            _ => return false,
        }
    }
    !(spaces && tabs)
}

// Git quotes a merge target containing a config comment delimiter. Accept
// only one literal branch ref in that form. Never unescape or reuse it as
// a command, a path to inspect, or approval for a network operation.
fn quoted_merge_ref(value: &str) -> bool {
    let Some(name) = value
        .strip_prefix("\"refs/heads/")
        .and_then(|value| value.strip_suffix('"'))
    else {
        return false;
    };
    name.contains(['#', ';'])
        && !name.starts_with('-')
        && !name.ends_with('.')
        && !name.contains("..")
        && name.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && !part.ends_with(".lock")
                && part
                    .chars()
                    .all(|c| c.is_alphanumeric() || "._-+#;@".contains(c))
        })
}

fn notes_ref(value: &str) -> bool {
    let Some(name) = value.strip_prefix("refs/notes/") else {
        return false;
    };
    // Accept literal notes refs and a final wildcard component. More
    // elaborate ref globs do not need to be interpreted by discovery.
    let mut parts = name.split('/').peekable();
    while let Some(part) = parts.next() {
        if part == "*" && parts.peek().is_none() {
            return true;
        }
        if part.is_empty()
            || part.starts_with('.')
            || part.ends_with('.')
            || part.ends_with(".lock")
            || part.contains("..")
            || !part
                .chars()
                .all(|c| c.is_alphanumeric() || "._-".contains(c))
        {
            return false;
        }
    }
    true
}

fn submodule_pattern(value: &str) -> bool {
    // These pathspecs are data only. Discovery never visits or activates
    // a submodule and never forwards the pattern to a command.
    let pattern = value.strip_prefix(":(exclude)").unwrap_or(value);
    let pattern = pattern.strip_suffix('/').unwrap_or(pattern);
    pattern == "."
        || pattern.split('/').all(|part| {
            !part.trim_ascii().is_empty()
                && !matches!(part, "." | "..")
                && !part.eq_ignore_ascii_case(".git")
                && part
                    .chars()
                    .all(|c| c.is_alphanumeric() || " ._-*?".contains(c))
        })
}

fn review_metadata(key: &str, value: &str) -> bool {
    const LABELS: &[&str] = &[
        "label",
        "color",
        "flag",
        "category",
        "department",
        "group",
        "team",
        "feature",
        "preference",
        "property",
        "theme",
        "tag",
        "key",
    ];
    LABELS.contains(&key)
        && value.len() <= 128
        && value.starts_with(char::is_alphanumeric)
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || " _-".contains(c))
}

pub(super) fn classify(raw: &str, local: bool) -> Check<Settings> {
    let mut current = "";
    let mut separate = None;
    let mut monitor = false;
    let mut cache = false;
    let mut format = false;
    let mut working = false;
    let mut review = false;
    for line in raw.lines() {
        if line.contains(['\r', '\0']) {
            return Err(CONFIG);
        }
        let line = line.trim_matches([' ', '\t']);
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if line.ends_with('\\') {
            return Err(CONFIG);
        }
        if line.starts_with('[') {
            let header = line
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
                .ok_or(CONFIG)?;
            current = section(header, local)?;
            continue;
        }
        let (key, value) = line.split_once('=').ok_or(CONFIG)?;
        let value = value.trim_matches([' ', '\t']);
        let key = key.trim_matches([' ', '\t']).to_ascii_lowercase();
        if local && !matches!((current, key.as_str()), ("user", "name" | "email")) {
            return Err(PRIVATE_CONFIG);
        }
        if current == "branch" && key == "merge" && quoted_merge_ref(value) {
            continue;
        }
        if value.is_empty() || value.contains(['"', '\\']) || value.chars().any(char::is_control) {
            return Err(CONFIG);
        }
        match (current, key.as_str()) {
            ("core", "repositoryformatversion") if !format && matches!(value, "0" | "1") => {
                format = true
            }
            ("core", "bare") if !working && value.eq_ignore_ascii_case("false") => working = true,
            ("core", "bare") if value.eq_ignore_ascii_case("true") => return Err(BARE),
            (
                "core",
                "filemode" | "logallrefupdates" | "ignorecase" | "precomposeunicode" | "symlinks"
                | "autocrlf" | "safecrlf",
            ) if boolean(value) => {}
            ("core", "logallrefupdates") if value == "always" => {}
            ("core", "autocrlf") if value == "input" => {}
            ("core", "safecrlf") if value == "warn" => {}
            ("core", "eol") if matches!(value, "lf" | "crlf" | "native") => {}
            ("core", "whitespace") if whitespace(value) => {}
            // These are installation preferences, never execution permission.
            // Broader Git boolean aliases may also be executable pathnames.
            ("core", "fsmonitor") if !monitor && literal_bool(value) => monitor = true,
            ("core", "untrackedcache") if !cache && literal_bool(value) => cache = true,
            ("core", "fsmonitor" | "hookspath" | "sshcommand" | "askpass") => return Err(EXEC),
            ("extensions", "worktreeconfig") if separate.is_none() => {
                separate = Some(
                    value
                        .to_ascii_lowercase()
                        .parse::<bool>()
                        .map_err(|_| CONFIG)?,
                );
            }
            ("extensions", "objectformat") if matches!(value, "sha1" | "sha256") => {}
            ("extensions", "refstorage") if value == "files" => {}
            ("extensions", "relativeworktrees") | ("worktree", "userelativepaths")
                if boolean(value) => {}
            ("remote", "url" | "pushurl") if value.contains("::") || value.starts_with('!') => {
                return Err(EXEC)
            }
            ("remote", "url" | "pushurl") => {}
            ("remote", "fetch") | ("branch", "remote" | "merge" | "pushremote")
                if !value.starts_with('!') => {}
            ("remote", "tagopt") if matches!(value, "--tags" | "--no-tags") => {}
            ("remote", "uploadpack" | "receivepack" | "vcs") => return Err(EXEC),
            ("branch", "rebase") if boolean(value) || matches!(value, "merges" | "interactive") => {
            }
            ("pull", "rebase") if matches!(value, "true" | "false" | "merges") => {}
            ("pull", "ff") if matches!(value, "true" | "false" | "only") => {}
            ("fetch" | "remote", "prune") if matches!(value, "true" | "false") => {}
            ("branch", "vscode-merge-base" | "description")
                if value
                    .chars()
                    .all(|c| c.is_alphanumeric() || ". _-/".contains(c)) => {}
            ("user", "name" | "email" | "signingkey") => {}
            ("push", "autosetupremote") | ("notes.rewrite", "amend" | "rebase")
                if boolean(value) => {}
            ("notes", "rewritemode")
                if matches!(
                    value,
                    "overwrite" | "concatenate" | "cat_sort_uniq" | "ignore"
                ) => {}
            // Both keys can occur multiple times. Check every value,
            // including any that appear after a review-only setting.
            ("notes", "rewriteref") if notes_ref(value) => {}
            ("submodule", "active") if submodule_pattern(value) => {}
            ("metadata", _) if review_metadata(&key, value) => review = true,
            _ => return Err(CONFIG),
        }
    }
    if !local && (!format || !working) {
        return Err(CONFIG);
    }
    Ok(Settings {
        separate: separate.unwrap_or(false),
        review,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn common(extra: &str) -> Check<Settings> {
        classify(
            &format!("[core]\n repositoryformatversion = 0\n bare = false\n{extra}\n"),
            false,
        )
    }

    #[test]
    fn repeated_preferences_and_canonical_notes_subsection_are_inert() {
        let settings = r#"
            [core]
                whitespace = blank-at-eol,-space-before-tab,tabwidth=4
            [push]
                autoSetupRemote = true
            [notes "rewrite"]
                amend = off
                rebase = yes
            [notes]
                rewriteRef = refs/notes/commits
                rewriteRef = refs/notes/review/*
                rewriteMode = concatenate
            [submodule]
                active = lib/*
                active = :(exclude)lib/private
        "#;
        assert_eq!(
            common(settings),
            Ok(Settings {
                separate: false,
                review: false
            })
        );
        for mode in ["overwrite", "concatenate", "cat_sort_uniq", "ignore"] {
            assert!(
                !common(&format!("[notes]\n rewriteMode = {mode}"))
                    .unwrap()
                    .review
            );
        }
        for width in [1, 63] {
            assert!(common(&format!(
                "[core]\n whitespace = trailing-space,tabwidth={width}"
            ))
            .is_ok());
        }
    }

    #[test]
    fn git_quoted_merge_refs_are_inert_only_in_a_branch() {
        let config = "[branch \"current\"]\n remote = 바다\n merge = \"refs/heads/feature/지도-#7\"\n merge = \"refs/heads/route;next\"";
        assert!(!common(config).unwrap().review);
        assert_eq!(classify(config, true), Err(PRIVATE_CONFIG));
        assert!(
            common(&format!("{config}\n[project]\n label = coast"))
                .unwrap()
                .review
        );
        for (extra, reason) in [
            ("[include]\n path = next", INCLUDE),
            ("[credential]\n helper = command", EXEC),
            ("[core]\n hooksPath = other", EXEC),
            ("[unknown]\n setting = x", CONFIG),
            (
                "[branch \"next\"]\n merge = \"refs/heads/#bad.lock\"",
                CONFIG,
            ),
        ] {
            assert_eq!(common(&format!("{config}\n{extra}")), Err(reason));
        }
    }

    #[test]
    fn quoted_merge_syntax_cannot_expand_other_values_or_escape_a_ref() {
        for field in [
            "[user]\n name",
            "[remote \"origin\"]\n url",
            "[branch \"main\"]\n remote",
            "[branch \"main\"]\n description",
            "[custom]\n label",
            "[notes]\n rewriteRef",
        ] {
            assert_eq!(
                common(&format!("{field} = \"refs/heads/route#7\"")),
                Err(CONFIG)
            );
        }
        for value in [
            "\"refs/heads/plain\"",
            "\"refs/tags/v#1\"",
            "\"refs/heads/#bad",
            "\"refs/heads/#one\" \"two\"",
            "\"refs/heads/#one\";more",
            "\"refs/heads/#two\\\"\"",
            "\"refs/heads/#two\\nend\"",
            "\"refs/heads/#bad\\\\path\"",
            "\"refs/heads/#bad\\\nnext\"",
            "\"refs/heads/#a;$(command)\"",
            "\"refs/heads/#x\x60run\x60\"",
        ] {
            assert_eq!(
                common(&format!("[branch \"main\"]\n merge = {value}")),
                Err(CONFIG)
            );
        }
        for name in [
            "-x#1",
            "x#1.",
            ".bad#1",
            "#1/..",
            "#1//main",
            "foo#1/",
            "#1/.bad",
            "#1.lock/path",
            "x..y#1",
            "x@{y#1",
            "#1 bug",
            "#1\tbug",
            "#1\u{7f}",
            "#1:x",
            "x#1~",
            "x#1^",
            "#1*",
            "#1?",
            "#1[",
        ] {
            assert!(
                !quoted_merge_ref(&format!("\"refs/heads/{name}\"")),
                "{name}"
            );
        }
    }

    #[test]
    fn invalid_preferences_never_fall_back_to_review() {
        for rule in [
            "[core]\n whitespace = tabwidth=0",
            "[core]\n whitespace = tabwidth=64",
            "[core]\n whitespace = tabwidth=8,tabwidth=2",
            "[core]\n whitespace = tab-in-indent,indent-with-non-tab",
            "[push]\n autoSetupRemote = perhaps",
            "[notes]\n rewrite.amend = true",
            "[notes \"Rewrite\"]\n amend = true",
            "[notes.unrelated \"rewrite\"]\n amend = true",
            "[notes \"rewrite\"]\n rebase = !run",
            "[notes]\n rewriteMode = union",
            "[notes]\n rewriteRef = refs/notes/default\n rewriteRef = refs/heads/other",
            "[notes]\n rewriteRef = refs/notes/../other",
            "[notes]\n rewriteRef = refs/notes/invalid.lock",
            "[submodule]\n active = lib/*\n active = :(exclude)../other",
            "[submodule]\n active = /other",
            "[submodule]\n active = :(attr:filter)lib",
            "[submodule \"lib\"]\n update = !run",
        ] {
            assert_eq!(common(rule), Err(CONFIG), "{rule}");
        }
    }

    #[test]
    fn review_is_never_a_shortcut_past_blocked_settings() {
        for entry in [
            "[demo]\n color = blue",
            "[review]\n label = amber",
            "[custom]\n flag = true",
            "[project]\n department = 항구 안내",
        ] {
            assert!(common(entry).unwrap().review);
            assert_eq!(classify(entry, true), Err(PRIVATE_CONFIG));
            for (suffix, error) in [
                ("[includeIf \"gitdir:*\"]\n path = /elsewhere", INCLUDE),
                ("[core]\n hooksPath = unsafe", EXEC),
                ("[credential]\n helper = run", EXEC),
                ("[remote \"origin\"]\n url = ext::run", EXEC),
                ("[custom]\n command = run", CONFIG),
                ("[custom]\n token = private", CONFIG),
                ("[custom]\n label = !run", CONFIG),
                ("[custom]\n flag = hello\\\nworld", CONFIG),
                ("[core]\n label = unknown", CONFIG),
            ] {
                assert_eq!(
                    common(&format!("{entry}\n{suffix}")),
                    Err(error),
                    "{suffix}"
                );
            }
        }
    }
}
