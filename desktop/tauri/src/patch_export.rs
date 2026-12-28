//! Native-only committed patch preview and one-shot save contract.
//! No command is registered here. The host must authorize its primary window,
//! derive navigation grants, use its isolated worker and present a native
//! Save dialog before constructing NativeChoice. Never deserialize a save path.
use crate::{
    navigation::Navigation,
    reader::{Checkout, Library, ReadRequest},
    revision::Anchor,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use super_git_core::git::log::{
    committed_patch::{self, Artifact, Format, MAX_PATCH_BYTES},
    refs,
};
use uuid::Uuid;

const DENIED: &str = "The patch selection expired or changed. Reopen Create Patch.";
const UNAVAILABLE: &str = "Cannot verify this committed patch.";
const DESTINATION: &str =
    "Choose a new .patch file in a private local folder outside repositories.";
const EXISTS: &str = "This file already exists. Choose another name; overwrite is unavailable.";
const SAVE_FAILED: &str = "Cannot safely save the patch. Choose another destination.";
const UNCERTAIN: &str = "The chosen folder changed during save. Check it before retrying.";
const TTL: Duration = Duration::from_secs(120);
const MAX_PREVIEW: usize = 128 * 1024;
const MAX_FORBIDDEN: usize = 4096;
const MAX_GENERATION: u64 = 9_007_199_254_740_991;

// Only opaque row ticket + row number, parent ordinal and a fixed format
// may enter preparation from the UI. The parent ordinal is one-based.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prepare {
    pub ticket: String,
    pub row: usize,
    pub parent: Option<usize>,
    pub format: Format,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    nonce: String,
    ticket: String,
    row: usize,
    anchor: Anchor,
    parent: Option<usize>,
    format: Format,
}

impl Plan {
    pub fn anchor(&self) -> &Anchor {
        &self.anchor
    }
}

// This is the private worker envelope, not an IPC reply. Raw artifact bytes
// are retained by native code and must never round trip through JavaScript.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Output {
    plan: Plan,
    parents: Vec<String>,
    artifact: Option<Artifact>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Preview {
    Parents {
        commit: String,
        parents: Vec<ParentChoice>,
        raw_only: bool,
    },
    Ready {
        ticket: String,
        commit: String,
        parent: Option<String>,
        format: Format,
        size: usize,
        sha256: String,
        preview: Option<String>,
        truncated: bool,
    },
}

#[derive(Debug, Serialize)]
pub struct ParentChoice {
    ordinal: usize,
    commit: String,
}

fn oid(id: &str, width: usize) -> bool {
    matches!(width, 40 | 64)
        && id.len() == width
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && !id.bytes().all(|b| b == b'0')
}

fn parent_id(
    parents: &[String],
    ordinal: Option<usize>,
    format: Format,
    width: usize,
) -> Result<Option<Option<String>>, String> {
    if parents.len() > 64 || parents.iter().any(|id| !oid(id, width)) {
        return Err(UNAVAILABLE.into());
    }
    match parents {
        [] if ordinal.is_none() => Ok(Some(None)),
        [parent] if ordinal.is_none() || ordinal == Some(1) => Ok(Some(Some(parent.clone()))),
        many if many.len() > 1 && ordinal.is_none() => Ok(None),
        many if many.len() > 1 && format == Format::Raw => {
            let index = ordinal.and_then(|n| n.checked_sub(1)).ok_or(DENIED)?;
            Ok(Some(Some(many.get(index).ok_or(DENIED)?.clone())))
        }
        _ => Err(DENIED.into()),
    }
}

// Export and line counts must both prove the native page and ordered
// parents before the core starts its bounded object-store inspection.
pub(crate) fn checked_row(
    library: &Library,
    anchor: &Anchor,
) -> Result<(Checkout, refs::RefRequest, Vec<String>), String> {
    let checkout = library.location(anchor.repo)?;
    if anchor.identity.is_empty()
        || anchor.identity != checkout.identity
        || !oid(&anchor.selection, anchor.selection.len())
    {
        return Err(DENIED.into());
    }
    let scope = ReadRequest {
        repo: anchor.repo,
        scope: anchor.scope.clone(),
        snapshot: Some(anchor.snapshot.clone()),
        offset: anchor.offset,
        mode: "window".into(),
    }
    .checked_scope()?;
    let mut query = refs::RefRequest {
        path: checkout.path.clone(),
        git_dir: checkout.git_dir.clone(),
        family: checkout.family.clone(),
        instance: checkout.instance.clone(),
        head: anchor.head.clone(),
        branch: anchor.branch.clone(),
        scope,
        offset: anchor.offset,
        selection: None,
    };
    let page = refs::read(query.clone()).map_err(|_| DENIED)?;
    if page.shallow || page.snapshot != anchor.snapshot {
        return Err(DENIED.into());
    }
    let parents = page
        .commits
        .into_iter()
        .find(|row| row.sha == anchor.selection)
        .ok_or(DENIED)?
        .parents;
    query.selection = Some(anchor.selection.clone());
    Ok((checkout, query, parents))
}

// Called inside the same private worker boundary as revision::inspect.
// Only an approved Library can provide the real checkout coordinates.
pub fn inspect(library: &Library, plan: Plan) -> Result<Output, String> {
    if !cfg!(target_os = "macos") {
        return Err(UNAVAILABLE.into());
    }
    let anchor = &plan.anchor;
    let (checkout, query, parents) = checked_row(library, anchor)?;
    let artifact = match parent_id(&parents, plan.parent, plan.format, anchor.selection.len())? {
        None => None,
        Some(parent) => Some(
            committed_patch::create(committed_patch::Request {
                query,
                member_id: checkout.member_id.clone(),
                parent,
                format: plan.format,
            })
            .map_err(|e| committed_patch::display_error(e).to_owned())?,
        ),
    };
    if library.location(anchor.repo)? != checkout {
        return Err(DENIED.into());
    }
    Ok(Output {
        plan,
        parents,
        artifact,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Context {
    window: String,
    session: String,
    generation: u64,
}

impl Context {
    fn new(window: &str, session: &str, generation: u64) -> Result<Self, String> {
        if !cfg!(target_os = "macos")
            || window != "primary"
            || session.is_empty()
            || session.len() > 128
            || generation == 0
            || generation > MAX_GENERATION
        {
            return Err(DENIED.into());
        }
        Ok(Self {
            window: window.to_owned(),
            session: session.to_owned(),
            generation,
        })
    }
}

struct Ready {
    context: Context,
    plan: Plan,
    token: String,
    expiry: Instant,
    artifact: Artifact,
}

// Store at most one pending worker grant and one preview artifact. This type
// belongs to one native view's state. Reset it when the view/session closes.
#[derive(Default)]
pub struct Exporter {
    context: Option<Context>,
    pending: Option<Plan>,
    ready: Option<Ready>,
}

pub struct Prompt {
    pub plan: Plan,
    pub generation: u64,
    pub message: String,
}

fn current(navigation: &Navigation, plan: &Plan) -> Result<(), String> {
    if navigation.anchor(&plan.ticket, plan.row)? != plan.anchor {
        return Err(DENIED.into());
    }
    Ok(())
}

fn digest_ok(artifact: &Artifact) -> bool {
    !artifact.bytes.is_empty()
        && artifact.bytes.len() <= MAX_PATCH_BYTES
        && artifact.sha256 == format!("{:x}", Sha256::digest(&artifact.bytes))
}

impl Exporter {
    // The host moves this exporter out of the view before asking the OS.
    // Nothing from the renderer supplies the description of the file.
    pub fn prompt(
        &self,
        session: &str,
        navigation: &Navigation,
        token: &str,
    ) -> Result<Prompt, String> {
        let generation = self.context.as_ref().ok_or(DENIED)?.generation;
        let ready = self.ready("primary", session, generation, navigation, token)?;
        let a = &ready.artifact;
        let format = match a.format {
            Format::Raw => "Raw patch",
            Format::Email => "Email patch including commit message and author",
        };
        let message = format!(
            "{} · {} bytes\nCommit {}\nFrom {}\nSHA-256 {}\nNew .patch file only. Choose a private local folder outside repositories.",
            format, a.bytes.len(), a.commit, a.parent.as_deref().unwrap_or("empty tree"), a.sha256
        );
        Ok(Prompt {
            generation,
            plan: ready.plan.clone(),
            message,
        })
    }

    // Navigation guards the displayed snapshot. Regeneration separately
    // catches real checkout and history changes while the panel was open.
    pub fn recheck(&self, output: &Output) -> Result<(), String> {
        let ready = self.ready.as_ref().ok_or(DENIED)?;
        let actual = output.artifact.as_ref().ok_or(DENIED)?;
        let approved = &ready.artifact;
        if output.plan != ready.plan
            || actual.format != approved.format
            || actual.commit != approved.commit
            || actual.parent != approved.parent
            || actual.sha256 != approved.sha256
            || actual.bytes != approved.bytes
        {
            return Err(DENIED.into());
        }
        Ok(())
    }

    pub fn reset(&mut self) {
        self.context = None;
        self.pending = None;
        self.ready = None;
    }

    pub fn cancel(&mut self, window: &str, session: &str, generation: u64) -> Result<(), String> {
        let context = Context::new(window, session, generation)?;
        if self.context.as_ref().is_some_and(|old| {
            old.window != context.window
                || old.session != context.session
                || old.generation > generation
        }) {
            return Err(DENIED.into());
        }
        self.context = Some(context);
        self.pending = None;
        self.ready = None;
        Ok(())
    }

    pub fn begin(
        &mut self,
        window: &str,
        session: &str,
        generation: u64,
        navigation: &Navigation,
        request: Prepare,
    ) -> Result<Plan, String> {
        let context = Context::new(window, session, generation)?;
        if request.ticket.is_empty()
            || request.ticket.len() > 128
            || request.row >= 100
            || request.parent.is_some_and(|n| n == 0 || n > 64)
            || self.context.as_ref().is_some_and(|old| {
                old.window != context.window
                    || old.session != context.session
                    || old.generation >= generation
            })
        {
            return Err(DENIED.into());
        }
        let anchor = navigation.anchor(&request.ticket, request.row)?;
        // A new selection invalidates all earlier grants and bytes immediately.
        self.context = Some(context);
        self.ready = None;
        let plan = Plan {
            nonce: Uuid::new_v4().to_string(),
            ticket: request.ticket,
            row: request.row,
            anchor,
            parent: request.parent,
            format: request.format,
        };
        self.pending = Some(plan.clone());
        Ok(plan)
    }

    pub fn publish(
        &mut self,
        window: &str,
        session: &str,
        generation: u64,
        navigation: &Navigation,
        output: Output,
    ) -> Result<Preview, String> {
        let context = Context::new(window, session, generation)?;
        if self.context.as_ref() != Some(&context) || self.pending.as_ref() != Some(&output.plan) {
            return Err(DENIED.into());
        }
        self.pending = None;
        current(navigation, &output.plan)?;
        let expected = parent_id(
            &output.parents,
            output.plan.parent,
            output.plan.format,
            output.plan.anchor.selection.len(),
        )?;
        match (expected, output.artifact) {
            (None, None) => Ok(Preview::Parents {
                commit: output.plan.anchor.selection,
                parents: output
                    .parents
                    .into_iter()
                    .enumerate()
                    .map(|(i, commit)| ParentChoice {
                        ordinal: i + 1,
                        commit,
                    })
                    .collect(),
                raw_only: true,
            }),
            (Some(parent), Some(artifact))
                if artifact.commit == output.plan.anchor.selection
                    && artifact.parent == parent
                    && artifact.format == output.plan.format
                    && digest_ok(&artifact) =>
            {
                let token = Uuid::new_v4().to_string();
                let (preview, truncated) = match std::str::from_utf8(&artifact.bytes) {
                    Ok(text) if text.len() <= MAX_PREVIEW => (Some(text.to_owned()), false),
                    Ok(text) => {
                        let mut end = MAX_PREVIEW;
                        while !text.is_char_boundary(end) {
                            end -= 1;
                        }
                        (Some(text[..end].to_owned()), true)
                    }
                    Err(_) => (None, false),
                };
                let reply = Preview::Ready {
                    ticket: token.clone(),
                    commit: artifact.commit.clone(),
                    parent: artifact.parent.clone(),
                    format: artifact.format,
                    size: artifact.bytes.len(),
                    sha256: artifact.sha256.clone(),
                    preview,
                    truncated,
                };
                self.ready = Some(Ready {
                    context,
                    plan: output.plan,
                    token,
                    expiry: Instant::now() + TTL,
                    artifact,
                });
                Ok(reply)
            }
            _ => Err(DENIED.into()),
        }
    }

    fn ready(
        &self,
        window: &str,
        session: &str,
        generation: u64,
        navigation: &Navigation,
        token: &str,
    ) -> Result<&Ready, String> {
        let context = Context::new(window, session, generation)?;
        let ready = self.ready.as_ref().ok_or(DENIED)?;
        if self.context.as_ref() != Some(&context)
            || ready.context != context
            || token != ready.token
            || Instant::now() >= ready.expiry
            || !digest_ok(&ready.artifact)
        {
            return Err(DENIED.into());
        }
        current(navigation, &ready.plan)?;
        Ok(ready)
    }

    // Host calls this ONLY after the OS-native Save picker returns a
    // location explicitly selected by the user. Do not expose path to IPC.
    // No filesystem writes occur until the separate commit step.
    #[cfg(target_os = "macos")]
    // Keep each authority witness explicit at the native call boundary.
    #[allow(clippy::too_many_arguments)]
    pub fn native_choice(
        &self,
        window: &str,
        session: &str,
        generation: u64,
        navigation: &Navigation,
        token: &str,
        path: PathBuf,
        registered: &Forbidden,
    ) -> Result<NativeChoice, String> {
        let ready = self.ready(window, session, generation, navigation, token)?;
        let parent = destination::validate(&path, registered, true)?;
        Ok(NativeChoice {
            context: ready.context.clone(),
            token: ready.token.clone(),
            digest: ready.artifact.sha256.clone(),
            path,
            parent: parent.id,
        })
    }

    // Consume a valid native choice exactly once. On an attempted save the
    // bytes and capability expire even if the chosen location fails.
    #[cfg(target_os = "macos")]
    // Do not bundle a renderer-shaped request with the native choice.
    #[allow(clippy::too_many_arguments)]
    pub fn save(
        &mut self,
        window: &str,
        session: &str,
        generation: u64,
        navigation: &Navigation,
        token: &str,
        choice: NativeChoice,
        registered: &Forbidden,
    ) -> Result<Saved, String> {
        let active = self.ready(window, session, generation, navigation, token)?;
        if choice.context != active.context
            || choice.token != active.token
            || choice.digest != active.artifact.sha256
        {
            return Err(DENIED.into());
        }
        let ready = self.ready.take().ok_or(DENIED)?;
        destination::commit(choice, &ready.artifact, registered)
    }
}

// Private organizer-owned exclusions. Include all known registered checkout
// roots and Git admin directories; never deserialize this from a web request.
pub struct Forbidden(Vec<PathBuf>);

impl Forbidden {
    pub fn new(paths: Vec<PathBuf>) -> Result<Self, String> {
        if paths.len() > MAX_FORBIDDEN
            || paths.iter().any(|p| {
                !p.is_absolute()
                    || p.components().any(|part| {
                        matches!(
                            part,
                            std::path::Component::CurDir | std::path::Component::ParentDir
                        )
                    })
            })
        {
            return Err(DESTINATION.into());
        }
        Ok(Self(paths))
    }
}

#[cfg(target_os = "macos")]
pub struct NativeChoice {
    context: Context,
    token: String,
    digest: String,
    path: PathBuf,
    parent: destination::Identity,
}

#[derive(Debug, Serialize)]
pub struct Saved {
    size: usize,
    sha256: String,
}

#[cfg(target_os = "macos")]
mod destination;

#[cfg(all(test, target_os = "macos"))]
mod tests;
