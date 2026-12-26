//! Internal, opt-in PostgreSQL storage slice. The trusted fixture owns the
//! connection and all identity/membership provisioning. No production caller.
use super::*;
use postgres::{Client, IsolationLevel, Row, Transaction};
use std::time::{SystemTime, UNIX_EPOCH};

impl From<postgres::Error> for Error {
    fn from(_: postgres::Error) -> Self {
        Self::Storage
    }
}

#[derive(Clone)]
pub struct PgPrincipal {
    instance: Uuid,
    id: PrincipalId,
    digest: [u8; 32],
}
#[derive(Clone)]
pub struct PgScope {
    actor: PgPrincipal,
    workspace: WorkspaceId,
    revision: i64,
}
/// Private lease proof, bound to the originating logical store, workspace,
/// worker and membership generation; it is not a substitute for current scope.
/// No public constructor or serializable representation.
pub struct PgClaim {
    instance: Uuid,
    workspace: WorkspaceId,
    worker: PrincipalId,
    membership_revision: i64,
    generation: Uuid,
    item: WorkItemId,
    revision: i64,
    expires_at: i64,
}
impl PgClaim {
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
pub struct PgRepository {
    client: Client,
    instance: Uuid,
}

fn marker(tx: &mut Transaction<'_>, instance: Uuid) -> Result<(), Error> {
    let found = tx.query_opt("SELECT instance FROM workboard_pg_preview.preview_identity WHERE singleton=1 AND application='workboard-pg-preview' AND version=1", &[])?;
    if found
        .map(|row| row.try_get::<_, String>(0))
        .transpose()?
        .is_some_and(|value| value == instance.to_string())
    {
        Ok(())
    } else {
        Err(Error::InvalidStore)
    }
}
fn principal(tx: &mut Transaction<'_>, actor: &PgPrincipal) -> Result<String, Error> {
    tx.query_opt(
        "SELECT kind FROM principals WHERE id=$1 AND credential_digest=$2",
        &[&actor.id.as_text(), &actor.digest.as_slice()],
    )?
    .map(|r| r.try_get(0))
    .transpose()?
    .ok_or(Error::Unavailable)
}
fn auth(tx: &mut Transaction<'_>, scope: &PgScope, write: bool) -> Result<String, Error> {
    let kind = principal(tx, &scope.actor)?;
    let role=tx.query_opt("SELECT role FROM memberships WHERE workspace_id=$1 AND principal_id=$2 AND active=1 AND revision=$3", &[&scope.workspace.as_text(), &scope.actor.id.as_text(), &scope.revision])?.map(|r|r.try_get::<_,String>(0)).transpose()?;
    match role.as_deref() {
        Some("owner" | "member") => Ok(kind),
        Some("viewer") if !write => Ok(kind),
        _ => Err(Error::Unavailable),
    }
}
fn event(
    tx: &mut Transaction<'_>,
    scope: &PgScope,
    item: WorkItemId,
    revision: i64,
    event: &str,
) -> Result<(), Error> {
    tx.execute("INSERT INTO work_history(workspace_id,item_id,revision,principal_id,membership_revision,event) VALUES($1,$2,$3,$4,$5,$6)", &[&scope.workspace.as_text(),&item.as_text(),&revision,&scope.actor.id.as_text(),&scope.revision,&event])?;
    Ok(())
}
fn item(row: Row) -> Result<WorkItem, Error> {
    let id: String = row.try_get(0)?;
    let state: String = row.try_get(4)?;
    let submission: Option<String> = row.try_get(6)?;
    Ok(WorkItem {
        id: WorkItemId::parse(&id).map_err(|_| Error::InvalidStore)?,
        project: row.try_get(1)?,
        key: row.try_get(2)?,
        title: row.try_get(3)?,
        state: match state.as_str() {
            "ready" => WorkState::Ready,
            "claimed" => WorkState::Claimed,
            "in_review" => WorkState::InReview,
            "approved" => WorkState::Approved,
            _ => return Err(Error::InvalidStore),
        },
        revision: row.try_get(5)?,
        submission: submission
            .map(|s| SubmissionId::parse(&s).map_err(|_| Error::InvalidStore))
            .transpose()?,
    })
}
const ITEM_SELECT: &str = "SELECT i.id,i.project,i.issue_key,i.title,i.state,i.revision,s.id FROM work_items i LEFT JOIN work_submissions s ON s.workspace_id=i.workspace_id AND s.item_id=i.id WHERE i.workspace_id=$1";
fn read(tx: &mut Transaction<'_>, scope: &PgScope, id: WorkItemId) -> Result<WorkItem, Error> {
    item(
        tx.query_opt(
            &format!("{ITEM_SELECT} AND i.id=$2"),
            &[&scope.workspace.as_text(), &id.as_text()],
        )?
        .ok_or(Error::Unavailable)?,
    )
}
fn clock() -> Result<i64, Error> {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| Error::Storage)?
            .as_secs(),
    )
    .map_err(|_| Error::Storage)
}
fn expiry(at: i64, seconds: i64) -> Result<i64, Error> {
    if !(1..=3600).contains(&seconds) {
        return Err(Error::InvalidValue);
    }
    at.checked_add(seconds).ok_or(Error::Storage)
}
fn current_member(
    tx: &mut Transaction<'_>,
    workspace: WorkspaceId,
    worker: &str,
    revision: i64,
) -> Result<bool, Error> {
    Ok(tx.query_one("SELECT EXISTS(SELECT 1 FROM memberships WHERE workspace_id=$1 AND principal_id=$2 AND revision=$3 AND active=1 AND role IN ('owner','member'))", &[&workspace.as_text(),&worker,&revision])?.try_get(0)?)
}
fn advance(
    tx: &mut Transaction<'_>,
    scope: &PgScope,
    id: WorkItemId,
    expected: i64,
    state: &str,
    kind: &str,
) -> Result<i64, Error> {
    let revision = expected.checked_add(1).ok_or(Error::Storage)?;
    if tx.execute("UPDATE work_items SET state=$1,revision=$2 WHERE workspace_id=$3 AND id=$4 AND revision=$5", &[&state,&revision,&scope.workspace.as_text(),&id.as_text(),&expected])?!=1{return Err(Error::Unavailable)}
    event(tx, scope, id, revision, kind)?;
    Ok(revision)
}
fn check_claim(
    tx: &mut Transaction<'_>,
    scope: &PgScope,
    claim: &PgClaim,
    at: i64,
) -> Result<(), Error> {
    if claim.instance != scope.actor.instance
        || claim.workspace != scope.workspace
        || claim.worker != scope.actor.id
        || claim.membership_revision != scope.revision
        || claim.expires_at <= at
    {
        return Err(Error::Unavailable);
    }
    let current = read(tx, scope, claim.item)?;
    if current.state != WorkState::Claimed || current.revision != claim.revision {
        return Err(Error::Unavailable);
    }
    let valid:bool=tx.query_one("SELECT EXISTS(SELECT 1 FROM work_claims WHERE workspace_id=$1 AND item_id=$2 AND principal_id=$3 AND membership_revision=$4 AND generation=$5 AND expires_at=$6 AND expires_at>$7)", &[&scope.workspace.as_text(),&claim.item.as_text(),&scope.actor.id.as_text(),&scope.revision,&claim.generation.to_string(),&claim.expires_at,&at])?.try_get(0)?;
    if valid {
        Ok(())
    } else {
        Err(Error::Unavailable)
    }
}
impl PgRepository {
    // Only the trusted disposable test harness may construct this prototype.
    #[cfg(test)]
    fn new(client: Client, instance: Uuid) -> Result<Self, Error> {
        let mut repo = Self { client, instance };
        repo.transaction(None)?.commit()?;
        Ok(repo)
    }
    fn transaction(&mut self, workspace: Option<WorkspaceId>) -> Result<Transaction<'_>, Error> {
        let mut builder = self.client.build_transaction();
        if workspace.is_none() {
            builder = builder
                .isolation_level(IsolationLevel::RepeatableRead)
                .read_only(true);
        } else {
            // The marker is read before waiting on the workspace lock. A
            // repeatable-read session default could retain a pre-revoke
            // snapshot after the lock is obtained. Explicit Read Committed
            // makes the following membership check see the lock holder's
            // committed changes, regardless of server/session default.
            builder = builder
                .isolation_level(IsolationLevel::ReadCommitted)
                .read_only(false);
        }
        let mut tx = builder.start()?;
        tx.batch_execute("SET LOCAL search_path=pg_catalog,workboard_pg_preview; SET LOCAL statement_timeout='8s'; SET LOCAL lock_timeout='8s'")?;
        marker(&mut tx, self.instance)?;
        if let Some(workspace) = workspace {
            tx.query_one(
                "SELECT pg_catalog.pg_advisory_xact_lock(pg_catalog.hashtextextended($1,0))",
                &[&workspace.as_text()],
            )?;
        }
        Ok(tx)
    }
    fn scoped(&mut self, scope: &PgScope, write: bool) -> Result<(Transaction<'_>, String), Error> {
        if scope.actor.instance != self.instance {
            return Err(Error::Unavailable);
        }
        let mut tx = self.transaction(if write { Some(scope.workspace) } else { None })?;
        let kind = auth(&mut tx, scope, write)?;
        Ok((tx, kind))
    }
    pub fn authenticate(&mut self, secret: &str) -> Result<PgPrincipal, Error> {
        let digest = digest(secret)?;
        let instance = self.instance;
        let mut tx = self.transaction(None)?;
        let row = tx
            .query_opt(
                "SELECT id FROM principals WHERE credential_digest=$1",
                &[&digest.as_slice()],
            )?
            .ok_or(Error::Unavailable)?;
        let id =
            PrincipalId::parse(&row.try_get::<_, String>(0)?).map_err(|_| Error::InvalidStore)?;
        tx.commit()?;
        Ok(PgPrincipal {
            instance,
            id,
            digest,
        })
    }
    pub fn select_scope(
        &mut self,
        actor: &PgPrincipal,
        workspace: WorkspaceId,
    ) -> Result<PgScope, Error> {
        if actor.instance != self.instance {
            return Err(Error::Unavailable);
        }
        let mut tx = self.transaction(None)?;
        principal(&mut tx, actor)?;
        let row=tx.query_opt("SELECT revision FROM memberships WHERE workspace_id=$1 AND principal_id=$2 AND active=1", &[&workspace.as_text(),&actor.id.as_text()])?.ok_or(Error::Unavailable)?;
        let revision = row.try_get(0)?;
        tx.commit()?;
        Ok(PgScope {
            actor: actor.clone(),
            workspace,
            revision,
        })
    }
    pub fn create_work_item(
        &mut self,
        scope: &PgScope,
        project: &str,
        key: &str,
        title: &str,
    ) -> Result<WorkItemId, Error> {
        let (mut tx, _) = self.scoped(scope, true)?;
        let (project, key, title) = (value(project)?, value(key)?, value(title)?);
        let id = WorkItemId::parse(&Uuid::new_v4().to_string())?;
        if tx.execute("INSERT INTO work_items(workspace_id,id,project,issue_key,title,state,revision) VALUES($1,$2,$3,$4,$5,'ready',1) ON CONFLICT(workspace_id,project,issue_key) DO NOTHING", &[&scope.workspace.as_text(),&id.as_text(),&project,&key,&title])?!=1{return Err(Error::Unavailable)}
        event(&mut tx, scope, id, 1, "created")?;
        tx.commit()?;
        Ok(id)
    }
    pub fn read_work_item(&mut self, scope: &PgScope, id: WorkItemId) -> Result<WorkItem, Error> {
        let (mut tx, _) = self.scoped(scope, false)?;
        let result = read(&mut tx, scope, id)?;
        tx.commit()?;
        Ok(result)
    }
    pub fn list_work_items(&mut self, scope: &PgScope) -> Result<Vec<WorkItem>, Error> {
        let (mut tx, _) = self.scoped(scope, false)?;
        let result = tx
            .query(
                &format!("{ITEM_SELECT} ORDER BY i.id"),
                &[&scope.workspace.as_text()],
            )?
            .into_iter()
            .map(item)
            .collect::<Result<Vec<_>, _>>()?;
        tx.commit()?;
        Ok(result)
    }
    pub fn claim_work_item(
        &mut self,
        scope: &PgScope,
        id: WorkItemId,
        expected: i64,
        seconds: i64,
    ) -> Result<PgClaim, Error> {
        let (mut tx, kind) = self.scoped(scope, true)?;
        if kind != "agent" {
            return Err(Error::Unavailable);
        }
        let now = clock()?;
        let expires_at = expiry(now, seconds)?;
        let current = read(&mut tx, scope, id)?;
        if current.revision != expected {
            return Err(Error::Unavailable);
        }
        match current.state {
            WorkState::Ready => {}
            WorkState::Claimed => {
                let row=tx.query_opt("SELECT principal_id,membership_revision,expires_at FROM work_claims WHERE workspace_id=$1 AND item_id=$2", &[&scope.workspace.as_text(),&id.as_text()])?.ok_or(Error::InvalidStore)?;
                let worker: String = row.try_get(0)?;
                let rev: i64 = row.try_get(1)?;
                let expires: i64 = row.try_get(2)?;
                let current = current_member(&mut tx, scope.workspace, &worker, rev)?;
                if expires > now && current {
                    return Err(Error::Unavailable);
                }
                tx.execute(
                    "DELETE FROM work_claims WHERE workspace_id=$1 AND item_id=$2",
                    &[&scope.workspace.as_text(), &id.as_text()],
                )?;
            }
            _ => return Err(Error::Unavailable),
        }
        let revision = advance(&mut tx, scope, id, expected, "claimed", "claimed")?;
        let generation = Uuid::new_v4();
        tx.execute("INSERT INTO work_claims(workspace_id,item_id,principal_id,membership_revision,generation,expires_at) VALUES($1,$2,$3,$4,$5,$6)", &[&scope.workspace.as_text(),&id.as_text(),&scope.actor.id.as_text(),&scope.revision,&generation.to_string(),&expires_at])?;
        tx.commit()?;
        Ok(PgClaim {
            instance: scope.actor.instance,
            workspace: scope.workspace,
            worker: scope.actor.id,
            membership_revision: scope.revision,
            generation,
            item: id,
            revision,
            expires_at,
        })
    }
    pub fn renew_work_claim(
        &mut self,
        scope: &PgScope,
        claim: &PgClaim,
        seconds: i64,
    ) -> Result<PgClaim, Error> {
        let (mut tx, _) = self.scoped(scope, true)?;
        let now = clock()?;
        check_claim(&mut tx, scope, claim, now)?;
        let expires_at = expiry(now, seconds)?;
        let revision = advance(
            &mut tx,
            scope,
            claim.item,
            claim.revision,
            "claimed",
            "renewed",
        )?;
        if tx.execute(
            "UPDATE work_claims SET expires_at=$1 WHERE workspace_id=$2 AND item_id=$3",
            &[
                &expires_at,
                &scope.workspace.as_text(),
                &claim.item.as_text(),
            ],
        )? != 1
        {
            return Err(Error::InvalidStore);
        }
        tx.commit()?;
        Ok(PgClaim {
            instance: claim.instance,
            workspace: claim.workspace,
            worker: claim.worker,
            membership_revision: claim.membership_revision,
            generation: claim.generation,
            revision,
            expires_at,
            item: claim.item,
        })
    }
    pub fn submit_work(
        &mut self,
        scope: &PgScope,
        claim: &PgClaim,
        summary: &str,
        evidence: &[WorkEvidence],
    ) -> Result<SubmissionId, Error> {
        let (mut tx, _) = self.scoped(scope, true)?;
        check_claim(&mut tx, scope, claim, clock()?)?;
        let summary = value(summary)?;
        if evidence.is_empty() || evidence.len() > 64 {
            return Err(Error::InvalidValue);
        }
        for entry in evidence {
            value(&entry.reference)?;
            value(&entry.summary)?;
        }
        let evidence = serde_json::to_string(evidence).map_err(|_| Error::Storage)?;
        let id = SubmissionId::parse(&Uuid::new_v4().to_string())?;
        let revision = advance(
            &mut tx,
            scope,
            claim.item,
            claim.revision,
            "in_review",
            "submitted",
        )?;
        tx.execute("INSERT INTO work_submissions(workspace_id,item_id,id,principal_id,membership_revision,revision,summary,evidence) VALUES($1,$2,$3,$4,$5,$6,$7,$8)", &[&scope.workspace.as_text(),&claim.item.as_text(),&id.as_text(),&scope.actor.id.as_text(),&scope.revision,&revision,&summary,&evidence])?;
        if tx.execute(
            "DELETE FROM work_claims WHERE workspace_id=$1 AND item_id=$2",
            &[&scope.workspace.as_text(), &claim.item.as_text()],
        )? != 1
        {
            return Err(Error::InvalidStore);
        }
        tx.commit()?;
        Ok(id)
    }
    pub fn read_work_submission(
        &mut self,
        scope: &PgScope,
        item: WorkItemId,
        submission: SubmissionId,
    ) -> Result<WorkSubmission, Error> {
        let (mut tx, _) = self.scoped(scope, false)?;
        let row=tx.query_opt("SELECT principal_id,revision,summary,evidence FROM work_submissions WHERE workspace_id=$1 AND item_id=$2 AND id=$3", &[&scope.workspace.as_text(),&item.as_text(),&submission.as_text()])?.ok_or(Error::Unavailable)?;
        let worker =
            PrincipalId::parse(&row.try_get::<_, String>(0)?).map_err(|_| Error::InvalidStore)?;
        let evidence =
            serde_json::from_str(&row.try_get::<_, String>(3)?).map_err(|_| Error::InvalidStore)?;
        let result = WorkSubmission {
            id: submission,
            worker,
            revision: row.try_get(1)?,
            summary: row.try_get(2)?,
            evidence,
        };
        tx.commit()?;
        Ok(result)
    }
    pub fn approve_work(
        &mut self,
        scope: &PgScope,
        item: WorkItemId,
        submission: SubmissionId,
        expected: i64,
        note: &str,
    ) -> Result<(), Error> {
        let (mut tx, _) = self.scoped(scope, true)?;
        let current = read(&mut tx, scope, item)?;
        if current.state != WorkState::InReview || current.revision != expected {
            return Err(Error::Unavailable);
        }
        let row=tx.query_opt("SELECT principal_id,membership_revision,revision FROM work_submissions WHERE workspace_id=$1 AND item_id=$2 AND id=$3", &[&scope.workspace.as_text(),&item.as_text(),&submission.as_text()])?.ok_or(Error::Unavailable)?;
        let worker: String = row.try_get(0)?;
        let worker_rev: i64 = row.try_get(1)?;
        let submitted_rev: i64 = row.try_get(2)?;
        if submitted_rev != expected
            || worker == scope.actor.id.as_text()
            || !current_member(&mut tx, scope.workspace, &worker, worker_rev)?
        {
            return Err(Error::Unavailable);
        }
        let note = value(note)?;
        let revision = advance(&mut tx, scope, item, expected, "approved", "approved")?;
        tx.execute("INSERT INTO work_approvals(workspace_id,item_id,submission_id,reviewer_id,membership_revision,revision,note) VALUES($1,$2,$3,$4,$5,$6,$7)", &[&scope.workspace.as_text(),&item.as_text(),&submission.as_text(),&scope.actor.id.as_text(),&scope.revision,&revision,&note])?;
        tx.commit()?;
        Ok(())
    }
    pub fn read_work_approval(
        &mut self,
        scope: &PgScope,
        item: WorkItemId,
        submission: SubmissionId,
    ) -> Result<WorkApproval, Error> {
        let (mut tx, _) = self.scoped(scope, false)?;
        let row=tx.query_opt("SELECT reviewer_id,revision,note FROM work_approvals WHERE workspace_id=$1 AND item_id=$2 AND submission_id=$3", &[&scope.workspace.as_text(),&item.as_text(),&submission.as_text()])?.ok_or(Error::Unavailable)?;
        let reviewer =
            PrincipalId::parse(&row.try_get::<_, String>(0)?).map_err(|_| Error::InvalidStore)?;
        let result = WorkApproval {
            submission,
            reviewer,
            revision: row.try_get(1)?,
            note: row.try_get(2)?,
        };
        tx.commit()?;
        Ok(result)
    }
    pub fn work_history(
        &mut self,
        scope: &PgScope,
        id: WorkItemId,
    ) -> Result<Vec<WorkEvent>, Error> {
        let (mut tx, _) = self.scoped(scope, false)?;
        read(&mut tx, scope, id)?;
        let rows=tx.query("SELECT revision,principal_id,membership_revision,event FROM work_history WHERE workspace_id=$1 AND item_id=$2 ORDER BY revision", &[&scope.workspace.as_text(),&id.as_text()])?;
        let result = rows
            .into_iter()
            .map(|r| {
                Ok(WorkEvent {
                    revision: r.try_get(0)?,
                    actor: PrincipalId::parse(&r.try_get::<_, String>(1)?)
                        .map_err(|_| Error::InvalidStore)?,
                    membership_revision: r.try_get(2)?,
                    event: r.try_get(3)?,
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
    use postgres::{Config, NoTls};
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Fixture {
        port: u16,
        root: std::path::PathBuf,
        bin_dir: std::path::PathBuf,
        instance: String,
        admin: String,
        runtime: String,
    }
    fn client(f: &Fixture, role: &str, password: &str) -> Client {
        client_database(f, role, password, "workboard_contract")
    }
    fn client_database(f: &Fixture, role: &str, password: &str, database: &str) -> Client {
        assert!(matches!(
            database,
            "postgres" | "workboard_contract" | "workboard_other" | "workboard_restored"
        ));
        assert!(password.len() == 48 && password.bytes().all(|v| v.is_ascii_hexdigit()));
        Config::new()
            .host("127.0.0.1")
            .port(f.port)
            .user(role)
            .password(password)
            .dbname(database)
            .connect_timeout(Duration::from_secs(5))
            .connect(NoTls)
            .map_err(|_| Error::Storage)
            .unwrap()
    }
    macro_rules! scenario {
        ($repo:expr,$a:expr,$b:expr,$worker:expr,$viewer:expr) => {{
            let repo = &mut $repo;
            let a = repo
                .create_work_item(&$a, "project", "ABC-1", "same")
                .unwrap();
            let b = repo
                .create_work_item(&$b, "project", "ABC-1", "same")
                .unwrap();
            assert_ne!(a, b);
            assert!(matches!(
                repo.create_work_item(&$a, "project", "ABC-1", "same"),
                Err(Error::Unavailable)
            ));
            assert!(matches!(
                repo.read_work_item(&$a, b),
                Err(Error::Unavailable)
            ));
            assert_eq!(repo.list_work_items(&$a).unwrap().len(), 1);
            assert_eq!(
                repo.read_work_item(&$viewer, a).unwrap().state,
                WorkState::Ready
            );
            assert!(matches!(
                repo.create_work_item(&$viewer, "project", "ABC-2", "same"),
                Err(Error::Unavailable)
            ));
            assert!(matches!(
                repo.claim_work_item(&$a, a, 1, 60),
                Err(Error::Unavailable)
            ));
            assert!(matches!(
                repo.claim_work_item(&$worker, b, 1, 60),
                Err(Error::Unavailable)
            ));
            assert!(matches!(
                repo.claim_work_item(&$worker, a, 1, 0),
                Err(Error::InvalidValue)
            ));
            let claim = repo.claim_work_item(&$worker, a, 1, 60).unwrap();
            assert_eq!(claim.item(), a);
            assert_eq!(claim.revision(), 2);
            assert!(matches!(
                repo.claim_work_item(&$worker, a, 1, 60),
                Err(Error::Unavailable)
            ));
            assert!(matches!(
                repo.claim_work_item(&$worker, a, 2, 60),
                Err(Error::Unavailable)
            ));
            assert_eq!(
                repo.read_work_item(&$a, a).unwrap().state,
                WorkState::Claimed
            );
            assert_eq!(
                repo.work_history(&$a, a)
                    .unwrap()
                    .iter()
                    .map(|e| e.event.as_str())
                    .collect::<Vec<_>>(),
                vec!["created", "claimed"]
            );
            assert!(matches!(repo.work_history(&$a, b), Err(Error::Unavailable)));
            a
        }};
    }
    fn evidence() -> Vec<WorkEvidence> {
        vec![WorkEvidence {
            reference: "fixture:result".into(),
            summary: "synthetic review evidence".into(),
        }]
    }
    macro_rules! review_scenario {
        ($repo:expr,$a:expr,$b:expr,$worker:expr,$viewer:expr,$reviewer:expr) => {{
            let repo = &mut $repo;
            let item = repo
                .create_work_item(&$a, "project", "REVIEW-1", "same")
                .unwrap();
            let claim = repo.claim_work_item(&$worker, item, 1, 120).unwrap();
            assert!(matches!(
                repo.renew_work_claim(&$b, &claim, 120),
                Err(Error::Unavailable)
            ));
            assert!(matches!(
                repo.renew_work_claim(&$a, &claim, 120),
                Err(Error::Unavailable)
            ));
            assert!(matches!(
                repo.renew_work_claim(&$worker, &claim, 0),
                Err(Error::InvalidValue)
            ));
            let renewed = repo.renew_work_claim(&$worker, &claim, 120).unwrap();
            assert_eq!(renewed.revision(), 3);
            assert!(matches!(
                repo.renew_work_claim(&$worker, &claim, 120),
                Err(Error::Unavailable)
            ));
            assert!(matches!(
                repo.submit_work(&$worker, &claim, "done", &evidence()),
                Err(Error::Unavailable)
            ));
            assert!(matches!(
                repo.submit_work(&$worker, &renewed, "done", &[]),
                Err(Error::InvalidValue)
            ));
            assert!(matches!(
                repo.submit_work(&$worker, &renewed, "done", &vec![evidence()[0].clone(); 65]),
                Err(Error::InvalidValue)
            ));
            assert!(matches!(
                repo.submit_work(&$viewer, &renewed, "done", &evidence()),
                Err(Error::Unavailable)
            ));
            let malformed = [WorkEvidence {
                reference: "bad\nreference".into(),
                summary: "synthetic".into(),
            }];
            assert!(matches!(
                repo.submit_work(&$worker, &renewed, "done", &malformed),
                Err(Error::InvalidValue)
            ));
            let submission = repo
                .submit_work(&$worker, &renewed, "done", &evidence())
                .unwrap();
            assert_eq!(
                repo.read_work_item(&$a, item).unwrap().submission,
                Some(submission)
            );
            let result = repo
                .read_work_submission(&$viewer, item, submission)
                .unwrap();
            assert_eq!(result.summary, "done");
            assert_eq!(result.revision, 4);
            assert_eq!(result.evidence, evidence());
            assert!(matches!(
                repo.read_work_submission(&$b, item, submission),
                Err(Error::Unavailable)
            ));
            assert!(matches!(
                repo.submit_work(&$worker, &renewed, "done", &evidence()),
                Err(Error::Unavailable)
            ));
            assert!(matches!(
                repo.approve_work(&$worker, item, submission, 4, "review"),
                Err(Error::Unavailable)
            ));
            assert!(matches!(
                repo.approve_work(&$viewer, item, submission, 4, "review"),
                Err(Error::Unavailable)
            ));
            assert!(matches!(
                repo.approve_work(&$reviewer, item, submission, 3, "review"),
                Err(Error::Unavailable)
            ));
            assert!(matches!(
                repo.approve_work(&$b, item, submission, 4, "review"),
                Err(Error::Unavailable)
            ));
            let wrong = SubmissionId::parse(&Uuid::new_v4().to_string()).unwrap();
            assert!(matches!(
                repo.approve_work(&$reviewer, item, wrong, 4, "review"),
                Err(Error::Unavailable)
            ));
            assert!(matches!(
                repo.read_work_approval(&$a, item, submission),
                Err(Error::Unavailable)
            ));
            repo.approve_work(&$reviewer, item, submission, 4, "independent review")
                .unwrap();
            let approval = repo.read_work_approval(&$viewer, item, submission).unwrap();
            assert_eq!(approval.revision, 5);
            assert_eq!(approval.note, "independent review");
            assert_ne!(approval.reviewer, result.worker);
            assert!(matches!(
                repo.read_work_approval(&$b, item, submission),
                Err(Error::Unavailable)
            ));
            assert!(matches!(
                repo.approve_work(&$reviewer, item, submission, 4, "repeat"),
                Err(Error::Unavailable)
            ));
            assert_eq!(
                repo.read_work_item(&$a, item).unwrap().state,
                WorkState::Approved
            );
            assert_eq!(
                repo.read_work_submission(&$a, item, submission).unwrap(),
                result
            );
            assert_eq!(
                repo.work_history(&$a, item)
                    .unwrap()
                    .iter()
                    .map(|e| (e.revision, e.event.as_str()))
                    .collect::<Vec<_>>(),
                vec![
                    (1, "created"),
                    (2, "claimed"),
                    (3, "renewed"),
                    (4, "submitted"),
                    (5, "approved")
                ]
            );
            (item, submission)
        }};
    }
    fn member_transition(
        control: &mut Client,
        workspace: WorkspaceId,
        principal: PrincipalId,
        active: i64,
    ) {
        let mut tx = control.transaction().map_err(|_| Error::Storage).unwrap();
        tx.query_one(
            "SELECT pg_catalog.pg_advisory_xact_lock(pg_catalog.hashtextextended($1,0))",
            &[&workspace.as_text()],
        )
        .map_err(|_| Error::Storage)
        .unwrap();
        assert_eq!(tx.execute("UPDATE memberships SET active=$1,revision=revision+1 WHERE workspace_id=$2 AND principal_id=$3", &[&active,&workspace.as_text(),&principal.as_text()]).map_err(|_|Error::Storage).unwrap(),1);
        tx.commit().map_err(|_| Error::Storage).unwrap();
    }
    // Exact fixture row sets and normalized ACLs, never printed or returned
    // outside this private synthetic test. Role identities preexist in this
    // single cluster; global role provisioning is not a restore operation.
    fn snapshot(client: &mut Client) -> Vec<String> {
        let mut rows = Vec::new();
        for table in [
            "workboard_pg_preview.principals",
            "workboard_pg_preview.workspaces",
            "workboard_pg_preview.memberships",
            "workboard_pg_preview.items",
            "workboard_pg_preview.work_items",
            "workboard_pg_preview.work_claims",
            "workboard_pg_preview.work_submissions",
            "workboard_pg_preview.work_approvals",
            "workboard_pg_preview.work_history",
            "sibling_fixture.private_item",
        ] {
            let sql = format!(
                "SELECT COALESCE(jsonb_agg(to_jsonb(t) ORDER BY to_jsonb(t)::text COLLATE \"C\"), '[]'::jsonb)::text FROM {table} t"
            );
            rows.push(
                client
                    .query_one(&sql, &[])
                    .map_err(|_| Error::Storage)
                    .unwrap()
                    .get(0),
            );
        }
        for sql in [
            "SELECT to_jsonb(g)::text FROM (SELECT n.nspname,c.relname,a.grantor::text,a.grantee::text,a.privilege_type,a.is_grantable FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace CROSS JOIN LATERAL pg_catalog.aclexplode(COALESCE(c.relacl,pg_catalog.acldefault('r',c.relowner))) a WHERE n.nspname IN ('workboard_pg_preview','sibling_fixture') AND c.relkind='r' ORDER BY 1,2,3,4,5,6) g",
            "SELECT to_jsonb(g)::text FROM (SELECT n.nspname,a.grantor::text,a.grantee::text,a.privilege_type,a.is_grantable FROM pg_catalog.pg_namespace n CROSS JOIN LATERAL pg_catalog.aclexplode(COALESCE(n.nspacl,pg_catalog.acldefault('n',n.nspowner))) a WHERE n.nspname IN ('workboard_pg_preview','sibling_fixture') ORDER BY 1,2,3,4,5) g",
            "SELECT to_jsonb(g)::text FROM (SELECT a.grantor::text,a.grantee::text,a.privilege_type,a.is_grantable FROM pg_catalog.pg_database d CROSS JOIN LATERAL pg_catalog.aclexplode(COALESCE(d.datacl,pg_catalog.acldefault('d',d.datdba))) a WHERE d.datname=current_database() ORDER BY 1,2,3,4) g",
        ] {
            let mut grants: Vec<String> = client
                .query(sql, &[])
                .map_err(|_| Error::Storage)
                .unwrap()
                .into_iter()
                .map(|row| row.get(0))
                .collect();
            grants.sort_unstable();
            rows.extend(grants);
        }
        rows
    }
    fn check_restricted(client: &mut Client) {
        assert!(client.query_one("SELECT NOT rolsuper AND NOT rolcreatedb AND NOT rolcreaterole AND NOT rolreplication FROM pg_catalog.pg_roles WHERE rolname=current_user",&[]).map_err(|_|Error::Storage).unwrap().get::<_,bool>(0));
        assert!(client.query_one("SELECT has_database_privilege(current_user,current_database(),'CONNECT') AND NOT has_database_privilege(current_user,current_database(),'CREATE') AND NOT has_database_privilege(current_user,current_database(),'TEMP') AND NOT has_schema_privilege(current_user,'workboard_pg_preview','CREATE')",&[]).map_err(|_|Error::Storage).unwrap().get::<_,bool>(0));
        for sql in [
            "SELECT * FROM sibling_fixture.private_item",
            "DELETE FROM sibling_fixture.private_item",
            "UPDATE workboard_pg_preview.memberships SET active=1",
            "DELETE FROM workboard_pg_preview.work_history",
            "UPDATE workboard_pg_preview.work_submissions SET summary='changed'",
            "DELETE FROM workboard_pg_preview.work_submissions",
            "UPDATE workboard_pg_preview.work_approvals SET note='changed'",
            "DELETE FROM workboard_pg_preview.work_approvals",
        ] {
            let err = client
                .execute(sql, &[])
                .expect_err("restored restricted role must deny fixture operation");
            assert_eq!(
                err.code(),
                Some(&postgres::error::SqlState::INSUFFICIENT_PRIVILEGE)
            );
        }
    }
    fn backup_tool(f: &Fixture, restore: bool, archive: &Path) {
        assert_eq!(f.bin_dir.canonicalize().unwrap(), f.bin_dir);
        assert_eq!(archive, f.root.join("rust-preview.dump"));
        let binary = f
            .bin_dir
            .join(if restore { "pg_restore" } else { "pg_dump" });
        assert!(binary.is_file());
        let mut command = std::process::Command::new(binary);
        command
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &f.root)
            .env("LANG", "C")
            .env("LC_ALL", "C")
            .env("PGCONNECT_TIMEOUT", "5")
            .env("PGPASSWORD", &f.admin)
            .args([
                "--host",
                "127.0.0.1",
                "--port",
                &f.port.to_string(),
                "--username",
                "fixture_admin",
                "--no-password",
                "--dbname",
                if restore {
                    "workboard_restored"
                } else {
                    "workboard_contract"
                },
            ]);
        if restore {
            command.arg("--exit-on-error").arg(archive);
        } else {
            command.args(["--format=custom", "--file"]).arg(archive);
        }
        let output = command.output().map_err(|_| Error::Storage).unwrap();
        assert!(output.status.success(), "disposable backup tool refused");
    }
    // Deliberately change the writer session default to Repeatable Read.
    // Actual lock wait proves the write starts before the trusted host revoke
    // commits. A current-membership refusal, not incidental SQL failure,
    // is required after the workspace lock is acquired.
    fn held_lock_revocation(
        f: &Fixture,
        instance: Uuid,
        workspace: WorkspaceId,
        subject: PrincipalId,
        scope: PgScope,
    ) {
        let mut writer = client(f, "workboard_runtime", &f.runtime);
        writer
            .batch_execute("SET default_transaction_isolation='repeatable read'")
            .map_err(|_| Error::Storage)
            .unwrap();
        assert_eq!(
            writer
                .query_one("SHOW default_transaction_isolation", &[])
                .map_err(|_| Error::Storage)
                .unwrap()
                .get::<_, String>(0),
            "repeatable read"
        );
        let pid: i32 = writer
            .query_one("SELECT pg_backend_pid()", &[])
            .map_err(|_| Error::Storage)
            .unwrap()
            .get(0);
        let mut writer = PgRepository::new(writer, instance).unwrap();
        let mut control = client(f, "fixture_admin", &f.admin);
        control
            .batch_execute("SET search_path=pg_catalog,workboard_pg_preview")
            .map_err(|_| Error::Storage)
            .unwrap();
        let mut tx = control.transaction().map_err(|_| Error::Storage).unwrap();
        tx.query_one(
            "SELECT pg_catalog.pg_advisory_xact_lock(pg_catalog.hashtextextended($1,0))",
            &[&workspace.as_text()],
        )
        .map_err(|_| Error::Storage)
        .unwrap();
        assert_eq!(tx.execute("UPDATE memberships SET active=0,revision=revision+1 WHERE workspace_id=$1 AND principal_id=$2", &[&workspace.as_text(),&subject.as_text()]).map_err(|_|Error::Storage).unwrap(),1);
        let result = std::thread::scope(|threads| {
            let worker = threads.spawn(move || {
                writer.create_work_item(&scope, "project", "ISOLATION-RACE", "same")
            });
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let waited = loop {
                let blocked:bool=tx.query_one("SELECT EXISTS(SELECT 1 FROM pg_catalog.pg_locks WHERE pid=$1 AND locktype='advisory' AND NOT granted)", &[&pid]).map_err(|_|Error::Storage).unwrap().get(0);
                if blocked {
                    break true;
                }
                if std::time::Instant::now() >= deadline {
                    break false;
                }
                std::thread::sleep(Duration::from_millis(20));
            };
            tx.commit().map_err(|_| Error::Storage).unwrap();
            let result = worker.join().unwrap();
            assert!(waited, "writer did not wait on actual advisory lock");
            result
        });
        // The red control is distinct from a generic driver/storage failure.
        match result {
            Err(Error::Unavailable) => {
                println!("PASS: held-lock revoke rejected with current membership")
            }
            Ok(_) => panic!("ISOLATION_RED_STALE_WRITE_ADMITTED"),
            Err(Error::Storage) => panic!("ISOLATION_RED_STORAGE_INSTEAD_OF_CURRENT_DENIAL"),
            Err(_) => panic!("ISOLATION_RED_WRONG_ERROR"),
        };
        let count:i64=control.query_one("SELECT count(*) FROM work_items WHERE workspace_id=$1 AND issue_key='ISOLATION-RACE'", &[&workspace.as_text()]).map_err(|_|Error::Storage).unwrap().get(0);
        assert_eq!(count, 0);
    }
    #[test]
    #[ignore = "requires confirmed disposable cluster via scripts/qualify_workspace_postgres_rust.py"]
    fn real_sqlite_and_postgres() {
        let mut input = String::new();
        std::io::stdin()
            .take(4096)
            .read_to_string(&mut input)
            .unwrap();
        let f: Fixture = serde_json::from_str(&input)
            .map_err(|_| Error::InvalidStore)
            .unwrap();
        assert_ne!(unsafe { libc::geteuid() }, 0);
        assert!(
            f.root
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("workboard-pg-rust-")
        );
        assert_eq!(fs::canonicalize(&f.root).unwrap(), f.root);
        safe_directory(&f.root).unwrap();
        let instance = Uuid::parse_str(&f.instance).unwrap();
        assert_eq!(instance.get_version_num(), 4);
        let mut control = client(&f, "fixture_admin", &f.admin);
        let data: String = control
            .query_one("SHOW data_directory", &[])
            .map_err(|_| Error::Storage)
            .unwrap()
            .get(0);
        assert_eq!(std::path::PathBuf::from(data), f.root.join("pgdata"));
        assert_eq!(
            control
                .query_one("SHOW listen_addresses", &[])
                .map_err(|_| Error::Storage)
                .unwrap()
                .get::<_, String>(0),
            "127.0.0.1"
        );
        control
            .batch_execute("SET search_path=pg_catalog,workboard_pg_preview")
            .map_err(|_| Error::Storage)
            .unwrap();
        let mut sqlite = Repository::create(&f.root.join("workspace-pilot.sqlite3")).unwrap();
        let mut actors = Vec::new();
        for kind in [
            PrincipalKind::Human,
            PrincipalKind::Human,
            PrincipalKind::Agent,
            PrincipalKind::Human,
            PrincipalKind::Human,
        ] {
            let (id, secret) = sqlite.provision_principal(kind, "same").unwrap();
            let hash = digest(secret.expose_secret()).unwrap();
            control
                .execute(
                    "INSERT INTO principals VALUES($1,$2,'same',$3)",
                    &[&id.as_text(), &kind.name(), &hash.as_slice()],
                )
                .map_err(|_| Error::Storage)
                .unwrap();
            actors.push((id, secret));
        }
        let sa = sqlite.authenticate(actors[0].1.expose_secret()).unwrap();
        let sb = sqlite.authenticate(actors[1].1.expose_secret()).unwrap();
        let wa = sqlite.create_workspace(&sa, "same").unwrap();
        let wb = sqlite.create_workspace(&sb, "same").unwrap();
        let a = sqlite.select_scope(&sa, wa).unwrap();
        let b = sqlite.select_scope(&sb, wb).unwrap();
        for (workspace, owner) in [(wa, actors[0].0), (wb, actors[1].0)] {
            control
                .execute(
                    "INSERT INTO workspaces VALUES($1,'same')",
                    &[&workspace.as_text()],
                )
                .map_err(|_| Error::Storage)
                .unwrap();
            control
                .execute(
                    "INSERT INTO memberships VALUES($1,$2,'owner',1,1)",
                    &[&workspace.as_text(), &owner.as_text()],
                )
                .map_err(|_| Error::Storage)
                .unwrap();
        }
        for (idx, role) in [(2, Role::Member), (3, Role::Viewer), (4, Role::Member)] {
            sqlite.share(&a, actors[idx].0, role).unwrap();
            control
                .execute(
                    "INSERT INTO memberships VALUES($1,$2,$3,1,1)",
                    &[&wa.as_text(), &actors[idx].0.as_text(), &role.name()],
                )
                .map_err(|_| Error::Storage)
                .unwrap();
        }
        let sw = sqlite.authenticate(actors[2].1.expose_secret()).unwrap();
        let sv = sqlite.authenticate(actors[3].1.expose_secret()).unwrap();
        let worker = sqlite.select_scope(&sw, wa).unwrap();
        let viewer = sqlite.select_scope(&sv, wa).unwrap();
        let sr = sqlite.authenticate(actors[4].1.expose_secret()).unwrap();
        let reviewer = sqlite.select_scope(&sr, wa).unwrap();
        let _ = scenario!(sqlite, a, b, worker, viewer);
        let (sqlite_approved, sqlite_submission) =
            review_scenario!(sqlite, a, b, worker, viewer, reviewer);
        // Actual expiry, not a fabricated caller clock.
        let expiry_item = sqlite
            .create_work_item(&a, "project", "EXPIRED-1", "same")
            .unwrap();
        let expired = sqlite.claim_work_item(&worker, expiry_item, 1, 1).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while clock().unwrap() < expired.expires_at() {
            assert!(
                std::time::Instant::now() < deadline,
                "fixture clock did not advance"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(matches!(
            sqlite.renew_work_claim(&worker, &expired, 120),
            Err(Error::Unavailable)
        ));
        assert!(matches!(
            sqlite.submit_work(&worker, &expired, "expired", &evidence()),
            Err(Error::Unavailable)
        ));
        assert_eq!(
            sqlite
                .claim_work_item(&worker, expiry_item, 2, 120)
                .unwrap()
                .revision(),
            3
        );
        // Actual SQLite stale reviewer and worker cases, independent from PG.
        let held = sqlite
            .create_work_item(&a, "project", "HELD-1", "same")
            .unwrap();
        let claim = sqlite.claim_work_item(&worker, held, 1, 120).unwrap();
        let submission = sqlite
            .submit_work(&worker, &claim, "held", &evidence())
            .unwrap();
        sqlite.revoke(&a, actors[4].0).unwrap();
        sqlite.share(&a, actors[4].0, Role::Member).unwrap();
        assert!(matches!(
            sqlite.approve_work(&reviewer, held, submission, 3, "stale reviewer"),
            Err(Error::Unavailable)
        ));
        let reviewer = sqlite.select_scope(&sr, wa).unwrap();
        let reviewer_control = sqlite
            .create_work_item(&a, "project", "REVIEW-GEN", "same")
            .unwrap();
        let claim = sqlite
            .claim_work_item(&worker, reviewer_control, 1, 120)
            .unwrap();
        let exact = sqlite
            .submit_work(&worker, &claim, "done", &evidence())
            .unwrap();
        sqlite
            .approve_work(&reviewer, reviewer_control, exact, 3, "fresh reviewer")
            .unwrap();
        sqlite.revoke(&a, actors[2].0).unwrap();
        sqlite.share(&a, actors[2].0, Role::Member).unwrap();
        assert!(matches!(
            sqlite.approve_work(&reviewer, held, submission, 3, "stale worker"),
            Err(Error::Unavailable)
        ));
        assert_eq!(
            sqlite.read_work_item(&a, held).unwrap().state,
            WorkState::InReview
        );
        assert_eq!(sqlite.work_history(&a, held).unwrap().len(), 3);
        // Closed-file SQLite reference backup; no live file copy or sidecar.
        let sqlite_held = held;
        let sqlite_held_submission = submission;
        let approved_before = sqlite
            .read_work_approval(&a, sqlite_approved, sqlite_submission)
            .unwrap();
        let evidence_before = sqlite
            .read_work_submission(&a, sqlite_approved, sqlite_submission)
            .unwrap();
        let history_before = sqlite.work_history(&a, sqlite_approved).unwrap();
        drop(sqlite);
        let original_path = f.root.join("workspace-pilot.sqlite3");
        for suffix in ["-journal", "-wal", "-shm"] {
            assert!(
                !f.root
                    .join(format!("workspace-pilot.sqlite3{suffix}"))
                    .exists()
            );
        }
        let original_bytes = fs::read(&original_path).unwrap();
        let restored_dir = f.root.join("sqlite-restored");
        fs::create_dir(&restored_dir).unwrap();
        let restored_path = restored_dir.join("workspace-pilot.sqlite3");
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&restored_path)
            .unwrap();
        fs::copy(&original_path, &restored_path).unwrap();
        assert!(fs::read(&restored_path).unwrap() == original_bytes);
        let mut sqlite_restored = Repository::open(&restored_path).unwrap();
        let ra = sqlite_restored
            .authenticate(actors[0].1.expose_secret())
            .unwrap();
        let restored_a = sqlite_restored.select_scope(&ra, wa).unwrap();
        let rr = sqlite_restored
            .authenticate(actors[4].1.expose_secret())
            .unwrap();
        let restored_reviewer = sqlite_restored.select_scope(&rr, wa).unwrap();
        assert_eq!(
            sqlite_restored
                .read_work_approval(&restored_a, sqlite_approved, sqlite_submission)
                .unwrap(),
            approved_before
        );
        assert_eq!(
            sqlite_restored
                .read_work_submission(&restored_a, sqlite_approved, sqlite_submission)
                .unwrap(),
            evidence_before
        );
        assert_eq!(
            sqlite_restored
                .work_history(&restored_a, sqlite_approved)
                .unwrap(),
            history_before
        );
        assert!(matches!(
            sqlite_restored.approve_work(
                &restored_reviewer,
                sqlite_held,
                sqlite_held_submission,
                3,
                "no replay"
            ),
            Err(Error::Unavailable)
        ));
        assert_eq!(
            sqlite_restored
                .read_work_item(&restored_a, sqlite_held)
                .unwrap()
                .state,
            WorkState::InReview
        );
        let positive = sqlite_restored
            .create_work_item(&restored_a, "project", "RESTORED-POSITIVE", "same")
            .unwrap();
        assert_eq!(
            sqlite_restored
                .read_work_item(&restored_a, positive)
                .unwrap()
                .state,
            WorkState::Ready
        );
        drop(sqlite_restored);
        assert!(fs::read(&original_path).unwrap() == original_bytes);
        assert!(matches!(
            PgRepository::new(client(&f, "workboard_runtime", &f.runtime), Uuid::new_v4()),
            Err(Error::InvalidStore)
        ));
        let mut pg =
            PgRepository::new(client(&f, "workboard_runtime", &f.runtime), instance).unwrap();
        assert!(matches!(
            pg.authenticate("invalid"),
            Err(Error::Unavailable)
        ));
        let pa = pg.authenticate(actors[0].1.expose_secret()).unwrap();
        let pb = pg.authenticate(actors[1].1.expose_secret()).unwrap();
        let pw = pg.authenticate(actors[2].1.expose_secret()).unwrap();
        let pv = pg.authenticate(actors[3].1.expose_secret()).unwrap();
        let a = pg.select_scope(&pa, wa).unwrap();
        let b = pg.select_scope(&pb, wb).unwrap();
        let worker = pg.select_scope(&pw, wa).unwrap();
        let viewer = pg.select_scope(&pv, wa).unwrap();
        assert!(matches!(pg.select_scope(&pw, wb), Err(Error::Unavailable)));
        let pr = pg.authenticate(actors[4].1.expose_secret()).unwrap();
        let reviewer = pg.select_scope(&pr, wa).unwrap();
        let id = scenario!(pg, a, b, worker, viewer);
        let (approved, approved_submission) = review_scenario!(pg, a, b, worker, viewer, reviewer);
        let expiry_item = pg
            .create_work_item(&a, "project", "EXPIRED-1", "same")
            .unwrap();
        let expired = pg.claim_work_item(&worker, expiry_item, 1, 1).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while clock().unwrap() < expired.expires_at() {
            assert!(
                std::time::Instant::now() < deadline,
                "fixture clock did not advance"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(matches!(
            pg.renew_work_claim(&worker, &expired, 120),
            Err(Error::Unavailable)
        ));
        assert!(matches!(
            pg.submit_work(&worker, &expired, "expired", &evidence()),
            Err(Error::Unavailable)
        ));
        assert_eq!(
            pg.claim_work_item(&worker, expiry_item, 2, 120)
                .unwrap()
                .revision(),
            3
        );
        let held = pg
            .create_work_item(&a, "project", "HELD-1", "same")
            .unwrap();
        let claim = pg.claim_work_item(&worker, held, 1, 120).unwrap();
        let held_submission = pg
            .submit_work(&worker, &claim, "held", &evidence())
            .unwrap();
        member_transition(&mut control, wa, actors[4].0, 0);
        member_transition(&mut control, wa, actors[4].0, 1);
        assert!(matches!(
            pg.approve_work(&reviewer, held, held_submission, 3, "stale reviewer"),
            Err(Error::Unavailable)
        ));
        let reviewer = pg.select_scope(&pr, wa).unwrap();
        let reviewer_control = pg
            .create_work_item(&a, "project", "REVIEW-GEN", "same")
            .unwrap();
        let claim = pg
            .claim_work_item(&worker, reviewer_control, 1, 120)
            .unwrap();
        let exact = pg
            .submit_work(&worker, &claim, "done", &evidence())
            .unwrap();
        pg.approve_work(&reviewer, reviewer_control, exact, 3, "fresh reviewer")
            .unwrap();
        let stale_item = pg
            .create_work_item(&a, "project", "STALE-1", "same")
            .unwrap();
        let stale_claim = pg.claim_work_item(&worker, stale_item, 1, 120).unwrap();
        // Trusted host changes membership through the same workspace lock.
        let mut tx = control.transaction().map_err(|_| Error::Storage).unwrap();
        tx.query_one(
            "SELECT pg_catalog.pg_advisory_xact_lock(pg_catalog.hashtextextended($1,0))",
            &[&wa.as_text()],
        )
        .map_err(|_| Error::Storage)
        .unwrap();
        tx.execute("UPDATE memberships SET active=0,revision=revision+1 WHERE workspace_id=$1 AND principal_id=$2", &[&wa.as_text(),&actors[2].0.as_text()]).map_err(|_|Error::Storage).unwrap();
        tx.commit().map_err(|_| Error::Storage).unwrap();
        assert!(matches!(
            pg.read_work_item(&worker, id),
            Err(Error::Unavailable)
        ));
        let mut tx = control.transaction().map_err(|_| Error::Storage).unwrap();
        tx.query_one(
            "SELECT pg_catalog.pg_advisory_xact_lock(pg_catalog.hashtextextended($1,0))",
            &[&wa.as_text()],
        )
        .map_err(|_| Error::Storage)
        .unwrap();
        tx.execute("UPDATE memberships SET active=1,revision=revision+1 WHERE workspace_id=$1 AND principal_id=$2", &[&wa.as_text(),&actors[2].0.as_text()]).map_err(|_|Error::Storage).unwrap();
        tx.commit().map_err(|_| Error::Storage).unwrap();
        assert!(matches!(
            pg.claim_work_item(&worker, id, 2, 60),
            Err(Error::Unavailable)
        ));
        let fresh = pg.select_scope(&pw, wa).unwrap();
        assert!(matches!(
            pg.renew_work_claim(&worker, &stale_claim, 120),
            Err(Error::Unavailable)
        ));
        assert!(matches!(
            pg.renew_work_claim(&fresh, &stale_claim, 120),
            Err(Error::Unavailable)
        ));
        assert!(matches!(
            pg.submit_work(&fresh, &stale_claim, "stale", &evidence()),
            Err(Error::Unavailable)
        ));
        assert!(matches!(
            pg.approve_work(&reviewer, held, held_submission, 3, "stale worker"),
            Err(Error::Unavailable)
        ));
        assert_eq!(
            pg.read_work_item(&a, held).unwrap().state,
            WorkState::InReview
        );
        assert_eq!(pg.work_history(&a, held).unwrap().len(), 3);
        let replacement = pg.claim_work_item(&fresh, stale_item, 2, 120).unwrap();
        assert_ne!(replacement.generation, stale_claim.generation);
        assert!(matches!(
            pg.submit_work(&fresh, &stale_claim, "stale", &evidence()),
            Err(Error::Unavailable)
        ));
        let active = pg.claim_work_item(&fresh, id, 2, 120).unwrap();
        assert_eq!(active.revision(), 3);
        // Distinct driver connections contend for one exact issue revision.
        let race = pg
            .create_work_item(&a, "project", "RACE-1", "same")
            .unwrap();
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let winners = std::thread::scope(|threads| {
            let mut handles = Vec::new();
            for _ in 0..2 {
                let barrier = barrier.clone();
                let scope = fresh.clone();
                let f = &f;
                handles.push(threads.spawn(move || {
                    let mut repo =
                        PgRepository::new(client(f, "workboard_runtime", &f.runtime), instance)
                            .unwrap();
                    barrier.wait();
                    match repo.claim_work_item(&scope, race, 1, 60) {
                        Ok(_) => 1,
                        Err(Error::Unavailable) => 0,
                        Err(e) => panic!("{e}"),
                    }
                }));
            }
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap())
                .sum::<i32>()
        });
        assert_eq!(winners, 1);
        assert_eq!(pg.work_history(&a, race).unwrap().len(), 2);
        drop(pg);
        // Restricted runtime cannot rewrite or remove even synthetic evidence
        // and review records. Use separate statements, not an aborted tx.
        let mut restricted = client(&f, "workboard_runtime", &f.runtime);
        for sql in [
            "UPDATE workboard_pg_preview.work_submissions SET summary='changed'",
            "DELETE FROM workboard_pg_preview.work_submissions",
            "UPDATE workboard_pg_preview.work_approvals SET note='changed'",
            "DELETE FROM workboard_pg_preview.work_approvals",
        ] {
            let err = restricted
                .execute(sql, &[])
                .expect_err("fixture runtime must not mutate review records");
            assert_eq!(
                err.code(),
                Some(&postgres::error::SqlState::INSUFFICIENT_PRIVILEGE)
            );
        }
        drop(restricted);
        let mut reopened =
            PgRepository::new(client(&f, "workboard_runtime", &f.runtime), instance).unwrap();
        assert_eq!(reopened.read_work_item(&a, id).unwrap().revision, 3);
        assert_eq!(reopened.work_history(&a, id).unwrap().len(), 3);
        assert_eq!(
            reopened
                .read_work_approval(&a, approved, approved_submission)
                .unwrap()
                .revision,
            5
        );
        let renewed = reopened.renew_work_claim(&fresh, &active, 600).unwrap();
        assert_eq!(renewed.revision(), 4);
        assert!(matches!(
            reopened.renew_work_claim(&fresh, &active, 120),
            Err(Error::Unavailable)
        ));
        // Simulate a separate store identity on an exact cloned database. The
        // trusted fixture creates the clone only inside its disposable cluster.
        drop(reopened);
        drop(control);
        let mut root = client_database(&f, "fixture_admin", &f.admin, "postgres");
        root.batch_execute("CREATE DATABASE workboard_other TEMPLATE workboard_contract")
            .map_err(|_| Error::Storage)
            .unwrap();
        root.batch_execute("REVOKE ALL ON DATABASE workboard_other FROM PUBLIC; GRANT CONNECT ON DATABASE workboard_other TO workboard_runtime;").map_err(|_|Error::Storage).unwrap();
        let mut other_control = client_database(&f, "fixture_admin", &f.admin, "workboard_other");
        let other_instance = Uuid::new_v4();
        other_control
            .execute(
                "UPDATE workboard_pg_preview.preview_identity SET instance=$1",
                &[&other_instance.to_string()],
            )
            .map_err(|_| Error::Storage)
            .unwrap();
        let mut other = PgRepository::new(
            client_database(&f, "workboard_runtime", &f.runtime, "workboard_other"),
            other_instance,
        )
        .unwrap();
        let other_worker = other.authenticate(actors[2].1.expose_secret()).unwrap();
        let other_scope = other.select_scope(&other_worker, wa).unwrap();
        assert!(matches!(
            other.renew_work_claim(&other_scope, &renewed, 120),
            Err(Error::Unavailable)
        ));
        assert!(matches!(
            other.submit_work(&other_scope, &renewed, "wrong origin", &evidence()),
            Err(Error::Unavailable)
        ));
        assert!(matches!(
            other.read_work_item(&fresh, id),
            Err(Error::Unavailable)
        ));
        assert_eq!(other.read_work_item(&other_scope, id).unwrap().revision, 4);
        assert_eq!(other.work_history(&other_scope, id).unwrap().len(), 4);
        drop(other);
        drop(other_control);
        // Workers quiescent. Actual custom dump and restore into another
        // fresh logical database rather than a template copy.
        let mut source = client(&f, "fixture_admin", &f.admin);
        let before = snapshot(&mut source);
        let source_marker: String = source
            .query_one(
                "SELECT instance FROM workboard_pg_preview.preview_identity WHERE singleton=1",
                &[],
            )
            .map_err(|_| Error::Storage)
            .unwrap()
            .get(0);
        assert_eq!(source_marker, instance.to_string());
        drop(source);
        let archive = f.root.join("rust-preview.dump");
        assert!(!archive.exists());
        backup_tool(&f, false, &archive);
        private_file(&archive).unwrap();
        assert!(fs::metadata(&archive).unwrap().len() > 0);
        root.batch_execute("CREATE DATABASE workboard_restored")
            .map_err(|_| Error::Storage)
            .unwrap();
        root.batch_execute("REVOKE ALL ON DATABASE workboard_restored FROM PUBLIC; GRANT CONNECT ON DATABASE workboard_restored TO workboard_runtime").map_err(|_|Error::Storage).unwrap();
        backup_tool(&f, true, &archive);
        let mut restored_control =
            client_database(&f, "fixture_admin", &f.admin, "workboard_restored");
        assert!(
            snapshot(&mut restored_control) == before,
            "logical restore row/ACL snapshot mismatch"
        );
        assert_eq!(
            restored_control
                .query_one(
                    "SELECT instance FROM workboard_pg_preview.preview_identity WHERE singleton=1",
                    &[]
                )
                .map_err(|_| Error::Storage)
                .unwrap()
                .get::<_, String>(0),
            source_marker
        );
        // Trusted fixture ownership, no runtime client active. Rotate the
        // restored logical origin before opening any typed repository.
        let restored_instance = Uuid::new_v4();
        assert_eq!(restored_control.execute("UPDATE workboard_pg_preview.preview_identity SET instance=$1 WHERE singleton=1", &[&restored_instance.to_string()]).map_err(|_|Error::Storage).unwrap(),1);
        assert!(
            snapshot(&mut restored_control) == before,
            "marker rotation changed restored rows/ACLs"
        );
        let mut restored_runtime =
            client_database(&f, "workboard_runtime", &f.runtime, "workboard_restored");
        check_restricted(&mut restored_runtime);
        assert!(matches!(
            PgRepository::new(
                client_database(&f, "workboard_runtime", &f.runtime, "workboard_restored"),
                instance
            ),
            Err(Error::InvalidStore)
        ));
        let mut restored = PgRepository::new(restored_runtime, restored_instance).unwrap();
        let restored_owner = restored.authenticate(actors[0].1.expose_secret()).unwrap();
        let owner_scope = restored.select_scope(&restored_owner, wa).unwrap();
        let restored_worker = restored.authenticate(actors[2].1.expose_secret()).unwrap();
        let worker_scope = restored.select_scope(&restored_worker, wa).unwrap();
        let restored_reviewer = restored.authenticate(actors[4].1.expose_secret()).unwrap();
        let reviewer_scope = restored.select_scope(&restored_reviewer, wa).unwrap();
        assert!(matches!(
            restored.select_scope(&pw, wa),
            Err(Error::Unavailable)
        ));
        assert!(matches!(
            restored.read_work_item(&fresh, id),
            Err(Error::Unavailable)
        ));
        assert!(matches!(
            restored.renew_work_claim(&worker_scope, &renewed, 120),
            Err(Error::Unavailable)
        ));
        assert!(matches!(
            restored.submit_work(&worker_scope, &renewed, "no replay", &evidence()),
            Err(Error::Unavailable)
        ));
        assert!(matches!(
            restored.approve_work(&reviewer, approved, approved_submission, 4, "old receipt"),
            Err(Error::Unavailable)
        ));
        assert!(matches!(
            restored.approve_work(
                &reviewer_scope,
                approved,
                approved_submission,
                4,
                "old receipt"
            ),
            Err(Error::Unavailable)
        ));
        assert!(matches!(
            restored.approve_work(&reviewer_scope, held, held_submission, 3, "held"),
            Err(Error::Unavailable)
        ));
        assert!(matches!(
            restored.claim_work_item(&worker_scope, id, 4, 120),
            Err(Error::Unavailable)
        ));
        assert_eq!(
            restored.read_work_item(&owner_scope, id).unwrap().state,
            WorkState::Claimed
        );
        assert_eq!(
            restored.read_work_item(&owner_scope, held).unwrap().state,
            WorkState::InReview
        );
        assert_eq!(
            restored
                .read_work_approval(&owner_scope, approved, approved_submission)
                .unwrap()
                .revision,
            5
        );
        assert_eq!(
            restored
                .read_work_submission(&owner_scope, approved, approved_submission)
                .unwrap()
                .evidence,
            evidence()
        );
        assert_eq!(
            restored.work_history(&owner_scope, approved).unwrap().len(),
            5
        );
        assert!(
            snapshot(&mut restored_control) == before,
            "read or refusal changed restored rows"
        );
        let positive = restored
            .create_work_item(&owner_scope, "project", "RESTORED-POSITIVE", "same")
            .unwrap();
        assert_eq!(
            restored
                .claim_work_item(&worker_scope, positive, 1, 120)
                .unwrap()
                .revision(),
            2
        );
        assert_eq!(
            restored.work_history(&owner_scope, positive).unwrap().len(),
            2
        );
        drop(restored);
        drop(restored_control);
        let mut source = client(&f, "fixture_admin", &f.admin);
        assert!(
            snapshot(&mut source) == before,
            "restore mutated original database"
        );
        assert_eq!(
            source
                .query_one(
                    "SELECT instance FROM workboard_pg_preview.preview_identity WHERE singleton=1",
                    &[]
                )
                .map_err(|_| Error::Storage)
                .unwrap()
                .get::<_, String>(0),
            source_marker
        );
        drop(source);
        println!(
            "PASS: actual pg_dump/pg_restore rows, ACLs, fresh origin, held state and original database; closed SQLite file restore"
        );
        held_lock_revocation(&f, instance, wa, actors[4].0, reviewer);
    }
}

#[cfg(all(test, feature = "postgres-tls-preview"))]
mod tls_fixture;
