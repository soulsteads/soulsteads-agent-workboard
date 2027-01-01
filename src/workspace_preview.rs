//! Internal SQLite workspace boundary experiment. No CLI, HTTP, MCP or web
//! route calls this repository. The host that constructs it is trusted to bind
//! an authenticated principal; opaque IDs are identifiers, not credentials.
//! Never open an existing board database with this module.
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    time::Duration,
};
use uuid::Uuid;

const APPLICATION_ID: i32 = 0x5742_5031; // WBP1, intentionally distinct from the board.
const VERSION: i32 = 4;
const SCHEMA: &str = "
CREATE TABLE principals (
    id TEXT PRIMARY KEY NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('human','agent')),
    display_name TEXT NOT NULL,
    credential_digest BLOB NOT NULL UNIQUE CHECK(length(credential_digest)=32)
);
CREATE TABLE workspaces (
    id TEXT PRIMARY KEY NOT NULL,
    display_name TEXT NOT NULL
);
CREATE TABLE memberships (
    workspace_id TEXT NOT NULL REFERENCES workspaces(id),
    principal_id TEXT NOT NULL REFERENCES principals(id),
    role TEXT NOT NULL CHECK(role IN ('owner','member','viewer')),
    active INTEGER NOT NULL CHECK(active IN (0,1)),
    revision INTEGER NOT NULL CHECK(typeof(revision)='integer' AND revision>0),
    CHECK(role!='owner' OR active=1),
    PRIMARY KEY(workspace_id, principal_id)
);
CREATE UNIQUE INDEX one_workspace_owner ON memberships(workspace_id) WHERE role='owner';
CREATE TABLE items (
    workspace_id TEXT NOT NULL REFERENCES workspaces(id),
    id TEXT NOT NULL,
    title TEXT NOT NULL,
    PRIMARY KEY(workspace_id, id)
);
";

macro_rules! opaque_id {
    ($name:ident) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub struct $name(Uuid);

        impl $name {
            fn new() -> Self {
                Self(Uuid::new_v4())
            }

            pub fn as_text(self) -> String {
                self.0.to_string()
            }

            /// Decode an identifier previously recorded by the trusted host.
            /// It is not a credential or proof of an authenticated subject.
            pub fn parse(value: &str) -> Result<Self, Error> {
                let id = Uuid::parse_str(value).map_err(|_| Error::InvalidValue)?;
                if id.to_string() != value || id.get_version_num() != 4 {
                    return Err(Error::InvalidValue);
                }
                Ok(Self(id))
            }
        }
    };
}

opaque_id!(PrincipalId);
opaque_id!(WorkspaceId);
opaque_id!(ItemId);

pub mod compat;
mod domain;
mod project;
pub use domain::{
    SubmissionId, WorkApproval, WorkClaim, WorkEvent, WorkEvidence, WorkItem, WorkItemId,
    WorkState, WorkSubmission,
};
pub use project::{ProjectId, ProjectIssueFields, ProjectRecord, ProjectScope};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PrincipalKind {
    Human,
    Agent,
}

impl PrincipalKind {
    fn name(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::Agent => "agent",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    Owner,
    Member,
    Viewer,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Member => "member",
            Self::Viewer => "viewer",
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    // Identical outward result for missing resource/actor or denied access.
    #[error("resource unavailable or access denied")]
    Unavailable,
    #[error("invalid workspace value")]
    InvalidValue,
    #[error("not a private workspace pilot database")]
    InvalidStore,
    #[error("workspace pilot storage operation failed")]
    Storage,
}

impl From<rusqlite::Error> for Error {
    fn from(_: rusqlite::Error) -> Self {
        Self::Storage
    }
}

impl From<io::Error> for Error {
    fn from(_: io::Error) -> Self {
        Self::Storage
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub display_name: String,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Item {
    pub id: ItemId,
    pub title: String,
}

/// A host-provisioned enrollment credential, returned once. No Debug or serializable
/// representation; the host must protect the secret and its delivery.
pub struct EnrollmentSecret(String);

impl EnrollmentSecret {
    pub fn expose_secret(&self) -> &str {
        &self.0
    }
}

/// Verified by this repository's private credential record, not a supplied ID.
/// Revalidated in each transaction. No public constructor or serialization.
#[derive(Clone)]
pub struct AuthenticatedPrincipal {
    id: PrincipalId,
    digest: [u8; 32],
}

impl AuthenticatedPrincipal {
    pub fn id(&self) -> PrincipalId {
        self.id
    }
}

/// A verified workspace selection. Old selections are never revalidated
/// into a newer membership revision automatically.
#[derive(Clone)]
pub struct WorkspaceScope {
    actor: AuthenticatedPrincipal,
    workspace: WorkspaceId,
    revision: i64,
}

fn digest(secret: &str) -> Result<[u8; 32], Error> {
    if secret.len() != 43 {
        return Err(Error::Unavailable);
    }
    let bytes = URL_SAFE_NO_PAD
        .decode(secret)
        .map_err(|_| Error::Unavailable)?;
    if bytes.len() != 32 || URL_SAFE_NO_PAD.encode(&bytes) != secret {
        return Err(Error::Unavailable);
    }
    Ok(Sha256::digest(bytes).into())
}

pub struct Repository {
    conn: Connection,
}

fn value(value: &str) -> Result<&str, Error> {
    if value.is_empty()
        || value.len() > 256
        || value.trim() != value
        || value.chars().any(char::is_control)
    {
        return Err(Error::InvalidValue);
    }
    Ok(value)
}

fn safe_directory(path: &Path) -> Result<(), Error> {
    if !path.is_absolute() || path.canonicalize()? != path {
        return Err(Error::InvalidStore);
    }
    // The pilot is a trusted host-local operation, not a descriptor-bound
    // SQLite open. The owner and root must keep the ancestry stable.
    let uid = unsafe { libc::geteuid() };
    for dir in path.ancestors() {
        let m = fs::symlink_metadata(dir)?;
        if !m.is_dir()
            || (m.uid() != 0 && m.uid() != uid)
            || (m.mode() & 0o022 != 0 && !(m.uid() == 0 && m.mode() & 0o1000 != 0))
        {
            return Err(Error::InvalidStore);
        }
    }
    let m = fs::symlink_metadata(path)?;
    if m.uid() != uid || m.mode() & 0o777 != 0o700 {
        return Err(Error::InvalidStore);
    }
    Ok(())
}

fn private_file(path: &Path) -> Result<(), Error> {
    private_metadata(&fs::symlink_metadata(path)?)
}

fn private_metadata(m: &fs::Metadata) -> Result<(), Error> {
    if !m.is_file()
        || m.nlink() != 1
        || m.mode() & 0o777 != 0o600
        || m.uid() != unsafe { libc::geteuid() }
    {
        return Err(Error::InvalidStore);
    }
    Ok(())
}

// Test-only, thread-local seam after actual sidecar metadata is observed.
// It never runs in an ordinary build or changes production path checks.
#[cfg(test)]
type SidecarObservationHook = Box<dyn FnOnce(&Path)>;
#[cfg(test)]
std::thread_local! {
    static SIDECAR_OBSERVED: std::cell::RefCell<Option<SidecarObservationHook>> = const { std::cell::RefCell::new(None) };
}
#[cfg(test)]
fn sidecar_observed(path: &Path) {
    let hook = SIDECAR_OBSERVED.with(|slot| slot.borrow_mut().take());
    if let Some(hook) = hook {
        hook(path);
    }
}

fn path_check(path: &Path) -> Result<(), Error> {
    let parent = path.parent().ok_or(Error::InvalidStore)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(Error::InvalidStore)?;
    // A fixed basename avoids URI argument interpretation and ensures this
    // deliberately isolated experiment cannot target the ordinary board path.
    if name != "workspace-pilot.sqlite3" || path != parent.join(name) {
        return Err(Error::InvalidStore);
    }
    safe_directory(parent)?;
    for suffix in ["-journal", "-wal", "-shm"] {
        let sidecar = parent.join(format!("{name}{suffix}"));
        match fs::symlink_metadata(&sidecar) {
            Ok(metadata) => {
                #[cfg(test)]
                sidecar_observed(&sidecar);
                // SQLite may remove a legitimate rollback journal when a
                // competing writer commits. Validate the exact observed
                // metadata once rather than statting its pathname again.
                // Unsafe observed metadata still fails; this does not
                // authorize path replacement by an untrusted host writer.
                private_metadata(&metadata)?;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

// Inspect the SQLite header before asking SQLite to open an existing file.
// A foreign database might otherwise recover a hot journal during opening.
fn check_header(path: &Path) -> Result<(), Error> {
    private_file(path)?;
    let mut header = [0_u8; 100];
    let mut file = fs::File::open(path)?;
    file.read_exact(&mut header)
        .map_err(|_| Error::InvalidStore)?;
    if &header[..16] != b"SQLite format 3\0"
        || header[18] != 1
        || header[19] != 1
        || header[60..64] != VERSION.to_be_bytes()
        || header[68..72] != APPLICATION_ID.to_be_bytes()
    {
        return Err(Error::InvalidStore);
    }
    Ok(())
}

fn connection(path: &Path) -> Result<Connection, Error> {
    private_file(path)?;
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    // We do not change journal mode when opening an unrecognized database.
    Ok(conn)
}

#[derive(Clone, Copy)]
enum Action {
    Read,
    Write,
    Manage,
}

fn verify_principal(tx: &Connection, actor: &AuthenticatedPrincipal) -> Result<(), Error> {
    let found: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM principals WHERE id=?1 AND credential_digest=?2)",
        params![actor.id.as_text(), actor.digest.as_slice()],
        |row| row.get(0),
    )?;
    if found {
        Ok(())
    } else {
        Err(Error::Unavailable)
    }
}

fn authorize(tx: &Connection, scope: &WorkspaceScope, action: Action) -> Result<(), Error> {
    verify_principal(tx, &scope.actor)?;
    let role: Option<String> = tx
        .query_row(
            "SELECT role FROM memberships WHERE workspace_id=?1 AND principal_id=?2
             AND active=1 AND revision=?3",
            params![
                scope.workspace.as_text(),
                scope.actor.id.as_text(),
                scope.revision
            ],
            |row| row.get(0),
        )
        .optional()?;
    let allowed = matches!(
        (role.as_deref(), action),
        (Some("owner"), _)
            | (Some("member"), Action::Read | Action::Write)
            | (Some("viewer"), Action::Read)
    );
    if allowed {
        Ok(())
    } else {
        Err(Error::Unavailable)
    }
}

impl Repository {
    /// Trusted local construction only. Never initializes or overwrites an
    /// existing file. The caller must create a dedicated private directory.
    pub fn create(path: &Path) -> Result<Self, Error> {
        path_check(path)?;
        // If any SQLite recovery sidecar is already present, refuse instead
        // of initializing over it, even if it is private.
        let parent = path.parent().ok_or(Error::InvalidStore)?;
        for suffix in ["-journal", "-wal", "-shm"] {
            match fs::symlink_metadata(parent.join(format!("workspace-pilot.sqlite3{suffix}"))) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                _ => return Err(Error::InvalidStore),
            }
        }
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?;
        let mut conn = connection(path)?;
        conn.pragma_update(None, "journal_mode", "DELETE")?;
        conn.pragma_update(None, "synchronous", "FULL")?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(SCHEMA)?;
        tx.execute_batch(project::PROJECT_SCHEMA)?;
        tx.execute_batch(domain::DOMAIN_SCHEMA)?;
        tx.pragma_update(None, "application_id", APPLICATION_ID)?;
        tx.pragma_update(None, "user_version", VERSION)?;
        tx.commit()?;
        Ok(Self { conn })
    }

    /// Reopen only the exact known pilot format. No automatic migration.
    pub fn open(path: &Path) -> Result<Self, Error> {
        path_check(path)?;
        check_header(path)?;
        let conn = connection(path)?;
        let id: i32 = conn.pragma_query_value(None, "application_id", |row| row.get(0))?;
        let version: i32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let journal: String = conn.pragma_query_value(None, "journal_mode", |row| row.get(0))?;
        if id != APPLICATION_ID || version != VERSION || journal != "delete" {
            return Err(Error::InvalidStore);
        }
        conn.pragma_update(None, "synchronous", "FULL")?;
        Ok(Self { conn })
    }

    /// Trusted host provisioning. No public or network entrypoint.
    /// Display names do not participate in identity.
    pub fn provision_principal(
        &mut self,
        kind: PrincipalKind,
        display_name: &str,
    ) -> Result<(PrincipalId, EnrollmentSecret), Error> {
        let display_name = value(display_name)?;
        let id = PrincipalId::new();
        let mut random = [0u8; 32];
        getrandom::fill(&mut random).map_err(|_| Error::Storage)?;
        let secret = EnrollmentSecret(URL_SAFE_NO_PAD.encode(random));
        let hash = digest(secret.expose_secret())?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO principals(id,kind,display_name,credential_digest) VALUES(?1,?2,?3,?4)",
            params![id.as_text(), kind.name(), display_name, hash.as_slice()],
        )?;
        tx.commit()?;
        Ok((id, secret))
    }

    /// Verify the host-provisioned credential; a public principal ID is never
    /// accepted here. The pilot has no transport, remote enrollment or login.
    pub fn authenticate(&mut self, secret: &str) -> Result<AuthenticatedPrincipal, Error> {
        let hash = digest(secret)?;
        let tx = self.conn.transaction()?;
        let id: String = tx
            .query_row(
                "SELECT id FROM principals WHERE credential_digest=?1",
                [hash.as_slice()],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(Error::Unavailable)?;
        let actor = AuthenticatedPrincipal {
            id: PrincipalId::parse(&id).map_err(|_| Error::InvalidStore)?,
            digest: hash,
        };
        tx.commit()?;
        Ok(actor)
    }

    /// Explicitly select the current active membership for a verified actor.
    /// Authorization rechecks that exact revision on every scoped operation.
    pub fn select_scope(
        &mut self,
        actor: &AuthenticatedPrincipal,
        workspace: WorkspaceId,
    ) -> Result<WorkspaceScope, Error> {
        let tx = self.conn.transaction()?;
        verify_principal(&tx, actor)?;
        let revision: i64 = tx.query_row(
            "SELECT revision FROM memberships WHERE workspace_id=?1 AND principal_id=?2 AND active=1",
            params![workspace.as_text(), actor.id.as_text()], |row| row.get(0),
        ).optional()?.ok_or(Error::Unavailable)?;
        tx.commit()?;
        Ok(WorkspaceScope {
            actor: actor.clone(),
            workspace,
            revision,
        })
    }

    /// Only a provisioned human may create a workspace and own it.
    pub fn create_workspace(
        &mut self,
        principal: &AuthenticatedPrincipal,
        display_name: &str,
    ) -> Result<WorkspaceId, Error> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        verify_principal(&tx, principal)?;
        let human: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM principals WHERE id=?1 AND kind='human')",
            [principal.id.as_text()],
            |row| row.get(0),
        )?;
        if !human {
            return Err(Error::Unavailable);
        }
        let display_name = value(display_name)?;
        let id = WorkspaceId::new();
        tx.execute(
            "INSERT INTO workspaces(id,display_name) VALUES(?1,?2)",
            params![id.as_text(), display_name],
        )?;
        tx.execute(
            "INSERT INTO memberships(workspace_id,principal_id,role,active,revision) VALUES(?1,?2,'owner',1,1)",
            params![id.as_text(), principal.id.as_text()],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Only the workspace owner can grant an explicitly selected existing
    /// principal a non-owner role. Owner transfer is deliberately absent.
    pub fn share(
        &mut self,
        scope: &WorkspaceScope,
        target: PrincipalId,
        role: Role,
    ) -> Result<(), Error> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        authorize(&tx, scope, Action::Manage)?;
        if scope.actor.id == target || role == Role::Owner {
            return Err(Error::Unavailable);
        }
        let found: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM principals WHERE id=?1)",
            [target.as_text()],
            |row| row.get(0),
        )?;
        if !found {
            return Err(Error::Unavailable);
        }
        let changed = tx.execute(
            "INSERT INTO memberships(workspace_id,principal_id,role,active,revision) VALUES(?1,?2,?3,1,1)
             ON CONFLICT(workspace_id,principal_id) DO UPDATE SET role=excluded.role,active=1,revision=memberships.revision+1
             WHERE memberships.role!='owner'",
            params![scope.workspace.as_text(), target.as_text(), role.name()],
        )?;
        if changed != 1 {
            return Err(Error::Unavailable);
        }
        tx.commit()?;
        Ok(())
    }

    pub fn revoke(&mut self, scope: &WorkspaceScope, target: PrincipalId) -> Result<(), Error> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        authorize(&tx, scope, Action::Manage)?;
        if scope.actor.id == target {
            return Err(Error::Unavailable);
        }
        let removed = tx.execute(
            "UPDATE memberships SET active=0,revision=revision+1 WHERE workspace_id=?1 AND principal_id=?2 AND role!='owner' AND active=1",
            params![scope.workspace.as_text(), target.as_text()],
        )?;
        if removed != 1 {
            return Err(Error::Unavailable);
        }
        tx.commit()?;
        Ok(())
    }

    pub fn list_workspaces(
        &mut self,
        principal: &AuthenticatedPrincipal,
    ) -> Result<Vec<Workspace>, Error> {
        let tx = self.conn.transaction()?;
        verify_principal(&tx, principal)?;
        let rows = {
            let mut stmt = tx.prepare(
                "SELECT w.id,w.display_name FROM workspaces w JOIN memberships m
                 ON m.workspace_id=w.id WHERE m.principal_id=?1 AND m.active=1 ORDER BY w.id",
            )?;
            stmt.query_map([principal.id.as_text()], |row| {
                Ok((row.get::<_, String>(0)?, row.get(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?
        };
        let result = rows
            .into_iter()
            .map(|(id, display_name)| {
                Ok(Workspace {
                    id: WorkspaceId::parse(&id).map_err(|_| Error::InvalidStore)?,
                    display_name,
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        tx.commit()?;
        Ok(result)
    }

    pub fn create_item(&mut self, scope: &WorkspaceScope, title: &str) -> Result<ItemId, Error> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        authorize(&tx, scope, Action::Write)?;
        let title = value(title)?;
        let id = ItemId::new();
        tx.execute(
            "INSERT INTO items(workspace_id,id,title) VALUES(?1,?2,?3)",
            params![scope.workspace.as_text(), id.as_text(), title],
        )?;
        tx.commit()?;
        Ok(id)
    }

    pub fn list_items(&mut self, scope: &WorkspaceScope) -> Result<Vec<Item>, Error> {
        let tx = self.conn.transaction()?;
        authorize(&tx, scope, Action::Read)?;
        let rows = {
            let mut stmt =
                tx.prepare("SELECT id,title FROM items WHERE workspace_id=?1 ORDER BY id")?;
            stmt.query_map([scope.workspace.as_text()], |row| {
                Ok((row.get::<_, String>(0)?, row.get(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?
        };
        let result = rows
            .into_iter()
            .map(|(id, title)| {
                Ok(Item {
                    id: ItemId::parse(&id).map_err(|_| Error::InvalidStore)?,
                    title,
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        tx.commit()?;
        Ok(result)
    }

    pub fn read_item(&mut self, scope: &WorkspaceScope, item: ItemId) -> Result<Item, Error> {
        let tx = self.conn.transaction()?;
        authorize(&tx, scope, Action::Read)?;
        let title = tx
            .query_row(
                "SELECT title FROM items WHERE workspace_id=?1 AND id=?2",
                params![scope.workspace.as_text(), item.as_text()],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(Error::Unavailable)?;
        tx.commit()?;
        Ok(Item { id: item, title })
    }
}

#[cfg(test)]
mod tests;
