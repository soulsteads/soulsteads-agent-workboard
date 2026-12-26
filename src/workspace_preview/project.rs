//! Explicit project selection and actual IssueCreate fields in the isolated
//! v4 workspace pilot. Workspace roles are inherited; project-specific
//! private ACLs, live transport, and production migration are absent.
use super::*;
use crate::model::{IssueKind, Priority, Project};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

opaque_id!(ProjectId);

pub(super) const PROJECT_SCHEMA: &str = "
CREATE TABLE project_catalog (
 workspace_id TEXT NOT NULL REFERENCES workspaces(id),
 id TEXT NOT NULL,
 project_key TEXT NOT NULL,
 name TEXT NOT NULL,
 description TEXT NOT NULL,
 issued_count INTEGER NOT NULL CHECK(typeof(issued_count)='integer' AND issued_count>=0),
 PRIMARY KEY(workspace_id,id), UNIQUE(workspace_id,project_key),
 UNIQUE(workspace_id,id,project_key)
);
";

#[derive(Debug)]
pub struct ProjectRecord {
    pub id: ProjectId,
    pub project: Project,
}

/// Private selected project authority derived only from a current verified
/// workspace scope; no caller-asserted ID is itself authority.
#[derive(Clone)]
pub struct SelectedProject<S> {
    pub(super) workspace: S,
    pub(super) project: ProjectId,
    pub(super) key: String,
}
pub type ProjectScope = SelectedProject<WorkspaceScope>;
impl<S> SelectedProject<S> {
    pub fn id(&self) -> ProjectId {
        self.project
    }
    pub fn key(&self) -> &str {
        &self.key
    }
}

/// Real supplied IssueCreate fields supported by this pilot. References
/// requiring assignee/parent/sprint authorization are intentionally absent;
/// command mapping must refuse them rather than ignore them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectIssueFields {
    pub kind: IssueKind,
    pub description: String,
    pub acceptance_criteria: Vec<String>,
    pub labels: Vec<String>,
    pub estimate: Option<f64>,
    pub priority: Priority,
    pub metadata: BTreeMap<String, Value>,
}

fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 16 && key.bytes().all(|b| b.is_ascii_uppercase())
}
fn valid_nonempty(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 100_000
}
pub(super) fn validate_project(project: &Project) -> Result<(), Error> {
    if !valid_key(&project.key)
        || !valid_nonempty(&project.name)
        || project.description.len() > 256 * 1024
    {
        return Err(Error::InvalidValue);
    }
    Ok(())
}

pub(super) fn encoded_fields(title: &str, fields: &ProjectIssueFields) -> Result<String, Error> {
    // Mirror current legacy input validation for the supported fields; no
    // truncation, trim, filtering or fabricated defaults. This pilot imposes
    // a separate bounded stored JSON envelope.
    if !valid_nonempty(title)
        || fields.kind == IssueKind::Subtask
        || fields.labels.len() > 100
        || fields
            .labels
            .iter()
            .any(|label| label.trim().is_empty() || label.len() > 100)
        || fields
            .estimate
            .is_some_and(|estimate| !estimate.is_finite() || estimate < 0.0)
    {
        return Err(Error::InvalidValue);
    }
    let encoded = serde_json::to_string(fields).map_err(|_| Error::InvalidValue)?;
    if encoded.len() > 256 * 1024 {
        return Err(Error::InvalidValue);
    }
    Ok(encoded)
}

pub(super) type ProjectRow = (String, String, String, String);
pub(super) fn record(row: ProjectRow) -> Result<ProjectRecord, Error> {
    let (id, key, name, description) = row;
    Ok(ProjectRecord {
        id: ProjectId::parse(&id).map_err(|_| Error::InvalidStore)?,
        project: Project {
            key,
            name,
            description,
        },
    })
}

fn verify_project(tx: &Connection, scope: &ProjectScope, action: Action) -> Result<(), Error> {
    authorize(tx, &scope.workspace, action)?;
    let exists:bool=tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM project_catalog WHERE workspace_id=?1 AND id=?2 AND project_key=?3)",
        params![scope.workspace.workspace.as_text(),scope.project.as_text(),scope.key],|r|r.get(0))?;
    if exists {
        Ok(())
    } else {
        Err(Error::Unavailable)
    }
}

impl Repository {
    /// Explicit project creation belongs to the workspace owner. Members
    /// can create issues in that project; viewers can only inspect it.
    pub fn create_project(
        &mut self,
        scope: &WorkspaceScope,
        project: Project,
    ) -> Result<ProjectRecord, Error> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        authorize(&tx, scope, Action::Manage)?;
        validate_project(&project)?;
        // Never silently adopt the preceding generic ready-item fixture rows
        // under a newly catalogued project. Both paths remain distinct.
        let generic: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM work_items WHERE workspace_id=?1 AND project_id IS NULL
              AND (project=?2 OR substr(issue_key,1,length(?2)+1)=?2||'-'))",
            params![scope.workspace.as_text(), project.key],
            |r| r.get(0),
        )?;
        if generic {
            return Err(Error::Unavailable);
        }
        let id = ProjectId::new();
        let changes = tx.execute(
            "INSERT INTO project_catalog(workspace_id,id,project_key,name,description,issued_count)
             VALUES(?1,?2,?3,?4,?5,0) ON CONFLICT(workspace_id,project_key) DO NOTHING",
            params![
                scope.workspace.as_text(),
                id.as_text(),
                project.key,
                project.name,
                project.description
            ],
        )?;
        if changes != 1 {
            return Err(Error::Unavailable);
        }
        tx.commit()?;
        Ok(ProjectRecord { id, project })
    }

    pub fn list_projects(&mut self, scope: &WorkspaceScope) -> Result<Vec<ProjectRecord>, Error> {
        let tx = self.conn.transaction()?;
        authorize(&tx, scope, Action::Read)?;
        let rows = {
            let mut stmt=tx.prepare("SELECT id,project_key,name,description FROM project_catalog WHERE workspace_id=?1 ORDER BY project_key")?;
            stmt.query_map([scope.workspace.as_text()], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<Result<Vec<_>, _>>()?
        };
        let records = rows
            .into_iter()
            .map(record)
            .collect::<Result<Vec<_>, _>>()?;
        tx.commit()?;
        Ok(records)
    }

    pub fn select_project(
        &mut self,
        scope: &WorkspaceScope,
        key: &str,
    ) -> Result<ProjectScope, Error> {
        let tx = self.conn.transaction()?;
        authorize(&tx, scope, Action::Read)?;
        let row:ProjectRow=tx.query_row(
            "SELECT id,project_key,name,description FROM project_catalog WHERE workspace_id=?1 AND project_key=?2",
            params![scope.workspace.as_text(),key],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?.ok_or(Error::Unavailable)?;
        let project = record(row)?;
        tx.commit()?;
        Ok(ProjectScope {
            workspace: scope.clone(),
            project: project.id,
            key: project.project.key,
        })
    }

    pub fn select_project_id(
        &mut self,
        scope: &WorkspaceScope,
        id: ProjectId,
    ) -> Result<ProjectScope, Error> {
        let tx = self.conn.transaction()?;
        authorize(&tx, scope, Action::Read)?;
        let row:ProjectRow=tx.query_row(
            "SELECT id,project_key,name,description FROM project_catalog WHERE workspace_id=?1 AND id=?2",
            params![scope.workspace.as_text(),id.as_text()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?.ok_or(Error::Unavailable)?;
        let project = record(row)?;
        tx.commit()?;
        Ok(ProjectScope {
            workspace: scope.clone(),
            project: project.id,
            key: project.project.key,
        })
    }

    /// Allocate the actual project-style key and persist exactly supported
    /// IssueCreate fields in Backlog, in the same scoped writer transaction.
    pub fn create_project_issue(
        &mut self,
        scope: &ProjectScope,
        title: &str,
        fields: ProjectIssueFields,
    ) -> Result<WorkItem, Error> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        verify_project(&tx, scope, Action::Write)?;
        let encoded = encoded_fields(title, &fields)?;
        let count:i64=tx.query_row(
            "UPDATE project_catalog SET issued_count=issued_count+1 WHERE workspace_id=?1 AND id=?2 AND project_key=?3 RETURNING issued_count",
            params![scope.workspace.workspace.as_text(),scope.project.as_text(),scope.key],|r|r.get(0))?;
        let key = format!("{}-{count}", scope.key);
        let collision: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM work_items WHERE workspace_id=?1 AND issue_key=?2)",
            params![scope.workspace.workspace.as_text(), key],
            |r| r.get(0),
        )?;
        if collision {
            return Err(Error::Unavailable);
        }
        let id = WorkItemId::new_project_item();
        tx.execute(
            "INSERT INTO work_items(workspace_id,id,project,issue_key,title,state,revision,project_id,issue_fields)
             VALUES(?1,?2,?3,?4,?5,'backlog',1,?6,?7)",
            params![scope.workspace.workspace.as_text(),id.as_text(),scope.key,key,title,scope.project.as_text(),encoded])?;
        domain::append_event(&tx, &scope.workspace, id, 1, "created")?;
        tx.commit()?;
        Ok(WorkItem {
            id,
            project: scope.key.clone(),
            key,
            title: title.into(),
            state: WorkState::Backlog,
            revision: 1,
            submission: None,
            project_id: Some(scope.project),
            fields: Some(fields),
        })
    }

    pub fn read_project_issue(
        &mut self,
        scope: &ProjectScope,
        item: WorkItemId,
    ) -> Result<WorkItem, Error> {
        let tx = self.conn.transaction()?;
        verify_project(&tx, scope, Action::Read)?;
        let row = domain::project_item_row(&tx, scope.workspace.workspace, item, scope.project)?;
        tx.commit()?;
        Ok(row)
    }

    pub fn list_project_issues(&mut self, scope: &ProjectScope) -> Result<Vec<WorkItem>, Error> {
        let tx = self.conn.transaction()?;
        verify_project(&tx, scope, Action::Read)?;
        let rows = domain::list_rows(&tx, scope.workspace.workspace, Some(scope.project))?;
        tx.commit()?;
        Ok(rows)
    }

    /// Narrow real Backlog -> Ready transition. No arbitrary state setter,
    /// reopening or dependency/assignment bypass.
    pub fn ready_project_issue(
        &mut self,
        scope: &ProjectScope,
        item: WorkItemId,
        expected_revision: i64,
    ) -> Result<WorkItem, Error> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        verify_project(&tx, scope, Action::Write)?;
        let mut row =
            domain::project_item_row(&tx, scope.workspace.workspace, item, scope.project)?;
        if row.revision != expected_revision || row.state != WorkState::Backlog {
            return Err(Error::Unavailable);
        }
        row.revision = domain::advance(
            &tx,
            &scope.workspace,
            item,
            expected_revision,
            "ready",
            "ready",
        )?;
        row.state = WorkState::Ready;
        tx.commit()?;
        Ok(row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Store,
        model::{Command, Issue},
        workspace_preview::compat::{
            CompatibilityAdapter, CompatibilityError, CompatibilityResponse,
        },
    };
    use serde_json::json;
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
    fn project(key: &str) -> Project {
        Project {
            key: key.into(),
            name: "Shared planning".into(),
            description: "Line one\nLine two".into(),
        }
    }
    fn fields() -> ProjectIssueFields {
        ProjectIssueFields {
            kind: IssueKind::Story,
            description: "Preserve description\nexactly".into(),
            acceptance_criteria: vec!["First".into(), "Second".into()],
            labels: vec![" needs review ".into(), "ux".into()],
            estimate: Some(2.5),
            priority: Priority::High,
            metadata: BTreeMap::from([("fixture".into(), json!({"nested":[1,true,"value"]}))]),
        }
    }
    fn denied<T>(result: Result<T, Error>) {
        assert!(matches!(result, Err(Error::Unavailable)));
    }
    fn unsupported(result: Result<CompatibilityResponse, CompatibilityError>) {
        assert!(matches!(result, Err(CompatibilityError::Unsupported(_))));
    }
    fn command(value: Value) -> Command {
        serde_json::from_value(value).unwrap()
    }
    fn legacy(store: &mut Store, actor: &str, value: Value) -> Value {
        store.execute(actor, command(value)).unwrap()
    }
    fn exec(adapter: &mut CompatibilityAdapter, db: &mut Repository, value: Value) -> Value {
        serde_json::to_value(adapter.execute(db, command(value)).unwrap()).unwrap()
    }
    fn compare_issue(pilot: &Value, legacy: &Issue) {
        let actual = serde_json::to_value(legacy).unwrap();
        for name in [
            "key",
            "project",
            "kind",
            "title",
            "description",
            "acceptance_criteria",
            "labels",
            "estimate",
            "priority",
            "metadata",
            "state",
            "revision",
        ] {
            assert_eq!(
                pilot[name], actual[name],
                "mismatched supported field: {name}"
            );
        }
        for missing in [
            "assignee",
            "parent",
            "sprint",
            "created_at",
            "updated_at",
            "lease",
        ] {
            assert!(pilot.get(missing).is_none(), "invented field: {missing}");
        }
    }

    #[test]
    fn actual_project_and_issue_create_preserve_each_supported_field_and_lifecycle() {
        let (dir, path) = fixture();
        let mut db = Repository::create(&path).unwrap();
        let owner = enroll(&mut db, PrincipalKind::Human, "Owner");
        let worker = enroll(&mut db, PrincipalKind::Agent, "Worker");
        let reviewer = enroll(&mut db, PrincipalKind::Agent, "Reviewer");
        let w = db.create_workspace(&owner, "Team").unwrap();
        let os = db.select_scope(&owner, w).unwrap();
        db.share(&os, worker.id(), Role::Member).unwrap();
        db.share(&os, reviewer.id(), Role::Member).unwrap();
        let mut oa = CompatibilityAdapter::new(os.clone());
        let mut wa = CompatibilityAdapter::new(db.select_scope(&worker, w).unwrap());
        let mut ra = CompatibilityAdapter::new(db.select_scope(&reviewer, w).unwrap());
        let mut legacy_store = Store::open(dir.path().join("workboard.sqlite3")).unwrap();
        for actor in ["worker", "reviewer"] {
            legacy(
                &mut legacy_store,
                actor,
                json!({"op":"agent_register","id":actor,"name":actor}),
            );
        }
        let create_project = json!({"op":"project_create","key":"RV","name":"  Shared planning  ","description":"Line one\nLine two"});
        let legacy_project = legacy(&mut legacy_store, "worker", create_project.clone());
        let pilot_project = exec(&mut oa, &mut db, create_project);
        for name in ["key", "name", "description"] {
            assert_eq!(pilot_project["project"][name], legacy_project[name]);
        }
        let legacy_projects = legacy(&mut legacy_store, "worker", json!({"op":"project_list"}));
        let pilot_projects = exec(&mut wa, &mut db, json!({"op":"project_list"}));
        assert_eq!(pilot_projects["projects"][0], pilot_project["project"]);
        for name in ["key", "name", "description"] {
            assert_eq!(
                pilot_projects["projects"][0][name],
                legacy_projects[0][name]
            );
        }
        let create = json!({"op":"issue_create","project":"RV","kind":"story","title":"  Exact title  ",
            "description":"Preserve description\nexactly","acceptance_criteria":["First","Second"],
            "labels":[" needs review ","ux"],"estimate":2.5,"priority":"high",
            "metadata":{"fixture":{"nested":[1,true,"value"]}}});
        let old: Issue =
            serde_json::from_value(legacy(&mut legacy_store, "worker", create.clone())).unwrap();
        let pilot = exec(&mut wa, &mut db, create);
        compare_issue(&pilot["issue"], &old);
        assert_eq!(pilot["issue"]["key"], "RV-1");
        assert_eq!(pilot["issue"]["state"], "backlog");
        assert_eq!(
            pilot["issue"]["project_id"],
            pilot_project["project"]["project_id"]
        );
        let selected = db.select_project(&os, "RV").unwrap();
        let id = WorkItemId::parse(pilot["issue"]["item_id"].as_str().unwrap()).unwrap();
        assert_eq!(
            db.read_project_issue(&selected, id).unwrap().fields,
            Some(fields())
        );
        let claim = json!({"op":"issue_claim","project":"RV","key":"RV-1","lease_seconds":120});
        assert!(legacy(&mut legacy_store, "worker", claim.clone())["claimed"].is_null());
        assert!(matches!(
            wa.execute(&mut db, command(claim.clone())),
            Err(CompatibilityError::Workspace(Error::Unavailable))
        ));
        let ready =
            json!({"op":"issue_transition","key":"RV-1","expected_revision":1,"state":"ready"});
        let old_ready: Issue =
            serde_json::from_value(legacy(&mut legacy_store, "worker", ready.clone())).unwrap();
        let pilot_ready = exec(&mut wa, &mut db, ready);
        compare_issue(&pilot_ready["issue"], &old_ready);
        let old_claim: Issue = serde_json::from_value(
            legacy(&mut legacy_store, "worker", claim.clone())["claimed"].clone(),
        )
        .unwrap();
        let pilot_claim = exec(&mut wa, &mut db, claim);
        compare_issue(&pilot_claim["issue"], &old_claim);
        let old_lease = old_claim.lease.as_ref().unwrap();
        let mut submit = json!({"op":"issue_submit","key":"RV-1","expected_revision":old_claim.revision,
            "lease_token":old_lease.token,"summary":"Work","evidence":[{"reference":"fixture","summary":"Proof"}]});
        let old_submit: Issue =
            serde_json::from_value(legacy(&mut legacy_store, "worker", submit.clone())).unwrap();
        submit.as_object_mut().unwrap().remove("lease_token");
        let pilot_submit = exec(&mut wa, &mut db, submit);
        compare_issue(&pilot_submit["issue"], &old_submit);
        let mut review = json!({"op":"issue_review","key":"RV-1","expected_revision":old_submit.revision,
            "submission_id":old_submit.submission.as_ref().unwrap().id,"approved":true,"note":"Independent review"});
        let old_review: Issue =
            serde_json::from_value(legacy(&mut legacy_store, "reviewer", review.clone())).unwrap();
        review["submission_id"] = pilot_submit["submission"]["id"].clone();
        let pilot_review = exec(&mut ra, &mut db, review);
        compare_issue(&pilot_review["issue"], &old_review);
        assert_eq!(pilot_review["issue"]["review_approved"], true);
        let events = json!({"op":"events","key":"RV-1"});
        let old_events = legacy(&mut legacy_store, "worker", events.clone());
        let pilot_events = exec(&mut oa, &mut db, events);
        assert_eq!(
            old_events
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e["action"].as_str().unwrap())
                .collect::<Vec<_>>(),
            pilot_events["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e["action"].as_str().unwrap())
                .collect::<Vec<_>>()
        );
        // Actual default priority and an empty description/criteria are data,
        // not guessed placeholders; the second independent key is monotonic.
        for invalid in [
            json!({"op":"issue_create","project":"RV","kind":"task","title":" "}),
            json!({"op":"issue_create","project":"RV","kind":"task","title":"Negative","estimate":-1}),
        ] {
            assert_eq!(
                legacy_store
                    .execute("worker", command(invalid.clone()))
                    .unwrap_err()
                    .code(),
                "invalid"
            );
            assert!(matches!(
                wa.execute(&mut db, command(invalid)),
                Err(CompatibilityError::Workspace(Error::InvalidValue))
            ));
        }
        let default =
            json!({"op":"issue_create","project":"RV","kind":"task","title":"Default task"});
        let old_default: Issue =
            serde_json::from_value(legacy(&mut legacy_store, "worker", default.clone())).unwrap();
        let pilot_default = exec(&mut wa, &mut db, default);
        compare_issue(&pilot_default["issue"], &old_default);
        assert_eq!(pilot_default["issue"]["key"], "RV-2");
        assert_eq!(pilot_default["issue"]["priority"], "medium");
        drop(db);
        let mut db = Repository::open(&path).unwrap();
        let readback = exec(&mut oa, &mut db, json!({"op":"issue_get","key":"RV-1"}));
        assert_eq!(readback["issue"], pilot_review["issue"]);
        assert_eq!(db.list_project_issues(&selected).unwrap().len(), 2);
    }

    #[test]
    fn typed_project_authority_scope_counters_and_refusal_are_atomic() {
        let (_dir, path) = fixture();
        let mut db = Repository::create(&path).unwrap();
        let a = enroll(&mut db, PrincipalKind::Human, "Same");
        let b = enroll(&mut db, PrincipalKind::Human, "Same");
        let member = enroll(&mut db, PrincipalKind::Agent, "Member");
        let viewer = enroll(&mut db, PrincipalKind::Human, "Viewer");
        let x = db.create_workspace(&a, "Team").unwrap();
        let y = db.create_workspace(&b, "Team").unwrap();
        let ax = db.select_scope(&a, x).unwrap();
        let by = db.select_scope(&b, y).unwrap();
        db.share(&ax, member.id(), Role::Member).unwrap();
        db.share(&ax, viewer.id(), Role::Viewer).unwrap();
        let mx = db.select_scope(&member, x).unwrap();
        let vx = db.select_scope(&viewer, x).unwrap();
        let px = db.create_project(&ax, project("RV")).unwrap();
        let py = db.create_project(&by, project("RV")).unwrap();
        assert_ne!(px.id, py.id);
        denied(db.create_project(&mx, project("BAD")));
        denied(db.create_project(&vx, project("BAD")));
        denied(db.create_project(&ax, project("RV")));
        assert!(matches!(
            db.create_project(&ax, project("lower")),
            Err(Error::InvalidValue)
        ));
        let other = db.create_project(&by, project("OTHER")).unwrap();
        let alternate = db.create_project(&ax, project("SECOND")).unwrap();
        denied(db.select_project_id(&ax, py.id));
        denied(db.select_project(&ax, "OTHER"));
        assert_eq!(db.list_projects(&vx).unwrap().len(), 2);
        let xsel = db.select_project_id(&mx, px.id).unwrap();
        let ysel = db.select_project_id(&by, py.id).unwrap();
        let vsel = db.select_project_id(&vx, px.id).unwrap();
        let xother = db.select_project_id(&ax, alternate.id).unwrap();
        let yother = db.select_project_id(&by, other.id).unwrap();
        let first = db.create_project_issue(&xsel, "Same", fields()).unwrap();
        let foreign = db.create_project_issue(&ysel, "Same", fields()).unwrap();
        assert_eq!(first.key, foreign.key);
        assert_ne!(first.id, foreign.id);
        // Schema constraint proof in a disposable fixture: a foreign project
        // ID with this workspace and matching visible project key is not a valid FK.
        let invalid_fk = db.conn.execute(
            "INSERT INTO work_items(workspace_id,id,project,issue_key,title,state,revision,project_id,issue_fields)
             VALUES(?1,?2,'RV','RV-99','Cross project','backlog',1,?3,?4)",
            params![x.as_text(),Uuid::new_v4().to_string(),py.id.as_text(),serde_json::to_string(&fields()).unwrap()],
        ).unwrap_err();
        assert!(
            matches!(invalid_fk,rusqlite::Error::SqliteFailure(e,_) if e.extended_code==rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY)
        );
        assert_eq!(db.read_project_issue(&vsel, first.id).unwrap(), first);
        denied(db.read_project_issue(&xsel, foreign.id));
        denied(db.read_project_issue(&xother, first.id));
        denied(db.read_project_issue(&yother, first.id));
        denied(db.create_project_issue(&vsel, "Forbidden", fields()));
        denied(db.ready_project_issue(&vsel, first.id, 1));
        denied(db.ready_project_issue(&xother, first.id, 1));
        denied(db.create_work_item(&ax, "RV", "BYPASS", "Ready bypass"));
        denied(db.create_work_item(&ax, "OTHERLABEL", "RV-99", "Reserved generated key"));
        db.create_work_item(&ax, "OLD", "OLD-1", "Earlier generic fixture")
            .unwrap();
        denied(db.create_project(&ax, project("OLD")));
        db.create_work_item(&ax, "GENERIC", "FUTURE-1", "Reserved key")
            .unwrap();
        denied(db.create_project(&ax, project("FUTURE")));
        let mut ma = CompatibilityAdapter::new(mx.clone());
        let mut va = CompatibilityAdapter::new(vx.clone());
        assert_eq!(
            exec(&mut va, &mut db, json!({"op":"project_list"}))["projects"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert!(matches!(
            va.execute(
                &mut db,
                command(json!({"op":"issue_create","project":"RV","kind":"task","title":"Viewer"}))
            ),
            Err(CompatibilityError::Workspace(Error::Unavailable))
        ));
        assert!(matches!(
            ma.execute(
                &mut db,
                command(json!({"op":"project_create","key":"NO","name":"Member"}))
            ),
            Err(CompatibilityError::Workspace(Error::Unavailable))
        ));
        assert!(matches!(
            ma.execute(
                &mut db,
                command(
                    json!({"op":"issue_create","project":"OTHER","kind":"task","title":"Foreign"})
                )
            ),
            Err(CompatibilityError::Workspace(Error::Unavailable))
        ));
        let bad = json!({"op":"issue_create","project":"RV","kind":"task","title":"Bad","assignee":"foreign"});
        unsupported(ma.execute(&mut db, command(bad)));
        for reference in [json!({"parent":"OTHER-1"}), json!({"sprint":"foreign"})] {
            let mut c = json!({"op":"issue_create","project":"RV","kind":"task","title":"Bad"});
            c.as_object_mut()
                .unwrap()
                .extend(reference.as_object().unwrap().clone());
            unsupported(ma.execute(&mut db, command(c)));
        }
        unsupported(ma.execute(
            &mut db,
            command(json!({"op":"issue_create","project":"RV","kind":"subtask","title":"Bad"})),
        ));
        assert!(matches!(
            db.create_project_issue(&xsel, " ", fields()),
            Err(Error::InvalidValue)
        ));
        let mut invalid = fields();
        invalid.estimate = Some(-1.0);
        assert!(matches!(
            db.create_project_issue(&xsel, "Bad", invalid),
            Err(Error::InvalidValue)
        ));
        let second = db.create_project_issue(&xsel, "Second", fields()).unwrap();
        assert_eq!(second.key, "RV-2");
        // Two actual independent scoped connections allocate unique keys
        // without losing a counter increment.
        let barrier = Arc::new(Barrier::new(2));
        let race = |scope: ProjectScope| {
            let path = path.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                let mut c = Repository::open(&path).unwrap();
                barrier.wait();
                c.create_project_issue(&scope, "Concurrent", fields())
                    .unwrap()
                    .key
            })
        };
        let one = race(xsel.clone());
        let two = race(xsel.clone());
        let mut keys = vec![one.join().unwrap(), two.join().unwrap()];
        keys.sort();
        assert_eq!(keys, vec!["RV-3", "RV-4"]);
        db.revoke(&ax, member.id()).unwrap();
        db.share(&ax, member.id(), Role::Member).unwrap();
        assert!(matches!(
            ma.execute(&mut db, command(json!({"op":"project_list"}))),
            Err(CompatibilityError::Workspace(Error::Unavailable))
        ));
        assert!(matches!(
            ma.execute(
                &mut db,
                command(
                    json!({"op":"issue_create","project":"RV","kind":"task","title":"Old scope"})
                )
            ),
            Err(CompatibilityError::Workspace(Error::Unavailable))
        ));
        denied(db.list_project_issues(&xsel));
        denied(db.read_project_issue(&xsel, first.id));
        denied(db.create_project_issue(&xsel, "Stale", fields()));
        denied(db.ready_project_issue(&xsel, first.id, 1));
        let fresh = db.select_scope(&member, x).unwrap();
        let fresh_project = db.select_project_id(&fresh, px.id).unwrap();
        assert_eq!(
            db.create_project_issue(&fresh_project, "Fresh", fields())
                .unwrap()
                .key,
            "RV-5"
        );
        assert_eq!(db.list_project_issues(&vsel).unwrap().len(), 5);
        let ready = db.ready_project_issue(&fresh_project, first.id, 1).unwrap();
        assert_eq!(ready.revision, 2);
        denied(db.ready_project_issue(&fresh_project, first.id, 1));
        let mut epic = fields();
        epic.kind = IssueKind::Epic;
        let epic = db
            .create_project_issue(&fresh_project, "Epic", epic)
            .unwrap();
        let epic = db.ready_project_issue(&fresh_project, epic.id, 1).unwrap();
        denied(db.claim_work_item(&fresh, epic.id, epic.revision, 60));
        assert_eq!(db.list_project_issues(&ysel).unwrap().len(), 1);
    }
}
