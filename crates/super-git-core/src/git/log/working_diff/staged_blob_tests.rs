use super::*;

fn selected(width: usize) -> Request {
    Request {
        path: "checkout".into(),
        git_dir: "checkout/.git".into(),
        family: "family".into(),
        instance: "instance".into(),
        member_id: "member".into(),
        head: Some("c".repeat(width)),
        branch: Some("main".into()),
        side: Side::Staged,
        change: FileChange {
            path: "한글 file".into(),
            original: None,
            index: 'M',
            worktree: 'M',
            conflict: false,
        },
    }
}

fn evidence(width: usize, mode: &str) -> (String, String) {
    let (old, new) = ("a".repeat(width), "b".repeat(width));
    let raw = format!(":{mode} {mode} {old} {new} M\0한글 file\0");
    let text = format!(
        "diff --git a/한글 file b/한글 file\nindex {old}..{new} {mode}\n\
         --- a/한글 file\t\n+++ b/한글 file\t\n@@ -1 +1 @@\n-old\r\n+new\r\n\
         @@ -10,2 +10,3 @@ example\n context\n-last\n\\ No newline at end of file\n\
         +first\n+last\n\\ No newline at end of file\n"
    );
    (raw, text)
}

fn staged(request: &Request, raw: &str, text: &str) -> Option<String> {
    verified_blobs(request, raw.as_bytes())
        .ok()?
        .staged_id(request, text)
}

#[test]
fn review_uses_the_new_regular_blob_across_object_formats() {
    for (width, mode) in [(40, "100644"), (64, "100755")] {
        let mut request = selected(width);
        let (raw, text) = evidence(width, mode);
        for worktree in [' ', 'M'] {
            request.change.worktree = worktree;
            assert_eq!(staged(&request, &raw, &text), Some("b".repeat(width)));
            assert!(complete_text(&text));
        }
    }
}

#[test]
fn review_only_accepts_the_staged_side_of_one_modification() {
    let (raw, text) = evidence(40, "100644");
    let mut request = selected(40);
    request.side = Side::Unstaged;
    assert!(staged(&request, &raw, &text).is_none());
    request.side = Side::Staged;
    request.change.worktree = 'D';
    assert!(staged(&request, &raw, &text).is_none());
    request.change.worktree = 'M';
    request.change.conflict = true;
    assert!(staged(&request, &raw, &text).is_none());
    request.change.conflict = false;
    request.change.original = Some("old".into());
    assert!(staged(&request, &raw, &text).is_none());
    request.change.original = None;
    request.head = None;
    assert!(staged(&request, &raw, &text).is_none());
}

#[test]
fn review_refuses_nonregular_or_ambiguous_raw_records() {
    let request = selected(40);
    let (raw, text) = evidence(40, "100644");
    for changed in [
        raw.replacen("100644", "100755", 1),
        raw.replace(" M\0", " M50\0"),
        raw.replace("file", "other"),
        raw.trim_end_matches('\0').to_owned(),
        raw.repeat(2),
    ] {
        assert!(staged(&request, &changed, &text).is_none());
    }
    for mode in ["120000", "160000", "000000"] {
        let (raw, text) = evidence(40, mode);
        assert!(staged(&request, &raw, &text).is_none());
    }
    for (from, to) in [
        ("0".repeat(40), "b".repeat(40)),
        ("a".repeat(40), "0".repeat(40)),
        ("a".repeat(40), "a".repeat(40)),
        ("a".repeat(40), "b".repeat(64)),
        ("a".repeat(64), "b".repeat(64)),
    ] {
        let substitute = |s: &str| {
            s.replace(&"a".repeat(40), &from)
                .replace(&"b".repeat(40), &to)
        };
        assert!(staged(&request, &substitute(&raw), &substitute(&text)).is_none());
    }
    assert!(staged(
        &request,
        &raw,
        &text.replace(&"b".repeat(40), &"c".repeat(40))
    )
    .is_none());
}

#[test]
fn working_header_must_start_from_the_index_blob_in_the_raw_record() {
    for width in [40, 64] {
        let mut request = selected(width);
        request.side = Side::Unstaged;
        let (raw, patch) = evidence(width, "100644");
        let work = raw.replace(&"b".repeat(width), &"0".repeat(width));
        let blobs = verified_blobs(&request, work.as_bytes()).unwrap();
        assert_eq!(blobs.working_base(&patch), Some("a".repeat(width)));
        assert!(blobs
            .working_base(&patch.replace(&"a".repeat(width), &"c".repeat(width)))
            .is_none());
        assert!(blobs
            .working_base(&patch.replace("100644", "100755"))
            .is_none());
        let staged = verified_blobs(&request, raw.as_bytes()).unwrap();
        assert!(staged.working_base(&patch).is_none());
    }
}

#[test]
fn review_needs_complete_text_hunks() {
    let (_, text) = evidence(40, "100644");
    let headers = text.split_once("--- ").unwrap().0;
    for incomplete in [
        format!("{headers}Binary files a/file and b/file differ\n"),
        text.replace("-old\r\n", ""),
        text.replace("+last\n", ""),
        text.replace("@@ -1 +1 @@", "@@ invalid @@"),
        text.replace("@@ -1 +1 @@", "@@ -0 +0 @@"),
        text.trim_end().to_owned(),
        text.repeat(2),
    ] {
        assert!(!complete_text(&incomplete));
    }
}
