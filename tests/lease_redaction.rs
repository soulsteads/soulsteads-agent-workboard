use agent_workboard::{Command, Store};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::PathBuf;

fn run(store: &mut Store, actor: &str, command: Value) -> Value {
    store
        .execute(actor, serde_json::from_value::<Command>(command).unwrap())
        .unwrap()
}

fn ready_task(store: &mut Store, key: &str) {
    run(
        store,
        "a",
        json!({"op":"issue_create","project":"AG","kind":"task","title":"Lease secret test","assignee":"a"}),
    );
    run(
        store,
        "a",
        json!({
            "op":"issue_transition",
            "key":key,
            "expected_revision":1,
            "state":"ready"
        }),
    );
}

fn claim(store: &mut Store) -> Value {
    run(
        store,
        "a",
        json!({"op":"issue_claim","project":"AG","key":"AG-1","lease_seconds":900}),
    )["claimed"]
        .clone()
}

#[test]
fn lease_tokens_reach_only_the_owner_and_never_reach_events() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("test.sqlite3")).unwrap();
    run(
        &mut store,
        "a",
        json!({"op":"agent_register","id":"a","name":"Agent A","capabilities":["rust"]}),
    );
    run(
        &mut store,
        "a",
        json!({"op":"agent_register","id":"b","name":"Agent B"}),
    );
    run(
        &mut store,
        "a",
        json!({"op":"project_create","key":"AG","name":"Agents"}),
    );
    ready_task(&mut store, "AG-1");

    let claimed = claim(&mut store);
    let token = claimed["lease"]["token"].as_str().unwrap().to_owned();
    assert!(!token.is_empty());

    let owner_read = run(&mut store, "a", json!({"op":"issue_get","key":"AG-1"}));
    assert_eq!(
        owner_read["issue"]["lease"]["token"].as_str().unwrap(),
        token
    );
    assert_eq!(
        owner_read["issue"]["lease"]["expires_at"],
        claimed["lease"]["expires_at"]
    );
    let outsider_read = run(&mut store, "b", json!({"op":"issue_get","key":"AG-1"}));
    assert!(outsider_read["issue"]["lease"].get("token").is_none());
    assert_eq!(
        outsider_read["issue"]["lease"]["expires_at"],
        claimed["lease"]["expires_at"]
    );

    for actor in ["a", "b"] {
        let events = run(&mut store, actor, json!({"op":"events","key":"AG-1"}));
        let claim_event = events
            .as_array()
            .unwrap()
            .iter()
            .find(|event| event["action"] == "issue_claimed")
            .expect("a claim event was persisted");
        assert!(claim_event["data"]["lease"].get("token").is_none());
        assert_eq!(
            claim_event["data"]["lease"]["expires_at"],
            claimed["lease"]["expires_at"]
        );
    }

    assert!(
        !store
            .observation_issue("AG-1")
            .unwrap()
            .to_string()
            .contains(&token)
    );
    assert!(
        !store
            .observation(Some("AG"))
            .unwrap()
            .to_string()
            .contains(&token)
    );

    run(
        &mut store,
        "a",
        json!({
            "op":"issue_heartbeat",
            "key":"AG-1",
            "lease_token":token
        }),
    );
}

#[test]
fn retrying_a_claim_leaves_ownership_and_the_live_lease_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("test.sqlite3")).unwrap();
    run(
        &mut store,
        "a",
        json!({"op":"agent_register","id":"a","name":"Agent A","capabilities":["rust"]}),
    );
    run(
        &mut store,
        "a",
        json!({"op":"agent_register","id":"b","name":"Agent B"}),
    );
    run(
        &mut store,
        "a",
        json!({"op":"project_create","key":"AG","name":"Agents"}),
    );
    ready_task(&mut store, "AG-1");

    let request = || {
        serde_json::from_value::<Command>(
            json!({"op":"issue_claim","project":"AG","key":"AG-1","lease_seconds":900}),
        )
        .unwrap()
    };
    let (first, replayed) = store
        .execute_idempotent("a", Some("claim-1"), request())
        .unwrap();
    let token = first["claimed"]["lease"]["token"]
        .as_str()
        .expect("claim must return a token");
    assert!(!replayed);
    assert!(!token.is_empty());
    let (replay, replayed) = store
        .execute_idempotent("a", Some("claim-1"), request())
        .unwrap();
    assert!(replayed);
    assert_eq!(replay["claimed"]["revision"], first["claimed"]["revision"]);
    assert!(replay["claimed"]["lease"].get("token").is_none());
    assert!(claim(&mut store).is_null());
    let current = run(&mut store, "a", json!({"op":"issue_get","key":"AG-1"}));
    assert!(current["issue"]["lease"]["token"].as_str() == Some(token));

    let conn = Connection::open(dir.path().join("test.sqlite3")).unwrap();
    let cached: String = conn
        .query_row(
            "SELECT response FROM idempotency WHERE key='claim-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!cached.contains(token));

    let outsider = run(
        &mut store,
        "b",
        json!({"op":"issue_claim","project":"AG","key":"AG-1","lease_seconds":900}),
    );
    assert_eq!(outsider["claimed"], Value::Null);

    ready_task(&mut store, "AG-2");
    run(
        &mut store,
        "a",
        json!({"op":"issue_release","key":"AG-1","lease_token":token}),
    );
    let (_, replayed) = store
        .execute_idempotent("a", Some("claim-1"), request())
        .unwrap();
    assert!(replayed);
    assert_eq!(
        run(&mut store, "a", json!({"op":"issue_get","key":"AG-1"}))["issue"]["state"],
        "ready"
    );
}

#[test]
fn migration_scrubs_lease_tokens_persisted_by_an_older_version() {
    let dir = tempfile::tempdir().unwrap();
    let path: PathBuf = dir.path().join("test.sqlite3");
    let mut store = Store::open(&path).unwrap();
    run(
        &mut store,
        "a",
        json!({"op":"agent_register","id":"a","name":"Agent A","capabilities":["rust"]}),
    );
    run(
        &mut store,
        "a",
        json!({"op":"project_create","key":"AG","name":"Agents"}),
    );
    ready_task(&mut store, "AG-1");
    let token = claim(&mut store)["lease"]["token"]
        .as_str()
        .unwrap()
        .to_owned();
    drop(store);

    let connection = Connection::open(&path).unwrap();
    let changed = connection
        .execute(
            "UPDATE events SET data = json_set(data, '$.lease.token', ?1) WHERE action = 'issue_claimed'",
            rusqlite::params![token],
        )
        .unwrap();
    assert_eq!(changed, 1);
    connection.execute(
        "INSERT INTO idempotency(actor,key,request_hash,response,created_at)
         VALUES('a','legacy','test',json_object('claimed',json_object('lease',json_object('token',?1,'expires_at',42))),0)",
        rusqlite::params![token],
    ).unwrap();
    connection.pragma_update(None, "user_version", 4).unwrap();
    drop(connection);

    let mut reopened = Store::open(&path).unwrap();
    let events = run(&mut reopened, "a", json!({"op":"events","key":"AG-1"}));
    let claim_event = events
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["action"] == "issue_claimed")
        .expect("the historical claim event remains auditable");
    assert!(claim_event["data"]["lease"].get("token").is_none());
    assert!(claim_event["data"]["lease"]["expires_at"].is_i64());
    let connection = Connection::open(path).unwrap();
    for sql in [
        "SELECT data FROM events WHERE action='issue_claimed'",
        "SELECT response FROM idempotency WHERE key='legacy'",
    ] {
        let payload: String = connection.query_row(sql, [], |row| row.get(0)).unwrap();
        assert!(!payload.contains(&token));
    }
}
