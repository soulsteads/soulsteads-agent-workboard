//! Actual loopback HTTP qualification of the common Command adapter. This
//! is test-only: preadmitted, synthetic scopes; no public auth, product
//! router, real user, long-running service or serializable lease authority.
use super::*;
use crate::model::Command;
use crate::workspace_preview::compat::{
    CompatibilityError, PreviewBackend, ScopedCompatibilityAdapter,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path as RoutePath, State},
    http::{HeaderMap, StatusCode, header},
    routing::{get as route_get, post},
};
use postgres::{Config, NoTls};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    thread::{self, JoinHandle},
};
use tokio::sync::{mpsc, oneshot};

const COOKIE: &str = "wb_command_fixture=";
#[derive(Clone)]
struct Dispatch {
    tx: mpsc::Sender<Job>,
    origin: String,
}
struct Admission {
    token: String,
    agent: bool,
}
struct Session<B: PreviewBackend> {
    agent: bool,
    adapter: ScopedCompatibilityAdapter<B>,
}
enum Op {
    Command(Box<Command>),
    Submission(String, String),
    Approval(String, String),
}
type WireResult = std::result::Result<Value, StatusCode>;
struct Job {
    admission: Admission,
    op: Op,
    reply: oneshot::Sender<WireResult>,
}

fn admission(
    headers: &HeaderMap,
    origin: &str,
    mutation: bool,
) -> std::result::Result<Admission, StatusCode> {
    let auth = headers
        .get_all(header::AUTHORIZATION)
        .iter()
        .collect::<Vec<_>>();
    let cookies = headers.get_all(header::COOKIE).iter().collect::<Vec<_>>();
    let unauthorized = StatusCode::UNAUTHORIZED;
    let (token, agent) = match (auth.as_slice(), cookies.as_slice()) {
        ([one], []) => (
            one.to_str()
                .map_err(|_| unauthorized)?
                .strip_prefix("Bearer ")
                .ok_or(unauthorized)?,
            true,
        ),
        ([], [one]) => {
            if mutation {
                let origins = headers.get_all(header::ORIGIN).iter().collect::<Vec<_>>();
                if origins.len() != 1 || origins[0].to_str().ok() != Some(origin) {
                    return Err(StatusCode::FORBIDDEN);
                }
            }
            (
                one.to_str()
                    .map_err(|_| unauthorized)?
                    .strip_prefix(COOKIE)
                    .ok_or(unauthorized)?,
                false,
            )
        }
        _ => return Err(unauthorized),
    };
    if token.len() != 43 || digest(token).is_err() {
        return Err(unauthorized);
    }
    Ok(Admission {
        token: token.into(),
        agent,
    })
}
fn error_status(error: CompatibilityError) -> StatusCode {
    match error {
        CompatibilityError::Workspace(Error::Unavailable) => StatusCode::NOT_FOUND,
        CompatibilityError::Workspace(Error::InvalidValue) | CompatibilityError::Unsupported(_) => {
            StatusCode::BAD_REQUEST
        }
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}
async fn dispatch(
    state: Dispatch,
    headers: HeaderMap,
    mutation: bool,
    op: Op,
) -> std::result::Result<Json<Value>, StatusCode> {
    let admission = admission(&headers, &state.origin, mutation)?;
    let (reply, receive) = oneshot::channel();
    state
        .tx
        .send(Job {
            admission,
            op,
            reply,
        })
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    receive
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .map(Json)
}
async fn command(
    State(state): State<Dispatch>,
    headers: HeaderMap,
    Json(command): Json<Command>,
) -> std::result::Result<Json<Value>, StatusCode> {
    dispatch(state, headers, true, Op::Command(Box::new(command))).await
}
async fn submission(
    State(state): State<Dispatch>,
    headers: HeaderMap,
    RoutePath((key, id)): RoutePath<(String, String)>,
) -> std::result::Result<Json<Value>, StatusCode> {
    dispatch(state, headers, false, Op::Submission(key, id)).await
}
async fn approval(
    State(state): State<Dispatch>,
    headers: HeaderMap,
    RoutePath((key, id)): RoutePath<(String, String)>,
) -> std::result::Result<Json<Value>, StatusCode> {
    dispatch(state, headers, false, Op::Approval(key, id)).await
}

// Sync postgres Client must not block a Tokio worker or create a nested
// runtime. The fixture owns both repositories and private adapter states on
// one dedicated synchronous worker thread; bounded jobs contain no scope.
fn work<B: PreviewBackend>(
    db: &mut B,
    sessions: &mut HashMap<String, Session<B>>,
    admission: Admission,
    op: Op,
) -> WireResult {
    let session = sessions
        .get_mut(&admission.token)
        .ok_or(StatusCode::UNAUTHORIZED)?;
    if session.agent != admission.agent {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let result = match op {
        Op::Command(command) => session
            .adapter
            .execute(db, *command)
            .map(|value| serde_json::to_value(value)),
        Op::Submission(key, id) => session
            .adapter
            .submission(db, &key, &id)
            .map(|value| serde_json::to_value(value)),
        Op::Approval(key, id) => session
            .adapter
            .review(db, &key, &id)
            .map(|value| serde_json::to_value(value)),
    }
    .map_err(error_status)?;
    result.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}
struct Server {
    addr: SocketAddr,
    origin: String,
    shutdown: Option<oneshot::Sender<()>>,
    listener: Option<JoinHandle<()>>,
    worker: Option<JoinHandle<()>>,
}
#[derive(Clone)]
struct Token {
    value: String,
    agent: bool,
}
impl Server {
    fn start<B>(mut db: B, scopes: Vec<(B::Scope, bool)>) -> (Self, Vec<Token>)
    where
        B: PreviewBackend + Send + 'static,
        B::Scope: Send + 'static,
        B::Claim: Send + 'static,
    {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        assert!(addr.ip().is_loopback());
        let origin = format!("http://{addr}");
        let (mut sessions, mut tokens) = (HashMap::new(), Vec::new());
        for (scope, agent) in scopes {
            let mut random = [0_u8; 32];
            getrandom::fill(&mut random).unwrap();
            let value = URL_SAFE_NO_PAD.encode(random);
            assert!(
                sessions
                    .insert(
                        value.clone(),
                        Session {
                            agent,
                            adapter: ScopedCompatibilityAdapter::<B>::new(scope)
                        }
                    )
                    .is_none()
            );
            tokens.push(Token { value, agent });
        }
        let (tx, mut receive) = mpsc::channel::<Job>(8);
        let worker = thread::spawn(move || {
            while let Some(job) = receive.blocking_recv() {
                let result = work(&mut db, &mut sessions, job.admission, job.op);
                let _ = job.reply.send(result);
            }
        });
        let dispatch = Dispatch {
            tx,
            origin: origin.clone(),
        };
        let (shutdown, stop) = oneshot::channel();
        let app = Router::new()
            .route("/fixture/command", post(command))
            .route("/fixture/submission/{key}/{id}", route_get(submission))
            .route("/fixture/approval/{key}/{id}", route_get(approval))
            .layer(DefaultBodyLimit::max(512 * 1024))
            .with_state(dispatch);
        let listener = thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async move {
                    let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                    axum::serve(listener, app)
                        .with_graceful_shutdown(async {
                            let _ = stop.await;
                        })
                        .await
                        .unwrap();
                });
        });
        (
            Self {
                addr,
                origin,
                shutdown: Some(shutdown),
                listener: Some(listener),
                worker: Some(worker),
            },
            tokens,
        )
    }
    fn shutdown_and_join(&mut self) -> bool {
        if let Some(stop) = self.shutdown.take() {
            let _ = stop.send(());
        }
        let listener = self
            .listener
            .take()
            .is_none_or(|handle| handle.join().is_ok());
        let worker = self
            .worker
            .take()
            .is_none_or(|handle| handle.join().is_ok());
        listener
            && worker
            && TcpStream::connect_timeout(&self.addr, Duration::from_millis(200)).is_err()
    }
    fn stop(&mut self) {
        assert!(
            self.shutdown_and_join(),
            "fixture listener or worker did not stop"
        );
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        if self.shutdown.is_some() {
            let _ = self.shutdown_and_join();
        }
    }
}
struct Http {
    agent: ureq::Agent,
    origin: String,
}
impl Http {
    fn new(server: &Server) -> Self {
        Self {
            agent: ureq::Agent::config_builder()
                .proxy(None)
                .max_redirects(0)
                .http_status_as_error(false)
                .timeout_global(Some(Duration::from_secs(10)))
                .build()
                .into(),
            origin: server.origin.clone(),
        }
    }
    fn reply(mut response: ureq::http::Response<ureq::Body>, expected: u16) -> Value {
        assert_eq!(response.status().as_u16(), expected);
        if response.status().is_success() {
            serde_json::from_str(&response.body_mut().read_to_string().unwrap()).unwrap()
        } else {
            Value::Null
        }
    }
    fn cmd_with(
        &self,
        session: Option<&Token>,
        cookie_also: Option<&Token>,
        origin: &str,
        value: Value,
        expected: u16,
    ) -> Value {
        let mut req = self
            .agent
            .post(format!("{}/fixture/command", self.origin))
            .header("Origin", origin)
            .header("Content-Type", "application/json")
            .header("Connection", "close");
        if let Some(s) = session {
            req = if s.agent {
                req.header("Authorization", format!("Bearer {}", s.value))
            } else {
                req.header("Cookie", format!("{COOKIE}{}", s.value))
            };
        }
        if let Some(s) = cookie_also {
            req = req.header("Cookie", format!("{COOKIE}{}", s.value));
        }
        Self::reply(
            req.send(value.to_string().as_bytes())
                .map_err(|_| Error::Storage)
                .unwrap(),
            expected,
        )
    }
    fn cmd(&self, session: &Token, value: Value, expected: u16) -> Value {
        self.cmd_with(Some(session), None, &self.origin, value, expected)
    }
    fn get(&self, session: &Token, kind: &str, key: &str, id: &str, expected: u16) -> Value {
        assert!(matches!(kind, "submission" | "approval"));
        assert!(
            key.bytes()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'-')
        );
        assert!(SubmissionId::parse(id).is_ok());
        let mut req = self
            .agent
            .get(format!("{}/fixture/{kind}/{key}/{id}", self.origin))
            .header("Connection", "close");
        req = if session.agent {
            req.header("Authorization", format!("Bearer {}", session.value))
        } else {
            req.header("Cookie", format!("{COOKIE}{}", session.value))
        };
        Self::reply(req.call().map_err(|_| Error::Storage).unwrap(), expected)
    }
}

struct Retained {
    approved_a: String,
    approved_b: String,
    held_revision: i64,
}
fn project_command() -> Value {
    json!({"op":"project_create","key":"WEB","name":"Same project","description":"exact\nproject detail"})
}
fn create_command(title: &str) -> Value {
    json!({"op":"issue_create","project":"WEB","kind":"story","title":title,"description":"exact\nissue detail","acceptance_criteria":["First","Second"],"labels":[" needs review ","ux"],"estimate":2.5,"priority":"high","metadata":{"fixture":{"nested":[1,true,"value"]}}})
}
fn claim(key: &str) -> Value {
    json!({"op":"issue_claim","project":"WEB","key":key,"lease_seconds":600})
}
fn ready(key: &str) -> Value {
    json!({"op":"issue_transition","key":key,"expected_revision":1,"state":"ready"})
}
fn submit(key: &str, revision: i64) -> Value {
    json!({"op":"issue_submit","key":key,"expected_revision":revision,"summary":"synthetic evidence","evidence":[{"reference":"fixture","summary":"proof"}]})
}
fn review(key: &str, revision: i64, id: &str) -> Value {
    json!({"op":"issue_review","key":key,"expected_revision":revision,"submission_id":id,"approved":true,"note":"independent"})
}
fn get(key: &str) -> Value {
    json!({"op":"issue_get","key":key})
}
fn history(http: &Http, token: &Token, key: &str) -> Vec<String> {
    http.cmd(token, json!({"op":"events","key":key}), 200)["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            assert!(row.get("id").is_none());
            row["action"].as_str().unwrap().into()
        })
        .collect()
}
fn create_both(http: &Http, tokens: &[Token], principals: &[PrincipalId]) -> Retained {
    let (a, aw, b, bw, viewer) = (&tokens[0], &tokens[1], &tokens[2], &tokens[3], &tokens[4]);
    http.cmd_with(None, None, &http.origin, project_command(), 401);
    http.cmd_with(Some(aw), Some(a), &http.origin, project_command(), 401);
    http.cmd_with(
        Some(a),
        None,
        "http://wrong.invalid",
        project_command(),
        403,
    );
    let wrong = Token {
        value: URL_SAFE_NO_PAD.encode([7_u8; 32]),
        agent: true,
    };
    http.cmd(&wrong, project_command(), 401);
    http.cmd(aw, project_command(), 404);
    http.cmd(viewer, project_command(), 404);
    http.cmd(
        a,
        json!({"op":"agent_register","id":"not-a-product-agent","name":"not a real registration"}),
        400,
    );
    let pa = http.cmd(a, project_command(), 200);
    let pb = http.cmd(b, project_command(), 200);
    assert_ne!(pa["project"]["project_id"], pb["project"]["project_id"]);
    assert_eq!(
        http.cmd(viewer, json!({"op":"project_list"}), 200)["projects"][0],
        pa["project"]
    );
    for unsupported in ["assignee", "parent", "sprint"] {
        let mut invalid = create_command("ignored?");
        invalid[unsupported] = json!("not-supported");
        http.cmd(aw, invalid, 400);
    }
    let mut invalid = create_command("unsupported subtask");
    invalid["kind"] = json!("subtask");
    http.cmd(aw, invalid, 400);
    http.cmd(viewer, create_command("forbidden"), 404);
    let ai = http.cmd(aw, create_command("A exact issue"), 200)["issue"].clone();
    let bi = http.cmd(bw, create_command("B exact issue"), 200)["issue"].clone();
    assert_eq!(ai["key"], "WEB-1");
    assert_eq!(bi["key"], "WEB-1");
    assert_ne!(ai["item_id"], bi["item_id"]);
    for (row, title, project) in [(&ai, "A exact issue", &pa), (&bi, "B exact issue", &pb)] {
        assert_eq!(row["project_id"], project["project"]["project_id"]);
        assert_eq!(row["title"], title);
        assert_eq!(row["state"], "backlog");
        assert_eq!(row["revision"], 1);
        let supplied = create_command(title);
        for field in [
            "kind",
            "title",
            "description",
            "acceptance_criteria",
            "labels",
            "estimate",
            "priority",
            "metadata",
        ] {
            assert_eq!(row[field], supplied[field], "exact supported field {field}");
        }
        for forbidden in [
            "assignee",
            "parent",
            "sprint",
            "created_at",
            "updated_at",
            "lease",
            "lease_token",
        ] {
            assert!(row.get(forbidden).is_none());
        }
    }
    assert_eq!(http.cmd(b, get("WEB-1"), 200)["issue"], bi);
    assert_eq!(http.cmd(viewer, get("WEB-1"), 200)["issue"], ai);
    http.cmd(viewer, ready("WEB-1"), 404);
    http.cmd(aw, claim("WEB-1"), 404);
    http.cmd(bw, claim("WEB-1"), 404);
    let mut approved = Vec::new();
    for (owner, worker, other, worker_id, owner_id) in [
        (a, aw, b, principals[2], principals[0]),
        (b, bw, a, principals[3], principals[1]),
    ] {
        assert_eq!(
            http.cmd(worker, ready("WEB-1"), 200)["issue"]["state"],
            "ready"
        );
        http.cmd(owner, claim("WEB-1"), 404);
        let claimed = http.cmd(worker, claim("WEB-1"), 200);
        assert_eq!(claimed["issue"]["revision"], 3);
        assert!(claimed.get("lease_token").is_none());
        let mut invalid = submit("WEB-1", 3);
        invalid["lease_token"] = json!("not-a-private-claim");
        http.cmd(worker, invalid, 400);
        let result = http.cmd(worker, submit("WEB-1", 3), 200);
        let id = result["submission"]["id"].as_str().unwrap().to_owned();
        assert_eq!(result["submission"]["actor"], worker_id.as_text());
        assert_eq!(result["issue"]["revision"], 4);
        assert_eq!(
            http.get(owner, "submission", "WEB-1", &id, 200),
            result["submission"]
        );
        http.get(other, "submission", "WEB-1", &id, 404);
        http.cmd(worker, review("WEB-1", 4, &id), 404);
        http.cmd(other, review("WEB-1", 4, &id), 404);
        let done = http.cmd(owner, review("WEB-1", 4, &id), 200);
        assert_eq!(done["issue"]["state"], "in_review");
        assert_eq!(done["issue"]["review_approved"], true);
        assert_eq!(done["review"]["actor"], owner_id.as_text());
        assert_eq!(done["review"]["external_outcome_verified"], false);
        assert_eq!(
            http.get(owner, "approval", "WEB-1", &id, 200),
            done["review"]
        );
        http.get(other, "approval", "WEB-1", &id, 404);
        http.cmd(owner, review("WEB-1", 4, &id), 404);
        assert_eq!(
            history(http, owner, "WEB-1"),
            vec![
                "issue_created",
                "issue_transitioned",
                "issue_claimed",
                "evidence_submitted",
                "review_recorded"
            ]
        );
        approved.push(id);
    }
    http.cmd(viewer, review("WEB-1", 4, &approved[0]), 404);
    http.cmd(aw, json!({"op":"issue_list","filter":{"label":"ux"}}), 400);
    let mut held = create_command("A held issue");
    held.as_object_mut().unwrap().remove("priority");
    let issue = http.cmd(aw, held, 200);
    assert_eq!(issue["issue"]["key"], "WEB-2");
    assert_eq!(issue["issue"]["priority"], "medium");
    http.cmd(aw, ready("WEB-2"), 200);
    let held = http.cmd(aw, claim("WEB-2"), 200);
    let held_revision = held["issue"]["revision"].as_i64().unwrap();
    http.cmd(b, get("WEB-2"), 404);
    http.cmd(b, json!({"op":"events","key":"WEB-2"}), 404);
    let list = http.cmd(
        a,
        json!({"op":"issue_list","filter":{"project":"WEB"}}),
        200,
    );
    assert_eq!(list["total"], 2);
    Retained {
        approved_a: approved.remove(0),
        approved_b: approved.remove(0),
        held_revision,
    }
}
fn stale(http: &Http, tokens: &[Token], retained: &Retained) {
    http.cmd(&tokens[1], get("WEB-2"), 404);
    http.cmd(&tokens[1], submit("WEB-2", retained.held_revision), 404);
    assert_eq!(
        http.cmd(&tokens[0], get("WEB-2"), 200)["issue"]["state"],
        "in_progress"
    );
    assert_eq!(
        http.get(&tokens[2], "approval", "WEB-1", &retained.approved_b, 200)["approved"],
        true
    );
}
fn resumed(http: &Http, tokens: &[Token], old: &[Token], retained: &Retained) {
    http.cmd(&old[0], get("WEB-1"), 401);
    http.cmd(&old[1], submit("WEB-2", retained.held_revision), 401);
    let (a, aw, b) = (&tokens[0], &tokens[1], &tokens[2]);
    assert_eq!(
        http.get(a, "approval", "WEB-1", &retained.approved_a, 200)["approved"],
        true
    );
    assert_eq!(
        http.get(b, "approval", "WEB-1", &retained.approved_b, 200)["approved"],
        true
    );
    assert_eq!(history(http, a, "WEB-1").len(), 5);
    http.cmd(aw, submit("WEB-2", retained.held_revision), 404);
    let replacement = http.cmd(aw, claim("WEB-2"), 200);
    let revision = replacement["issue"]["revision"].as_i64().unwrap();
    assert_eq!(revision, retained.held_revision + 1);
    let issued = http.cmd(aw, submit("WEB-2", revision), 200);
    let id = issued["submission"]["id"].as_str().unwrap();
    assert_eq!(
        http.cmd(a, review("WEB-2", revision + 1, id), 200)["issue"]["review_approved"],
        true
    );
    http.get(b, "approval", "WEB-2", id, 404);
    assert_eq!(
        history(http, a, "WEB-2"),
        vec![
            "issue_created",
            "issue_transitioned",
            "issue_claimed",
            "issue_claimed",
            "evidence_submitted",
            "review_recorded"
        ]
    );
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    port: u16,
    root: std::path::PathBuf,
    instance: String,
    admin: String,
    runtime: String,
}
fn pg_client(f: &Fixture, role: &str, password: &str) -> Client {
    assert!(matches!(role, "fixture_admin" | "workboard_runtime"));
    assert!(password.len() == 48 && password.bytes().all(|b| b.is_ascii_hexdigit()));
    Config::new()
        .host("127.0.0.1")
        .port(f.port)
        .user(role)
        .password(password)
        .dbname("workboard_contract")
        .connect_timeout(Duration::from_secs(5))
        .connect(NoTls)
        .map_err(|_| Error::Storage)
        .unwrap()
}
fn sqlite_scopes(
    db: &mut Repository,
    actors: &[(PrincipalId, EnrollmentSecret)],
    wa: WorkspaceId,
    wb: WorkspaceId,
) -> Vec<(WorkspaceScope, bool)> {
    [
        (0, wa, false),
        (2, wa, true),
        (1, wb, false),
        (3, wb, true),
        (4, wa, false),
    ]
    .into_iter()
    .map(|(idx, w, agent)| {
        let actor = db.authenticate(actors[idx].1.expose_secret()).unwrap();
        (db.select_scope(&actor, w).unwrap(), agent)
    })
    .collect()
}
fn pg_scopes(
    db: &mut PgRepository,
    actors: &[(PrincipalId, EnrollmentSecret)],
    wa: WorkspaceId,
    wb: WorkspaceId,
) -> Vec<(PgScope, bool)> {
    [
        (0, wa, false),
        (2, wa, true),
        (1, wb, false),
        (3, wb, true),
        (4, wa, false),
    ]
    .into_iter()
    .map(|(idx, w, agent)| {
        let actor = db.authenticate(actors[idx].1.expose_secret()).unwrap();
        (db.select_scope(&actor, w).unwrap(), agent)
    })
    .collect()
}
#[test]
#[ignore = "requires explicit disposable PostgreSQL cluster via scripts/qualify_workspace_postgres_http.py"]
fn actual_http_transport() {
    let mut input = String::new();
    std::io::stdin()
        .take(4096)
        .read_to_string(&mut input)
        .unwrap();
    let f: Fixture = serde_json::from_str(&input)
        .map_err(|_| Error::InvalidStore)
        .unwrap();
    assert_ne!(unsafe { libc::geteuid() }, 0);
    assert!(
        f.root
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("workboard-pg-http-")
    );
    assert_eq!(fs::canonicalize(&f.root).unwrap(), f.root);
    safe_directory(&f.root).unwrap();
    let instance = Uuid::parse_str(&f.instance).unwrap();
    assert_eq!(instance.get_version_num(), 4);
    let mut control = pg_client(&f, "fixture_admin", &f.admin);
    let data: String = control
        .query_one("SHOW data_directory", &[])
        .map_err(|_| Error::Storage)
        .unwrap()
        .get(0);
    assert_eq!(std::path::PathBuf::from(data), f.root.join("pgdata"));
    assert_eq!(
        control
            .query_one("SHOW listen_addresses", &[])
            .map_err(|_| Error::Storage)
            .unwrap()
            .get::<_, String>(0),
        "127.0.0.1"
    );
    control
        .batch_execute("SET search_path=pg_catalog,workboard_pg_preview")
        .map_err(|_| Error::Storage)
        .unwrap();
    let path = f.root.join("workspace-pilot.sqlite3");
    let mut sqlite = Repository::create(&path).unwrap();
    let mut actors = Vec::new();
    for kind in [
        PrincipalKind::Human,
        PrincipalKind::Human,
        PrincipalKind::Agent,
        PrincipalKind::Agent,
        PrincipalKind::Human,
    ] {
        let (id, secret) = sqlite.provision_principal(kind, "Same name").unwrap();
        let hash = digest(secret.expose_secret()).unwrap();
        control
            .execute(
                "INSERT INTO principals VALUES($1,$2,'Same name',$3)",
                &[&id.as_text(), &kind.name(), &hash.as_slice()],
            )
            .map_err(|_| Error::Storage)
            .unwrap();
        actors.push((id, secret));
    }
    let a = sqlite.authenticate(actors[0].1.expose_secret()).unwrap();
    let b = sqlite.authenticate(actors[1].1.expose_secret()).unwrap();
    let wa = sqlite.create_workspace(&a, "Same").unwrap();
    let wb = sqlite.create_workspace(&b, "Same").unwrap();
    let sa = sqlite.select_scope(&a, wa).unwrap();
    let sb = sqlite.select_scope(&b, wb).unwrap();
    for (w, owner) in [(wa, actors[0].0), (wb, actors[1].0)] {
        control
            .execute("INSERT INTO workspaces VALUES($1,'Same')", &[&w.as_text()])
            .map_err(|_| Error::Storage)
            .unwrap();
        control
            .execute(
                "INSERT INTO memberships VALUES($1,$2,'owner',1,1)",
                &[&w.as_text(), &owner.as_text()],
            )
            .map_err(|_| Error::Storage)
            .unwrap();
    }
    for (scope, w, idx, role) in [
        (&sa, wa, 2, Role::Member),
        (&sb, wb, 3, Role::Member),
        (&sa, wa, 4, Role::Viewer),
    ] {
        sqlite.share(scope, actors[idx].0, role).unwrap();
        control
            .execute(
                "INSERT INTO memberships VALUES($1,$2,$3,1,1)",
                &[&w.as_text(), &actors[idx].0.as_text(), &role.name()],
            )
            .map_err(|_| Error::Storage)
            .unwrap();
    }
    let principals = actors.iter().map(|(id, _)| *id).collect::<Vec<_>>();
    let scopes = sqlite_scopes(&mut sqlite, &actors, wa, wb);
    let (mut server, tokens) = Server::start(sqlite, scopes);
    let http = Http::new(&server);
    let retained = create_both(&http, &tokens, &principals);
    // Real separate connection changes membership while the private HTTP
    // session and its old held claim remain in the running fixture.
    let mut control_sqlite = Repository::open(&path).unwrap();
    control_sqlite.revoke(&sa, actors[2].0).unwrap();
    control_sqlite
        .share(&sa, actors[2].0, Role::Member)
        .unwrap();
    drop(control_sqlite);
    stale(&http, &tokens, &retained);
    server.stop();
    let mut sqlite = Repository::open(&path).unwrap();
    let scopes = sqlite_scopes(&mut sqlite, &actors, wa, wb);
    let (mut reopened, fresh) = Server::start(sqlite, scopes);
    resumed(&Http::new(&reopened), &fresh, &tokens, &retained);
    reopened.stop();
    println!(
        "PASS: actual loopback HTTP SQLite common Command workflow, stale denial and independent reopen"
    );
    let mut pg =
        PgRepository::new(pg_client(&f, "workboard_runtime", &f.runtime), instance).unwrap();
    let scopes = pg_scopes(&mut pg, &actors, wa, wb);
    let (mut server, tokens) = Server::start(pg, scopes);
    let http = Http::new(&server);
    let retained = create_both(&http, &tokens, &principals);
    // Trusted fixture membership control, not an HTTP/public enrollment route.
    for active in [0_i64, 1_i64] {
        let mut tx = control.transaction().map_err(|_| Error::Storage).unwrap();
        tx.query_one(
            "SELECT pg_catalog.pg_advisory_xact_lock(pg_catalog.hashtextextended($1,0))",
            &[&wa.as_text()],
        )
        .map_err(|_| Error::Storage)
        .unwrap();
        assert_eq!(tx.execute("UPDATE memberships SET active=$1,revision=revision+1 WHERE workspace_id=$2 AND principal_id=$3", &[&active,&wa.as_text(),&actors[2].0.as_text()]).map_err(|_|Error::Storage).unwrap(),1);
        tx.commit().map_err(|_| Error::Storage).unwrap();
    }
    stale(&http, &tokens, &retained);
    server.stop();
    let mut pg =
        PgRepository::new(pg_client(&f, "workboard_runtime", &f.runtime), instance).unwrap();
    let scopes = pg_scopes(&mut pg, &actors, wa, wb);
    let (mut reopened, fresh) = Server::start(pg, scopes);
    resumed(&Http::new(&reopened), &fresh, &tokens, &retained);
    reopened.stop();
    println!(
        "PASS: actual loopback HTTP PostgreSQL common Command workflow, stale denial and independent reconnect"
    );
}
