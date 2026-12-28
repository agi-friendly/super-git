use super::*;
use serde_json::json;

fn pin() -> Repository {
    Repository {
        id: 1,
        name: "Example".into(),
        branch: Some("main".into()),
        head: Some("e".repeat(40)),
        identity: "a".repeat(64),
        available: true,
        reason: None,
    }
}

fn mixed() -> FileChange {
    FileChange {
        path: "notes/길 안내.txt".into(),
        original: None,
        index: 'M',
        worktree: 'M',
        conflict: false,
    }
}

#[test]
fn launch_capability_cannot_come_from_the_renderer() {
    assert_eq!(
        check_scope(Scope::Workspace).is_ok(),
        cfg!(target_os = "macos")
    );
    assert!(check_scope(Scope::Practice).is_err());
    assert_eq!(
        check_scope(Scope::SyntheticLab).is_ok(),
        cfg!(target_os = "macos")
    );
    let list = json!({"kind": "list"});
    let diff = json!({"kind": "diff", "row": 0, "snapshot": "b".repeat(64), "side": "unstaged"});
    for input in [list, diff] {
        assert!(serde_json::from_value::<Request>(input.clone()).is_ok());
        for key in [
            "path", "repo", "identity", "git_dir", "scope", "pin", "command", "draft",
        ] {
            let mut forged = input.clone();
            forged[key] = "forged".into();
            assert!(serde_json::from_value::<Request>(forged).is_err());
        }
    }
    for input in [
        json!({"kind": "stage"}),
        json!({"kind": "diff", "row": 0, "snapshot": "b".repeat(64), "side": "both"}),
        json!({"kind": "diff", "row": -1, "snapshot": "b".repeat(64), "side": "staged"}),
    ] {
        assert!(serde_json::from_value::<Request>(input).is_err());
    }
}

#[test]
fn status_witness_binds_native_pin_branch_head_raw_paths_and_order() {
    let base = pin();
    let expected = snapshot(&base, &[mixed()]).unwrap();
    assert_eq!(expected.len(), 64);
    for changed in [
        Repository {
            identity: "d".repeat(64),
            ..pin()
        },
        Repository {
            head: None,
            ..pin()
        },
        Repository {
            branch: None,
            ..pin()
        },
    ] {
        assert_ne!(snapshot(&changed, &[mixed()]).unwrap(), expected);
    }
    let alternate = || FileChange {
        path: "notes/길 안내.txt".into(),
        ..mixed()
    };
    assert_ne!(snapshot(&base, &[alternate()]).unwrap(), expected);
    assert_ne!(
        snapshot(&base, &[mixed(), alternate()]).unwrap(),
        snapshot(&base, &[alternate(), mixed()]).unwrap()
    );
    let rename = |source: &str| FileChange {
        index: 'R',
        original: Some(source.into()),
        ..mixed()
    };
    assert_ne!(
        snapshot(&base, &[rename("old")]).unwrap(),
        snapshot(&base, &[rename("other")]).unwrap()
    );
    assert!(snapshot(&base, &(0..=MAX_ROWS).map(|_| mixed()).collect::<Vec<_>>()).is_err());
}

#[test]
fn version_choice_rejects_ambiguous_conflicted_and_missing_sides() {
    for side in [Side::Staged, Side::Unstaged] {
        assert_eq!(selected(vec![mixed()], 0, side).unwrap(), mixed());
        assert!(selected(vec![mixed()], 1, side).is_err());
        assert!(selected(vec![mixed(), mixed()], 0, side).is_err());
        let conflict = FileChange {
            conflict: true,
            ..mixed()
        };
        assert!(selected(vec![conflict], 0, side).is_err());
    }
    let new = || FileChange {
        index: '?',
        worktree: '?',
        ..mixed()
    };
    assert!(selected(vec![new()], 0, Side::Staged).is_err());
    assert!(selected(vec![new()], 0, Side::Unstaged).is_ok());
    let staged_only = FileChange {
        worktree: ' ',
        ..mixed()
    };
    assert!(selected(vec![staged_only], 0, Side::Unstaged).is_err());
}
