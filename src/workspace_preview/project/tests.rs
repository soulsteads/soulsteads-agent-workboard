use super::*;
use crate::{
    Store,
    model::{Command, Issue},
    workspace_preview::compat::{CompatibilityAdapter, CompatibilityError, CompatibilityResponse},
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
    let ready = json!({"op":"issue_transition","key":"RV-1","expected_revision":1,"state":"ready"});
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
    let default = json!({"op":"issue_create","project":"RV","kind":"task","title":"Default task"});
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
            command(json!({"op":"issue_create","project":"OTHER","kind":"task","title":"Foreign"}))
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
            command(json!({"op":"issue_create","project":"RV","kind":"task","title":"Old scope"}))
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
