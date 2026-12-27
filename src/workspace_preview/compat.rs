//! Narrow compatibility projection shared by the internal workspace pilots.
//! It accepts selected real Workboard Command variants, never registers them
//! on the product router, and deliberately does not pretend to return Issue
//! or Event where the pilot has no persisted fields.
use super::*;
use crate::model::{Command, Evidence, IssueFilter, IssueKind, Priority, Project, State};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, thiserror::Error)]
pub enum CompatibilityError {
    #[error(transparent)]
    Workspace(#[from] Error),
    #[error("workspace pilot does not support {0}")]
    Unsupported(&'static str),
}

type Result<T> = std::result::Result<T, CompatibilityError>;

/// Actual common Issue fields plus explicit pilot identity/review markers.
/// No default kind, priority, timestamps, relationships or lease token are
/// invented. This is not the full legacy Issue wire response.
#[derive(Debug, Serialize)]
pub struct IssueProjection {
    pub item_id: String,
    pub key: String,
    pub project: String,
    pub title: String,
    pub state: State,
    pub revision: i64,
    pub submission_id: Option<String>,
    pub review_approved: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(flatten)]
    pub fields: Option<ProjectIssueFields>,
}

fn state(value: WorkState) -> State {
    match value {
        WorkState::Backlog => State::Backlog,
        WorkState::Ready => State::Ready,
        WorkState::Claimed => State::InProgress,
        // In Workboard, a review records approval; the issue does not
        // become Done until a separate permitted transition.
        WorkState::InReview | WorkState::Approved => State::InReview,
    }
}

impl From<WorkItem> for IssueProjection {
    fn from(item: WorkItem) -> Self {
        Self {
            item_id: item.id.as_text(),
            key: item.key,
            project: item.project,
            title: item.title,
            state: state(item.state),
            revision: item.revision,
            submission_id: item.submission.map(SubmissionId::as_text),
            review_approved: (item.state == WorkState::Approved).then_some(true),
            project_id: item.project_id.map(ProjectId::as_text),
            fields: item.fields,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct SubmissionProjection {
    pub id: String,
    pub actor: String,
    pub revision: i64,
    pub summary: String,
    pub evidence: Vec<Evidence>,
}

impl From<WorkSubmission> for SubmissionProjection {
    fn from(record: WorkSubmission) -> Self {
        Self {
            id: record.id.as_text(),
            actor: record.worker.as_text(),
            revision: record.revision,
            summary: record.summary,
            evidence: record
                .evidence
                .into_iter()
                .map(|entry| Evidence {
                    reference: entry.reference,
                    summary: entry.summary,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ReviewProjection {
    pub submission_id: String,
    pub actor: String,
    pub revision: i64,
    pub approved: bool,
    pub note: String,
    pub external_outcome_verified: bool,
}

impl From<WorkApproval> for ReviewProjection {
    fn from(record: WorkApproval) -> Self {
        Self {
            submission_id: record.submission.as_text(),
            actor: record.reviewer.as_text(),
            revision: record.revision,
            approved: true,
            note: record.note,
            // Exactly like actual Workboard review, no external effect is
            // verified by recording a review.
            external_outcome_verified: false,
        }
    }
}

/// Issue-local history projection. A revision is not a legacy global event ID.
#[derive(Debug, Serialize)]
pub struct HistoryProjection {
    pub revision: i64,
    pub actor: String,
    pub membership_revision: i64,
    pub action: &'static str,
}

impl TryFrom<WorkEvent> for HistoryProjection {
    type Error = CompatibilityError;

    fn try_from(record: WorkEvent) -> Result<Self> {
        let action = match record.event.as_str() {
            "created" => "issue_created",
            "ready" => "issue_transitioned",
            "claimed" => "issue_claimed",
            "renewed" => "claim_renewed",
            "submitted" => "evidence_submitted",
            "approved" => "review_recorded",
            _ => return Err(Error::InvalidStore.into()),
        };
        Ok(Self {
            revision: record.revision,
            actor: record.actor.as_text(),
            membership_revision: record.membership_revision,
            action,
        })
    }
}

/// Internal typed result, deliberately distinct from the complete existing
/// product response. No generated lease credential, relation or event ID.
#[derive(Debug, Serialize)]
pub struct ProjectProjection {
    pub project_id: String,
    #[serde(flatten)]
    pub project: Project,
}

impl From<ProjectRecord> for ProjectProjection {
    fn from(record: ProjectRecord) -> Self {
        Self {
            project_id: record.id.as_text(),
            project: record.project,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "projection", rename_all = "snake_case")]
pub enum CompatibilityResponse {
    Project {
        project: ProjectProjection,
    },
    Projects {
        projects: Vec<ProjectProjection>,
    },
    Created {
        issue: IssueProjection,
    },
    Transitioned {
        issue: IssueProjection,
    },

    Issue {
        issue: IssueProjection,
    },
    List {
        items: Vec<IssueProjection>,
        total: usize,
    },
    Claimed {
        issue: IssueProjection,
        lease_expires_at: i64,
    },
    Submitted {
        issue: IssueProjection,
        submission: SubmissionProjection,
    },
    Reviewed {
        issue: IssueProjection,
        review: ReviewProjection,
    },
    History {
        issue_key: String,
        items: Vec<HistoryProjection>,
    },
}

// Sealed, narrow storage contract: only the two reviewed internal typed
// repositories can back this command projection. No caller-defined authority.
mod sealed {
    pub trait Sealed {}
}
pub trait PreviewBackend: sealed::Sealed {
    type Scope;
    type ProjectScope;
    type Claim;
    fn actor_id(scope: &Self::Scope) -> PrincipalId;
    fn claim_revision(claim: &Self::Claim) -> i64;
    fn claim_expiry(claim: &Self::Claim) -> i64;
    fn list_work_items(&mut self, scope: &Self::Scope)
    -> std::result::Result<Vec<WorkItem>, Error>;
    fn create_project(
        &mut self,
        scope: &Self::Scope,
        project: Project,
    ) -> std::result::Result<ProjectRecord, Error>;
    fn list_projects(
        &mut self,
        scope: &Self::Scope,
    ) -> std::result::Result<Vec<ProjectRecord>, Error>;
    fn select_project(
        &mut self,
        scope: &Self::Scope,
        key: &str,
    ) -> std::result::Result<Self::ProjectScope, Error>;
    fn select_project_id(
        &mut self,
        scope: &Self::Scope,
        id: ProjectId,
    ) -> std::result::Result<Self::ProjectScope, Error>;
    fn create_project_issue(
        &mut self,
        scope: &Self::ProjectScope,
        title: &str,
        fields: ProjectIssueFields,
    ) -> std::result::Result<WorkItem, Error>;
    fn ready_project_issue(
        &mut self,
        scope: &Self::ProjectScope,
        id: WorkItemId,
        revision: i64,
    ) -> std::result::Result<WorkItem, Error>;
    fn claim_work_item(
        &mut self,
        scope: &Self::Scope,
        id: WorkItemId,
        revision: i64,
        seconds: i64,
    ) -> std::result::Result<Self::Claim, Error>;
    fn submit_work(
        &mut self,
        scope: &Self::Scope,
        claim: &Self::Claim,
        summary: &str,
        evidence: &[WorkEvidence],
    ) -> std::result::Result<SubmissionId, Error>;
    fn approve_work(
        &mut self,
        scope: &Self::Scope,
        id: WorkItemId,
        submission: SubmissionId,
        revision: i64,
        note: &str,
    ) -> std::result::Result<(), Error>;
    fn work_history(
        &mut self,
        scope: &Self::Scope,
        id: WorkItemId,
    ) -> std::result::Result<Vec<WorkEvent>, Error>;
    fn read_work_submission(
        &mut self,
        scope: &Self::Scope,
        id: WorkItemId,
        submission: SubmissionId,
    ) -> std::result::Result<WorkSubmission, Error>;
    fn read_work_approval(
        &mut self,
        scope: &Self::Scope,
        id: WorkItemId,
        submission: SubmissionId,
    ) -> std::result::Result<WorkApproval, Error>;
}
macro_rules! backend {
    ($repo:ty,$scope:ty,$project:ty,$claim:ty,$actor:expr) => {
        impl sealed::Sealed for $repo {}
        impl PreviewBackend for $repo {
            type Scope = $scope;
            type ProjectScope = $project;
            type Claim = $claim;
            fn actor_id(scope: &Self::Scope) -> PrincipalId {
                ($actor)(scope)
            }
            fn claim_revision(claim: &Self::Claim) -> i64 {
                claim.revision()
            }
            fn claim_expiry(claim: &Self::Claim) -> i64 {
                claim.expires_at()
            }
            fn list_work_items(
                &mut self,
                scope: &Self::Scope,
            ) -> std::result::Result<Vec<WorkItem>, Error> {
                <$repo>::list_work_items(self, scope)
            }
            fn create_project(
                &mut self,
                scope: &Self::Scope,
                project: Project,
            ) -> std::result::Result<ProjectRecord, Error> {
                <$repo>::create_project(self, scope, project)
            }
            fn list_projects(
                &mut self,
                scope: &Self::Scope,
            ) -> std::result::Result<Vec<ProjectRecord>, Error> {
                <$repo>::list_projects(self, scope)
            }
            fn select_project(
                &mut self,
                scope: &Self::Scope,
                key: &str,
            ) -> std::result::Result<Self::ProjectScope, Error> {
                <$repo>::select_project(self, scope, key)
            }
            fn select_project_id(
                &mut self,
                scope: &Self::Scope,
                id: ProjectId,
            ) -> std::result::Result<Self::ProjectScope, Error> {
                <$repo>::select_project_id(self, scope, id)
            }
            fn create_project_issue(
                &mut self,
                scope: &Self::ProjectScope,
                title: &str,
                fields: ProjectIssueFields,
            ) -> std::result::Result<WorkItem, Error> {
                <$repo>::create_project_issue(self, scope, title, fields)
            }
            fn ready_project_issue(
                &mut self,
                scope: &Self::ProjectScope,
                id: WorkItemId,
                revision: i64,
            ) -> std::result::Result<WorkItem, Error> {
                <$repo>::ready_project_issue(self, scope, id, revision)
            }
            fn claim_work_item(
                &mut self,
                scope: &Self::Scope,
                id: WorkItemId,
                revision: i64,
                seconds: i64,
            ) -> std::result::Result<Self::Claim, Error> {
                <$repo>::claim_work_item(self, scope, id, revision, seconds)
            }
            fn submit_work(
                &mut self,
                scope: &Self::Scope,
                claim: &Self::Claim,
                summary: &str,
                evidence: &[WorkEvidence],
            ) -> std::result::Result<SubmissionId, Error> {
                <$repo>::submit_work(self, scope, claim, summary, evidence)
            }
            fn approve_work(
                &mut self,
                scope: &Self::Scope,
                id: WorkItemId,
                submission: SubmissionId,
                revision: i64,
                note: &str,
            ) -> std::result::Result<(), Error> {
                <$repo>::approve_work(self, scope, id, submission, revision, note)
            }
            fn work_history(
                &mut self,
                scope: &Self::Scope,
                id: WorkItemId,
            ) -> std::result::Result<Vec<WorkEvent>, Error> {
                <$repo>::work_history(self, scope, id)
            }
            fn read_work_submission(
                &mut self,
                scope: &Self::Scope,
                id: WorkItemId,
                submission: SubmissionId,
            ) -> std::result::Result<WorkSubmission, Error> {
                <$repo>::read_work_submission(self, scope, id, submission)
            }
            fn read_work_approval(
                &mut self,
                scope: &Self::Scope,
                id: WorkItemId,
                submission: SubmissionId,
            ) -> std::result::Result<WorkApproval, Error> {
                <$repo>::read_work_approval(self, scope, id, submission)
            }
        }
    };
}
backend!(
    Repository,
    WorkspaceScope,
    ProjectScope,
    WorkClaim,
    |scope: &WorkspaceScope| scope.actor.id()
);
#[cfg(feature = "postgres-preview")]
backend!(
    postgres_preview::PgRepository,
    postgres_preview::PgScope,
    postgres_preview::PgProjectScope,
    postgres_preview::PgClaim,
    |scope: &postgres_preview::PgScope| scope.actor_id()
);

/// Trusted in-process holder of an already verified scope and backend-specific
/// private claims. Neither credentials nor leases can be deserialized here.
/// A new selected scope has no claim objects from a prior one.
pub struct ScopedCompatibilityAdapter<B: PreviewBackend> {
    scope: B::Scope,
    claims: BTreeMap<String, B::Claim>,
}
/// Existing concrete SQLite compatibility adapter, preserving its call sites.
pub type CompatibilityAdapter = ScopedCompatibilityAdapter<Repository>;
#[cfg(feature = "postgres-preview")]
pub type PgCompatibilityAdapter = ScopedCompatibilityAdapter<postgres_preview::PgRepository>;

fn scoped_item(rows: Vec<WorkItem>, key: &str) -> Result<WorkItem> {
    let mut matching = rows.into_iter().filter(|row| row.key == key);
    let first = matching.next().ok_or(Error::Unavailable)?;
    // The current pilot allows project-local issue keys, while the legacy
    // command names only an issue key. Never guess if ambiguous.
    if matching.next().is_some() {
        return Err(Error::Unavailable.into());
    }
    Ok(first)
}

fn check_filter(filter: &IssueFilter) -> Result<()> {
    if filter.kind.is_some()
        || filter.priority.is_some()
        || filter.assignee.is_some()
        || filter.unassigned
        || filter.parent.is_some()
        || filter.sprint.is_some()
        || filter.label.is_some()
        || filter.text.is_some()
        || filter.actionable
        || filter.offset != 0
        || filter.limit.is_some()
    {
        return Err(CompatibilityError::Unsupported(
            "this issue filter, ordering or pagination",
        ));
    }
    if filter.state.is_some_and(|s| {
        !matches!(
            s,
            State::Backlog | State::Ready | State::InProgress | State::InReview
        )
    }) {
        return Err(CompatibilityError::Unsupported("this issue state filter"));
    }
    Ok(())
}

impl<B: PreviewBackend> ScopedCompatibilityAdapter<B> {
    pub fn new(scope: B::Scope) -> Self {
        Self {
            scope,
            claims: BTreeMap::new(),
        }
    }

    /// Selects only supported actual Command variants. All resource lookup
    /// starts from one already scoped list; the subsequent domain mutation
    /// or detail read rechecks the exact membership and issue/lease revision.
    pub fn execute(&mut self, db: &mut B, command: Command) -> Result<CompatibilityResponse> {
        // Also denies an old selected scope even for a command this small
        // adapter doesn't support. No product-global or unscoped fallback.
        let visible = db.list_work_items(&self.scope)?;
        match command {
            Command::ProjectCreate {
                key,
                name,
                description,
            } => {
                let project = db.create_project(
                    &self.scope,
                    Project {
                        key,
                        name,
                        description,
                    },
                )?;
                Ok(CompatibilityResponse::Project {
                    project: project.into(),
                })
            }
            Command::ProjectList {} => Ok(CompatibilityResponse::Projects {
                projects: db
                    .list_projects(&self.scope)?
                    .into_iter()
                    .map(ProjectProjection::from)
                    .collect(),
            }),
            Command::IssueCreate {
                project,
                kind,
                title,
                description,
                acceptance_criteria,
                assignee,
                parent,
                sprint,
                labels,
                estimate,
                priority,
                metadata,
            } => {
                if assignee.is_some()
                    || parent.is_some()
                    || sprint.is_some()
                    || kind == IssueKind::Subtask
                {
                    return Err(CompatibilityError::Unsupported(
                        "assignee, parent, sprint or subtask reference",
                    ));
                }
                let selected = db.select_project(&self.scope, &project)?;
                let issue = db.create_project_issue(
                    &selected,
                    &title,
                    ProjectIssueFields {
                        kind,
                        description,
                        acceptance_criteria,
                        labels,
                        estimate,
                        priority: priority.unwrap_or(Priority::Medium),
                        metadata,
                    },
                )?;
                Ok(CompatibilityResponse::Created {
                    issue: issue.into(),
                })
            }
            Command::IssueTransition {
                key,
                expected_revision,
                state,
                lease_token,
            } => {
                if state != State::Ready || lease_token.is_some() {
                    return Err(CompatibilityError::Unsupported(
                        "this issue transition or legacy lease token",
                    ));
                }
                let row = scoped_item(visible, &key)?;
                let id = row.project_id.ok_or(CompatibilityError::Unsupported(
                    "transition of generic fixture item",
                ))?;
                let project = db.select_project_id(&self.scope, id)?;
                let ready = db.ready_project_issue(&project, row.id, expected_revision)?;
                Ok(CompatibilityResponse::Transitioned {
                    issue: ready.into(),
                })
            }
            Command::IssueGet { key } => Ok(CompatibilityResponse::Issue {
                issue: scoped_item(visible, &key)?.into(),
            }),
            Command::IssueList { filter } => {
                check_filter(&filter)?;
                let items: Vec<_> = visible
                    .into_iter()
                    .filter(|row| {
                        filter.project.as_ref().is_none_or(|p| row.project == *p)
                            && filter.state.is_none_or(|s| state(row.state) == s)
                    })
                    .map(IssueProjection::from)
                    .collect();
                // Legacy default page is 100; no false parity with its
                // priority/board ordering or globally paged query.
                if items.len() > 100 {
                    return Err(CompatibilityError::Unsupported("paged issue lists"));
                }
                let total = items.len();
                Ok(CompatibilityResponse::List { items, total })
            }
            Command::IssueClaim {
                project,
                key,
                lease_seconds,
            } => {
                let key =
                    key.ok_or(CompatibilityError::Unsupported("automatic issue selection"))?;
                let seconds = lease_seconds.unwrap_or(900);
                if !(1..=3600).contains(&seconds) {
                    return Err(CompatibilityError::Unsupported("this lease duration"));
                }
                let mut item = scoped_item(visible, &key)?;
                if item.project != project {
                    return Err(Error::Unavailable.into());
                }
                let claim = db.claim_work_item(&self.scope, item.id, item.revision, seconds)?;
                item.state = WorkState::Claimed;
                item.revision = B::claim_revision(&claim);
                let lease_expires_at = B::claim_expiry(&claim);
                self.claims.insert(item.id.as_text(), claim);
                // Committed mutation receipt, not a separate post-commit read
                // that might fail after a successful claim.
                Ok(CompatibilityResponse::Claimed {
                    issue: item.into(),
                    lease_expires_at,
                })
            }
            Command::IssueSubmit {
                key,
                expected_revision,
                lease_token,
                summary,
                evidence,
                artifact,
            } => {
                // The legacy token is not a pilot lease generation. Never
                // ignore a provided token or an artifact the pilot cannot bind.
                if lease_token.is_some() || artifact.is_some() {
                    return Err(CompatibilityError::Unsupported(
                        "legacy lease tokens or submission artifacts",
                    ));
                }
                let mut item = scoped_item(visible, &key)?;
                let id = item.id.as_text();
                let claim = self.claims.get(&id).ok_or(Error::Unavailable)?;
                if B::claim_revision(claim) != expected_revision
                    || item.revision != expected_revision
                {
                    return Err(Error::Unavailable.into());
                }
                let work_evidence: Vec<_> = evidence
                    .iter()
                    .map(|entry| WorkEvidence {
                        reference: entry.reference.clone(),
                        summary: entry.summary.clone(),
                    })
                    .collect();
                let submission_id = db.submit_work(&self.scope, claim, &summary, &work_evidence)?;
                self.claims.remove(&id);
                // Domain checked the exact increment and committed the write.
                item.revision = expected_revision + 1;
                item.state = WorkState::InReview;
                item.submission = Some(submission_id);
                Ok(CompatibilityResponse::Submitted {
                    issue: item.into(),
                    submission: SubmissionProjection {
                        id: submission_id.as_text(),
                        actor: B::actor_id(&self.scope).as_text(),
                        revision: expected_revision + 1,
                        summary,
                        evidence,
                    },
                })
            }
            Command::IssueReview {
                key,
                expected_revision,
                submission_id,
                approved,
                note,
            } => {
                if !approved {
                    return Err(CompatibilityError::Unsupported(
                        "review rejection and reopen",
                    ));
                }
                let mut item = scoped_item(visible, &key)?;
                let submission = SubmissionId::parse(&submission_id)?;
                if item.revision != expected_revision || item.submission != Some(submission) {
                    return Err(Error::Unavailable.into());
                }
                db.approve_work(&self.scope, item.id, submission, expected_revision, &note)?;
                item.state = WorkState::Approved;
                item.revision = expected_revision + 1;
                Ok(CompatibilityResponse::Reviewed {
                    issue: item.into(),
                    review: ReviewProjection {
                        submission_id,
                        actor: B::actor_id(&self.scope).as_text(),
                        revision: expected_revision + 1,
                        approved: true,
                        note,
                        external_outcome_verified: false,
                    },
                })
            }
            Command::Events { key, after, limit } => {
                if after.is_some() || limit.is_some() {
                    return Err(CompatibilityError::Unsupported(
                        "legacy event cursors or pagination",
                    ));
                }
                let key = key.ok_or(CompatibilityError::Unsupported("global history"))?;
                let item = scoped_item(visible, &key)?;
                let rows = db.work_history(&self.scope, item.id)?;
                if rows.len() > 100 {
                    return Err(CompatibilityError::Unsupported("paged history"));
                }
                Ok(CompatibilityResponse::History {
                    issue_key: key,
                    items: rows
                        .into_iter()
                        .map(HistoryProjection::try_from)
                        .collect::<Result<_>>()?,
                })
            }
            _ => Err(CompatibilityError::Unsupported("this command")),
        }
    }

    /// Exact scoped stored submission readback, without inventing a legacy
    /// timestamp, snapshot, or artifact field.
    pub fn submission(
        &self,
        db: &mut B,
        key: &str,
        submission: &str,
    ) -> Result<SubmissionProjection> {
        let item = scoped_item(db.list_work_items(&self.scope)?, key)?;
        Ok(db
            .read_work_submission(&self.scope, item.id, SubmissionId::parse(submission)?)?
            .into())
    }

    /// Exact scoped stored approval readback, not an external outcome receipt.
    pub fn review(&self, db: &mut B, key: &str, submission: &str) -> Result<ReviewProjection> {
        let item = scoped_item(db.list_work_items(&self.scope)?, key)?;
        Ok(db
            .read_work_approval(&self.scope, item.id, SubmissionId::parse(submission)?)?
            .into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Store, model::Issue};
    use serde_json::{Value, json};
    use std::{os::unix::fs::PermissionsExt, path::PathBuf};

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        (dir, path.join("workspace-pilot.sqlite3"))
    }

    fn enroll(db: &mut Repository, kind: PrincipalKind, name: &str) -> AuthenticatedPrincipal {
        let (_, secret) = db.provision_principal(kind, name).unwrap();
        db.authenticate(secret.expose_secret()).unwrap()
    }

    fn command(json: Value) -> Command {
        serde_json::from_value(json).unwrap()
    }

    fn legacy(store: &mut Store, actor: &str, json: Value) -> Value {
        store.execute(actor, command(json)).unwrap()
    }

    fn projected(adapter: &mut CompatibilityAdapter, db: &mut Repository, json: Value) -> Value {
        serde_json::to_value(adapter.execute(db, command(json)).unwrap()).unwrap()
    }

    fn unavailable(result: Result<CompatibilityResponse>) {
        assert!(matches!(
            result,
            Err(CompatibilityError::Workspace(Error::Unavailable))
        ));
    }

    fn unsupported(result: Result<CompatibilityResponse>) {
        assert!(matches!(result, Err(CompatibilityError::Unsupported(_))));
    }

    fn compare_issue(pilot: &Value, legacy: &Issue, pilot_start: i64, legacy_start: i64) {
        assert_eq!(pilot["key"], legacy.key);
        assert_eq!(pilot["project"], legacy.project);
        assert_eq!(pilot["title"], legacy.title);
        assert_eq!(pilot["state"], serde_json::to_value(legacy.state).unwrap());
        assert_eq!(
            pilot["revision"].as_i64().unwrap() - pilot_start,
            legacy.revision - legacy_start
        );
        // Avoid claiming a full Issue schema, timestamps, or relationships.
        for unsupported in [
            "kind",
            "priority",
            "created_at",
            "updated_at",
            "lease",
            "description",
            "links",
        ] {
            assert!(pilot.get(unsupported).is_none(), "fake field {unsupported}");
        }
    }

    #[test]
    fn actual_legacy_commands_and_scoped_projection_agree_on_supported_lifecycle() {
        let (dir, path) = fixture();
        let mut db = Repository::create(&path).unwrap();
        let owner = enroll(&mut db, PrincipalKind::Human, "Owner");
        let worker = enroll(&mut db, PrincipalKind::Agent, "Worker");
        let reviewer = enroll(&mut db, PrincipalKind::Agent, "Reviewer");
        let w = db.create_workspace(&owner, "Team").unwrap();
        let owner_scope = db.select_scope(&owner, w).unwrap();
        db.share(&owner_scope, worker.id(), Role::Member).unwrap();
        db.share(&owner_scope, reviewer.id(), Role::Member).unwrap();
        let worker_scope = db.select_scope(&worker, w).unwrap();
        let reviewer_scope = db.select_scope(&reviewer, w).unwrap();
        let mut owner_adapter = CompatibilityAdapter::new(owner_scope.clone());
        let mut worker_adapter = CompatibilityAdapter::new(worker_scope);
        let mut reviewer_adapter = CompatibilityAdapter::new(reviewer_scope);
        db.create_work_item(&owner_scope, "RV", "RV-1", "Review evidence")
            .unwrap();

        // Real Workboard control, separate disposable legacy database. The
        // ordinary behavior starts in Backlog, then an explicit Ready step.
        let mut store = Store::open(dir.path().join("workboard.sqlite3")).unwrap();
        for actor in ["worker", "reviewer"] {
            legacy(
                &mut store,
                actor,
                json!({"op":"agent_register","id":actor,"name":actor}),
            );
        }
        legacy(
            &mut store,
            "worker",
            json!({"op":"project_create","key":"RV","name":"Review"}),
        );
        let initial = legacy(
            &mut store,
            "worker",
            json!({"op":"issue_create","project":"RV","kind":"task","title":"Review evidence"}),
        );
        let ready = legacy(
            &mut store,
            "worker",
            json!({"op":"issue_transition","key":"RV-1","expected_revision":initial["revision"],"state":"ready"}),
        );
        let legacy_get = legacy(&mut store, "worker", json!({"op":"issue_get","key":"RV-1"}));
        assert_eq!(legacy_get["issue"], ready);
        let legacy_ready: Issue = serde_json::from_value(legacy_get["issue"].clone()).unwrap();
        let pilot_ready = projected(
            &mut owner_adapter,
            &mut db,
            json!({"op":"issue_get","key":"RV-1"}),
        );
        compare_issue(
            &pilot_ready["issue"],
            &legacy_ready,
            1,
            legacy_ready.revision,
        );
        let filter = json!({"op":"issue_list","filter":{"project":"RV","state":"ready"}});
        let legacy_list = legacy(&mut store, "worker", filter.clone());
        let pilot_list = projected(&mut owner_adapter, &mut db, filter);
        assert_eq!(pilot_list["total"], legacy_list["total"]);
        assert_eq!(pilot_list["items"], json!([pilot_ready["issue"]]));
        let legacy_list_item: Issue =
            serde_json::from_value(legacy_list["items"][0].clone()).unwrap();
        compare_issue(
            &pilot_list["items"][0],
            &legacy_list_item,
            1,
            legacy_ready.revision,
        );

        let claim = json!({"op":"issue_claim","project":"RV","key":"RV-1","lease_seconds":120});
        let legacy_claim: Issue =
            serde_json::from_value(legacy(&mut store, "worker", claim.clone())["claimed"].clone())
                .unwrap();
        let pilot_claim = projected(&mut worker_adapter, &mut db, claim);
        compare_issue(
            &pilot_claim["issue"],
            &legacy_claim,
            1,
            legacy_ready.revision,
        );
        assert!(pilot_claim.get("lease_token").is_none());
        let legacy_lease = legacy_claim.lease.as_ref().unwrap();
        assert!(pilot_claim["lease_expires_at"].as_i64().unwrap() > 0);
        let evidence = json!([{"reference":"fixture:report","summary":"Reviewed output"}]);
        let mut submit = json!({"op":"issue_submit","key":"RV-1","expected_revision":legacy_claim.revision,
            "lease_token":legacy_lease.token,"summary":"Completed fixture","evidence":evidence});
        let legacy_submitted: Issue =
            serde_json::from_value(legacy(&mut store, "worker", submit.clone())).unwrap();
        submit["expected_revision"] = pilot_claim["issue"]["revision"].clone();
        submit.as_object_mut().unwrap().remove("lease_token"); // private held claim, not legacy token
        let pilot_submitted = projected(&mut worker_adapter, &mut db, submit);
        compare_issue(
            &pilot_submitted["issue"],
            &legacy_submitted,
            1,
            legacy_ready.revision,
        );
        let legacy_submission = legacy_submitted.submission.as_ref().unwrap();
        assert_eq!(
            pilot_submitted["submission"]["summary"],
            legacy_submission.summary
        );
        assert_eq!(
            pilot_submitted["submission"]["evidence"],
            serde_json::to_value(&legacy_submission.evidence).unwrap()
        );
        assert_eq!(
            pilot_submitted["submission"]["actor"],
            worker.id().as_text()
        );
        assert_eq!(legacy_submission.actor, "worker");
        assert!(pilot_submitted["submission"].get("at").is_none());
        assert!(
            pilot_submitted["submission"]
                .get("issue_snapshot")
                .is_none()
        );
        let sid = pilot_submitted["submission"]["id"].as_str().unwrap();
        assert_eq!(
            serde_json::to_value(reviewer_adapter.submission(&mut db, "RV-1", sid).unwrap())
                .unwrap(),
            pilot_submitted["submission"]
        );

        let mut review = json!({"op":"issue_review","key":"RV-1","expected_revision":legacy_submitted.revision,
            "submission_id":legacy_submission.id,"approved":true,"note":"Independent inspection"});
        let legacy_reviewed: Issue =
            serde_json::from_value(legacy(&mut store, "reviewer", review.clone())).unwrap();
        assert_eq!(legacy_reviewed.state, State::InReview);
        assert!(legacy_reviewed.review.as_ref().unwrap().approved);
        review["expected_revision"] = pilot_submitted["issue"]["revision"].clone();
        review["submission_id"] = json!(sid);
        let pilot_reviewed = projected(&mut reviewer_adapter, &mut db, review);
        compare_issue(
            &pilot_reviewed["issue"],
            &legacy_reviewed,
            1,
            legacy_ready.revision,
        );
        let legacy_review = legacy_reviewed.review.as_ref().unwrap();
        assert_eq!(pilot_reviewed["review"]["approved"], legacy_review.approved);
        assert_eq!(pilot_reviewed["review"]["note"], legacy_review.note);
        assert_eq!(
            pilot_reviewed["review"]["external_outcome_verified"],
            legacy_review.external_outcome_verified
        );
        assert_eq!(pilot_reviewed["review"]["actor"], reviewer.id().as_text());
        assert_eq!(legacy_review.actor, "reviewer");
        assert_eq!(pilot_reviewed["review"]["submission_id"], sid);
        assert_eq!(
            serde_json::to_value(owner_adapter.review(&mut db, "RV-1", sid).unwrap()).unwrap(),
            pilot_reviewed["review"]
        );
        let history = json!({"op":"events","key":"RV-1"});
        let legacy_events = legacy(&mut store, "worker", history.clone());
        let pilot_events = projected(&mut owner_adapter, &mut db, history);
        let legacy_actions: Vec<_> = legacy_events
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["action"].as_str().unwrap())
            .filter(|name| *name != "issue_transitioned")
            .collect();
        let pilot_actions: Vec<_> = pilot_events["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["action"].as_str().unwrap())
            .collect();
        assert_eq!(pilot_actions, legacy_actions);
        assert_eq!(
            pilot_actions,
            vec![
                "issue_created",
                "issue_claimed",
                "evidence_submitted",
                "review_recorded"
            ]
        );
        assert!(pilot_events["items"][0].get("id").is_none());
        assert!(pilot_events["items"][0].get("created_at").is_none());
        drop(db);
        let mut reopened = Repository::open(&path).unwrap();
        let readback = projected(
            &mut owner_adapter,
            &mut reopened,
            json!({"op":"issue_get","key":"RV-1"}),
        );
        assert_eq!(readback["issue"], pilot_reviewed["issue"]);
        assert_eq!(
            serde_json::to_value(owner_adapter.review(&mut reopened, "RV-1", sid).unwrap())
                .unwrap(),
            pilot_reviewed["review"]
        );
    }

    #[test]
    fn exact_scope_and_revision_refuse_foreign_or_unsupported_commands() {
        let (_dir, path) = fixture();
        let mut db = Repository::create(&path).unwrap();
        let a = enroll(&mut db, PrincipalKind::Human, "Owner");
        let b = enroll(&mut db, PrincipalKind::Human, "Owner");
        let worker = enroll(&mut db, PrincipalKind::Agent, "Worker");
        let reviewer = enroll(&mut db, PrincipalKind::Agent, "Reviewer");
        let x = db.create_workspace(&a, "Team").unwrap();
        let y = db.create_workspace(&b, "Team").unwrap();
        let ax = db.select_scope(&a, x).unwrap();
        let by = db.select_scope(&b, y).unwrap();
        db.share(&ax, worker.id(), Role::Member).unwrap();
        db.share(&ax, reviewer.id(), Role::Member).unwrap();
        let wx = db.select_scope(&worker, x).unwrap();
        let rx = db.select_scope(&reviewer, x).unwrap();
        let mut owner = CompatibilityAdapter::new(ax.clone());
        let mut foreign = CompatibilityAdapter::new(by.clone());
        let mut worker_adapter = CompatibilityAdapter::new(wx);
        let mut reviewer_adapter = CompatibilityAdapter::new(rx);
        db.create_work_item(&ax, "RV", "RV-1", "Local title")
            .unwrap();
        db.create_work_item(&by, "RV", "RV-1", "Foreign title")
            .unwrap();
        db.create_work_item(&by, "RV", "RV-2", "Foreign only")
            .unwrap();
        let get = json!({"op":"issue_get","key":"RV-1"});
        assert_eq!(
            projected(&mut owner, &mut db, get.clone())["issue"]["title"],
            "Local title"
        );
        assert_eq!(
            projected(&mut foreign, &mut db, get.clone())["issue"]["title"],
            "Foreign title"
        );
        assert_eq!(
            projected(&mut owner, &mut db, json!({"op":"issue_list"}))["total"],
            1
        );
        unavailable(owner.execute(&mut db, command(json!({"op":"issue_get","key":"RV-2"}))));
        unavailable(owner.execute(&mut db, command(json!({"op":"events","key":"RV-2"}))));
        unavailable(worker_adapter.execute(
            &mut db,
            command(json!({"op":"issue_claim","project":"RV","key":"RV-2"})),
        ));
        unsupported(owner.execute(
            &mut db,
            command(json!({"op":"issue_list","filter":{"kind":"task"}})),
        ));
        unsupported(owner.execute(
            &mut db,
            command(json!({"op":"issue_list","filter":{"offset":1}})),
        ));
        unsupported(owner.execute(
            &mut db,
            command(json!({"op":"events","key":"RV-1","after":1})),
        ));
        unsupported(
            worker_adapter.execute(&mut db, command(json!({"op":"issue_claim","project":"RV"}))),
        );
        unavailable(owner.execute(
            &mut db,
            command(
                json!({"op":"issue_create","project":"RV","kind":"task","title":"Not supported"}),
            ),
        ));
        let claim = projected(
            &mut worker_adapter,
            &mut db,
            json!({"op":"issue_claim","project":"RV","key":"RV-1","lease_seconds":120}),
        );
        assert_eq!(claim["issue"]["revision"], 2);
        let mut submit = json!({"op":"issue_submit","key":"RV-1","expected_revision":2,"summary":"Evidence","evidence":[{"reference":"fixture","summary":"Proof"}]});
        let mut with_token = submit.clone();
        with_token["lease_token"] = json!("legacy-token");
        unsupported(worker_adapter.execute(&mut db, command(with_token)));
        let mut with_artifact = submit.clone();
        with_artifact["artifact"] =
            json!({"version":1,"files":[{"path":"fixture.json","sha256":"a".repeat(64)}]});
        unsupported(worker_adapter.execute(&mut db, command(with_artifact)));
        let mut stale_revision = submit.clone();
        stale_revision["expected_revision"] = json!(1);
        unavailable(worker_adapter.execute(&mut db, command(stale_revision)));
        assert_eq!(
            projected(&mut owner, &mut db, get.clone())["issue"]["revision"],
            2
        );
        db.revoke(&ax, worker.id()).unwrap();
        db.share(&ax, worker.id(), Role::Member).unwrap();
        unavailable(worker_adapter.execute(&mut db, command(submit.clone())));
        unavailable(worker_adapter.execute(&mut db, command(json!({"op":"issue_list"}))));
        let mut fresh = CompatibilityAdapter::new(db.select_scope(&worker, x).unwrap());
        unavailable(fresh.execute(&mut db, command(submit.clone()))); // no inherited claim
        let claimed = projected(
            &mut fresh,
            &mut db,
            json!({"op":"issue_claim","project":"RV","key":"RV-1","lease_seconds":120}),
        );
        submit["expected_revision"] = claimed["issue"]["revision"].clone();
        let submitted = projected(&mut fresh, &mut db, submit);
        let sid = submitted["submission"]["id"].as_str().unwrap();
        let approval = json!({"op":"issue_review","key":"RV-1","expected_revision":submitted["issue"]["revision"],"submission_id":sid,"approved":true,"note":"Review"});
        let mut reject = approval.clone();
        reject["approved"] = json!(false);
        unsupported(reviewer_adapter.execute(&mut db, command(reject)));
        unavailable(fresh.execute(&mut db, command(approval.clone())));
        let mut wrong = approval.clone();
        wrong["submission_id"] = json!(Uuid::new_v4().to_string());
        unavailable(reviewer_adapter.execute(&mut db, command(wrong)));
        db.revoke(&ax, reviewer.id()).unwrap();
        db.share(&ax, reviewer.id(), Role::Member).unwrap();
        unavailable(reviewer_adapter.execute(&mut db, command(approval.clone())));
        let mut refreshed_reviewer =
            CompatibilityAdapter::new(db.select_scope(&reviewer, x).unwrap());
        let mut outdated = approval.clone();
        outdated["expected_revision"] = json!(1);
        unavailable(refreshed_reviewer.execute(&mut db, command(outdated)));
        let approved = projected(&mut refreshed_reviewer, &mut db, approval.clone());
        assert_eq!(approved["issue"]["state"], "in_review");
        assert_eq!(approved["issue"]["review_approved"], true);
        unavailable(refreshed_reviewer.execute(&mut db, command(approval)));
        assert!(matches!(
            foreign.submission(&mut db, "RV-1", sid),
            Err(CompatibilityError::Workspace(Error::Unavailable))
        ));
        assert!(matches!(
            foreign.review(&mut db, "RV-1", sid),
            Err(CompatibilityError::Workspace(Error::Unavailable))
        ));
        // An identical key in two projects inside a workspace must not pick a
        // random item through the legacy key-only command surface.
        db.create_work_item(&ax, "OTHER", "RV-1", "Ambiguous local key")
            .unwrap();
        unavailable(owner.execute(&mut db, command(get)));
        unavailable(fresh.execute(
            &mut db,
            command(json!({"op":"issue_claim","project":"OTHER","key":"RV-1"})),
        ));
        assert_eq!(
            projected(&mut owner, &mut db, json!({"op":"issue_list"}))["total"],
            2
        );
    }
}

#[cfg(all(test, feature = "postgres-preview"))]
pub(super) mod cross_engine_fixture;
