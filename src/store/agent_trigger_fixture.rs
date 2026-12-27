//! Synthetic notification-only outbox qualification. No ACP calls, agent turns,
//! tool execution, public routes, configuration loader or real credentials.
use super::*;
use crate::model::State;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Notice {
    delivery_id: String,
    issue: String,
    event_id: i64,
    revision: i64,
    state: State,
}

#[derive(Clone)]
struct Rule {
    id: String,
    project: String,
    issue: Option<String>,
    source: String,
    target: String,
    state: State,
}

struct Access<'a> {
    source: &'a str,
    target: &'a str,
}

// These are existing Workboard key and scoped-event APIs, not invented grants.
fn admitted(store: &Store, rule: &Rule, keys: &Access<'_>) -> bool {
    [(keys.source, &rule.source), (keys.target, &rule.target)]
        .into_iter()
        .all(|(token, name)| {
            store
                .authenticate(token)
                .is_ok_and(|a| a.is_some_and(|a| &a.id == name))
                && store
                    .stream_cursor_as(Some(token), Some(&rule.project), None)
                    .is_ok()
        })
}

fn project_notice(rule: &Rule, event: &Event) -> Option<Notice> {
    let issue = event.issue.as_ref()?;
    if event.action != "issue_transitioned"
        || event.data["project"].as_str()? != rule.project
        || event.data["key"].as_str()? != issue
        || rule.issue.as_ref().is_some_and(|wanted| wanted != issue)
        || serde_json::from_value::<State>(event.data["state"].clone()).ok()? != rule.state
    {
        return None;
    }
    let revision = event.data["revision"].as_i64()?;
    if revision < 1 || event.id < 1 {
        return None;
    }
    Some(Notice {
        // Rule UUID scopes a project-local event ID; no global ID assumption.
        delivery_id: format!("{}:{}", rule.id, event.id),
        issue: issue.clone(),
        event_id: event.id,
        revision,
        state: rule.state,
    })
}

fn observed(store: &Store, rule: &Rule, token: &str, notice: &Notice) -> bool {
    store
        .events_after_as(Some(token), Some(&rule.project), notice.event_id - 1, 1)
        .is_ok_and(|events| {
            events
                .first()
                .is_some_and(|ev| project_notice(rule, ev).as_ref() == Some(notice))
        })
}

type RuleIdentity = (String, String, Option<String>, String, String, String);

struct Outbox {
    conn: Connection,
    rule: Rule,
}

#[derive(Clone, Copy)]
enum Receiver {
    Offline,
    Accepted,
    UnknownAfterReceipt,
    InterruptedBeforeReceipt,
}
impl Outbox {
    fn open(path: &Path, rule: Rule) -> Self {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch("
            CREATE TABLE IF NOT EXISTS rule(id TEXT PRIMARY KEY,project TEXT NOT NULL,issue TEXT,source TEXT NOT NULL,target TEXT NOT NULL,state TEXT NOT NULL,cursor INTEGER NOT NULL,active INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS delivery(id TEXT PRIMARY KEY,event_id INTEGER NOT NULL UNIQUE,payload TEXT NOT NULL,status TEXT NOT NULL,attempts INTEGER NOT NULL DEFAULT 0);
            CREATE TABLE IF NOT EXISTS receipt(id TEXT PRIMARY KEY,target TEXT NOT NULL,payload TEXT NOT NULL);
        ").unwrap();
        let result = Self { conn, rule };
        // Reopening never trusts a different configuration to reuse the cursor.
        let existing: Option<RuleIdentity> = result
            .conn
            .query_row(
                "SELECT id,project,issue,source,target,state FROM rule",
                [],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .optional()
            .unwrap();
        if let Some(row) = existing {
            assert_eq!(row, result.identity());
        }
        result
            .conn
            .execute(
                "UPDATE delivery SET status='held' WHERE status='attempting'",
                [],
            )
            .unwrap();
        result
    }
    fn identity(&self) -> RuleIdentity {
        (
            self.rule.id.clone(),
            self.rule.project.clone(),
            self.rule.issue.clone(),
            self.rule.source.clone(),
            self.rule.target.clone(),
            encode(&self.rule.state).unwrap(),
        )
    }
    fn configure(&self, store: &Store, keys: &Access<'_>) -> bool {
        if !admitted(store, &self.rule, keys) {
            return false;
        }
        let cursor = store
            .stream_cursor_as(Some(keys.source), Some(&self.rule.project), None)
            .unwrap();
        let (id, project, issue, source, target, state) = self.identity();
        self.conn
            .execute(
                "INSERT INTO rule VALUES(?1,?2,?3,?4,?5,?6,?7,1)",
                params![id, project, issue, source, target, state, cursor],
            )
            .unwrap();
        true
    }
    fn active(&self) -> bool {
        self.conn
            .query_row(
                "SELECT active=1 FROM rule WHERE id=?1",
                [&self.rule.id],
                |r| r.get(0),
            )
            .unwrap()
    }
    fn hold(&mut self) {
        let tx = self.conn.transaction().unwrap();
        tx.execute("UPDATE rule SET active=0", []).unwrap();
        tx.execute(
            "UPDATE delivery SET status='held' WHERE status IN ('pending','attempting')",
            [],
        )
        .unwrap();
        tx.commit().unwrap();
    }
    fn scan(&mut self, store: &Store, keys: &Access<'_>) {
        if !self.active() {
            return;
        }
        if !admitted(store, &self.rule, keys) {
            self.hold();
            return;
        }
        let mut cursor = self
            .conn
            .query_row("SELECT cursor FROM rule", [], |r| r.get::<_, i64>(0))
            .unwrap();
        // Private events are intentionally limited to one per scoped read.
        // Bound each fixture pass, advance over nonmatches as well.
        for _ in 0..64 {
            let Ok(events) =
                store.events_after_as(Some(keys.source), Some(&self.rule.project), cursor, 1)
            else {
                self.hold();
                return;
            };
            let Some(event) = events.first() else { break };
            let notice = project_notice(&self.rule, event);
            if let Some(n) = &notice
                && (!admitted(store, &self.rule, keys)
                    || !observed(store, &self.rule, keys.source, n)
                    || !observed(store, &self.rule, keys.target, n))
            {
                self.hold();
                return;
            }
            let tx = self.conn.transaction().unwrap();
            if let Some(n) = notice {
                tx.execute("INSERT OR IGNORE INTO delivery(id,event_id,payload,status) VALUES(?1,?2,?3,'pending')", params![n.delivery_id,n.event_id,encode(&n).unwrap()]).unwrap();
            }
            cursor = event.id;
            tx.execute("UPDATE rule SET cursor=?1", [cursor]).unwrap();
            tx.commit().unwrap();
        }
    }
    fn deliver(&mut self, store: &Store, keys: &Access<'_>, mode: Receiver) {
        if !self.active() {
            return;
        }
        if !admitted(store, &self.rule, keys) {
            self.hold();
            return;
        }
        let payload: Option<String> = self
            .conn
            .query_row(
                "SELECT payload FROM delivery WHERE status='pending' ORDER BY event_id LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()
            .unwrap();
        let Some(payload) = payload else { return };
        let notice: Notice = serde_json::from_str(&payload).unwrap();
        // Revalidate source and recipient's access to this precise event.
        if !observed(store, &self.rule, keys.source, &notice)
            || !observed(store, &self.rule, keys.target, &notice)
        {
            self.hold();
            return;
        }
        // Known offline before the attempt is safe to leave queued. Persist
        // attempting before calling a receiver; an unknown outcome is held.
        if matches!(mode, Receiver::Offline) {
            return;
        }
        assert_eq!(self.conn.execute(
            "UPDATE delivery SET status='attempting', attempts=attempts+1 WHERE id=?1 AND status='pending'",
            [&notice.delivery_id]).unwrap(), 1);
        if matches!(mode, Receiver::InterruptedBeforeReceipt) {
            return;
        }
        // Synthetic passive inbox, separate transaction from outbox progress.
        // No Workboard writes, prompt, session, command, tool or network.
        self.conn
            .execute(
                "INSERT INTO receipt VALUES(?1,?2,?3)",
                params![notice.delivery_id, self.rule.target, payload],
            )
            .unwrap();
        if matches!(mode, Receiver::Accepted) {
            self.conn
                .execute(
                    "UPDATE delivery SET status='delivered' WHERE id=?1",
                    [&notice.delivery_id],
                )
                .unwrap();
        }
    }
    fn count(&self, status: &str) -> i64 {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM delivery WHERE status=?1",
                [status],
                |r| r.get(0),
            )
            .unwrap()
    }
    fn receipts(&self) -> Vec<Notice> {
        let mut stmt = self
            .conn
            .prepare("SELECT payload FROM receipt ORDER BY rowid")
            .unwrap();
        stmt.query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .map(|r| serde_json::from_str(&r.unwrap()).unwrap())
            .collect()
    }
    fn receipt_target(&self, delivery_id: &str) -> String {
        self.conn
            .query_row(
                "SELECT target FROM receipt WHERE id=?1",
                [delivery_id],
                |r| r.get(0),
            )
            .unwrap()
    }
    fn attempts(&self) -> i64 {
        self.conn
            .query_row("SELECT COALESCE(SUM(attempts),0) FROM delivery", [], |r| {
                r.get(0)
            })
            .unwrap()
    }
}

fn local(store: &mut Store, actor: &str, value: Value) -> Value {
    store
        .execute(actor, serde_json::from_value(value).unwrap())
        .unwrap()
}
fn keyed(store: &mut Store, token: &str, value: Value) -> Value {
    store
        .execute_with_api_key(token, None, serde_json::from_value(value).unwrap())
        .unwrap()
        .0
}
fn token(store: &mut Store, agent: &str) -> String {
    local(
        store,
        "owner",
        json!({"op":"api_key_create","agent":agent,"label":"synthetic"}),
    )["api_key"]
        .as_str()
        .unwrap()
        .to_owned()
}
fn setup(store: &mut Store) -> (String, String, String, String) {
    for id in ["owner", "reviewer", "recipient", "outsider"] {
        local(store, id, json!({"op":"agent_register","id":id,"name":id}));
    }
    (
        token(store, "owner"),
        token(store, "reviewer"),
        token(store, "recipient"),
        token(store, "outsider"),
    )
}
fn create_issue(store: &mut Store, owner: &str, project: &str) -> Value {
    keyed(
        store,
        owner,
        json!({"op":"issue_create","project":project,"kind":"task","title":"PRIVATE_FIXTURE_TEXT","description":"PRIVATE_FIXTURE_DESCRIPTION","assignee":"owner"}),
    )
}
fn transition(store: &mut Store, token: &str, issue: &Value, state: &str) -> Value {
    keyed(
        store,
        token,
        json!({"op":"issue_transition","key":issue["key"],"expected_revision":issue["revision"],"state":state}),
    )
}
fn complete(store: &mut Store, owner: &str, reviewer: &str, issue: Value) -> Value {
    complete_with(store, owner, reviewer, issue, |_| {})
}
fn complete_with(
    store: &mut Store,
    owner: &str,
    reviewer: &str,
    issue: Value,
    mut before_done: impl FnMut(&Store),
) -> Value {
    let issue = transition(store, owner, &issue, "ready");
    before_done(store);
    let issue = transition(store, owner, &issue, "in_progress");
    before_done(store);
    let premature: Command = serde_json::from_value(json!({"op":"issue_transition","key":issue["key"],"expected_revision":issue["revision"],"state":"done"})).unwrap();
    assert!(store.execute_with_api_key(owner, None, premature).is_err());
    let submitted = keyed(
        store,
        owner,
        json!({"op":"issue_submit","key":issue["key"],"expected_revision":issue["revision"],"summary":"PRIVATE_EVIDENCE","evidence":[{"reference":"synthetic","summary":"PRIVATE_PROOF"}]}),
    );
    before_done(store);
    let review = json!({"op":"issue_review","key":submitted["key"],"expected_revision":submitted["revision"],"submission_id":submitted["submission"]["id"],"approved":true,"note":"PRIVATE_REVIEW"});
    assert!(
        store
            .execute_with_api_key(owner, None, serde_json::from_value(review.clone()).unwrap())
            .is_err()
    );
    let approved = keyed(store, reviewer, review);
    before_done(store);
    transition(store, owner, &approved, "done")
}
fn rule(project: &str, issue: Option<&Value>) -> Rule {
    Rule {
        id: uuid::Uuid::new_v4().to_string(),
        project: project.into(),
        issue: issue.map(|i| i["key"].as_str().unwrap().to_owned()),
        source: "owner".into(),
        target: "recipient".into(),
        state: State::Done,
    }
}
fn membership(store: &mut Store, owner: &str, project: &str, agent: &str, grant: bool) {
    keyed(
        store,
        owner,
        json!({"op":if grant {"project_member_grant"} else {"project_member_revoke"},"project":project,"agent":agent}),
    );
}

#[test]
fn real_shared_transition_offline_dedupe_restart_and_unknown_outcomes() {
    let dir = tempfile::tempdir().unwrap();
    let board = dir.path().join("board.sqlite");
    let file = dir.path().join("outbox.sqlite");
    let mut store = Store::open(&board).unwrap();
    let (owner, reviewer, recipient, outsider) = setup(&mut store);
    let keys = Access {
        source: &owner,
        target: &recipient,
    };
    for project in ["OPEN", "OTHER"] {
        keyed(
            &mut store,
            &owner,
            json!({"op":"project_create","key":project,"name":"Synthetic"}),
        );
    }
    let issue = create_issue(&mut store, &owner, "OPEN");
    let historical = complete(&mut store, &owner, &reviewer, issue);
    let issue = transition(&mut store, &owner, &historical, "backlog");
    let rule = rule("OPEN", Some(&issue));
    let mut outbox = Outbox::open(&file, rule.clone());
    assert!(!outbox.configure(
        &store,
        &Access {
            source: &owner,
            target: &outsider
        }
    ));
    assert!(outbox.configure(&store, &keys));
    let other = create_issue(&mut store, &owner, "OTHER");
    complete(&mut store, &owner, &reviewer, other);
    let wrong_issue = create_issue(&mut store, &owner, "OPEN");
    complete(&mut store, &owner, &reviewer, wrong_issue);
    outbox.scan(&store, &keys);
    assert_eq!(outbox.count("pending"), 0);
    let mut observed_nonmatches = 0;
    let done = complete_with(&mut store, &owner, &reviewer, issue, |store| {
        outbox.scan(store, &keys);
        outbox.deliver(store, &keys, Receiver::Accepted);
        assert_eq!(outbox.count("pending"), 0);
        assert_eq!(outbox.attempts(), 0);
        assert!(outbox.receipts().is_empty());
        observed_nonmatches += 1;
    });
    assert_eq!(observed_nonmatches, 4);
    outbox.scan(&store, &keys);
    outbox.scan(&store, &keys);
    assert_eq!(outbox.count("pending"), 1);
    let last_event = store.stream_cursor(Some("OPEN"), None).unwrap();
    outbox.deliver(&store, &keys, Receiver::Offline);
    assert_eq!(outbox.attempts(), 0);
    drop(outbox);
    drop(store);
    let mut store = Store::open(&board).unwrap();
    let mut outbox = Outbox::open(&file, rule.clone());
    outbox.scan(&store, &keys);
    outbox.deliver(&store, &keys, Receiver::Accepted);
    outbox.deliver(&store, &keys, Receiver::Accepted);
    let received = outbox.receipts();
    assert_eq!(received.len(), 1);
    assert_eq!(outbox.receipt_target(&received[0].delivery_id), "recipient");
    assert_eq!(received[0].issue, done["key"].as_str().unwrap());
    assert_eq!(received[0].revision, done["revision"].as_i64().unwrap());
    assert_eq!(received[0].state, State::Done);
    assert_eq!(received[0].event_id, last_event);
    assert_eq!(
        received[0].delivery_id,
        format!("{}:{}", rule.id, last_event)
    );
    let payload = serde_json::to_value(&received[0]).unwrap();
    assert_eq!(payload.as_object().unwrap().len(), 5);
    assert!(!payload.to_string().contains("PRIVATE_"));
    assert_eq!(outbox.attempts(), 1);
    assert_eq!(store.stream_cursor(Some("OPEN"), None).unwrap(), last_event);
    // Reopening and independently completing the same issue creates a new event,
    // never reuses a receipt, and an uncertain attempt is not repeated.
    let reopened = transition(&mut store, &owner, &done, "backlog");
    let done = complete(&mut store, &owner, &reviewer, reopened);
    outbox.scan(&store, &keys);
    outbox.deliver(&store, &keys, Receiver::UnknownAfterReceipt);
    assert_eq!(outbox.count("attempting"), 1);
    drop(outbox);
    let mut outbox = Outbox::open(&file, rule.clone());
    assert_eq!(outbox.count("held"), 1);
    outbox.scan(&store, &keys);
    outbox.deliver(&store, &keys, Receiver::Accepted);
    assert_eq!(outbox.receipts().len(), 2);
    assert_eq!(outbox.attempts(), 2);
    let reopened = transition(&mut store, &owner, &done, "backlog");
    complete(&mut store, &owner, &reviewer, reopened);
    outbox.scan(&store, &keys);
    outbox.deliver(&store, &keys, Receiver::InterruptedBeforeReceipt);
    drop(outbox);
    let mut outbox = Outbox::open(&file, rule);
    outbox.deliver(&store, &keys, Receiver::Accepted);
    assert_eq!(outbox.receipts().len(), 2);
    assert_eq!(outbox.count("held"), 2);
    assert_eq!(outbox.attempts(), 3);
}

#[test]
fn real_private_scope_current_membership_and_observed_revocation_hold() {
    let dir = tempfile::tempdir().unwrap();
    let board = dir.path().join("board.sqlite");
    let file = dir.path().join("outbox.sqlite");
    let mut store = Store::open(&board)
        .unwrap()
        .allow_private_project_creation();
    let (owner, reviewer, recipient, outsider) = setup(&mut store);
    let keys = Access {
        source: &owner,
        target: &recipient,
    };
    let private = keyed(
        &mut store,
        &owner,
        json!({"op":"project_create_private","name":"Private synthetic"}),
    );
    let project = private["key"].as_str().unwrap();
    membership(&mut store, &owner, project, "reviewer", true);
    let rule = rule(project, None);
    let mut outbox = Outbox::open(&file, rule.clone());
    assert!(!outbox.configure(&store, &keys));
    membership(&mut store, &owner, project, "recipient", true);
    assert!(outbox.configure(&store, &keys));
    let other = keyed(
        &mut store,
        &owner,
        json!({"op":"project_create_private","name":"Other private synthetic"}),
    );
    let other_project = other["key"].as_str().unwrap();
    membership(&mut store, &owner, other_project, "reviewer", true);
    let wrong = create_issue(&mut store, &owner, other_project);
    let wrong = complete(&mut store, &owner, &reviewer, wrong);
    assert!(
        store
            .events_after_as(Some(&recipient), Some(other_project), 0, 1)
            .is_err()
    );
    assert!(
        store
            .events_after_as(Some(&outsider), Some(project), 0, 1)
            .is_err()
    );
    assert!(store.events_after(Some(project), 0, 1).is_err());
    outbox.scan(&store, &keys);
    assert_eq!(outbox.count("pending"), 0);
    let issue = create_issue(&mut store, &owner, project);
    let done = complete(&mut store, &owner, &reviewer, issue);
    outbox.scan(&store, &keys);
    outbox.deliver(&store, &keys, Receiver::Accepted);
    assert_eq!(outbox.receipts().len(), 1);
    assert_eq!(outbox.receipts()[0].issue, done["key"].as_str().unwrap());
    assert_eq!(
        outbox.receipt_target(&outbox.receipts()[0].delivery_id),
        "recipient"
    );
    assert_ne!(outbox.receipts()[0].issue, wrong["key"].as_str().unwrap());
    let next = create_issue(&mut store, &owner, project);
    complete(&mut store, &owner, &reviewer, next);
    outbox.scan(&store, &keys);
    assert_eq!(outbox.count("pending"), 1);
    membership(&mut store, &owner, project, "recipient", false);
    outbox.deliver(&store, &keys, Receiver::Accepted);
    assert!(!outbox.active());
    assert_eq!(outbox.count("held"), 1);
    membership(&mut store, &owner, project, "recipient", true);
    drop(outbox);
    drop(store);
    let store = Store::open(&board).unwrap();
    let mut outbox = Outbox::open(&file, rule.clone());
    outbox.scan(&store, &keys);
    outbox.deliver(&store, &keys, Receiver::Accepted);
    assert_eq!(outbox.receipts().len(), 1);
    assert_eq!(outbox.attempts(), 1);
    // The source is independently scoped: a valid but revoked member's key
    // cannot keep delivering merely because the recipient remains admitted.
    let mut store = store;
    let mut next_rule = rule;
    next_rule.id = uuid::Uuid::new_v4().to_string();
    next_rule.source = "reviewer".into();
    let mut source_outbox = Outbox::open(&dir.path().join("source.sqlite"), next_rule);
    let new_keys = Access {
        source: &reviewer,
        target: &recipient,
    };
    assert!(source_outbox.configure(&store, &new_keys));
    let next = create_issue(&mut store, &owner, project);
    complete(&mut store, &owner, &reviewer, next);
    source_outbox.scan(&store, &new_keys);
    assert_eq!(source_outbox.count("pending"), 1);
    membership(&mut store, &owner, project, "reviewer", false);
    source_outbox.deliver(&store, &new_keys, Receiver::Accepted);
    assert_eq!(source_outbox.count("held"), 1);
    assert_eq!(source_outbox.receipts().len(), 0);
    assert_eq!(source_outbox.attempts(), 0);
}
