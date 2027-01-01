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

fn enrolled(db: &mut Repository, kind: PrincipalKind, name: &str) -> AuthenticatedPrincipal {
    let (id, secret) = db.provision_principal(kind, name).unwrap();
    let actor = db.authenticate(secret.expose_secret()).unwrap();
    assert_eq!(id, actor.id());
    unavailable(db.authenticate(&id.as_text()));
    actor
}

#[test]
fn two_humans_and_agents_are_isolated_until_shared_and_revoked() {
    let (_dir, path) = fixture();
    let mut db = Repository::create(&path).unwrap();
    let a = enrolled(&mut db, PrincipalKind::Human, "Sam");
    let b = enrolled(&mut db, PrincipalKind::Human, "Sam");
    let agent_a = enrolled(&mut db, PrincipalKind::Agent, "Worker");
    let agent_b = enrolled(&mut db, PrincipalKind::Agent, "Worker");
    assert_ne!(a.id(), b.id());
    assert_eq!(PrincipalId::parse(&a.id().as_text()).unwrap(), a.id());
    assert!(PrincipalId::parse("Sam").is_err());
    assert_ne!(agent_a.id(), agent_b.id());
    let x = db.create_workspace(&a, "Team").unwrap();
    let y = db.create_workspace(&b, "Team").unwrap();
    assert_ne!(x, y);
    unavailable(db.create_workspace(&agent_a, "Team"));
    let ax = db.select_scope(&a, x).unwrap();
    let by = db.select_scope(&b, y).unwrap();
    let item_x = db.create_item(&ax, "Report").unwrap();
    let item_y = db.create_item(&by, "Report").unwrap();
    assert_ne!(item_x, item_y);
    assert_eq!(
        db.list_workspaces(&a).unwrap(),
        vec![Workspace {
            id: x,
            display_name: "Team".into()
        }]
    );
    assert_eq!(
        db.list_workspaces(&b).unwrap(),
        vec![Workspace {
            id: y,
            display_name: "Team".into()
        }]
    );
    unavailable(db.select_scope(&a, y));
    unavailable(db.select_scope(&b, x));
    unavailable(db.read_item(&ax, item_y));
    unavailable(db.read_item(&ax, ItemId::new()));
    unavailable(db.share(&ax, b.id(), Role::Owner));
    unavailable(db.revoke(&ax, a.id()));
    db.share(&ax, agent_a.id(), Role::Member).unwrap();
    db.share(&by, agent_b.id(), Role::Member).unwrap();
    let agent_ax = db.select_scope(&agent_a, x).unwrap();
    let agent_by = db.select_scope(&agent_b, y).unwrap();
    let shared = db.create_item(&agent_ax, "Shared").unwrap();
    unavailable(db.read_item(&agent_by, shared));
    unavailable(db.select_scope(&agent_b, x));
    unavailable(db.share(&agent_ax, b.id(), Role::Viewer));
    db.share(&ax, b.id(), Role::Viewer).unwrap();
    let viewer_bx = db.select_scope(&b, x).unwrap();
    assert_eq!(db.list_workspaces(&b).unwrap().len(), 2);
    assert_eq!(db.read_item(&viewer_bx, item_x).unwrap().title, "Report");
    assert_eq!(db.list_items(&viewer_bx).unwrap().len(), 2);
    unavailable(db.create_item(&viewer_bx, "No write"));
    unavailable(db.share(&viewer_bx, agent_b.id(), Role::Viewer));
    db.share(&ax, b.id(), Role::Member).unwrap();
    unavailable(db.read_item(&viewer_bx, item_x));
    let bx = db.select_scope(&b, x).unwrap();
    let by_b = db.create_item(&bx, "Joint").unwrap();
    assert_eq!(db.read_item(&ax, by_b).unwrap().title, "Joint");
    let mut second = Repository::open(&path).unwrap();
    assert_eq!(second.read_item(&bx, item_x).unwrap().title, "Report");
    db.revoke(&ax, b.id()).unwrap();
    unavailable(second.read_item(&bx, item_x));
    unavailable(second.list_items(&bx));
    unavailable(second.create_item(&bx, "Revoked"));
    unavailable(second.select_scope(&b, x));
    assert_eq!(
        second.list_workspaces(&b).unwrap(),
        vec![Workspace {
            id: y,
            display_name: "Team".into()
        }]
    );
    assert_eq!(second.read_item(&by, item_y).unwrap().title, "Report");
    db.revoke(&ax, agent_a.id()).unwrap();
    unavailable(second.read_item(&agent_ax, shared));
    assert_eq!(second.list_items(&ax).unwrap().len(), 3);
    db.share(&ax, b.id(), Role::Member).unwrap();
    unavailable(second.read_item(&bx, item_x));
    unavailable(second.read_item(&viewer_bx, item_x));
    let reenrolled_bx = second.select_scope(&b, x).unwrap();
    assert!(reenrolled_bx.revision > bx.revision);
    assert_eq!(
        second.read_item(&reenrolled_bx, item_x).unwrap().title,
        "Report"
    );
    drop(db);
    drop(second);
    let mut reopened = Repository::open(&path).unwrap();
    unavailable(reopened.read_item(&bx, item_x));
    assert_eq!(
        reopened.read_item(&reenrolled_bx, item_x).unwrap().title,
        "Report"
    );
    assert_eq!(reopened.read_item(&ax, item_x).unwrap().title, "Report");
}

#[test]
fn concurrent_open_after_observed_rollback_journal_disappears() {
    use std::sync::mpsc;
    let (_dir, path) = fixture();
    let mut db = Repository::create(&path).unwrap();
    let owner = enrolled(&mut db, PrincipalKind::Human, "Owner");
    let workspace = db.create_workspace(&owner, "Team").unwrap();
    let scope = db.select_scope(&owner, workspace).unwrap();
    let item = ItemId::new();
    drop(db);
    let identity = |path: &Path| {
        let m = fs::symlink_metadata(path).unwrap();
        (m.dev(), m.ino(), m.uid(), m.mode(), m.nlink())
    };
    let db_identity = identity(&path);
    let parent_identity = identity(path.parent().unwrap());
    let journal = path.with_file_name("workspace-pilot.sqlite3-journal");
    let writer_path = path.clone();
    let writer_journal = journal.clone();
    let (ready_tx, ready_rx) = mpsc::channel();
    let (observed_tx, observed_rx) = mpsc::channel();
    let (committed_tx, committed_rx) = mpsc::channel();
    let writer = std::thread::spawn(move || {
        let mut writer = Repository::open(&writer_path).unwrap();
        let tx = writer
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        tx.execute(
            "INSERT INTO items(workspace_id,id,title) VALUES(?1,?2,'committed synthetic item')",
            params![workspace.as_text(), item.as_text()],
        )
        .unwrap();
        // Real SQLite rollback journal exists with its permitted private
        // metadata while the write transaction remains uncommitted.
        private_file(&writer_journal).unwrap();
        ready_tx.send(()).unwrap();
        observed_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        tx.commit().unwrap();
        assert!(!writer_journal.exists());
        committed_tx.send(()).unwrap();
    });
    ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    SIDECAR_OBSERVED.with(|slot| {
        assert!(
            slot.borrow_mut()
                .replace(Box::new(move |observed| {
                    assert_eq!(observed, journal);
                    observed_tx.send(()).unwrap();
                    committed_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                    assert!(
                        !observed.exists(),
                        "SQLite committed and removed observed journal"
                    );
                }))
                .is_none()
        );
    });
    // Exercise actual public open, not only a simulated stat helper.
    let opened = Repository::open(&path);
    writer.join().unwrap();
    assert!(SIDECAR_OBSERVED.with(|slot| slot.borrow().is_none()));
    let mut opened = match opened {
        Ok(db) => db,
        Err(Error::Storage) => panic!("SIDECAR_RED_STORAGE_AFTER_OBSERVED_JOURNAL_REMOVED"),
        Err(error) => panic!("unexpected open error: {error}"),
    };
    assert_eq!(
        opened.read_item(&scope, item).unwrap().title,
        "committed synthetic item"
    );
    assert_eq!(identity(&path), db_identity);
    assert_eq!(identity(path.parent().unwrap()), parent_identity);
}

#[test]
fn observed_unsafe_sidecars_fail_without_rewriting_database() {
    let (_dir, path) = fixture();
    drop(Repository::create(&path).unwrap());
    let original = fs::read(&path).unwrap();
    let identity = |path: &Path| {
        let m = fs::symlink_metadata(path).unwrap();
        (m.dev(), m.ino(), m.uid(), m.mode(), m.nlink())
    };
    let db_identity = identity(&path);
    let parent_identity = identity(path.parent().unwrap());
    let journal = path.with_file_name("workspace-pilot.sqlite3-journal");
    fs::write(&journal, b"unsafe mode").unwrap();
    fs::set_permissions(&journal, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(matches!(Repository::open(&path), Err(Error::InvalidStore)));
    assert!(fs::read(&path).unwrap() == original);
    fs::remove_file(&journal).unwrap();
    let target = path.with_file_name("synthetic-sidecar-target");
    fs::write(&target, b"sentinel").unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
    std::os::unix::fs::symlink(&target, &journal).unwrap();
    assert!(matches!(Repository::open(&path), Err(Error::InvalidStore)));
    assert_eq!(fs::read(&target).unwrap(), b"sentinel");
    assert!(fs::read(&path).unwrap() == original);
    fs::remove_file(&journal).unwrap();
    fs::hard_link(&target, &journal).unwrap();
    assert!(matches!(Repository::open(&path), Err(Error::InvalidStore)));
    assert_eq!(fs::read(&target).unwrap(), b"sentinel");
    assert!(fs::read(&path).unwrap() == original);
    fs::remove_file(&journal).unwrap();
    // An observed unsafe sidecar must still be refused even if the
    // trusted fixture removes it before the check completes.
    fs::write(&journal, b"unsafe disappearing").unwrap();
    fs::set_permissions(&journal, fs::Permissions::from_mode(0o644)).unwrap();
    SIDECAR_OBSERVED.with(|slot| {
        assert!(
            slot.borrow_mut()
                .replace(Box::new(move |observed| {
                    assert_eq!(observed, journal);
                    fs::remove_file(observed).unwrap();
                }))
                .is_none()
        )
    });
    assert!(matches!(Repository::open(&path), Err(Error::InvalidStore)));
    assert!(SIDECAR_OBSERVED.with(|slot| slot.borrow().is_none()));
    assert!(fs::read(&path).unwrap() == original);
    assert!(Repository::open(&path).is_ok());
    assert_eq!(identity(&path), db_identity);
    assert_eq!(identity(path.parent().unwrap()), parent_identity);
}

#[test]
fn simultaneous_writers_keep_same_names_and_workspace_scope() {
    use std::sync::{Arc, Barrier};
    let (_dir, path) = fixture();
    let mut db = Repository::create(&path).unwrap();
    let a = enrolled(&mut db, PrincipalKind::Human, "Same");
    let b = enrolled(&mut db, PrincipalKind::Human, "Same");
    let x = db.create_workspace(&a, "Same").unwrap();
    let y = db.create_workspace(&b, "Same").unwrap();
    let ax = db.select_scope(&a, x).unwrap();
    let by = db.select_scope(&b, y).unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let task = |scope: WorkspaceScope| {
        let path = path.clone();
        let barrier = barrier.clone();
        std::thread::spawn(move || {
            barrier.wait();
            let mut c = Repository::open(&path).unwrap();
            (0..12)
                .map(|_| c.create_item(&scope, "Same").unwrap())
                .collect::<Vec<_>>()
        })
    };
    let first = task(ax.clone());
    let second = task(by.clone());
    let ids_a = first.join().unwrap();
    let ids_b = second.join().unwrap();
    assert_eq!(db.list_items(&ax).unwrap().len(), 12);
    assert_eq!(db.list_items(&by).unwrap().len(), 12);
    for id in ids_a {
        assert_eq!(db.read_item(&ax, id).unwrap().title, "Same");
        unavailable(db.read_item(&by, id));
    }
    for id in ids_b {
        assert_eq!(db.read_item(&by, id).unwrap().title, "Same");
        unavailable(db.read_item(&ax, id));
    }
}

#[test]
fn enrollment_is_bound_to_store_and_concurrent_changes_invalidate_old_scopes() {
    use std::sync::{Arc, Barrier};
    let (_dir, path) = fixture();
    let mut db = Repository::create(&path).unwrap();
    let (owner_id, owner_secret) = db
        .provision_principal(PrincipalKind::Human, "Owner")
        .unwrap();
    let owner = db.authenticate(owner_secret.expose_secret()).unwrap();
    assert_eq!(owner.id(), owner_id);
    // The credential is not in the principal row.
    let stored: Vec<u8> = db
        .conn
        .query_row(
            "SELECT credential_digest FROM principals WHERE id=?1",
            [owner_id.as_text()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored.len(), 32);
    assert_ne!(stored, owner_secret.expose_secret().as_bytes());
    unavailable(db.authenticate("not a credential"));
    let b = enrolled(&mut db, PrincipalKind::Agent, "Agent");
    let x = db.create_workspace(&owner, "Team").unwrap();
    let ax = db.select_scope(&owner, x).unwrap();
    db.share(&ax, b.id(), Role::Member).unwrap();
    let old = db.select_scope(&b, x).unwrap();
    let (_other_dir, other_path) = fixture();
    let mut other = Repository::create(&other_path).unwrap();
    unavailable(other.authenticate(owner_secret.expose_secret()));
    unavailable(other.list_workspaces(&owner));
    unavailable(other.select_scope(&owner, x));
    unavailable(other.list_items(&ax));
    let barrier = Arc::new(Barrier::new(2));
    let writer = |role| {
        let path = path.clone();
        let barrier = barrier.clone();
        let scope = ax.clone();
        let id = b.id();
        std::thread::spawn(move || {
            let mut conn = Repository::open(&path).unwrap();
            barrier.wait();
            conn.share(&scope, id, role).unwrap();
        })
    };
    let t1 = writer(Role::Viewer);
    let t2 = writer(Role::Member);
    t1.join().unwrap();
    t2.join().unwrap();
    unavailable(db.list_items(&old));
    let current = db.select_scope(&b, x).unwrap();
    assert_eq!(current.revision, old.revision + 2);
    db.revoke(&ax, b.id()).unwrap();
    unavailable(db.revoke(&ax, b.id()));
    db.share(&ax, b.id(), Role::Member).unwrap();
    let latest = db.select_scope(&b, x).unwrap();
    assert_eq!(latest.revision, current.revision + 2);
    unavailable(db.create_item(&current, "Stale"));
    db.create_item(&latest, "Fresh").unwrap();
    db.share(&ax, b.id(), Role::Member).unwrap();
    unavailable(db.list_items(&latest));
    let renewed = db.select_scope(&b, x).unwrap();
    assert_eq!(renewed.revision, latest.revision + 1);
    assert_eq!(db.list_items(&renewed).unwrap().len(), 1);
    unavailable(db.share(&ax, b.id(), Role::Owner));
    unavailable(db.revoke(&ax, owner.id()));
    let owners: i64 = db
        .conn
        .query_row(
            "SELECT count(*) FROM memberships WHERE workspace_id=?1 AND role='owner' AND active=1",
            [x.as_text()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(owners, 1);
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
    for old in [1, 2, 3] {
        let raw = Connection::open(&path).unwrap();
        raw.pragma_update(None, "user_version", old).unwrap();
        drop(raw);
        let old_contents = fs::read(&path).unwrap();
        assert!(matches!(Repository::open(&path), Err(Error::InvalidStore)));
        assert_eq!(fs::read(&path).unwrap(), old_contents);
    }
    let raw = Connection::open(&path).unwrap();
    raw.pragma_update(None, "user_version", VERSION).unwrap();
    drop(raw);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(matches!(Repository::open(&path), Err(Error::InvalidStore)));
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let alias = path.with_file_name("alias.sqlite3");
    fs::rename(&path, &alias).unwrap();
    std::os::unix::fs::symlink(&alias, &path).unwrap();
    assert!(matches!(Repository::open(&path), Err(Error::InvalidStore)));
}
