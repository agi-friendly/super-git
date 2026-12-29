//! Single-commit path list. The pinned viewer keeps its own inspector,
//! cancellation generation, Details ticket and navigation.
use super::{inspector::Inspector, worker, Source};
use crate::{
    revision::{Anchor, SingleFiles},
    Host, DENIED,
};
use serde::Deserialize;
use std::sync::atomic::Ordering;

const STALE: &str = "The changed files are no longer current. Select the commit again.";

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub(crate) enum Request {
    Single {
        ticket: String,
        row: usize,
        counts: bool,
    },
    CancelSingle {},
}

#[derive(Default)]
pub(super) struct Panel {
    jobs: Inspector,
    displayed: Option<List>,
}

struct List {
    anchor: Anchor,
    digest: [u8; 32],
}

impl Panel {
    pub(super) fn revoke(&mut self) {
        self.jobs.stop();
        self.displayed = None;
    }

    fn expected(&self, anchor: &Anchor) -> Result<[u8; 32], String> {
        self.displayed
            .as_ref()
            .filter(|list| &list.anchor == anchor)
            .map(|list| list.digest)
            .ok_or_else(|| STALE.to_owned())
    }
}

pub(crate) async fn project(
    host: &Host,
    key: &str,
    generation: u64,
    request: Request,
) -> Result<Option<SingleFiles>, String> {
    if generation > 9_007_199_254_740_991 {
        return Err(DENIED.into());
    }
    let view = host.views[0].clone();
    let (ticket, row, plan, expected, job) = {
        let mut state = view.review_state(key)?;
        let Request::Single {
            ticket,
            row,
            counts,
        } = request
        else {
            state.reviews.single.jobs.cancel(generation);
            return Ok(None);
        };
        let anchor = state.navigation.single_anchor(&ticket, row)?;
        let panel = &mut state.reviews.single;
        let expected = if counts {
            Some(panel.expected(&anchor)?)
        } else {
            None
        };
        let job = panel.jobs.reserve(generation, &view.pending)?;
        if !counts {
            panel.displayed = None;
        }
        (
            ticket,
            row,
            SingleFiles::plan(anchor, counts),
            expected,
            job,
        )
    };

    let anchor = &plan.anchor;
    let id = anchor.repo;
    let manager = host.organizer.clone();
    let (source, revision) = if let Some(org) = &manager {
        let revision = org.snapshot()?.revision;
        org.current(id, &anchor.identity, true)?;
        let grant = org.grant(id)?;
        if grant.repo.identity != anchor.identity
            || !matches!(grant.source, Source::Member { boundary: None, .. })
        {
            return Err(DENIED.into());
        }
        (grant.source, Some(revision))
    } else {
        if host
            .repos
            .get(id)
            .is_none_or(|r| r.id != id || !r.available || r.identity != anchor.identity)
        {
            return Err(DENIED.into());
        }
        (host.source.clone().ok_or(DENIED)?, None)
    };

    let key = key.to_owned();
    tauri::async_runtime::spawn_blocking(move || {
        let _permit = view.worker.lock().map_err(|_| STALE)?;
        if job.cancel.load(Ordering::Acquire) {
            return Err(STALE.into());
        }
        // Check the same member before dispatch and under the final
        // Organizer -> window fence. Never hold a layout lock over Git.
        let current = |model: &crate::workspace::Workspace| -> Result<(), String> {
            model.verified_generation()?;
            let s = model.snapshot();
            let Source::Member { checkout, .. } = &source else {
                return Err(STALE.into());
            };
            if s.viewing != Some(id)
                || !s.tabs.contains(&id)
                || model.entry(id) != Some(checkout.as_ref())
            {
                return Err(STALE.into());
            }
            Ok(())
        };
        if let (Some(org), Some(rev)) = (&manager, revision) {
            org.with_layout(rev, |model| current(model))?;
        }
        if view
            .review_state(&key)?
            .navigation
            .single_anchor(&ticket, row)?
            != plan.anchor
        {
            return Err(STALE.into());
        }
        let result = worker::revision(&source, &plan, &job.cancel)
            .and_then(|output| SingleFiles::project(&plan, output));
        let publish = || {
            let mut state = view.review_state(&key)?;
            state.reviews.single.jobs.complete(&job)?;
            if job.cancel.load(Ordering::Acquire)
                || state.navigation.single_anchor(&ticket, row)? != plan.anchor
            {
                return Err(STALE.into());
            }
            let (response, digest) = result?;
            let panel = &mut state.reviews.single;
            if let Some(prior) = expected {
                if digest != prior || panel.expected(&plan.anchor)? != prior {
                    panel.displayed = None;
                    return Err(STALE.into());
                }
            } else {
                panel.displayed = Some(List {
                    anchor: plan.anchor,
                    digest,
                });
            }
            Ok(Some(response))
        };
        if let (Some(org), Some(rev)) = (manager, revision) {
            org.with_layout(rev, |model| {
                current(model)?;
                publish()
            })
        } else {
            publish()
        }
    })
    .await
    .map_err(|_| DENIED)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspection::InspectionRequest;
    use serde_json::{from_value, json};
    #[test]
    fn single_requests_are_disjoint_from_viewer_and_never_accept_paths() {
        let request = json!({"kind":"single","ticket":"page","row":1,"counts":false});
        assert!(matches!(
            from_value::<InspectionRequest>(request.clone()),
            Ok(InspectionRequest::Single(_))
        ));
        for forbidden in [
            "path", "source", "args", "id", "parent", "scope", "target", "sha", "member", "mode",
            "offset", "token",
        ] {
            let mut forged = request.clone();
            forged[forbidden] = json!("not granted");
            assert!(from_value::<InspectionRequest>(forged).is_err());
        }
        assert!(matches!(
            from_value::<InspectionRequest>(
                json!({"kind":"open","ticket":"page","row":1,"mode":"details"})
            ),
            Ok(InspectionRequest::Viewer(_))
        ));
        assert!(
            from_value::<InspectionRequest>(json!({"kind":"cancelsingle","ticket":"foreign"}))
                .is_err()
        );
    }
    #[test]
    fn count_needs_the_published_list_and_does_not_own_the_viewer() {
        let view = super::super::View::default();
        let key = view.begin().unwrap();
        let mut state = view.review_state(&key).unwrap();
        let viewer = state.files.reserve(1, &view.pending).unwrap();
        let panel = &mut state.reviews.single;
        let anchor = Anchor {
            repo: 0,
            identity: "checkout".into(),
            scope: "HEAD".into(),
            head: None,
            branch: None,
            offset: 100,
            snapshot: "s".repeat(64),
            selection: "1".repeat(40),
        };
        assert!(panel.expected(&anchor).is_err());
        let pending = panel.jobs.reserve(1, &view.pending).unwrap();
        panel.displayed = Some(List {
            anchor: anchor.clone(),
            digest: [8; 32],
        });
        assert_eq!(panel.expected(&anchor).unwrap(), [8; 32]);
        let mut other = anchor.clone();
        other.identity = "other checkout".into();
        assert!(panel.expected(&other).is_err());
        panel.revoke();
        assert!(panel.jobs.complete(&pending).is_err());
        assert!(panel.expected(&anchor).is_err());
        state.files.complete(&viewer).unwrap();
    }
}
