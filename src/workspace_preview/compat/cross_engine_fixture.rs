//! The same actual commands against both typed repositories and a separate
//! ordinary legacy Store. All accounts, issues and paths are fixture-only.
use super::*;
use crate::{Store, model::Issue};
use serde_json::{Value, json};

pub(in crate::workspace_preview) struct Pending<B: PreviewBackend> {
    adapter: ScopedCompatibilityAdapter<B>,
    revision: i64,
}
fn command(value: Value) -> Command {
    serde_json::from_value(value).unwrap()
}
fn projected<B: PreviewBackend>(
    adapter: &mut ScopedCompatibilityAdapter<B>,
    db: &mut B,
    value: Value,
) -> Value {
    serde_json::to_value(adapter.execute(db, command(value)).unwrap()).unwrap()
}
fn legacy(store: &mut Store, actor: &str, value: Value) -> Value {
    store.execute(actor, command(value)).unwrap()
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
            "supported field mismatch: {name}"
        );
    }
    for name in [
        "assignee",
        "parent",
        "sprint",
        "created_at",
        "updated_at",
        "lease",
        "links",
    ] {
        assert!(
            pilot.get(name).is_none(),
            "invented unsupported field: {name}"
        );
    }
}
fn unavailable<T>(result: Result<T>) {
    assert!(matches!(
        result,
        Err(CompatibilityError::Workspace(Error::Unavailable))
    ));
}
fn unsupported<T>(result: Result<T>) {
    assert!(matches!(result, Err(CompatibilityError::Unsupported(_))));
}

pub(in crate::workspace_preview) fn run<B: PreviewBackend>(
    db: &mut B,
    owner: B::Scope,
    worker: B::Scope,
    reviewer: B::Scope,
    viewer: B::Scope,
    foreign: B::Scope,
    legacy_dir: &Path,
) -> Pending<B>
where
    B::Scope: Clone,
{
    let mut oa = ScopedCompatibilityAdapter::<B>::new(owner);
    let mut wa = ScopedCompatibilityAdapter::<B>::new(worker.clone());
    let mut ra = ScopedCompatibilityAdapter::<B>::new(reviewer);
    let mut va = ScopedCompatibilityAdapter::<B>::new(viewer);
    let mut fa = ScopedCompatibilityAdapter::<B>::new(foreign);
    fs::create_dir(legacy_dir).unwrap();
    safe_directory(legacy_dir).unwrap();
    let mut store = Store::open(legacy_dir.join("workboard.sqlite3")).unwrap();
    for actor in ["worker", "reviewer"] {
        legacy(
            &mut store,
            actor,
            json!({"op":"agent_register","id":actor,"name":actor}),
        );
    }
    let create_project = json!({"op":"project_create","key":"CMD","name":"  Shared command planning  ","description":"Line one\nLine two"});
    let old = legacy(&mut store, "worker", create_project.clone());
    unavailable(wa.execute(db, command(create_project.clone())));
    unavailable(va.execute(db, command(create_project.clone())));
    let made = projected(&mut oa, db, create_project.clone());
    let listed = projected(&mut va, db, json!({"op":"project_list"}));
    let same = listed["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["key"] == "CMD")
        .unwrap();
    assert_eq!(same, &made["project"]);
    for name in ["key", "name", "description"] {
        assert_eq!(made["project"][name], old[name]);
    }
    let foreign_project = projected(&mut fa, db, create_project);
    assert_ne!(
        foreign_project["project"]["project_id"],
        made["project"]["project_id"]
    );
    let create = json!({"op":"issue_create","project":"CMD","kind":"story","title":"  Exact command title  ","description":"Preserve description\nexactly","acceptance_criteria":["First","Second"],"labels":[" needs review ","ux"],"estimate":2.5,"priority":"high","metadata":{"fixture":{"nested":[1,true,"value"]}}});
    for field in ["assignee", "parent", "sprint"] {
        let mut invalid = create.clone();
        invalid[field] = json!("unsupported");
        unsupported(wa.execute(db, command(invalid)));
    }
    let mut subtask = create.clone();
    subtask["kind"] = json!("subtask");
    unsupported(wa.execute(db, command(subtask)));
    unavailable(va.execute(db, command(create.clone())));
    let old: Issue = serde_json::from_value(legacy(&mut store, "worker", create.clone())).unwrap();
    let pilot = projected(&mut wa, db, create.clone());
    compare_issue(&pilot["issue"], &old);
    assert_eq!(pilot["issue"]["key"], "CMD-1");
    let mut foreign_create = create;
    foreign_create["title"] = json!("foreign only");
    let foreign_issue = projected(&mut fa, db, foreign_create);
    assert_eq!(foreign_issue["issue"]["key"], "CMD-1");
    assert_ne!(foreign_issue["issue"]["item_id"], pilot["issue"]["item_id"]);
    assert_eq!(
        projected(&mut fa, db, json!({"op":"issue_get","key":"CMD-1"}))["issue"]["title"],
        "foreign only"
    );
    assert_eq!(
        projected(&mut va, db, json!({"op":"issue_get","key":"CMD-1"}))["issue"]["title"],
        pilot["issue"]["title"]
    );
    unsupported(va.execute(
        db,
        command(json!({"op":"issue_list","filter":{"label":"ux"}})),
    ));
    unsupported(va.execute(db, command(json!({"op":"events"}))));
    let claim = json!({"op":"issue_claim","project":"CMD","key":"CMD-1","lease_seconds":120});
    assert!(legacy(&mut store, "worker", claim.clone())["claimed"].is_null());
    unavailable(wa.execute(db, command(claim.clone())));
    unsupported(wa.execute(db, command(json!({"op":"issue_claim","project":"CMD"}))));
    let ready =
        json!({"op":"issue_transition","key":"CMD-1","expected_revision":1,"state":"ready"});
    let old_ready: Issue =
        serde_json::from_value(legacy(&mut store, "worker", ready.clone())).unwrap();
    unavailable(va.execute(db, command(ready.clone())));
    compare_issue(&projected(&mut wa, db, ready)["issue"], &old_ready);
    let old_claim: Issue =
        serde_json::from_value(legacy(&mut store, "worker", claim.clone())["claimed"].clone())
            .unwrap();
    let pilot_claim = projected(&mut wa, db, claim);
    compare_issue(&pilot_claim["issue"], &old_claim);
    assert!(
        pilot_claim.get("lease_token").is_none() && pilot_claim["issue"].get("lease").is_none()
    );
    let mut submit = json!({"op":"issue_submit","key":"CMD-1","expected_revision":old_claim.revision,"lease_token":old_claim.lease.as_ref().unwrap().token,"summary":"Work","evidence":[{"reference":"fixture","summary":"Proof"}]});
    unsupported(wa.execute(db, command(submit.clone())));
    let old_submit: Issue =
        serde_json::from_value(legacy(&mut store, "worker", submit.clone())).unwrap();
    submit.as_object_mut().unwrap().remove("lease_token");
    let mut fresh_without_claim = ScopedCompatibilityAdapter::<B>::new(worker.clone());
    unavailable(fresh_without_claim.execute(db, command(submit.clone())));
    let pilot_submit = projected(&mut wa, db, submit.clone());
    compare_issue(&pilot_submit["issue"], &old_submit);
    unavailable(wa.execute(db, command(submit)));
    let mut review = json!({"op":"issue_review","key":"CMD-1","expected_revision":old_submit.revision,"submission_id":old_submit.submission.as_ref().unwrap().id,"approved":true,"note":"Independent review"});
    let old_review: Issue =
        serde_json::from_value(legacy(&mut store, "reviewer", review.clone())).unwrap();
    review["submission_id"] = pilot_submit["submission"]["id"].clone();
    let mut reject = review.clone();
    reject["approved"] = json!(false);
    unsupported(ra.execute(db, command(reject)));
    unavailable(wa.execute(db, command(review.clone())));
    unavailable(va.execute(db, command(review.clone())));
    unavailable(fa.execute(db, command(review.clone())));
    let pilot_review = projected(&mut ra, db, review.clone());
    compare_issue(&pilot_review["issue"], &old_review);
    assert_eq!(pilot_review["issue"]["review_approved"], true);
    assert_eq!(pilot_review["issue"]["state"], "in_review");
    assert_eq!(pilot_review["review"]["external_outcome_verified"], false);
    unavailable(ra.execute(db, command(review)));
    let submission = pilot_submit["submission"]["id"].as_str().unwrap();
    let submitted = serde_json::to_value(oa.submission(db, "CMD-1", submission).unwrap()).unwrap();
    assert_eq!(submitted, pilot_submit["submission"]);
    let reviewed = serde_json::to_value(oa.review(db, "CMD-1", submission).unwrap()).unwrap();
    assert_eq!(reviewed, pilot_review["review"]);
    unavailable(fa.submission(db, "CMD-1", submission));
    unavailable(fa.review(db, "CMD-1", submission));
    let events = json!({"op":"events","key":"CMD-1"});
    let old_events = legacy(&mut store, "worker", events.clone());
    let pilot_events = projected(&mut oa, db, events);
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
    let filter = json!({"op":"issue_list","filter":{"project":"CMD","state":"in_review"}});
    let old_list = legacy(&mut store, "worker", filter.clone());
    let pilot_list = projected(&mut va, db, filter);
    assert_eq!(old_list["total"], pilot_list["total"]);
    assert_eq!(pilot_list["items"], json!([pilot_review["issue"]]));
    for invalid in [
        json!({"op":"issue_create","project":"CMD","kind":"task","title":" "}),
        json!({"op":"issue_create","project":"CMD","kind":"task","title":"Negative","estimate":-1}),
    ] {
        assert_eq!(
            store
                .execute("worker", command(invalid.clone()))
                .unwrap_err()
                .code(),
            "invalid"
        );
        assert!(matches!(
            wa.execute(db, command(invalid)),
            Err(CompatibilityError::Workspace(Error::InvalidValue))
        ));
    }
    let default =
        json!({"op":"issue_create","project":"CMD","kind":"task","title":"Default priority"});
    let old_default: Issue =
        serde_json::from_value(legacy(&mut store, "worker", default.clone())).unwrap();
    let pilot_default = projected(&mut wa, db, default);
    compare_issue(&pilot_default["issue"], &old_default);
    assert_eq!(pilot_default["issue"]["key"], "CMD-2");
    assert_eq!(pilot_default["issue"]["priority"], "medium");
    projected(
        &mut wa,
        db,
        json!({"op":"issue_transition","key":"CMD-2","expected_revision":1,"state":"ready"}),
    );
    let held = projected(
        &mut wa,
        db,
        json!({"op":"issue_claim","project":"CMD","key":"CMD-2","lease_seconds":600}),
    );
    let revision = held["issue"]["revision"].as_i64().unwrap();
    Pending {
        adapter: wa,
        revision,
    }
}
impl<B: PreviewBackend> Pending<B> {
    pub(in crate::workspace_preview) fn verify_regrant(mut self, db: &mut B, fresh: B::Scope) {
        let submission = json!({"op":"issue_submit","key":"CMD-2","expected_revision":self.revision,"summary":"old private claim","evidence":[{"reference":"fixture","summary":"Proof"}]});
        unavailable(self.adapter.execute(db, command(submission.clone())));
        let mut fresh = ScopedCompatibilityAdapter::<B>::new(fresh);
        unavailable(fresh.execute(db, command(submission)));
        let replacement = projected(
            &mut fresh,
            db,
            json!({"op":"issue_claim","project":"CMD","key":"CMD-2","lease_seconds":120}),
        );
        assert_eq!(replacement["issue"]["revision"], self.revision + 1);
    }
}
