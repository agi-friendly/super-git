use std::env;

use super::*;

fn oracle(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(repo)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn setting(repo: &Path, key: &str, scope: &str, file: &Path, value: &str) {
    let result = oracle(
        repo,
        &[
            "config",
            "-z",
            "--show-scope",
            "--show-origin",
            "--get",
            key,
        ],
    );
    let fields: Vec<_> = result.split_terminator('\0').collect();
    assert_eq!(fields.len(), 3);
    assert_eq!(fields[0], scope);
    let origin = repo.join(fields[1].strip_prefix("file:").unwrap());
    assert_eq!(origin.canonicalize().unwrap(), file);
    assert_eq!(fields[2], value);
}

fn observe(input: &CommitInput, root: &Path, reasons: &[&str]) -> Review {
    let before = contents(root);
    let review = inspect_staged_content(input).unwrap();
    assert_eq!(contents(root), before);
    assert_eq!(
        review.blockers.len(),
        reasons.len(),
        "{:?}",
        review.blockers
    );
    for &reason in reasons {
        assert!(
            review.blockers.iter().any(|b| b.contains(reason)),
            "{:?}",
            review.blockers
        );
    }
    review
}

#[test]
fn staged_policy_matches_git_identities_and_blocks_hooks_and_signing() {
    // The reader drops inherited config paths. Isolate the default locations
    // and all identity overrides in a child without changing sibling tests.
    const CHILD: &str = "SG_TEST_STAGED_POLICY";
    if env::var_os(CHILD).is_none() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let run = Command::new(env::current_exe().unwrap())
            .args(["--exact", "git::local_commit::observation_tests::policy::staged_policy_matches_git_identities_and_blocks_hooks_and_signing"])
            .current_dir(&root)
            .env_clear()
            .env(CHILD, "1")
            .env("PATH", env::var_os("PATH").unwrap())
            .env("HOME", root.join("home"))
            .env("XDG_CONFIG_HOME", root.join("xdg"))
            .env("TMPDIR", &root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_TRACE2", "0")
            .output()
            .unwrap();
        assert!(run.status.success(), "{run:?}");
        assert!(String::from_utf8_lossy(&run.stdout).contains("1 passed"));
        return;
    }

    let root = env::current_dir().unwrap();
    assert_eq!(env::temp_dir(), root);
    let home = root.join("home");
    assert_eq!(env::var_os("HOME").unwrap(), home.as_os_str());
    fs::create_dir(&home).unwrap();
    fs::create_dir(root.join("xdg")).unwrap();
    let (_repo, input) = mixed();
    let repo = &input.path;
    let local = input.git_dir.join("config");
    let global = home.join(".gitconfig");
    fs::write(
        &global,
        "[user]\nemail = shared@example.invalid\nuseConfigOnly = true\n\
         [committer]\nemail = recorder@example.invalid\n[commit]\ngpgSign = false\n",
    )
    .unwrap();
    git(repo, &["config", "--unset", "user.email"]);
    git(repo, &["config", "author.name", "Writer"]);

    // Each role uses a different override and a different user.* fallback.
    setting(repo, "author.name", "local", &local, "Writer");
    setting(
        repo,
        "user.email",
        "global",
        &global,
        "shared@example.invalid",
    );
    setting(repo, "user.name", "local", &local, "Example");
    setting(
        repo,
        "committer.email",
        "global",
        &global,
        "recorder@example.invalid",
    );
    setting(repo, "commit.gpgSign", "global", &global, "false");
    let review = observe(&input, &root, &[]);
    for (key, actual, expected) in [
        (
            "GIT_AUTHOR_IDENT",
            review.author,
            "Writer <shared@example.invalid>",
        ),
        (
            "GIT_COMMITTER_IDENT",
            review.committer,
            "Example <recorder@example.invalid>",
        ),
    ] {
        assert_eq!(actual, expected);
        assert!(oracle(repo, &["var", key]).starts_with(&format!("{expected} ")));
    }

    // On some Git versions var succeeds even when only the other role
    // has an email. An unproven address must never be sampled or displayed.
    let original = fs::read_to_string(&global).unwrap();
    fs::write(
        &global,
        original.replace("email = shared@example.invalid", ""),
    )
    .unwrap();
    for key in ["author.email", "user.email"] {
        let absent = Command::new("git")
            .args(["config", "--get", key])
            .current_dir(repo)
            .output()
            .unwrap();
        assert_eq!(absent.status.code(), Some(1));
        assert!(absent.stdout.is_empty() && absent.stderr.is_empty());
    }
    setting(
        repo,
        "committer.email",
        "global",
        &global,
        "recorder@example.invalid",
    );

    // With no configured email for either role, the original core check
    // must report both blockers. Never print a fallback identity on error.
    fs::write(&global, "[user]\nuseConfigOnly = true\n").unwrap();
    let missing = observe(&input, &root, &["GIT_AUTHOR_IDENT", "GIT_COMMITTER_IDENT"]);
    assert!(missing.author.is_empty() && missing.committer.is_empty());
    fs::write(&global, original).unwrap();

    git(repo, &["config", "commit.gpgSign", "true"]);
    setting(repo, "commit.gpgSign", "local", &local, "true");
    observe(&input, &root, &["commit.gpgSign"]);
    git(repo, &["config", "--unset", "commit.gpgSign"]);

    // No executable hooks or command bodies are needed to reject policy.
    let hooks = input.git_dir.join("hooks");
    fs::create_dir_all(&hooks).unwrap();
    for name in ["pre-commit", "post-commit"] {
        fs::write(hooks.join(name), b"").unwrap();
    }
    observe(&input, &root, &["pre-commit hook", "post-commit hook"]);
    let custom = input.git_dir.join("custom-hooks");
    fs::create_dir(&custom).unwrap();
    git(
        repo,
        &["config", "core.hooksPath", custom.to_str().unwrap()],
    );
    setting(
        repo,
        "core.hooksPath",
        "local",
        &local,
        custom.to_str().unwrap(),
    );
    git(repo, &["config", "hook.sample.event", "pre-commit"]);
    setting(repo, "hook.sample.event", "local", &local, "pre-commit");
    observe(&input, &root, &["core.hooksPath", "Configured hooks"]);
}
