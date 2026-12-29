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
    let content = json!({"kind":"candidate", "row": 0, "snapshot": "b".repeat(64)});
    let working = json!({"kind":"working","row":0,"snapshot":"b".repeat(64)});
    assert!(serde_json::from_value::<Request>(working).is_err());
    let selected = json!({"kind":"working","rows":[0],"snapshot":"b".repeat(64)});
    for input in [list, diff, content, selected] {
        assert!(serde_json::from_value::<Request>(input.clone()).is_ok());
        for key in [
            "path", "repo", "identity", "git_dir", "scope", "pin", "command", "draft", "message",
            "author", "plan_id", "approved", "execute",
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
        assert_eq!(selected(&[mixed()], 0, side).unwrap(), mixed());
        assert!(selected(&[mixed()], 1, side).is_err());
        assert!(selected(&[mixed(), mixed()], 0, side).is_err());
        let conflict = FileChange {
            conflict: true,
            ..mixed()
        };
        assert!(selected(&[conflict], 0, side).is_err());
    }
    let new = || FileChange {
        index: '?',
        worktree: '?',
        ..mixed()
    };
    assert!(selected(&[new()], 0, Side::Staged).is_err());
    assert!(selected(&[new()], 0, Side::Unstaged).is_ok());
    let staged_only = FileChange {
        worktree: ' ',
        ..mixed()
    };
    assert!(selected(&[staged_only], 0, Side::Unstaged).is_err());
}

#[test]
fn staged_comparison_only_accepts_distinct_verified_staged_rows() {
    let files = (0..9)
        .map(|n| FileChange {
            path: format!("item-{n}"),
            ..mixed()
        })
        .collect::<Vec<_>>();
    let valid = staged(&files, &[7, 0, 2]).unwrap();
    assert_eq!(valid[0].path, "item-7");
    assert_eq!(valid[1].path, "item-0");
    for rows in [vec![], vec![0, 0], vec![9], (0..9).collect::<Vec<_>>()] {
        assert!(staged(&files, &rows).is_err());
    }
    for index in [' ', '?'] {
        assert!(staged(&[FileChange { index, ..mixed() }], &[0]).is_err());
    }
    assert!(staged(&[mixed(), mixed()], &[0]).is_err());
    assert!(staged(
        &[
            mixed(),
            mixed(),
            FileChange {
                path: "different".into(),
                ..mixed()
            }
        ],
        &[2]
    )
    .is_err());
    assert!(staged(
        &[FileChange {
            conflict: true,
            ..mixed()
        }],
        &[0]
    )
    .is_err());
    let good = json!({"kind":"staged","snapshot":"a".repeat(64),"rows":[0,1]});
    assert!(serde_json::from_value::<Request>(good.clone()).is_ok());
    for field in [
        "head",
        "id",
        "message",
        "path",
        "plan_id",
        "confirmed",
        "execute",
        "version",
    ] {
        let mut forged = good.clone();
        forged[field] = "arbitrary".into();
        assert!(serde_json::from_value::<Request>(forged).is_err());
    }
}

#[test]
fn serialized_limit_applies_after_attaching_the_saved_draft() {
    // Tabs cost two bytes in JSON. A complete, in-budget worker response
    // can cross the wire limit once the host attaches a saved draft.
    let reply = |message| Reply::Staged {
        snapshot: "a".repeat(64),
        rows: vec![0, 1],
        patches: vec!["\t".repeat(1024 * 1024 - 256); 2],
        head: Some("a".repeat(40)),
        branch: Some("main".into()),
        message,
    };
    assert!(reply(None).bounded().is_ok());
    assert!(reply(Some("review".into())).bounded().is_ok());
    assert!(reply(Some("draft".repeat(1024))).bounded().is_err());
}

#[test]
fn working_rows_cannot_silently_substitute_another_version() {
    let mut rows = vec![mixed()];
    for i in 1..=8 {
        rows.push(FileChange {
            path: format!("file-{i}"),
            index: ' ',
            ..mixed()
        });
    }
    assert!(working_selection(&rows, &[7, 0, 1, 2, 3, 4, 5, 6]).is_ok());
    for ids in [vec![], vec![0, 0], vec![1, 9], (0..9).collect()] {
        assert!(working_selection(&rows, &ids).is_err());
    }
    for (index, worktree) in [('M', ' '), ('M', 'D'), ('A', 'M'), ('?', '?'), ('D', ' ')] {
        rows[1].index = index;
        rows[1].worktree = worktree;
        assert!(working_selection(&rows, &[0, 1]).is_err());
    }
    rows[1].conflict = true;
    assert!(working_selection(&rows, &[0]).is_err());
    rows[1] = mixed();
    assert!(working_selection(&rows, &[0]).is_err());
}
