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
/// Readback of a committed claim, not a lease capability. Renewal and
/// submission will require a separately qualified origin-bound lease proof.
pub struct PgClaim {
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
        let now = i64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| Error::Storage)?
                .as_secs(),
        )
        .map_err(|_| Error::Storage)?;
        if !(1..=3600).contains(&seconds) {
            return Err(Error::InvalidValue);
        }
        let expires_at = now.checked_add(seconds).ok_or(Error::Storage)?;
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
                let current:bool=tx.query_one("SELECT EXISTS(SELECT 1 FROM memberships WHERE workspace_id=$1 AND principal_id=$2 AND revision=$3 AND active=1 AND role IN ('owner','member'))", &[&scope.workspace.as_text(),&worker,&rev])?.try_get(0)?;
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
        let revision = expected.checked_add(1).ok_or(Error::Storage)?;
        if tx.execute("UPDATE work_items SET state='claimed',revision=$1 WHERE workspace_id=$2 AND id=$3 AND revision=$4", &[&revision,&scope.workspace.as_text(),&id.as_text(),&expected])?!=1{return Err(Error::Unavailable)}
        let generation = Uuid::new_v4().to_string();
        tx.execute("INSERT INTO work_claims(workspace_id,item_id,principal_id,membership_revision,generation,expires_at) VALUES($1,$2,$3,$4,$5,$6)", &[&scope.workspace.as_text(),&id.as_text(),&scope.actor.id.as_text(),&scope.revision,&generation,&expires_at])?;
        event(&mut tx, scope, id, revision, "claimed")?;
        tx.commit()?;
        Ok(PgClaim {
            item: id,
            revision,
            expires_at,
        })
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
        instance: String,
        admin: String,
        runtime: String,
    }
    fn client(f: &Fixture, role: &str, password: &str) -> Client {
        assert!(password.len() == 48 && password.bytes().all(|v| v.is_ascii_hexdigit()));
        Config::new()
            .host("127.0.0.1")
            .port(f.port)
            .user(role)
            .password(password)
            .dbname("workboard_contract")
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
        for (idx, role) in [(2, Role::Member), (3, Role::Viewer)] {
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
        let _ = scenario!(sqlite, a, b, worker, viewer);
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
        let id = scenario!(pg, a, b, worker, viewer);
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
        assert_eq!(pg.claim_work_item(&fresh, id, 2, 60).unwrap().revision(), 3);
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
        let mut reopened =
            PgRepository::new(client(&f, "workboard_runtime", &f.runtime), instance).unwrap();
        assert_eq!(reopened.read_work_item(&a, id).unwrap().revision, 3);
        assert_eq!(reopened.work_history(&a, id).unwrap().len(), 3);
    }
}
