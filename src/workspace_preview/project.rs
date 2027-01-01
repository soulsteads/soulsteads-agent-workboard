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
pub struct ProjectScope {
    workspace: WorkspaceScope,
    project: ProjectId,
    key: String,
}
impl ProjectScope {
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

fn encoded_fields(title: &str, fields: &ProjectIssueFields) -> Result<String, Error> {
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

type ProjectRow = (String, String, String, String);
fn record(row: ProjectRow) -> Result<ProjectRecord, Error> {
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
        if !valid_key(&project.key)
            || !valid_nonempty(&project.name)
            || project.description.len() > 256 * 1024
        {
            return Err(Error::InvalidValue);
        }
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
mod tests;
