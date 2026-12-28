//! Internal SQLite workspace boundary experiment. No CLI, HTTP, MCP or web
//! route calls this repository. The host that constructs it is trusted to bind
//! an authenticated principal; opaque IDs are identifiers, not credentials.
//! Never open an existing board database with this module.
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    time::Duration,
};
use uuid::Uuid;

const APPLICATION_ID: i32 = 0x5742_5031; // WBP1, intentionally distinct from the board.
const VERSION: i32 = 1;
const SCHEMA: &str = "
CREATE TABLE principals (
    id TEXT PRIMARY KEY NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('human','agent')),
    display_name TEXT NOT NULL
);
CREATE TABLE workspaces (
    id TEXT PRIMARY KEY NOT NULL,
    display_name TEXT NOT NULL
);
CREATE TABLE memberships (
    workspace_id TEXT NOT NULL REFERENCES workspaces(id),
    principal_id TEXT NOT NULL REFERENCES principals(id),
    role TEXT NOT NULL CHECK(role IN ('owner','member','viewer')),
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
    let m = fs::symlink_metadata(path)?;
    if !m.is_file()
        || m.nlink() != 1
        || m.mode() & 0o777 != 0o600
        || m.uid() != unsafe { libc::geteuid() }
    {
        return Err(Error::InvalidStore);
    }
    Ok(())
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
            Ok(_) => private_file(&sidecar)?,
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

fn authorize(
    tx: &Connection,
    principal: PrincipalId,
    workspace: WorkspaceId,
    action: Action,
) -> Result<(), Error> {
    let role: Option<String> = tx
        .query_row(
            "SELECT m.role FROM memberships m JOIN principals p ON p.id=m.principal_id
         WHERE m.workspace_id=?1 AND m.principal_id=?2",
            params![workspace.as_text(), principal.as_text()],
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

    /// Trusted host provisioning. No authentication or network entrypoint.
    /// Display names do not participate in identity.
    pub fn provision_principal(
        &mut self,
        kind: PrincipalKind,
        display_name: &str,
    ) -> Result<PrincipalId, Error> {
        let display_name = value(display_name)?;
        let id = PrincipalId::new();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO principals(id,kind,display_name) VALUES(?1,?2,?3)",
            params![id.as_text(), kind.name(), display_name],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Only a provisioned human may create a workspace and own it.
    pub fn create_workspace(
        &mut self,
        principal: PrincipalId,
        display_name: &str,
    ) -> Result<WorkspaceId, Error> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let human: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM principals WHERE id=?1 AND kind='human')",
            [principal.as_text()],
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
            "INSERT INTO memberships(workspace_id,principal_id,role) VALUES(?1,?2,'owner')",
            params![id.as_text(), principal.as_text()],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Only the workspace owner can grant an explicitly selected existing
    /// principal a non-owner role. Owner transfer is deliberately absent.
    pub fn share(
        &mut self,
        actor: PrincipalId,
        workspace: WorkspaceId,
        target: PrincipalId,
        role: Role,
    ) -> Result<(), Error> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        authorize(&tx, actor, workspace, Action::Manage)?;
        if actor == target || role == Role::Owner {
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
            "INSERT INTO memberships(workspace_id,principal_id,role) VALUES(?1,?2,?3)
             ON CONFLICT(workspace_id,principal_id) DO UPDATE SET role=excluded.role
             WHERE memberships.role!='owner'",
            params![workspace.as_text(), target.as_text(), role.name()],
        )?;
        if changed != 1 {
            return Err(Error::Unavailable);
        }
        tx.commit()?;
        Ok(())
    }

    pub fn revoke(
        &mut self,
        actor: PrincipalId,
        workspace: WorkspaceId,
        target: PrincipalId,
    ) -> Result<(), Error> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        authorize(&tx, actor, workspace, Action::Manage)?;
        if actor == target {
            return Err(Error::Unavailable);
        }
        let removed = tx.execute(
            "DELETE FROM memberships WHERE workspace_id=?1 AND principal_id=?2 AND role!='owner'",
            params![workspace.as_text(), target.as_text()],
        )?;
        if removed != 1 {
            return Err(Error::Unavailable);
        }
        tx.commit()?;
        Ok(())
    }

    pub fn list_workspaces(&mut self, principal: PrincipalId) -> Result<Vec<Workspace>, Error> {
        let tx = self.conn.transaction()?;
        let rows = {
            let mut stmt = tx.prepare(
                "SELECT w.id,w.display_name FROM workspaces w JOIN memberships m
                 ON m.workspace_id=w.id WHERE m.principal_id=?1 ORDER BY w.id",
            )?;
            stmt.query_map([principal.as_text()], |row| {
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

    pub fn create_item(
        &mut self,
        principal: PrincipalId,
        workspace: WorkspaceId,
        title: &str,
    ) -> Result<ItemId, Error> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        authorize(&tx, principal, workspace, Action::Write)?;
        let title = value(title)?;
        let id = ItemId::new();
        tx.execute(
            "INSERT INTO items(workspace_id,id,title) VALUES(?1,?2,?3)",
            params![workspace.as_text(), id.as_text(), title],
        )?;
        tx.commit()?;
        Ok(id)
    }

    pub fn list_items(
        &mut self,
        principal: PrincipalId,
        workspace: WorkspaceId,
    ) -> Result<Vec<Item>, Error> {
        let tx = self.conn.transaction()?;
        authorize(&tx, principal, workspace, Action::Read)?;
        let rows = {
            let mut stmt =
                tx.prepare("SELECT id,title FROM items WHERE workspace_id=?1 ORDER BY id")?;
            stmt.query_map([workspace.as_text()], |row| {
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

    pub fn read_item(
        &mut self,
        principal: PrincipalId,
        workspace: WorkspaceId,
        item: ItemId,
    ) -> Result<Item, Error> {
        let tx = self.conn.transaction()?;
        authorize(&tx, principal, workspace, Action::Read)?;
        let title = tx
            .query_row(
                "SELECT title FROM items WHERE workspace_id=?1 AND id=?2",
                params![workspace.as_text(), item.as_text()],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(Error::Unavailable)?;
        tx.commit()?;
        Ok(Item { id: item, title })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn fixture() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        let db = path.join("workspace-pilot.sqlite3");
        (dir, db)
    }

    fn unavailable<T>(result: Result<T, Error>) {
        assert!(matches!(result, Err(Error::Unavailable)));
    }

    #[test]
    fn two_humans_and_agents_are_isolated_until_shared_and_revoked() {
        let (_dir, path) = fixture();
        let mut db = Repository::create(&path).unwrap();
        // Equal names are deliberately not identity.
        let a = db.provision_principal(PrincipalKind::Human, "Sam").unwrap();
        let b = db.provision_principal(PrincipalKind::Human, "Sam").unwrap();
        let agent_a = db
            .provision_principal(PrincipalKind::Agent, "Worker")
            .unwrap();
        let agent_b = db
            .provision_principal(PrincipalKind::Agent, "Worker")
            .unwrap();
        assert_ne!(a, b);
        assert_eq!(PrincipalId::parse(&a.as_text()).unwrap(), a);
        assert!(PrincipalId::parse("Sam").is_err());
        assert_ne!(agent_a, agent_b);
        let x = db.create_workspace(a, "Team").unwrap();
        let y = db.create_workspace(b, "Team").unwrap();
        assert_ne!(x, y);
        unavailable(db.create_workspace(agent_a, "Team"));
        let item_x = db.create_item(a, x, "Report").unwrap();
        let item_y = db.create_item(b, y, "Report").unwrap();
        assert_ne!(item_x, item_y);
        assert_eq!(
            db.list_workspaces(a).unwrap(),
            vec![Workspace {
                id: x,
                display_name: "Team".into()
            }]
        );
        assert_eq!(
            db.list_workspaces(b).unwrap(),
            vec![Workspace {
                id: y,
                display_name: "Team".into()
            }]
        );
        unavailable(db.list_items(a, y));
        unavailable(db.read_item(a, y, item_y));
        unavailable(db.read_item(a, x, item_y));
        unavailable(db.read_item(a, x, ItemId::new()));
        unavailable(db.create_item(a, y, "Forbidden"));
        unavailable(db.share(b, x, agent_b, Role::Member));
        unavailable(db.share(a, x, b, Role::Owner));
        unavailable(db.revoke(a, x, a));
        db.share(a, x, agent_a, Role::Member).unwrap();
        db.share(b, y, agent_b, Role::Member).unwrap();
        let shared = db.create_item(agent_a, x, "Shared").unwrap();
        unavailable(db.read_item(agent_b, x, shared));
        unavailable(db.list_items(agent_b, x));
        unavailable(db.share(agent_a, x, b, Role::Viewer));
        db.share(a, x, b, Role::Viewer).unwrap();
        assert_eq!(db.list_workspaces(b).unwrap().len(), 2);
        assert_eq!(db.read_item(b, x, item_x).unwrap().title, "Report");
        assert_eq!(db.list_items(b, x).unwrap().len(), 2);
        unavailable(db.create_item(b, x, "No write"));
        unavailable(db.share(b, x, agent_b, Role::Viewer));
        db.share(a, x, b, Role::Member).unwrap();
        let by_b = db.create_item(b, x, "Joint").unwrap();
        assert_eq!(db.read_item(a, x, by_b).unwrap().title, "Joint");
        // A second open handle must recheck membership in the next transaction.
        let mut second = Repository::open(&path).unwrap();
        assert_eq!(second.read_item(b, x, item_x).unwrap().title, "Report");
        db.revoke(a, x, b).unwrap();
        unavailable(second.read_item(b, x, item_x));
        unavailable(second.list_items(b, x));
        unavailable(second.create_item(b, x, "Revoked"));
        assert_eq!(
            second.list_workspaces(b).unwrap(),
            vec![Workspace {
                id: y,
                display_name: "Team".into()
            }]
        );
        assert_eq!(second.read_item(b, y, item_y).unwrap().title, "Report");
        db.revoke(a, x, agent_a).unwrap();
        unavailable(second.read_item(agent_a, x, shared));
        assert_eq!(second.list_items(a, x).unwrap().len(), 3);
        drop(db);
        drop(second);
        let mut reopened = Repository::open(&path).unwrap();
        unavailable(reopened.read_item(b, x, item_x));
        assert_eq!(reopened.read_item(a, x, item_x).unwrap().title, "Report");
    }

    #[test]
    fn simultaneous_writers_keep_same_names_and_workspace_scope() {
        use std::sync::{Arc, Barrier};
        let (_dir, path) = fixture();
        let mut db = Repository::create(&path).unwrap();
        let a = db
            .provision_principal(PrincipalKind::Human, "Same")
            .unwrap();
        let b = db
            .provision_principal(PrincipalKind::Human, "Same")
            .unwrap();
        let x = db.create_workspace(a, "Same").unwrap();
        let y = db.create_workspace(b, "Same").unwrap();
        let barrier = Arc::new(Barrier::new(2));
        let task = |principal, workspace| {
            let path = path.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                let mut c = Repository::open(&path).unwrap();
                (0..12)
                    .map(|_| c.create_item(principal, workspace, "Same").unwrap())
                    .collect::<Vec<_>>()
            })
        };
        let first = task(a, x);
        let second = task(b, y);
        let ids_a = first.join().unwrap();
        let ids_b = second.join().unwrap();
        assert_eq!(db.list_items(a, x).unwrap().len(), 12);
        assert_eq!(db.list_items(b, y).unwrap().len(), 12);
        for id in ids_a {
            assert_eq!(db.read_item(a, x, id).unwrap().title, "Same");
            unavailable(db.read_item(b, y, id));
        }
        for id in ids_b {
            assert_eq!(db.read_item(b, y, id).unwrap().title, "Same");
            unavailable(db.read_item(a, x, id));
        }
    }

    #[test]
    fn rejects_existing_unknown_and_unsafe_state_without_rewriting() {
        let (_dir, path) = fixture();
        let ordinary = path.with_file_name("workboard.sqlite3");
        let board = crate::Store::open(&ordinary).unwrap();
        drop(board);
        assert!(Repository::open(&ordinary).is_err());
        assert!(Repository::create(&ordinary).is_err());
        let board = crate::Store::open(&ordinary).unwrap();
        drop(board);
        let unknown = Connection::open(&path).unwrap();
        unknown
            .execute_batch("CREATE TABLE sentinel(v TEXT); INSERT INTO sentinel VALUES('intact');")
            .unwrap();
        drop(unknown);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(matches!(Repository::open(&path), Err(Error::InvalidStore)));
        assert!(Repository::create(&path).is_err());
        let unknown = Connection::open(&path).unwrap();
        let sentinel: String = unknown
            .query_row("SELECT v FROM sentinel", [], |row| row.get(0))
            .unwrap();
        assert_eq!(sentinel, "intact");
        drop(unknown);
        fs::remove_file(&path).unwrap();
        fs::write(
            path.with_file_name("workspace-pilot.sqlite3-journal"),
            b"retained",
        )
        .unwrap();
        fs::set_permissions(
            path.with_file_name("workspace-pilot.sqlite3-journal"),
            fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        assert!(Repository::create(&path).is_err());
        assert!(!path.exists());
        assert_eq!(
            fs::read(path.with_file_name("workspace-pilot.sqlite3-journal")).unwrap(),
            b"retained"
        );
        fs::remove_file(path.with_file_name("workspace-pilot.sqlite3-journal")).unwrap();
        let db = Repository::create(&path).unwrap();
        drop(db);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(Repository::open(&path), Err(Error::InvalidStore)));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let alias = path.with_file_name("alias.sqlite3");
        fs::rename(&path, &alias).unwrap();
        std::os::unix::fs::symlink(&alias, &path).unwrap();
        assert!(matches!(Repository::open(&path), Err(Error::InvalidStore)));
    }
}
