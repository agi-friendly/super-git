//! One verified root commit per example. Reading the existing observation
//! keeps the log and Changes on the same bytes without opening a Git process.
use super::proof::Observation;
use crate::reader::{self, Checkout, Page, ReadRequest, Repository};
use sha2::{Digest, Sha256};
use super_git_core::git::log::{refs, LogCommit};
use time::OffsetDateTime;

const INVALID: &str = "Cannot verify the history of this Changes example.";
const BRANCH: &str = "refs/heads/main";

pub(super) fn catalog(
    checkout: &Checkout,
    id: usize,
    observed: &Observation,
) -> Result<Repository, String> {
    let identity = format!("{:x}", sha2::digest::Output::<Sha256>::from(observed.id));
    if checkout.identity != identity
        || !checkout.main
        || checkout.scope.is_some()
        || checkout.branch != "main"
        || checkout.git_dir.as_os_str() != checkout.path.join(".git").as_os_str()
    {
        return Err(INVALID.into());
    }
    Ok(Repository {
        id,
        name: checkout.name.clone(),
        branch: Some(checkout.branch.clone()),
        head: Some(observed.head.clone()),
        identity,
        available: true,
        reason: None,
    })
}

pub(super) fn page(
    checkout: &Checkout,
    id: usize,
    request: &ReadRequest,
    observed: &Observation,
) -> Result<Page, String> {
    request.checked_scope()?;
    let repo = catalog(checkout, id, observed)?;
    if request.repo != id
        || request.offset != 0
        || !matches!(request.scope.as_str(), "HEAD" | "ALL" | BRANCH)
    {
        return Err(INVALID.into());
    }
    // The examples deliberately share a commit ID. A ticket from one
    // checkout or ref must never resume a read of the other.
    let snapshot = snapshot(&repo.identity, id, &request.scope);
    if request.snapshot.as_ref().is_some_and(|s| s != &snapshot) {
        return Err(INVALID.into());
    }
    let row = root_commit(&observed.head, &observed.commit)?;
    let reference = refs::Reference {
        name: BRANCH.into(),
        kind: "local".into(),
        object: row.sha.clone(),
        tip: Some(row.sha.clone()),
        subject: row.subject.clone(),
        timestamp: Some(row.timestamp),
        symbolic: None,
    };
    let result = refs::RefPage {
        refs: vec![reference],
        snapshot,
        shallow: false,
        window: (request.mode != "page").then(|| refs::Window {
            offset: 0,
            total: 1,
            lanes: vec![],
            member_id: checkout.member_id.clone(),
            shallow: false,
            next_sha: None,
            next_parents: None,
        }),
        commits: vec![row],
        next: None,
        next_sha: None,
        next_parents: None,
        selection_available: false,
    };
    reader::make_page(request.clone(), &repo, result)
}

fn snapshot(identity: &str, id: usize, scope: &str) -> String {
    let stamp = format!("super-git.organizer-changes.log.v1\0{identity}\0{id}\0{scope}");
    format!("{:x}", Sha256::digest(stamp))
}

// decode::decode has already authenticated the full object and admitted
// exactly one UTC author, UTC committer, no parents and a one-line message.
fn root_commit(sha: &str, body: &str) -> Result<LogCommit, &'static str> {
    let lines: Vec<_> = body.lines().collect();
    let [tree, author, committer, "", subject] = lines.as_slice() else {
        return Err(INVALID);
    };
    if !tree.starts_with("tree ") || subject.is_empty() {
        return Err(INVALID);
    }
    let (author, authored) = signature(author.strip_prefix("author ").ok_or(INVALID)?)?;
    let (committer, committed) = signature(committer.strip_prefix("committer ").ok_or(INVALID)?)?;
    Ok(LogCommit {
        sha: sha.into(),
        parents: vec![],
        author,
        committer,
        authored_at: iso(authored),
        committed_at: iso(committed),
        date: committed.date().to_string(),
        timestamp: committed.unix_timestamp(),
        subject: (*subject).into(),
    })
}

fn signature(value: &str) -> Result<(String, OffsetDateTime), &'static str> {
    let (actor, seconds) = value
        .strip_suffix(" +0000")
        .and_then(|s| s.rsplit_once("> "))
        .ok_or(INVALID)?;
    let (name, _) = actor.split_once(" <").ok_or(INVALID)?;
    let stamp = OffsetDateTime::from_unix_timestamp(seconds.parse().map_err(|_| INVALID)?)
        .map_err(|_| INVALID)?;
    Ok((name.into(), stamp))
}

fn iso(stamp: OffsetDateTime) -> String {
    let (h, m, s) = stamp.to_hms();
    format!("{}T{h:02}:{m:02}:{s:02}+00:00", stamp.date())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_uses_the_object_signatures_and_subject() {
        let body = "tree abc\nauthor First Writer <a@example.invalid> 0 +0000\n\
                    committer Second <b@example.invalid> 1700000000 +0000\n\nDifferent title\n";
        let row = root_commit("example", body).unwrap();
        assert_eq!(row.author, "First Writer");
        assert_eq!(row.authored_at, "1970-01-01T00:00:00+00:00");
        assert_eq!(row.committer, "Second");
        assert_eq!(row.committed_at, "2023-11-14T22:13:20+00:00");
        assert_eq!(row.date, "2023-11-14");
        assert_eq!(row.timestamp, 1_700_000_000);
        assert_eq!(row.subject, "Different title");
        assert!(root_commit("example", &body.replace("abc", "abc\nparent def")).is_err());
        assert!(root_commit("example", &body.replace("+0000", "+0900")).is_err());
    }

    #[test]
    fn matching_tips_cannot_transfer_a_scope_or_checkout_snapshot() {
        let first = snapshot("harbor", 0, "HEAD");
        assert_ne!(first, snapshot("meadow", 0, "HEAD"));
        assert_ne!(first, snapshot("harbor", 1, "HEAD"));
        assert_ne!(first, snapshot("harbor", 0, "ALL"));
        assert_ne!(first, snapshot("harbor", 0, BRANCH));
    }
}
