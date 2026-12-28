//! A combined view owns two independent HEAD walks. Neither source may
//! advance the Work log's tickets, nor can the renderer name a checkout.
use crate::{
    organizer::ReadGrant,
    reader::{Checkout, Page, ReadRequest},
    worker::{self, Source},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

const INVALID: &str = "Choose two different available checkouts.";
const CHANGED: &str = "Combined history changed. Reload both logs.";
const LIMIT: usize = 10_000;

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Request {
    Open {},
    Next {},
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reply {
    viewer: Option<Page>,
    target: Option<Page>,
    same_family: bool,
    viewer_name: String,
    target_name: String,
    next: bool,
}

// Cloning the window state under its lock never copies thousands of IDs.
// Only a successfully checked pair is eligible to replace that state.
#[derive(Clone, Default)]
pub struct Pair(Option<[Arc<Walk>; 2]>);

#[derive(PartialEq, Eq)]
struct Member {
    id: usize,
    checkout: Box<Checkout>,
    boundary: Option<PathBuf>,
    display: String,
}

impl Member {
    fn from_grant(grant: &ReadGrant) -> Result<Self, String> {
        let Source::Member {
            id,
            checkout,
            boundary,
        } = &grant.source
        else {
            return Err(INVALID.into());
        };
        if *id != grant.repo.id
            || !grant.repo.available
            || grant.repo.identity != checkout.identity
            || grant.display.is_empty()
            || checkout.identity.is_empty()
            || checkout.member_id.is_empty()
            || checkout.family.is_empty()
            || checkout.instance.is_empty()
        {
            return Err(INVALID.into());
        }
        Ok(Self {
            id: *id,
            checkout: checkout.clone(),
            boundary: boundary.clone(),
            display: grant.display.clone(),
        })
    }
}

type Edge = (String, Vec<String>);

enum Boundary {
    Next(Edge),
    End { offset: usize, rows: Vec<Edge> },
}

struct Walk {
    member: Member,
    snapshot: String,
    head: Option<String>,
    branch: Option<String>,
    shallow: bool,
    seen: HashSet<String>,
    boundary: Boundary,
}

impl Walk {
    fn more(&self) -> bool {
        matches!(self.boundary, Boundary::Next(_))
    }

    fn plan(member: &Member, prior: Option<&Arc<Self>>) -> Result<ReadRequest, String> {
        let mut request = ReadRequest {
            repo: member.id,
            scope: "HEAD".into(),
            mode: "page".into(),
            snapshot: None,
            offset: 0,
        };
        if let Some(previous) = prior {
            if previous.member != *member {
                return Err(CHANGED.into());
            }
            request.offset = match previous.boundary {
                Boundary::Next(_) => previous.seen.len(),
                Boundary::End { offset, .. } => offset,
            };
            if request.offset >= LIMIT {
                return Err("Combined history covers up to 10,000 commits per checkout.".into());
            }
            // The reader requires a fresh request for page zero. Compare its
            // returned snapshot too, including an empty or one-page source.
            if request.offset != 0 {
                request.snapshot = Some(previous.snapshot.clone());
            }
        }
        Ok(request)
    }

    fn checked(
        member: Member,
        prior: Option<&Arc<Self>>,
        offset: usize,
        mut page: Page,
    ) -> Result<(Arc<Self>, Option<Page>), String> {
        if page.repo != member.id
            || page.identity != member.checkout.identity
            || page.scope != "HEAD"
            || page.snapshot.is_empty()
            || page.offset != offset
            || page.total.is_some()
            || page.commits.len() > 100
            || (offset > 0 && page.commits.is_empty())
            || (offset == 0 && page.commits.first().map(|c| &c.sha) != page.head.as_ref())
            || prior.is_some_and(|p| {
                p.snapshot != page.snapshot
                    || p.head != page.head
                    || p.branch != page.branch
                    || p.shallow != page.shallow
            })
        {
            return Err(CHANGED.into());
        }
        // Object format is per source. Two checkouts can legitimately use
        // different widths, but no edge can mix formats within one walk.
        let width = page.head.as_deref().map_or(0, str::len);
        let valid_id = |id: &str| {
            matches!(width, 40 | 64)
                && id.len() == width
                && id
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        };
        if page
            .commits
            .iter()
            .any(|c| !valid_id(&c.sha) || c.parents.iter().any(|id| !valid_id(id)))
        {
            return Err(CHANGED.into());
        }
        let rows = || {
            page.commits
                .iter()
                .map(|c| (c.sha.clone(), c.parents.clone()))
                .collect::<Vec<_>>()
        };
        let boundary = match (page.next, &page.next_sha, &page.next_parents) {
            (Some(next), Some(sha), Some(parents))
                if next == offset + 100
                    && page.commits.len() == 100
                    && valid_id(sha)
                    && parents.iter().all(|p| valid_id(p)) =>
            {
                Boundary::Next((sha.clone(), parents.clone()))
            }
            (None, None, None) => Boundary::End {
                offset,
                rows: rows(),
            },
            _ => return Err(CHANGED.into()),
        };
        if let Some(previous) = prior {
            match (&previous.boundary, &boundary) {
                (Boundary::Next((sha, parents)), _)
                    if page
                        .commits
                        .first()
                        .is_some_and(|c| c.sha == *sha && c.parents == *parents) => {}
                // A finished source cannot silently become a different
                // checkout or acquire another page while the other advances.
                (Boundary::End { rows, .. }, Boundary::End { rows: again, .. })
                    if rows == again =>
                {
                    return Ok((previous.clone(), None));
                }
                _ => return Err(CHANGED.into()),
            }
        }
        let mut seen = prior.map(|p| p.seen.clone()).unwrap_or_default();
        if seen.len() != offset
            || page.commits.iter().any(|c| !seen.insert(c.sha.clone()))
            || matches!(&boundary, Boundary::Next((sha, _)) if seen.contains(sha))
        {
            return Err(CHANGED.into());
        }
        page.identity.clone_from(&member.display);
        let walk = Self {
            member,
            snapshot: page.snapshot.clone(),
            head: page.head.clone(),
            branch: page.branch.clone(),
            shallow: page.shallow,
            seen,
            boundary,
        };
        Ok((Arc::new(walk), Some(page)))
    }
}

impl Pair {
    pub fn advance(
        &self,
        request: Request,
        viewer: &ReadGrant,
        target: &ReadGrant,
        cancel: &AtomicBool,
    ) -> Result<(Self, Reply), String> {
        self.read_pair(request, viewer, target, cancel, |grant, request| {
            worker::read(&grant.source, &grant.repo.identity, request, cancel)
        })
    }

    fn read_pair(
        &self,
        request: Request,
        viewer: &ReadGrant,
        target: &ReadGrant,
        cancel: &AtomicBool,
        mut read: impl FnMut(&ReadGrant, ReadRequest) -> Result<Page, String>,
    ) -> Result<(Self, Reply), String> {
        let a = Member::from_grant(viewer)?;
        let b = Member::from_grant(target)?;
        if a.id == b.id
            || a.display == b.display
            || a.boundary != b.boundary
            || a.checkout.path == b.checkout.path
            || a.checkout.git_dir == b.checkout.git_dir
            || a.checkout.identity == b.checkout.identity
        {
            return Err(INVALID.into());
        }
        let same_family =
            a.checkout.family == b.checkout.family && a.checkout.instance == b.checkout.instance;
        let (left, right) = match request {
            Request::Open {} => (None, None),
            Request::Next {} => {
                let [v, t] = self.0.as_ref().ok_or(CHANGED)?;
                if !v.more() && !t.more() {
                    return Err(CHANGED.into());
                }
                (Some(v), Some(t))
            }
        };
        // Reject a replaced member or a cap on either side before launching
        // even the first worker. Both reads share the window's cancellation.
        let first = Walk::plan(&a, left)?;
        let second = Walk::plan(&b, right)?;
        let active = || {
            if cancel.load(Ordering::Acquire) {
                Err(crate::navigation::CANCELED)
            } else {
                Ok(())
            }
        };
        active()?;
        let (v, viewer_page) = Walk::checked(a, left, first.offset, read(viewer, first)?)?;
        active()?;
        let (t, target_page) = Walk::checked(b, right, second.offset, read(target, second)?)?;
        active()?;
        let reply = Reply {
            viewer: viewer_page,
            target: target_page,
            viewer_name: viewer.repo.name.clone(),
            target_name: target.repo.name.clone(),
            same_family,
            next: v.more() || t.more(),
        };
        Ok((Self(Some([v, t])), reply))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::Repository;
    use serde_json::json;

    fn grant(id: usize) -> ReadGrant {
        let path = PathBuf::from(format!("private-{id}"));
        let identity = format!("native-{id}");
        let checkout = Checkout {
            git_dir: path.join(".git"),
            path,
            family: "family".into(),
            instance: "one".into(),
            member_id: format!("member-{id}"),
            identity: identity.clone(),
            name: "Garden".into(),
            branch: "main".into(),
            main: id == 0,
            scope: None,
        };
        ReadGrant {
            source: Source::Member {
                id,
                checkout: Box::new(checkout),
                boundary: None,
            },
            repo: Repository {
                id,
                identity,
                name: "Garden".into(),
                branch: None,
                head: None,
                available: true,
                reason: None,
            },
            display: format!("public-{id}"),
        }
    }

    fn page(req: &ReadRequest, count: usize) -> Page {
        let sha = |n: usize| format!("{:040x}", n + 1);
        let parents = |n: usize| {
            if n + 1 < count {
                vec![sha(n + 1)]
            } else {
                vec![]
            }
        };
        let end = count.min(req.offset + 100);
        let next = (end < count).then_some(end);
        let rows = (req.offset..end)
            .map(|n| {
                json!({
                    "sha":sha(n), "parents":parents(n),"author":"A","committer":"B",
                    "subject":"review","timestamp":1,"date":"","authored_at":"","committed_at":""
                })
            })
            .collect::<Vec<_>>();
        serde_json::from_value(json!({
            "repo":req.repo, "identity":format!("native-{}",req.repo),
            "scope":"HEAD", "head":(count > 0).then(|| sha(0)), "branch":"main", "shallow":false,
            "snapshot":"a".repeat(64), "offset":req.offset, "commits":rows,"refs":[],
            "lanes":(req.offset == 0).then(Vec::<String>::new),
            "next":next, "next_sha":next.map(sha), "next_parents":next.map(parents)
        }))
        .unwrap()
    }

    fn run(pair: &Pair, request: Request, counts: [usize; 2]) -> (Pair, Reply) {
        pair.read_pair(
            request,
            &grant(0),
            &grant(1),
            &AtomicBool::new(false),
            |_, req| {
                assert_eq!(req.scope, "HEAD");
                assert_eq!(req.mode, "page");
                assert_eq!(req.snapshot.is_none(), req.offset == 0);
                Ok(page(&req, counts[req.repo]))
            },
        )
        .unwrap()
    }

    #[test]
    fn renderer_never_supplies_the_pair_or_receives_private_grants() {
        for kind in ["open", "next"] {
            assert!(serde_json::from_value::<Request>(json!({"kind":kind})).is_ok());
            for key in [
                "repo", "scope", "offset", "cursor", "path", "snapshot", "identity",
            ] {
                assert!(serde_json::from_value::<Request>(json!({"kind":kind, (key):0})).is_err());
            }
        }
        let (_, reply) = run(&Pair::default(), Request::Open {}, [1, 1]);
        let data = serde_json::to_value(reply).unwrap();
        assert_eq!(data["viewer"]["identity"], "public-0");
        assert_eq!(data["target"]["identity"], "public-1");
        assert_eq!(data["viewerName"], "Garden");
        assert_eq!(data["sameFamily"], true);
        for text in ["member-", "private-", "native-", "ticket"] {
            assert!(!data.to_string().contains(text));
        }
    }

    #[test]
    fn grants_are_distinct_immutable_and_bound_to_the_instance() {
        let cancelled = AtomicBool::new(false);
        let first = grant(0);
        let mut second = grant(1);
        let unopened = Pair::default();
        let next = Request::Next {};
        assert!(unopened.advance(next, &first, &second, &cancelled).is_err());
        assert!(unopened
            .advance(Request::Open {}, &first, &first, &cancelled)
            .is_err());
        let (open, _) = run(&unopened, Request::Open {}, [101, 101]);
        let Source::Member { checkout, .. } = &mut second.source else {
            panic!()
        };
        checkout.instance = "other".into();
        assert!(open
            .read_pair(Request::Next {}, &first, &second, &cancelled, |_, _| {
                panic!("Stale grant reached a worker")
            })
            .is_err());
        let (_, reply) = open
            .read_pair(Request::Open {}, &first, &second, &cancelled, |_, req| {
                Ok(page(&req, 1))
            })
            .unwrap();
        assert!(!reply.same_family);
    }

    #[test]
    fn changed_second_page_cannot_partially_publish_the_first() {
        let (pair, _) = run(&Pair::default(), Request::Open {}, [201, 201]);
        for drift in 0..10 {
            let failed = pair.read_pair(
                Request::Next {},
                &grant(0),
                &grant(1),
                &AtomicBool::new(false),
                |_, req| {
                    assert_eq!(req.offset, 100);
                    let mut p = page(&req, 201);
                    if req.repo == 1 {
                        match drift {
                            0 => p.snapshot.push('b'),
                            1 => p.shallow = true,
                            2 => p.branch = None,
                            3 => p.commits[0].parents.clear(),
                            4 => p.commits[99].sha = p.head.clone().unwrap(),
                            5 => p.next_sha.clone_from(&p.head),
                            6 => p.identity = "replacement".into(),
                            7 => p.next_sha = Some("bad".to_owned()),
                            8 => p.commits[86].parents.push("f".repeat(64)),
                            _ => p.offset = 0,
                        }
                    }
                    Ok(p)
                },
            );
            assert!(failed.is_err());
        }
        let (pair, both) = run(&pair, Request::Next {}, [201, 201]);
        assert_eq!(both.viewer.unwrap().offset, 100);
        assert_eq!(both.target.unwrap().offset, 100);
        let (done, last) = run(&pair, Request::Next {}, [201, 201]);
        assert!(!last.next);
        assert!(done
            .advance(
                Request::Next {},
                &grant(0),
                &grant(1),
                &AtomicBool::new(false)
            )
            .is_err());
    }

    #[test]
    fn exhausted_zero_and_nonzero_pages_must_still_match() {
        for count in [0, 1, 100, 101] {
            let sizes = [count, 301];
            let (pair, _) = run(&Pair::default(), Request::Open {}, sizes);
            let (pair, _) = run(&pair, Request::Next {}, sizes);
            let changed = pair.read_pair(
                Request::Next {},
                &grant(0),
                &grant(1),
                &AtomicBool::new(false),
                |_, req| {
                    assert_eq!(req.repo, 0);
                    assert_eq!(req.offset, if count > 100 { 100 } else { 0 });
                    Ok(page(&req, count + 1))
                },
            );
            assert!(changed.is_err());
            let (_, next) = run(&pair, Request::Next {}, sizes);
            assert!(next.viewer.is_none());
            assert_eq!(next.target.unwrap().offset, 200);
        }
    }

    #[test]
    fn cancellation_between_workers_and_limit_prevent_further_reads() {
        let cancel = AtomicBool::new(false);
        let interrupted =
            Pair::default().read_pair(Request::Open {}, &grant(0), &grant(1), &cancel, |_, req| {
                assert_eq!(req.repo, 0);
                cancel.store(true, Ordering::Release);
                Ok(page(&req, 100))
            });
        assert!(interrupted.is_err());
        let (mut pair, _) = run(&Pair::default(), Request::Open {}, [101, 101]);
        let right = &mut pair.0.as_mut().unwrap()[1];
        Arc::get_mut(right).unwrap().seen = (0..LIMIT).map(|n| n.to_string()).collect();
        assert!(pair
            .read_pair(
                Request::Next {},
                &grant(0),
                &grant(1),
                &AtomicBool::new(false),
                |_, _| panic!("Limit must reject before the first worker")
            )
            .is_err());
    }
}
