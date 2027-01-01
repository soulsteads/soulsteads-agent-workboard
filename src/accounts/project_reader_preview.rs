//! Dormant opt-in account-store foundation. Only fresh separate preview DBs:
//! no ordinary account migration, new product role, route, or board authority.
use super::*;
use crate::Store;

pub struct ProjectReaderPreview {
    accounts: Accounts,
}

// Opaque, non-serialized selection. No raw session credential is retained.
pub struct SelectedRead {
    origin: [u8; 32],
    session: [u8; 32],
    username: String,
    project: String,
    account_generation: i64,
    grant_generation: i64,
}
pub struct AuthorizedProjectRead<'a> {
    selected: &'a SelectedRead,
    _reservation: &'a rusqlite::Transaction<'a>,
}
impl AuthorizedProjectRead<'_> {
    pub fn username(&self) -> &str {
        &self.selected.username
    }
    pub fn project(&self) -> &str {
        &self.selected.project
    }
}
impl Accounts {
    pub(super) fn preview_only(&self) -> bool {
        #[cfg(test)]
        {
            self.2
        }
        #[cfg(not(test))]
        {
            self.1
        }
    }
}
const SCHEMA: &str = "
CREATE TABLE preview_project_identity (
 singleton INTEGER PRIMARY KEY CHECK(singleton=1),
 origin BLOB NOT NULL CHECK(typeof(origin)='blob' AND length(origin)=32),
 next_generation INTEGER NOT NULL CHECK(typeof(next_generation)='integer' AND next_generation>0)
);
CREATE TABLE preview_project_reader (
 username TEXT NOT NULL REFERENCES accounts(username),
 project TEXT NOT NULL,
 generation INTEGER NOT NULL UNIQUE CHECK(typeof(generation)='integer' AND generation>0),
 active INTEGER NOT NULL CHECK(active IN (0,1)),
 PRIMARY KEY(username,project)
);
";
fn valid_project(project: &str) -> bool {
    let Some(id) = project.strip_prefix("private-") else {
        return false;
    };
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        && uuid::Uuid::parse_str(id).is_ok_and(|uuid| uuid.get_version_num() == 4)
}
fn valid_existing(board: &Store, project: &str) -> Result<bool, Error> {
    Ok(valid_project(project)
        && board
            .existing_private_project_for_preview(project)
            .map_err(|_| Error::Storage)?)
}
fn origin(tx: &Connection) -> Result<[u8; 32], Error> {
    let bytes: Vec<u8> = tx.query_row(
        "SELECT origin FROM preview_project_identity WHERE singleton=1",
        [],
        |r| r.get(0),
    )?;
    bytes.try_into().map_err(|_| Error::Storage)
}
fn live_reader(tx: &Connection, token: &str, project: &str) -> Result<(Identity, i64, i64), Error> {
    let identity = identify(tx, token)?.ok_or(Error::Credentials)?;
    if identity.role != Role::BoardViewer || !valid_project(project) {
        return Err(Error::Forbidden);
    }
    let grant:Option<(i64,i64)>=tx.query_row(
        "SELECT a.generation,g.generation FROM preview_project_reader g JOIN accounts a ON a.username=g.username
         WHERE g.username=?1 AND g.project=?2 AND g.active=1 AND a.role='board_viewer' AND a.enabled=1",
        params![identity.username,project],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
    let (account, grant) = grant.ok_or(Error::Forbidden)?;
    Ok((identity, account, grant))
}
pub(super) fn retire_account(tx: &Connection, username: &str) -> Result<(), Error> {
    tx.execute(
        "UPDATE preview_project_reader SET active=0 WHERE username=?1",
        [username],
    )?;
    Ok(())
}
impl ProjectReaderPreview {
    /// Explicit fresh private directory. Ordinary Accounts::open rejects this
    /// format even with the feature compiled, and preview open rejects v1–v3.
    pub fn create(dir: &Path, administrator: &str, password: &str) -> Result<Self, Error> {
        validate_dir(dir)?;
        if fs::read_dir(dir)?.next().is_some() {
            return Err(Error::Exists);
        }
        if !username_ok(administrator) {
            return Err(Error::Username);
        }
        let hash = verifier(password)?;
        let marker = random::<32>()?;
        create_store_with(dir, Some((administrator, &hash)), None, |tx| {
            enable_board_operator(tx)?;
            tx.execute_batch(SCHEMA)?;
            tx.execute(
                "INSERT INTO preview_project_identity VALUES(1,?1,1)",
                [&marker[..]],
            )?;
            tx.pragma_update(None, "user_version", PROJECT_PREVIEW_VERSION)?;
            Ok(())
        })?;
        Self::open(dir)
    }
    pub fn open(dir: &Path) -> Result<Self, Error> {
        let accounts = Accounts(
            dir.to_path_buf(),
            #[cfg(test)]
            None,
            true,
        );
        let conn = accounts.connection()?;
        origin(&conn)?;
        let next: i64 = conn.query_row(
            "SELECT next_generation FROM preview_project_identity WHERE singleton=1",
            [],
            |r| r.get(0),
        )?;
        if next < 1 {
            return Err(Error::Storage);
        }
        Ok(Self { accounts })
    }
    /// Established host administrator credentials only; no new public role.
    pub fn change_account(
        &self,
        administrator: &str,
        password: &str,
        username: &str,
        change: Change<'_>,
    ) -> Result<(), Error> {
        self.accounts
            .change(administrator, password, username, change)
    }
    /// Host-owned, existing private project check. The project key is not a
    /// board origin; cloned/restored boards are deliberately unqualified.
    pub fn grant(
        &self,
        administrator: &str,
        password: &str,
        username: &str,
        board: &Store,
        project: &str,
    ) -> Result<i64, Error> {
        let mut conn = self.accounts.connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_admin(&tx, administrator, password)?;
        if !valid_existing(board, project)? {
            return Err(Error::Forbidden);
        }
        let eligible:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM accounts WHERE username=?1 AND role='board_viewer' AND enabled=1)",
          [username],|r|r.get(0))?;
        if !eligible {
            return Err(Error::Forbidden);
        }
        let current:Option<i64>=tx.query_row("SELECT generation FROM preview_project_reader WHERE username=?1 AND project=?2 AND active=1",
          params![username,project],|r|r.get(0)).optional()?;
        if let Some(generation) = current {
            return Ok(generation);
        }
        let generation: i64 = tx.query_row(
            "SELECT next_generation FROM preview_project_identity WHERE singleton=1",
            [],
            |r| r.get(0),
        )?;
        let next = generation
            .checked_add(1)
            .filter(|_| generation > 0)
            .ok_or(Error::Storage)?;
        if tx.execute("UPDATE preview_project_identity SET next_generation=?1 WHERE singleton=1 AND next_generation=?2",params![next,generation])?!=1 {return Err(Error::Storage)}
        tx.execute(
            "INSERT INTO preview_project_reader VALUES(?1,?2,?3,1)
          ON CONFLICT(username,project) DO UPDATE SET generation=excluded.generation,active=1",
            params![username, project, generation],
        )?;
        tx.commit()?;
        Ok(generation)
    }
    pub fn revoke(
        &self,
        administrator: &str,
        password: &str,
        username: &str,
        project: &str,
    ) -> Result<bool, Error> {
        let mut conn = self.accounts.connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_admin(&tx, administrator, password)?;
        if !valid_project(project) {
            return Err(Error::Forbidden);
        }
        let changed=tx.execute("UPDATE preview_project_reader SET active=0 WHERE username=?1 AND project=?2 AND active=1",
          params![username,project])?==1;
        tx.commit()?;
        Ok(changed)
    }
    /// No observer, caller-asserted identity or global-role fallback.
    pub fn select(&self, token: &str, board: &Store, project: &str) -> Result<SelectedRead, Error> {
        let mut conn = self.accounts.connection()?;
        let tx = conn.transaction()?;
        let (identity, account_generation, grant_generation) = live_reader(&tx, token, project)?;
        if !valid_existing(board, project)? {
            return Err(Error::Forbidden);
        }
        Ok(SelectedRead {
            origin: origin(&tx)?,
            session: digest(token).ok_or(Error::Credentials)?,
            username: identity.username,
            project: project.to_owned(),
            account_generation,
            grant_generation,
        })
    }
    /// Read metadata admission only under the actual account writer
    /// reservation. No product board route uses this proof or grants a write.
    pub fn with_read<T>(
        &self,
        token: &str,
        board: &Store,
        selected: &SelectedRead,
        operation: impl FnOnce(&AuthorizedProjectRead<'_>) -> T,
    ) -> Result<T, Error> {
        let mut conn = self.accounts.connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (identity, account_generation, grant_generation) =
            live_reader(&tx, token, &selected.project)?;
        if origin(&tx)? != selected.origin
            || digest(token).ok_or(Error::Credentials)? != selected.session
            || identity.username != selected.username
            || account_generation != selected.account_generation
            || grant_generation != selected.grant_generation
            || !valid_existing(board, &selected.project)?
        {
            return Err(Error::Forbidden);
        }
        Ok(operation(&AuthorizedProjectRead {
            selected,
            _reservation: &tx,
        }))
    }
}

#[cfg(test)]
mod tests;
