//! Internal, separately scoped issue lifecycle. No production transport calls
//! these methods. Every mutation holds one immediate SQLite transaction.
use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

opaque_id!(WorkItemId);
opaque_id!(SubmissionId);
impl WorkItemId {
    pub(super) fn new_project_item() -> Self {
        Self::new()
    }
}

pub(super) const DOMAIN_SCHEMA: &str = "
CREATE TABLE work_items (
 workspace_id TEXT NOT NULL REFERENCES workspaces(id),
 id TEXT NOT NULL,
 project TEXT NOT NULL, issue_key TEXT NOT NULL, title TEXT NOT NULL,
 state TEXT NOT NULL CHECK(state IN ('backlog','ready','claimed','in_review','approved')),
 revision INTEGER NOT NULL CHECK(typeof(revision)='integer' AND revision>0),
 project_id TEXT, issue_fields TEXT,
 CHECK((project_id IS NULL AND issue_fields IS NULL AND state!='backlog') OR
       (project_id IS NOT NULL AND issue_fields IS NOT NULL)),
 PRIMARY KEY(workspace_id,id), UNIQUE(workspace_id,project,issue_key),
 FOREIGN KEY(workspace_id,project_id,project) REFERENCES project_catalog(workspace_id,id,project_key)
);
CREATE TABLE work_claims (
 workspace_id TEXT NOT NULL, item_id TEXT NOT NULL,
 principal_id TEXT NOT NULL,
 membership_revision INTEGER NOT NULL CHECK(typeof(membership_revision)='integer' AND membership_revision>0),
 generation TEXT NOT NULL, expires_at INTEGER NOT NULL,
 PRIMARY KEY(workspace_id,item_id),
 FOREIGN KEY(workspace_id,item_id) REFERENCES work_items(workspace_id,id),
 FOREIGN KEY(workspace_id,principal_id) REFERENCES memberships(workspace_id,principal_id)
);
CREATE TABLE work_submissions (
 workspace_id TEXT NOT NULL, item_id TEXT NOT NULL, id TEXT NOT NULL,
 principal_id TEXT NOT NULL, membership_revision INTEGER NOT NULL,
 revision INTEGER NOT NULL, summary TEXT NOT NULL, evidence TEXT NOT NULL,
 PRIMARY KEY(workspace_id,item_id,id), UNIQUE(workspace_id,item_id),
 FOREIGN KEY(workspace_id,item_id) REFERENCES work_items(workspace_id,id),
 FOREIGN KEY(workspace_id,principal_id) REFERENCES memberships(workspace_id,principal_id)
);
CREATE TABLE work_approvals (
 workspace_id TEXT NOT NULL, item_id TEXT NOT NULL, submission_id TEXT NOT NULL,
 reviewer_id TEXT NOT NULL, membership_revision INTEGER NOT NULL,
 revision INTEGER NOT NULL, note TEXT NOT NULL,
 PRIMARY KEY(workspace_id,item_id,submission_id),
 FOREIGN KEY(workspace_id,item_id,submission_id) REFERENCES work_submissions(workspace_id,item_id,id),
 FOREIGN KEY(workspace_id,reviewer_id) REFERENCES memberships(workspace_id,principal_id)
);
CREATE TABLE work_history (
 workspace_id TEXT NOT NULL, item_id TEXT NOT NULL, revision INTEGER NOT NULL,
 principal_id TEXT NOT NULL, membership_revision INTEGER NOT NULL,
 event TEXT NOT NULL CHECK(event IN ('created','ready','claimed','renewed','submitted','approved')),
 PRIMARY KEY(workspace_id,item_id,revision),
 FOREIGN KEY(workspace_id,item_id) REFERENCES work_items(workspace_id,id),
 FOREIGN KEY(workspace_id,principal_id) REFERENCES memberships(workspace_id,principal_id)
);
";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkState {
    Backlog,
    Ready,
    Claimed,
    InReview,
    Approved,
}

impl WorkState {
    fn parse(value: &str) -> Result<Self, Error> {
        match value {
            "backlog" => Ok(Self::Backlog),
            "ready" => Ok(Self::Ready),
            "claimed" => Ok(Self::Claimed),
            "in_review" => Ok(Self::InReview),
            "approved" => Ok(Self::Approved),
            _ => Err(Error::InvalidStore),
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct WorkItem {
    pub id: WorkItemId,
    pub project: String,
    pub key: String,
    pub title: String,
    pub state: WorkState,
    pub revision: i64,
    pub submission: Option<SubmissionId>,
    pub project_id: Option<ProjectId>,
    pub fields: Option<ProjectIssueFields>,
}

/// Opaque internal lease proof. The generation is kept private, never returned
/// by a board read or serialized. It is no substitute for the verified scope.
pub struct WorkClaim {
    workspace: WorkspaceId,
    item: WorkItemId,
    generation: Uuid,
    revision: i64,
    expires_at: i64,
}

impl WorkClaim {
    pub fn item(&self) -> WorkItemId {
        self.item
    }
    pub fn revision(&self) -> i64 {
        self.revision
    }
    pub fn expires_at(&self) -> i64 {
        self.expires_at
    }
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkEvidence {
    pub reference: String,
    pub summary: String,
}

#[derive(Debug, Eq, PartialEq)]
pub struct WorkSubmission {
    pub id: SubmissionId,
    pub worker: PrincipalId,
    pub revision: i64,
    pub summary: String,
    pub evidence: Vec<WorkEvidence>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct WorkApproval {
    pub submission: SubmissionId,
    pub reviewer: PrincipalId,
    pub revision: i64,
    pub note: String,
}

#[derive(Debug, Eq, PartialEq)]
pub struct WorkEvent {
    pub revision: i64,
    pub actor: PrincipalId,
    pub membership_revision: i64,
    pub event: String,
}

pub(super) type ItemRow = (
    String,
    String,
    String,
    String,
    String,
    i64,
    Option<String>,
    Option<String>,
    Option<String>,
);

pub(super) fn item_from_row(row: ItemRow) -> Result<WorkItem, Error> {
    let (id, project, key, title, state, revision, submission, project_id, fields) = row;
    let project_id = project_id
        .map(|id| ProjectId::parse(&id).map_err(|_| Error::InvalidStore))
        .transpose()?;
    let fields = fields
        .map(|encoded| serde_json::from_str(&encoded).map_err(|_| Error::InvalidStore))
        .transpose()?;
    if project_id.is_some() != fields.is_some() {
        return Err(Error::InvalidStore);
    }
    Ok(WorkItem {
        id: WorkItemId::parse(&id).map_err(|_| Error::InvalidStore)?,
        project,
        key,
        title,
        state: WorkState::parse(&state)?,
        revision,
        submission: submission
            .map(|id| SubmissionId::parse(&id).map_err(|_| Error::InvalidStore))
            .transpose()?,
        project_id,
        fields,
    })
}

fn item_sql_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ItemRow> {
    Ok((
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
        r.get(6)?,
        r.get(7)?,
        r.get(8)?,
    ))
}

pub(super) fn item_row(
    tx: &Connection,
    workspace: WorkspaceId,
    item: WorkItemId,
) -> Result<WorkItem, Error> {
    constrained_item_row(tx, workspace, item, None)
}

pub(super) fn project_item_row(
    tx: &Connection,
    workspace: WorkspaceId,
    item: WorkItemId,
    project: ProjectId,
) -> Result<WorkItem, Error> {
    constrained_item_row(tx, workspace, item, Some(project))
}

fn constrained_item_row(
    tx: &Connection,
    workspace: WorkspaceId,
    item: WorkItemId,
    project: Option<ProjectId>,
) -> Result<WorkItem, Error> {
    let row = tx.query_row(
        "SELECT i.id,i.project,i.issue_key,i.title,i.state,i.revision,s.id,i.project_id,i.issue_fields FROM work_items i
         LEFT JOIN work_submissions s ON s.workspace_id=i.workspace_id AND s.item_id=i.id
         WHERE i.workspace_id=?1 AND i.id=?2 AND (?3 IS NULL OR i.project_id=?3)",
        params![workspace.as_text(),item.as_text(),project.map(ProjectId::as_text)], item_sql_row,
    ).optional()?.ok_or(Error::Unavailable)?;
    item_from_row(row)
}

pub(super) fn list_rows(
    tx: &Connection,
    workspace: WorkspaceId,
    project: Option<ProjectId>,
) -> Result<Vec<WorkItem>, Error> {
    let rows = {
        let mut stmt=tx.prepare("SELECT i.id,i.project,i.issue_key,i.title,i.state,i.revision,s.id,i.project_id,i.issue_fields FROM work_items i
            LEFT JOIN work_submissions s ON s.workspace_id=i.workspace_id AND s.item_id=i.id
            WHERE i.workspace_id=?1 AND (?2 IS NULL OR i.project_id=?2) ORDER BY i.id")?;
        stmt.query_map(
            params![workspace.as_text(), project.map(ProjectId::as_text)],
            item_sql_row,
        )?
        .collect::<Result<Vec<_>, _>>()?
    };
    rows.into_iter().map(item_from_row).collect()
}

fn exact_revision(current: &WorkItem, expected: i64) -> Result<(), Error> {
    if current.revision == expected {
        Ok(())
    } else {
        Err(Error::Unavailable)
    }
}

pub(super) fn advance(
    tx: &Connection,
    scope: &WorkspaceScope,
    item: WorkItemId,
    expected: i64,
    state: &str,
    event: &str,
) -> Result<i64, Error> {
    let next = expected.checked_add(1).ok_or(Error::Storage)?;
    let changed = tx.execute(
        "UPDATE work_items SET state=?1,revision=?2 WHERE workspace_id=?3 AND id=?4 AND revision=?5",
        params![state,next,scope.workspace.as_text(),item.as_text(),expected],
    )?;
    if changed != 1 {
        return Err(Error::Unavailable);
    }
    append_event(tx, scope, item, next, event)?;
    Ok(next)
}

pub(super) fn append_event(
    tx: &Connection,
    scope: &WorkspaceScope,
    item: WorkItemId,
    revision: i64,
    event: &str,
) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO work_history(workspace_id,item_id,revision,principal_id,membership_revision,event)
         VALUES(?1,?2,?3,?4,?5,?6)",
        params![scope.workspace.as_text(),item.as_text(),revision,scope.actor.id.as_text(),scope.revision,event],
    )?;
    Ok(())
}

fn current_member(
    tx: &Connection,
    workspace: WorkspaceId,
    principal: &str,
    revision: i64,
) -> Result<bool, Error> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM memberships WHERE workspace_id=?1 AND principal_id=?2
         AND revision=?3 AND active=1 AND role IN ('owner','member'))",
        params![workspace.as_text(), principal, revision],
        |r| r.get(0),
    )?)
}

fn require_agent(tx: &Connection, scope: &WorkspaceScope) -> Result<(), Error> {
    let agent: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM principals WHERE id=?1 AND kind='agent')",
        [scope.actor.id.as_text()],
        |r| r.get(0),
    )?;
    if agent {
        Ok(())
    } else {
        Err(Error::Unavailable)
    }
}

fn now() -> Result<i64, Error> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Storage)?
        .as_secs();
    i64::try_from(seconds).map_err(|_| Error::Storage)
}

fn expiry(at: i64, seconds: i64) -> Result<i64, Error> {
    if !(1..=3600).contains(&seconds) {
        return Err(Error::InvalidValue);
    }
    at.checked_add(seconds).ok_or(Error::Storage)
}

fn check_claim(
    tx: &Connection,
    scope: &WorkspaceScope,
    claim: &WorkClaim,
    at: i64,
) -> Result<(), Error> {
    if claim.workspace != scope.workspace || claim.expires_at <= at {
        return Err(Error::Unavailable);
    }
    let item = item_row(tx, scope.workspace, claim.item)?;
    exact_revision(&item, claim.revision)?;
    if item.state != WorkState::Claimed {
        return Err(Error::Unavailable);
    }
    let valid: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM work_claims WHERE workspace_id=?1 AND item_id=?2
         AND principal_id=?3 AND membership_revision=?4 AND generation=?5 AND expires_at=?6 AND expires_at>?7)",
        params![scope.workspace.as_text(),claim.item.as_text(),scope.actor.id.as_text(),scope.revision,
            claim.generation.to_string(),claim.expires_at,at], |r|r.get(0),
    )?;
    if valid {
        Ok(())
    } else {
        Err(Error::Unavailable)
    }
}

impl Repository {
    pub fn create_work_item(
        &mut self,
        scope: &WorkspaceScope,
        project: &str,
        key: &str,
        title: &str,
    ) -> Result<WorkItemId, Error> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        authorize(&tx, scope, Action::Write)?;
        let (project, key, title) = (value(project)?, value(key)?, value(title)?);
        let catalogued: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM project_catalog WHERE workspace_id=?1
              AND (project_key=?2 OR substr(?3,1,length(project_key)+1)=project_key||'-'))",
            params![scope.workspace.as_text(), project, key],
            |r| r.get(0),
        )?;
        if catalogued {
            return Err(Error::Unavailable);
        }
        let id = WorkItemId::new();
        let inserted=tx.execute(
            "INSERT INTO work_items(workspace_id,id,project,issue_key,title,state,revision)
             VALUES(?1,?2,?3,?4,?5,'ready',1) ON CONFLICT(workspace_id,project,issue_key) DO NOTHING",
            params![scope.workspace.as_text(),id.as_text(),project,key,title],
        )?;
        if inserted != 1 {
            return Err(Error::Unavailable);
        }
        append_event(&tx, scope, id, 1, "created")?;
        tx.commit()?;
        Ok(id)
    }

    pub fn read_work_item(
        &mut self,
        scope: &WorkspaceScope,
        item: WorkItemId,
    ) -> Result<WorkItem, Error> {
        let tx = self.conn.transaction()?;
        authorize(&tx, scope, Action::Read)?;
        let row = item_row(&tx, scope.workspace, item)?;
        tx.commit()?;
        Ok(row)
    }

    pub fn list_work_items(&mut self, scope: &WorkspaceScope) -> Result<Vec<WorkItem>, Error> {
        let tx = self.conn.transaction()?;
        authorize(&tx, scope, Action::Read)?;
        let items = list_rows(&tx, scope.workspace, None)?;
        tx.commit()?;
        Ok(items)
    }

    /// Only an enrolled agent can acquire a ready, expired or stale claim.
    /// The expiry clock is host-local and never supplied by a request.
    pub fn claim_work_item(
        &mut self,
        scope: &WorkspaceScope,
        item: WorkItemId,
        expected_revision: i64,
        seconds: i64,
    ) -> Result<WorkClaim, Error> {
        self.claim_at(scope, item, expected_revision, seconds, None)
    }

    // The optional clock is private to this module's disposable fixtures.
    fn claim_at(
        &mut self,
        scope: &WorkspaceScope,
        item: WorkItemId,
        expected_revision: i64,
        seconds: i64,
        fixture_clock: Option<i64>,
    ) -> Result<WorkClaim, Error> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        authorize(&tx, scope, Action::Write)?;
        require_agent(&tx, scope)?;
        let at = match fixture_clock {
            Some(at) => at,
            None => now()?,
        };
        let expires_at = expiry(at, seconds)?;
        let current = item_row(&tx, scope.workspace, item)?;
        exact_revision(&current, expected_revision)?;
        if current
            .fields
            .as_ref()
            .is_some_and(|fields| fields.kind == crate::model::IssueKind::Epic)
        {
            return Err(Error::Unavailable);
        }
        match current.state {
            WorkState::Ready => {}
            WorkState::Claimed => {
                let (worker,rev,expires):(String,i64,i64)=tx.query_row(
                    "SELECT principal_id,membership_revision,expires_at FROM work_claims WHERE workspace_id=?1 AND item_id=?2",
                    params![scope.workspace.as_text(),item.as_text()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
                ).optional()?.ok_or(Error::InvalidStore)?;
                if expires > at && current_member(&tx, scope.workspace, &worker, rev)? {
                    return Err(Error::Unavailable);
                }
                tx.execute(
                    "DELETE FROM work_claims WHERE workspace_id=?1 AND item_id=?2",
                    params![scope.workspace.as_text(), item.as_text()],
                )?;
            }
            _ => return Err(Error::Unavailable),
        }
        let generation = Uuid::new_v4();
        let revision = advance(&tx, scope, item, expected_revision, "claimed", "claimed")?;
        tx.execute(
            "INSERT INTO work_claims(workspace_id,item_id,principal_id,membership_revision,generation,expires_at)
             VALUES(?1,?2,?3,?4,?5,?6)",
            params![scope.workspace.as_text(),item.as_text(),scope.actor.id.as_text(),scope.revision,generation.to_string(),expires_at],
        )?;
        tx.commit()?;
        Ok(WorkClaim {
            workspace: scope.workspace,
            item,
            generation,
            revision,
            expires_at,
        })
    }

    pub fn renew_work_claim(
        &mut self,
        scope: &WorkspaceScope,
        claim: &WorkClaim,
        seconds: i64,
    ) -> Result<WorkClaim, Error> {
        self.renew_at(scope, claim, seconds, None)
    }

    fn renew_at(
        &mut self,
        scope: &WorkspaceScope,
        claim: &WorkClaim,
        seconds: i64,
        fixture_clock: Option<i64>,
    ) -> Result<WorkClaim, Error> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        authorize(&tx, scope, Action::Write)?;
        let at = match fixture_clock {
            Some(at) => at,
            None => now()?,
        };
        check_claim(&tx, scope, claim, at)?;
        let expires_at = expiry(at, seconds)?;
        let revision = advance(&tx, scope, claim.item, claim.revision, "claimed", "renewed")?;
        tx.execute(
            "UPDATE work_claims SET expires_at=?1 WHERE workspace_id=?2 AND item_id=?3",
            params![expires_at, scope.workspace.as_text(), claim.item.as_text()],
        )?;
        tx.commit()?;
        Ok(WorkClaim {
            workspace: scope.workspace,
            item: claim.item,
            generation: claim.generation,
            revision,
            expires_at,
        })
    }

    pub fn submit_work(
        &mut self,
        scope: &WorkspaceScope,
        claim: &WorkClaim,
        summary: &str,
        evidence: &[WorkEvidence],
    ) -> Result<SubmissionId, Error> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        authorize(&tx, scope, Action::Write)?;
        check_claim(&tx, scope, claim, now()?)?;
        let summary = value(summary)?;
        if evidence.is_empty() || evidence.len() > 64 {
            return Err(Error::InvalidValue);
        }
        for entry in evidence {
            value(&entry.reference)?;
            value(&entry.summary)?;
        }
        let evidence = serde_json::to_string(evidence).map_err(|_| Error::Storage)?;
        let id = SubmissionId::new();
        let revision = advance(
            &tx,
            scope,
            claim.item,
            claim.revision,
            "in_review",
            "submitted",
        )?;
        tx.execute(
            "INSERT INTO work_submissions(workspace_id,item_id,id,principal_id,membership_revision,revision,summary,evidence)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            params![scope.workspace.as_text(),claim.item.as_text(),id.as_text(),scope.actor.id.as_text(),scope.revision,revision,summary,evidence],
        )?;
        tx.execute(
            "DELETE FROM work_claims WHERE workspace_id=?1 AND item_id=?2",
            params![scope.workspace.as_text(), claim.item.as_text()],
        )?;
        tx.commit()?;
        Ok(id)
    }

    pub fn read_work_submission(
        &mut self,
        scope: &WorkspaceScope,
        item: WorkItemId,
        submission: SubmissionId,
    ) -> Result<WorkSubmission, Error> {
        let tx = self.conn.transaction()?;
        authorize(&tx, scope, Action::Read)?;
        let (worker, revision, summary, evidence): (String, i64, String, String) = tx
            .query_row(
                "SELECT principal_id,revision,summary,evidence FROM work_submissions
             WHERE workspace_id=?1 AND item_id=?2 AND id=?3",
                params![
                    scope.workspace.as_text(),
                    item.as_text(),
                    submission.as_text()
                ],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?
            .ok_or(Error::Unavailable)?;
        let worker = PrincipalId::parse(&worker).map_err(|_| Error::InvalidStore)?;
        let evidence = serde_json::from_str(&evidence).map_err(|_| Error::InvalidStore)?;
        tx.commit()?;
        Ok(WorkSubmission {
            id: submission,
            worker,
            revision,
            summary,
            evidence,
        })
    }

    /// Records an independent approval of this exact submission and revision.
    /// It does not verify external effects or mark the real Workboard done.
    pub fn approve_work(
        &mut self,
        scope: &WorkspaceScope,
        item: WorkItemId,
        submission: SubmissionId,
        expected_revision: i64,
        note: &str,
    ) -> Result<(), Error> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        authorize(&tx, scope, Action::Write)?;
        let current = item_row(&tx, scope.workspace, item)?;
        exact_revision(&current, expected_revision)?;
        if current.state != WorkState::InReview {
            return Err(Error::Unavailable);
        }
        let (worker, worker_rev, submitted_rev): (String, i64, i64) = tx
            .query_row(
                "SELECT principal_id,membership_revision,revision FROM work_submissions
             WHERE workspace_id=?1 AND item_id=?2 AND id=?3",
                params![
                    scope.workspace.as_text(),
                    item.as_text(),
                    submission.as_text()
                ],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?
            .ok_or(Error::Unavailable)?;
        if submitted_rev != expected_revision
            || worker == scope.actor.id.as_text()
            || !current_member(&tx, scope.workspace, &worker, worker_rev)?
        {
            return Err(Error::Unavailable);
        }
        let note = value(note)?;
        let revision = advance(&tx, scope, item, expected_revision, "approved", "approved")?;
        tx.execute(
            "INSERT INTO work_approvals(workspace_id,item_id,submission_id,reviewer_id,membership_revision,revision,note)
             VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![scope.workspace.as_text(),item.as_text(),submission.as_text(),scope.actor.id.as_text(),scope.revision,revision,note],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn read_work_approval(
        &mut self,
        scope: &WorkspaceScope,
        item: WorkItemId,
        submission: SubmissionId,
    ) -> Result<WorkApproval, Error> {
        let tx = self.conn.transaction()?;
        authorize(&tx, scope, Action::Read)?;
        let (reviewer,revision,note):(String,i64,String)=tx.query_row(
            "SELECT reviewer_id,revision,note FROM work_approvals WHERE workspace_id=?1 AND item_id=?2 AND submission_id=?3",
            params![scope.workspace.as_text(),item.as_text(),submission.as_text()],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
        ).optional()?.ok_or(Error::Unavailable)?;
        let reviewer = PrincipalId::parse(&reviewer).map_err(|_| Error::InvalidStore)?;
        tx.commit()?;
        Ok(WorkApproval {
            submission,
            reviewer,
            revision,
            note,
        })
    }

    pub fn work_history(
        &mut self,
        scope: &WorkspaceScope,
        item: WorkItemId,
    ) -> Result<Vec<WorkEvent>, Error> {
        let tx = self.conn.transaction()?;
        authorize(&tx, scope, Action::Read)?;
        item_row(&tx, scope.workspace, item)?;
        let rows = {
            let mut stmt=tx.prepare(
                "SELECT revision,principal_id,membership_revision,event FROM work_history WHERE workspace_id=?1 AND item_id=?2 ORDER BY revision")?;
            stmt.query_map(params![scope.workspace.as_text(), item.as_text()], |r| {
                Ok((r.get(0)?, r.get::<_, String>(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<Result<Vec<_>, _>>()?
        };
        let result = rows
            .into_iter()
            .map(|(revision, actor, membership_revision, event)| {
                Ok(WorkEvent {
                    revision,
                    actor: PrincipalId::parse(&actor).map_err(|_| Error::InvalidStore)?,
                    membership_revision,
                    event,
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        tx.commit()?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        os::unix::fs::PermissionsExt,
        path::PathBuf,
        sync::{Arc, Barrier},
    };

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
    fn denied<T>(result: Result<T, Error>) {
        assert!(matches!(result, Err(Error::Unavailable)));
    }
    fn evidence() -> Vec<WorkEvidence> {
        vec![WorkEvidence {
            reference: "fixture/result".into(),
            summary: "Actual disposable proof".into(),
        }]
    }

    #[test]
    fn scoped_issue_claim_submission_and_approval_survive_reopen() {
        let (_dir, path) = fixture();
        let mut db = Repository::create(&path).unwrap();
        let a = enroll(&mut db, PrincipalKind::Human, "Sam");
        let b = enroll(&mut db, PrincipalKind::Human, "Sam");
        let worker = enroll(&mut db, PrincipalKind::Agent, "Worker");
        let other_agent = enroll(&mut db, PrincipalKind::Agent, "Worker");
        let reviewer = enroll(&mut db, PrincipalKind::Human, "Reviewer");
        let x = db.create_workspace(&a, "Same").unwrap();
        let y = db.create_workspace(&b, "Same").unwrap();
        let ax = db.select_scope(&a, x).unwrap();
        let by = db.select_scope(&b, y).unwrap();
        let item = db
            .create_work_item(&ax, "Team", "ISSUE-1", "Same task")
            .unwrap();
        let foreign = db
            .create_work_item(&by, "Team", "ISSUE-1", "Same task")
            .unwrap();
        assert_ne!(item, foreign);
        denied(db.create_work_item(&ax, "Team", "ISSUE-1", "Duplicate"));
        assert_eq!(db.list_work_items(&ax).unwrap().len(), 1);
        assert_eq!(db.list_work_items(&by).unwrap().len(), 1);
        denied(db.read_work_item(&ax, foreign));
        denied(db.work_history(&by, item));
        denied(db.claim_work_item(&ax, item, 1, 60)); // humans do not claim agent leases
        db.share(&ax, worker.id(), Role::Member).unwrap();
        db.share(&by, other_agent.id(), Role::Member).unwrap();
        db.share(&ax, reviewer.id(), Role::Viewer).unwrap();
        let wx = db.select_scope(&worker, x).unwrap();
        let oy = db.select_scope(&other_agent, y).unwrap();
        let viewer = db.select_scope(&reviewer, x).unwrap();
        assert_eq!(
            db.read_work_item(&viewer, item).unwrap().state,
            WorkState::Ready
        );
        denied(db.claim_work_item(&oy, item, 1, 60));
        denied(db.claim_work_item(&viewer, item, 1, 60));
        let claim = db.claim_work_item(&wx, item, 1, 60).unwrap();
        assert_eq!(claim.item(), item);
        assert_eq!(claim.revision(), 2);
        denied(db.claim_work_item(&wx, item, 2, 60)); // no second live lease
        denied(db.renew_work_claim(&oy, &claim, 60));
        let renewed = db.renew_work_claim(&wx, &claim, 90).unwrap();
        assert_eq!(renewed.revision(), 3);
        denied(db.renew_work_claim(&wx, &claim, 60));
        denied(db.submit_work(&wx, &claim, "stale", &evidence()));
        assert!(matches!(
            db.submit_work(&wx, &renewed, "empty", &[]),
            Err(Error::InvalidValue)
        ));
        assert_eq!(db.read_work_item(&wx, item).unwrap().revision, 3);
        let submission = db
            .submit_work(&wx, &renewed, "Work complete", &evidence())
            .unwrap();
        let current = db.read_work_item(&viewer, item).unwrap();
        assert_eq!(current.state, WorkState::InReview);
        assert_eq!(current.revision, 4);
        assert_eq!(current.submission, Some(submission));
        let record = db.read_work_submission(&viewer, item, submission).unwrap();
        assert_eq!(record.worker, worker.id());
        assert_eq!(record.evidence, evidence());
        denied(db.read_work_submission(&by, item, submission));
        denied(db.approve_work(&wx, item, submission, 4, "Self review"));
        denied(db.approve_work(&viewer, item, submission, 4, "Viewer"));
        db.share(&ax, reviewer.id(), Role::Member).unwrap();
        let reviewer_x = db.select_scope(&reviewer, x).unwrap();
        denied(db.approve_work(
            &reviewer_x,
            item,
            SubmissionId::new(),
            4,
            "Wrong submission",
        ));
        denied(db.approve_work(&reviewer_x, item, submission, 3, "Old issue revision"));
        db.revoke(&ax, reviewer.id()).unwrap();
        db.share(&ax, reviewer.id(), Role::Member).unwrap();
        let mut reopened = Repository::open(&path).unwrap();
        denied(reopened.approve_work(&reviewer_x, item, submission, 4, "Stale queued approval"));
        let fresh = reopened.select_scope(&reviewer, x).unwrap();
        reopened
            .approve_work(&fresh, item, submission, 4, "Independent review")
            .unwrap();
        denied(db.approve_work(&ax, item, submission, 4, "Repeated approval"));
        let approved = db.read_work_item(&ax, item).unwrap();
        assert_eq!(approved.state, WorkState::Approved);
        assert_eq!(approved.revision, 5);
        let approval = db.read_work_approval(&ax, item, submission).unwrap();
        assert_eq!(approval.reviewer, reviewer.id());
        assert_eq!(approval.revision, 5);
        assert_eq!(approval.note, "Independent review");
        denied(db.read_work_approval(&by, item, submission));
        let history = db.work_history(&ax, item).unwrap();
        assert_eq!(
            history.iter().map(|e| e.event.as_str()).collect::<Vec<_>>(),
            vec!["created", "claimed", "renewed", "submitted", "approved"]
        );
        assert_eq!(
            history.iter().map(|e| e.revision).collect::<Vec<_>>(),
            vec![1, 2, 3, 4, 5]
        );
        assert_eq!(history[4].membership_revision, fresh.revision);
        assert_eq!(db.work_history(&by, foreign).unwrap().len(), 1);
        drop(db);
        drop(reopened);
        let mut db = Repository::open(&path).unwrap();
        assert_eq!(db.read_work_item(&ax, item).unwrap(), approved);
        assert_eq!(
            db.read_work_submission(&ax, item, submission).unwrap(),
            record
        );
        assert_eq!(
            db.read_work_approval(&ax, item, submission).unwrap(),
            approval
        );
        assert_eq!(db.work_history(&ax, item).unwrap(), history);
        denied(db.read_work_item(&reviewer_x, item));
    }

    #[test]
    fn one_concurrent_claim_wins_and_revoked_generation_never_revives() {
        let (_dir, path) = fixture();
        let mut db = Repository::create(&path).unwrap();
        let owner = enroll(&mut db, PrincipalKind::Human, "Owner");
        let a = enroll(&mut db, PrincipalKind::Agent, "Agent");
        let b = enroll(&mut db, PrincipalKind::Agent, "Agent");
        let x = db.create_workspace(&owner, "Same").unwrap();
        let ox = db.select_scope(&owner, x).unwrap();
        db.share(&ox, a.id(), Role::Member).unwrap();
        db.share(&ox, b.id(), Role::Member).unwrap();
        let ax = db.select_scope(&a, x).unwrap();
        let bx = db.select_scope(&b, x).unwrap();
        let item = db.create_work_item(&ox, "Team", "ISSUE-1", "Same").unwrap();
        let barrier = Arc::new(Barrier::new(2));
        let race = |scope: WorkspaceScope| {
            let path = path.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                let mut c = Repository::open(&path).unwrap();
                barrier.wait();
                (scope.clone(), c.claim_work_item(&scope, item, 1, 120))
            })
        };
        let t1 = race(ax.clone());
        let t2 = race(bx.clone());
        let results = [t1.join().unwrap(), t2.join().unwrap()];
        let mut successes = 0;
        let mut winner = None;
        for (scope, res) in results {
            match res {
                Ok(claim) => {
                    successes += 1;
                    winner = Some((scope, claim));
                }
                Err(Error::Unavailable) => {}
                Err(e) => panic!("unexpected claim result: {e}"),
            }
        }
        assert_eq!(successes, 1);
        let (old, claim) = winner.unwrap();
        let loser = if old.actor.id == ax.actor.id {
            &bx
        } else {
            &ax
        };
        denied(db.claim_work_item(loser, item, 2, 60)); // same current revision, live claim
        db.revoke(&ox, old.actor.id).unwrap();
        db.share(&ox, old.actor.id, Role::Member).unwrap();
        let fresh = db.select_scope(&old.actor, x).unwrap();
        denied(db.renew_work_claim(&old, &claim, 60));
        denied(db.renew_work_claim(&fresh, &claim, 60));
        denied(db.submit_work(&fresh, &claim, "Stale generation", &evidence()));
        let replacement = db.claim_work_item(loser, item, 2, 60).unwrap();
        assert_eq!(replacement.revision(), 3);
        denied(db.renew_work_claim(&fresh, &claim, 60));
        let submission = db
            .submit_work(loser, &replacement, "New proof", &evidence())
            .unwrap();
        // Revocation after submit cannot turn a stale worker decision into approval.
        db.revoke(&ox, loser.actor.id).unwrap();
        db.share(&ox, loser.actor.id, Role::Member).unwrap();
        denied(db.approve_work(&ox, item, submission, 4, "Stale worker"));
        assert_eq!(
            db.read_work_item(&ox, item).unwrap().state,
            WorkState::InReview
        );
        assert_eq!(db.work_history(&ox, item).unwrap().len(), 4);
    }

    #[test]
    fn expired_lease_requires_new_generation_and_exact_revision() {
        let (_dir, path) = fixture();
        let mut db = Repository::create(&path).unwrap();
        let owner = enroll(&mut db, PrincipalKind::Human, "Owner");
        let agent = enroll(&mut db, PrincipalKind::Agent, "Agent");
        let x = db.create_workspace(&owner, "Team").unwrap();
        let ox = db.select_scope(&owner, x).unwrap();
        db.share(&ox, agent.id(), Role::Member).unwrap();
        let ax = db.select_scope(&agent, x).unwrap();
        let item = db.create_work_item(&ox, "Project", "P-1", "Task").unwrap();
        let past = now().unwrap() - 60;
        let expired = db.claim_at(&ax, item, 1, 1, Some(past)).unwrap();
        assert!(expired.expires_at() < now().unwrap());
        denied(db.renew_work_claim(&ax, &expired, 60));
        denied(db.submit_work(&ax, &expired, "Late", &evidence()));
        denied(db.claim_work_item(&ax, item, 1, 60));
        let fresh = db.claim_work_item(&ax, item, 2, 60).unwrap();
        assert_ne!(fresh.generation, expired.generation);
        drop(db);
        let mut db = Repository::open(&path).unwrap();
        denied(db.submit_work(&ax, &expired, "Old", &evidence()));
        let renewed = db.renew_work_claim(&ax, &fresh, 60).unwrap();
        assert_eq!(renewed.revision(), 4);
        assert!(renewed.expires_at() >= now().unwrap());
        denied(db.submit_work(&ax, &fresh, "Old revision", &evidence()));
        db.submit_work(&ax, &renewed, "Current", &evidence())
            .unwrap();
        assert_eq!(
            db.read_work_item(&ox, item).unwrap().state,
            WorkState::InReview
        );
    }
}
