use super::*;
use serde_json::json;

fn request(version: Version, rows: &[usize]) -> Request {
    Request {
        snapshot: "a".repeat(64),
        version,
        rows: rows.to_vec(),
    }
}

fn item(path: &str, index: char, worktree: char) -> FileChange {
    FileChange {
        path: path.into(),
        original: None,
        index,
        worktree,
        conflict: false,
    }
}

#[test]
fn only_version_snapshot_and_indices_are_renderer_inputs() {
    let wire = json!({"version":"staged","rows":[2, 0],"snapshot":"a".repeat(64)});
    assert!(serde_json::from_value::<Request>(wire.clone()).is_ok());
    for field in [
        "path",
        "repo",
        "message",
        "target",
        "head",
        "identity",
        "scope",
        "command",
        "plan_id",
        "confirmed",
        "execute",
        "selected",
    ] {
        let mut forged = wire.clone();
        forged[field] = json!(true);
        assert!(serde_json::from_value::<Request>(forged).is_err());
    }
    for forged in [
        json!({"version":"all","rows":[1],"snapshot":"a".repeat(64)}),
        json!({"version":"staged","rows":[-1],"snapshot":"a".repeat(64)}),
        json!({"version":"working","rows":["map.txt"],"snapshot":"a".repeat(64)}),
        json!({"version":"working","rows":[1]}),
    ] {
        assert!(serde_json::from_value::<Request>(forged).is_err());
    }
}

#[test]
fn no_selection_can_fall_back_to_all_staged_or_cross_sides() {
    let rows = [
        item("map.txt", 'M', 'M'),
        item("guide.md", 'A', ' '),
        item("notes/길 안내.txt", '?', '?'),
    ];
    for version in [Version::Working, Version::Staged] {
        assert_eq!(
            selected(&request(version, &[0]), &rows).unwrap(),
            ["map.txt"]
        );
        for ids in [&[][..], &[0, 0], &[0, 1, 2], &[3]] {
            assert!(selected(&request(version, ids), &rows).is_err());
        }
    }
    let staged = request(Version::Staged, &[0, 1]);
    let working = request(Version::Working, &[2, 0]);
    assert_eq!(selected(&staged, &rows).unwrap(), ["guide.md", "map.txt"]);
    assert_eq!(
        selected(&working, &rows).unwrap(),
        ["map.txt", "notes/길 안내.txt"]
    );
    assert!(selected(&request(Version::Working, &[1]), &rows).is_err());
    assert!(selected(&request(Version::Staged, &[2]), &rows).is_err());
    let many = (0..129)
        .map(|i| item(&format!("file-{i}"), 'M', 'M'))
        .collect::<Vec<_>>();
    let mut all = request(Version::Staged, &(0..129).collect::<Vec<_>>());
    assert!(selected(&all, &many).is_err());
    all.rows.pop();
    assert_eq!(selected(&all, &many).unwrap().len(), 128);
}

#[test]
fn ambiguous_or_unsafe_paths_block_the_entire_review() {
    let req = request(Version::Staged, &[0]);
    for extra in [
        item("one", 'A', ' '),
        FileChange {
            conflict: true,
            ..item("two", 'M', 'M')
        },
        FileChange {
            original: Some("old".into()),
            ..item("two", 'M', 'M')
        },
        item("two", 'T', 'M'),
        item("two", 'R', ' '),
        item("../two", 'M', ' '),
        item(".git/config", 'M', ' '),
        item("child/.Git/config", 'M', ' '),
    ] {
        assert!(selected(&req, &[item("one", 'M', 'M'), extra]).is_err());
    }
}
