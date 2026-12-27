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
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::mpsc;

    const ADMIN: &str = "Synthetic preview administrator only";
    const PASS: &str = "Synthetic preview reader only";
    fn private_dir() -> tempfile::TempDir {
        tempfile::Builder::new()
            .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .tempdir_in(std::env::current_dir().unwrap())
            .unwrap()
    }
    fn preview(dir: &Path) -> ProjectReaderPreview {
        let result = ProjectReaderPreview::create(dir, "admin", ADMIN).unwrap();
        for (user, role) in [
            ("alice", Role::BoardViewer),
            ("bob", Role::BoardViewer),
            ("operator", Role::BoardOperator),
            ("activity", Role::ActivityReader),
        ] {
            result
                .change_account("admin", ADMIN, user, Change::Create(role, PASS))
                .unwrap();
        }
        result
    }
    fn login(preview: &ProjectReaderPreview, user: &str) -> String {
        preview
            .accounts
            .login(
                user,
                if user == "admin" { ADMIN } else { PASS },
                &dummy_verifier().unwrap(),
                None,
            )
            .unwrap()
    }
    fn private_board(dir: &Path) -> (Store, String, String) {
        let mut board = Store::open(dir.join("board.sqlite"))
            .unwrap()
            .allow_private_project_creation();
        board
            .execute(
                "owner",
                serde_json::from_value(
                    json!({"op":"agent_register","id":"owner","name":"Synthetic owner"}),
                )
                .unwrap(),
            )
            .unwrap();
        let token = board
            .execute(
                "owner",
                serde_json::from_value(
                    json!({"op":"api_key_create","agent":"owner","label":"Synthetic"}),
                )
                .unwrap(),
            )
            .unwrap()["api_key"]
            .as_str()
            .unwrap()
            .to_owned();
        let mut create = |name: &str| {
            board
                .execute_with_api_key(
                    &token,
                    None,
                    serde_json::from_value(json!({"op":"project_create_private","name":name}))
                        .unwrap(),
                )
                .unwrap()
                .0["key"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let alpha = create("Alpha");
        let bravo = create("Bravo");
        board
            .execute(
                "owner",
                serde_json::from_value(json!({"op":"project_create","key":"OPEN","name":"Shared"}))
                    .unwrap(),
            )
            .unwrap();
        (board, alpha, bravo)
    }

    #[test]
    fn isolated_preview_never_opens_or_migrates_normal_stores() {
        for version in [VERSION, PENDING_VERSION, OPERATOR_VERSION] {
            let dir = private_dir();
            if version == PENDING_VERSION {
                Accounts::issue_enrollment(dir.path()).unwrap();
            } else {
                Accounts::bootstrap(dir.path(), "admin", ADMIN).unwrap();
                if version == OPERATOR_VERSION {
                    Accounts::open(dir.path())
                        .unwrap()
                        .change(
                            "admin",
                            ADMIN,
                            "operator",
                            Change::Create(Role::BoardOperator, PASS),
                        )
                        .unwrap();
                }
            }
            let path = dir.path().join(DB);
            let before = fs::read(&path).unwrap();
            assert!(matches!(
                ProjectReaderPreview::create(dir.path(), "admin", ADMIN),
                Err(Error::Exists)
            ));
            assert!(matches!(
                ProjectReaderPreview::open(dir.path()),
                Err(Error::Storage)
            ));
            let normal = Accounts::open(dir.path()).unwrap();
            assert_eq!(
                normal
                    .connection()
                    .unwrap()
                    .pragma_query_value(None, "user_version", |r| r.get::<_, u32>(0))
                    .unwrap(),
                version
            );
            assert_eq!(fs::read(path).unwrap(), before);
        }
        let dir = private_dir();
        let preview = preview(dir.path());
        let path = dir.path().join(DB);
        let before = fs::read(&path).unwrap();
        assert!(matches!(Accounts::open(dir.path()), Err(Error::Storage)));
        assert!(matches!(
            Accounts::issue_enrollment(dir.path()),
            Err(Error::Storage)
        ));
        assert!(matches!(
            Accounts::bootstrap(dir.path(), "replacement", ADMIN),
            Err(Error::Exists)
        ));
        assert!(matches!(
            ProjectReaderPreview::create(dir.path(), "replacement", ADMIN),
            Err(Error::Exists)
        ));
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(
            preview
                .accounts
                .connection()
                .unwrap()
                .pragma_query_value(None, "user_version", |r| r.get::<_, u32>(0))
                .unwrap(),
            PROJECT_PREVIEW_VERSION
        );
        assert!(ProjectReaderPreview::open(dir.path()).is_ok());
        assert!(matches!(Accounts::open(dir.path()), Err(Error::Storage)));
    }

    #[test]
    fn actual_current_scope_generation_and_revoke_reservation() {
        let dir = private_dir();
        let board_dir = private_dir();
        let (board, alpha, bravo) = private_board(board_dir.path());
        let preview = preview(dir.path());
        let alice = login(&preview, "alice");
        let bob = login(&preview, "bob");
        let operator = login(&preview, "operator");
        let admin = login(&preview, "admin");
        let activity = login(&preview, "activity");
        for token in [&alice, &bob, &operator, &admin, &activity] {
            assert!(matches!(
                preview.select(token, &board, &alpha),
                Err(Error::Forbidden)
            ));
        }
        assert!(matches!(
            preview.grant("operator", PASS, "alice", &board, &alpha),
            Err(Error::Forbidden)
        ));
        assert!(matches!(
            preview.grant("admin", PASS, "alice", &board, &alpha),
            Err(Error::Forbidden)
        ));
        for user in ["operator", "admin", "activity", "missing"] {
            assert!(matches!(
                preview.grant("admin", ADMIN, user, &board, &alpha),
                Err(Error::Forbidden)
            ));
        }
        assert!(matches!(
            preview.grant("admin", ADMIN, "alice", &board, "OPEN"),
            Err(Error::Forbidden)
        ));
        let missing = format!("private-{}", uuid::Uuid::new_v4().simple());
        assert!(matches!(
            preview.grant("admin", ADMIN, "alice", &board, &missing),
            Err(Error::Forbidden)
        ));
        let first = preview
            .grant("admin", ADMIN, "alice", &board, &alpha)
            .unwrap();
        assert_eq!(
            preview
                .grant("admin", ADMIN, "alice", &board, &alpha)
                .unwrap(),
            first
        );
        let second = preview
            .grant("admin", ADMIN, "bob", &board, &bravo)
            .unwrap();
        assert!(second > first);
        let scope = preview.select(&alice, &board, &alpha).unwrap();
        let bob_scope = preview.select(&bob, &board, &bravo).unwrap();
        assert_eq!(
            preview
                .with_read(&alice, &board, &scope, |a| (
                    a.username().to_owned(),
                    a.project().to_owned()
                ))
                .unwrap(),
            ("alice".into(), alpha.clone())
        );
        assert_eq!(
            preview
                .with_read(&bob, &board, &bob_scope, |a| a.project().to_owned())
                .unwrap(),
            bravo
        );
        assert!(matches!(
            preview.select(&alice, &board, &bravo),
            Err(Error::Forbidden)
        ));
        assert!(matches!(
            preview.select(&bob, &board, &alpha),
            Err(Error::Forbidden)
        ));
        assert!(
            preview
                .with_read(&bob, &board, &scope, |_| panic!("wrong account admitted"))
                .is_err()
        );
        let other_session = login(&preview, "alice");
        assert!(matches!(
            preview.with_read(&other_session, &board, &scope, |_| panic!(
                "wrong session admitted"
            )),
            Err(Error::Forbidden)
        ));

        // Actual independent SQLite writer contention, not a timed simulation.
        let (go, begin) = mpsc::channel();
        let (started, waiting) = mpsc::channel();
        let (done, finished) = mpsc::channel();
        let child = ProjectReaderPreview::open(dir.path()).unwrap();
        let project = alpha.clone();
        let worker = std::thread::spawn(move || {
            begin.recv_timeout(Duration::from_secs(5)).unwrap();
            let mut connection = child.accounts.connection().unwrap();
            connection.busy_timeout(Duration::ZERO).unwrap();
            let error = connection
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .unwrap_err();
            assert_eq!(
                error.sqlite_error_code(),
                Some(rusqlite::ErrorCode::DatabaseBusy)
            );
            drop(connection);
            started.send(()).unwrap();
            done.send(child.revoke("admin", ADMIN, "alice", &project).unwrap())
                .unwrap();
        });
        preview
            .with_read(&alice, &board, &scope, |a| {
                assert_eq!(a.project(), alpha);
                go.send(()).unwrap();
                waiting.recv_timeout(Duration::from_secs(5)).unwrap();
                assert!(finished.try_recv().is_err());
            })
            .unwrap();
        assert!(finished.recv_timeout(Duration::from_secs(5)).unwrap());
        worker.join().unwrap();
        assert!(matches!(
            preview.with_read(&alice, &board, &scope, |_| panic!("revoked grant admitted")),
            Err(Error::Forbidden)
        ));
        assert!(!preview.revoke("admin", ADMIN, "alice", &alpha).unwrap());
        assert_eq!(
            preview
                .with_read(&bob, &board, &bob_scope, |a| a.project().to_owned())
                .unwrap(),
            bravo
        );
        drop(preview);
        let preview = ProjectReaderPreview::open(dir.path()).unwrap();
        let third = preview
            .grant("admin", ADMIN, "alice", &board, &alpha)
            .unwrap();
        assert!(third > second);
        assert!(matches!(
            preview.with_read(&alice, &board, &scope, |_| panic!(
                "regranted old scope admitted"
            )),
            Err(Error::Forbidden)
        ));
        let current = preview.select(&alice, &board, &alpha).unwrap();
        assert_eq!(
            preview
                .with_read(&alice, &board, &current, |a| a.project().to_owned())
                .unwrap(),
            alpha
        );
        preview
            .change_account("admin", ADMIN, "alice", Change::Role(Role::BoardOperator))
            .unwrap();
        assert!(matches!(
            preview.with_read(&alice, &board, &current, |_| panic!(
                "revoked session admitted"
            )),
            Err(Error::Credentials)
        ));
        assert!(matches!(
            preview.select(&login(&preview, "alice"), &board, &alpha),
            Err(Error::Forbidden)
        ));
        preview
            .change_account("admin", ADMIN, "alice", Change::Role(Role::BoardViewer))
            .unwrap();
        let alice = login(&preview, "alice");
        assert!(matches!(
            preview.select(&alice, &board, &alpha),
            Err(Error::Forbidden)
        ));
        let fourth = preview
            .grant("admin", ADMIN, "alice", &board, &alpha)
            .unwrap();
        assert!(fourth > third);
        let current = preview.select(&alice, &board, &alpha).unwrap();
        preview
            .change_account("admin", ADMIN, "alice", Change::Revoke)
            .unwrap();
        let replacement = login(&preview, "alice");
        assert!(matches!(
            preview.with_read(&replacement, &board, &current, |_| panic!(
                "old selected session admitted"
            )),
            Err(Error::Forbidden)
        ));
        assert!(preview.select(&replacement, &board, &alpha).is_ok());
        preview
            .change_account("admin", ADMIN, "alice", Change::Enable(false))
            .unwrap();
        preview
            .change_account("admin", ADMIN, "alice", Change::Enable(true))
            .unwrap();
        let alice = login(&preview, "alice");
        assert!(matches!(
            preview.select(&alice, &board, &alpha),
            Err(Error::Forbidden)
        ));
        let fifth = preview
            .grant("admin", ADMIN, "alice", &board, &alpha)
            .unwrap();
        assert!(fifth > fourth);
        let before_password = preview.select(&alice, &board, &alpha).unwrap();
        const NEW: &str = "Synthetic replacement preview reader only";
        preview
            .change_account("admin", ADMIN, "alice", Change::Password(NEW))
            .unwrap();
        assert!(matches!(
            preview.with_read(&alice, &board, &before_password, |_| panic!(
                "old password session admitted"
            )),
            Err(Error::Credentials)
        ));
        assert!(matches!(
            preview
                .accounts
                .login("alice", PASS, &dummy_verifier().unwrap(), None),
            Err(Error::Credentials)
        ));
        let changed = preview
            .accounts
            .login("alice", NEW, &dummy_verifier().unwrap(), None)
            .unwrap();
        // Password change retires session authority, not the host's explicit
        // project grant. A fresh session selects the same grant generation.
        assert_eq!(
            preview
                .grant("admin", ADMIN, "alice", &board, &alpha)
                .unwrap(),
            fifth
        );
        assert!(matches!(
            preview.with_read(&changed, &board, &before_password, |_| panic!(
                "old selection admitted after password change"
            )),
            Err(Error::Forbidden)
        ));
        let fresh = preview.select(&changed, &board, &alpha).unwrap();
        assert_eq!(
            preview
                .with_read(&changed, &board, &fresh, |a| a.project().to_owned())
                .unwrap(),
            alpha
        );
        assert_eq!(
            preview
                .with_read(&bob, &board, &bob_scope, |a| a.project().to_owned())
                .unwrap(),
            bravo
        );
    }
}
