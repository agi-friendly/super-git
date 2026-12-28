//! Only display data crosses the worker boundary. Git paths, config,
//! diagnostics, status, other checkouts and approval tokens stay private.
use serde::{Deserialize, Serialize};
use super_git_core::git::log::{self, refs};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Repository {
    pub id: usize,
    pub name: String,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub identity: String,
    pub available: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReadRequest {
    pub repo: usize,
    pub scope: String,
    pub snapshot: Option<String>,
    pub offset: usize,
    pub mode: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub repo: usize,
    pub identity: String,
    pub scope: String,
    pub snapshot: String,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub offset: usize,
    pub total: Option<usize>,
    pub shallow: bool,
    pub lanes: Option<Vec<String>>,
    pub commits: Vec<Commit>,
    pub next: Option<usize>,
    pub next_sha: Option<String>,
    pub next_parents: Option<Vec<String>>,
    pub refs: Vec<Reference>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Commit {
    pub sha: String,
    pub parents: Vec<String>,
    pub author: String,
    pub committer: String,
    pub authored_at: String,
    pub committed_at: String,
    pub date: String,
    pub timestamp: i64,
    pub subject: String,
}

impl From<log::LogCommit> for Commit {
    fn from(row: log::LogCommit) -> Self {
        Self {
            sha: row.sha,
            parents: row.parents,
            author: row.author,
            committer: row.committer,
            authored_at: row.authored_at,
            committed_at: row.committed_at,
            date: row.date,
            timestamp: row.timestamp,
            subject: row.subject,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub name: String,
    pub kind: String,
    pub object: String,
    pub tip: Option<String>,
    pub subject: String,
    pub timestamp: Option<i64>,
    pub symbolic: Option<String>,
}

impl From<refs::Reference> for Reference {
    fn from(row: refs::Reference) -> Self {
        Self {
            name: row.name,
            kind: row.kind,
            object: row.object,
            tip: row.tip,
            subject: row.subject,
            timestamp: row.timestamp,
            symbolic: row.symbolic,
        }
    }
}
