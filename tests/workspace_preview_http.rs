#![cfg(all(unix, feature = "workspace-preview"))]
//! Test-only HTTP surface for the isolated workspace pilot. No listener, real
//! account, product router, public endpoint or deployment is created.
use agent_workboard::workspace_preview::*;
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{Path, State},
    http::{HeaderMap, Request, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    os::unix::fs::PermissionsExt,
    sync::{Arc, Mutex},
};
use tower::ServiceExt;

const ORIGIN: &str = "http://fixture.localhost";
const COOKIE: &str = "wb_fixture_session=";
type Shared = Arc<Mutex<Fixture>>;
type Reply = Result<Response, StatusCode>;

#[derive(Clone)]
struct Identity {
    name: String,
    agent: bool,
}
struct Session {
    actor: AuthenticatedPrincipal,
    identity: Identity,
    selected: Option<(WorkspaceId, WorkspaceScope)>,
    claims: HashMap<String, WorkClaim>,
}
struct Fixture {
    db: Repository,
    identities: HashMap<String, Identity>,
    sessions: HashMap<String, Session>,
}

fn status(error: Error) -> StatusCode {
    match error {
        Error::Unavailable => StatusCode::NOT_FOUND,
        Error::InvalidValue => StatusCode::BAD_REQUEST,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

fn reply(value: Value) -> Reply {
    Ok(Json(value).into_response())
}

fn token(headers: &HeaderMap, mutation: bool) -> Result<(String, bool), StatusCode> {
    let denied = StatusCode::UNAUTHORIZED;
    // Fixture accepts exactly one transport: human cookie or agent bearer.
    let auth = headers
        .get_all(header::AUTHORIZATION)
        .iter()
        .collect::<Vec<_>>();
    let cookies = headers.get_all(header::COOKIE).iter().collect::<Vec<_>>();
    match (auth.as_slice(), cookies.as_slice()) {
        ([one], []) => {
            let token = one
                .to_str()
                .map_err(|_| denied)?
                .strip_prefix("Bearer ")
                .ok_or(denied)?;
            if token.len() != 43 {
                return Err(denied);
            }
            Ok((token.to_owned(), true))
        }
        ([], [one]) => {
            let token = one
                .to_str()
                .map_err(|_| denied)?
                .strip_prefix(COOKIE)
                .ok_or(denied)?;
            if token.len() != 43 {
                return Err(denied);
            }
            if mutation && headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) != Some(ORIGIN)
            {
                return Err(StatusCode::FORBIDDEN);
            }
            Ok((token.to_owned(), false))
        }
        _ => Err(denied),
    }
}

fn admitted<'a>(
    fixture: &'a mut Fixture,
    headers: &HeaderMap,
    mutation: bool,
) -> Result<(&'a mut Repository, &'a mut Session), StatusCode> {
    let (key, agent) = token(headers, mutation)?;
    let Fixture { db, sessions, .. } = fixture;
    let session = sessions.get_mut(&key).ok_or(StatusCode::UNAUTHORIZED)?;
    if session.identity.agent != agent {
        return Err(StatusCode::UNAUTHORIZED);
    }
    // A selected scope never silently refreshes after grant/revocation. This
    // fixture denies the entire stale selected session, even workspace switch.
    // An unselected session has made no scoped decision yet.
    if let Some((_, scope)) = &session.selected {
        db.list_work_items(scope).map_err(|e| match e {
            Error::Unavailable => StatusCode::UNAUTHORIZED,
            other => status(other),
        })?;
    }
    Ok((db, session))
}

fn scope(session: &Session) -> Result<WorkspaceScope, StatusCode> {
    session
        .selected
        .as_ref()
        .map(|(_, s)| s.clone())
        .ok_or(StatusCode::CONFLICT)
}

fn lock(state: &Shared) -> Result<std::sync::MutexGuard<'_, Fixture>, StatusCode> {
    state.lock().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Login {
    credential: String,
}

async fn login(State(state): State<Shared>, headers: HeaderMap, Json(body): Json<Login>) -> Reply {
    // The fixture is not a public login endpoint. The explicit origin models a
    // local UI request and cookies cannot be used as agent API credentials.
    if headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) != Some(ORIGIN) {
        return Err(StatusCode::FORBIDDEN);
    }
    let mut f = lock(&state)?;
    let actor = f.db.authenticate(&body.credential).map_err(|e| match e {
        Error::Unavailable => StatusCode::UNAUTHORIZED,
        other => status(other),
    })?;
    let identity = f
        .identities
        .get(&actor.id().as_text())
        .cloned()
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let mut random = [0u8; 32];
    getrandom::fill(&mut random).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let key = URL_SAFE_NO_PAD.encode(random);
    if f.sessions.contains_key(&key) {
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    }
    let agent = identity.agent;
    let name = identity.name.clone();
    f.sessions.insert(
        key.clone(),
        Session {
            actor,
            identity,
            selected: None,
            claims: HashMap::new(),
        },
    );
    if agent {
        // Only this synthetic fixture's explicit agent login returns a bearer
        // session. No raw production key or actual provider is involved.
        reply(json!({"agent":name,"fixture_token":key}))
    } else {
        Ok((
            [(
                header::SET_COOKIE,
                format!("{COOKIE}{key}; Path=/fixture; HttpOnly; SameSite=Strict"),
            )],
            Json(json!({"human":name})),
        )
            .into_response())
    }
}

async fn logout(State(state): State<Shared>, headers: HeaderMap) -> Reply {
    // A stale cookie can still be discarded, but cannot access or select work.
    let (key, agent) = token(&headers, true)?;
    let mut f = lock(&state)?;
    if f.sessions
        .get(&key)
        .is_none_or(|s| s.identity.agent != agent)
    {
        return Err(StatusCode::UNAUTHORIZED);
    }
    f.sessions.remove(&key);
    if agent {
        reply(json!({"signed_out":true}))
    } else {
        Ok((
            [(
                header::SET_COOKIE,
                format!("{COOKIE}; Path=/fixture; HttpOnly; SameSite=Strict; Max-Age=0"),
            )],
            Json(json!({"signed_out":true})),
        )
            .into_response())
    }
}

async fn session(State(state): State<Shared>, headers: HeaderMap) -> Reply {
    let mut f = lock(&state)?;
    let (_, s) = admitted(&mut f, &headers, false)?;
    reply(
        json!({"name":s.identity.name,"principal":s.actor.id().as_text(),"kind":if s.identity.agent {"agent"} else {"human"},
        "workspace":s.selected.as_ref().map(|(w,_)|w.as_text())}),
    )
}

async fn workspaces(State(state): State<Shared>, headers: HeaderMap) -> Reply {
    let mut f = lock(&state)?;
    let (db, s) = admitted(&mut f, &headers, false)?;
    let rows = db.list_workspaces(&s.actor).map_err(status)?;
    reply(
        json!({"workspaces":rows.into_iter().map(|w|json!({"id":w.id.as_text(),"name":w.display_name})).collect::<Vec<_>>()}),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    workspace: String,
}

async fn select(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Selection>,
) -> Reply {
    let mut f = lock(&state)?;
    let (db, s) = admitted(&mut f, &headers, true)?;
    let id = WorkspaceId::parse(&body.workspace).map_err(status)?;
    let selected = db.select_scope(&s.actor, id).map_err(status)?;
    s.selected = Some((id, selected));
    // Don't carry any held claim objects across an explicit workspace switch.
    s.claims.clear();
    reply(json!({"workspace":id.as_text()}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Membership {
    principal: String,
    role: String,
}

async fn membership(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Membership>,
) -> Reply {
    let mut f = lock(&state)?;
    let (db, s) = admitted(&mut f, &headers, true)?;
    let scope = scope(s)?;
    let target = PrincipalId::parse(&body.principal).map_err(status)?;
    match body.role.as_str() {
        "member" => db.share(&scope, target, Role::Member),
        "viewer" => db.share(&scope, target, Role::Viewer),
        "revoked" => db.revoke(&scope, target),
        _ => return Err(StatusCode::BAD_REQUEST),
    }
    .map_err(status)?;
    reply(json!({"changed":true}))
}

fn item_json(item: WorkItem) -> Value {
    let state = match item.state {
        WorkState::Backlog => "backlog",
        WorkState::Ready => "ready",
        WorkState::Claimed => "claimed",
        WorkState::InReview => "in_review",
        WorkState::Approved => "approved",
    };
    json!({"id":item.id.as_text(),"project":item.project,"key":item.key,"title":item.title,
        "revision":item.revision,"state":state,"submission":item.submission.map(|s|s.as_text())})
}
async fn issues(State(state): State<Shared>, headers: HeaderMap) -> Reply {
    let mut f = lock(&state)?;
    let (db, s) = admitted(&mut f, &headers, false)?;
    let items = db.list_work_items(&scope(s)?).map_err(status)?;
    reply(json!({"issues":items.into_iter().map(item_json).collect::<Vec<_>>()}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewItem {
    project: String,
    key: String,
    title: String,
}

async fn create_issue(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<NewItem>,
) -> Reply {
    let mut f = lock(&state)?;
    let (db, s) = admitted(&mut f, &headers, true)?;
    let id = db
        .create_work_item(&scope(s)?, &body.project, &body.key, &body.title)
        .map_err(status)?;
    Ok((
        StatusCode::CREATED,
        Json(json!({"id":id.as_text(),"revision":1,"state":"ready"})),
    )
        .into_response())
}

async fn issue(State(state): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Reply {
    let mut f = lock(&state)?;
    let (db, s) = admitted(&mut f, &headers, false)?;
    reply(item_json(
        db.read_work_item(&scope(s)?, WorkItemId::parse(&id).map_err(status)?)
            .map_err(status)?,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClaimBody {
    revision: i64,
    seconds: i64,
}

async fn claim(
    State(state): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<ClaimBody>,
) -> Reply {
    let mut f = lock(&state)?;
    let (db, s) = admitted(&mut f, &headers, true)?;
    let claim = db
        .claim_work_item(
            &scope(s)?,
            WorkItemId::parse(&id).map_err(status)?,
            body.revision,
            body.seconds,
        )
        .map_err(status)?;
    let revision = claim.revision();
    s.claims.insert(id, claim);
    reply(json!({"revision":revision,"state":"claimed"}))
}

async fn renew(
    State(state): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<ClaimBody>,
) -> Reply {
    let mut f = lock(&state)?;
    let (db, s) = admitted(&mut f, &headers, true)?;
    let selected = scope(s)?;
    let old = s.claims.get(&id).ok_or(StatusCode::NOT_FOUND)?;
    if old.revision() != body.revision {
        return Err(StatusCode::NOT_FOUND);
    }
    let updated = db
        .renew_work_claim(&selected, old, body.seconds)
        .map_err(status)?;
    let revision = updated.revision();
    s.claims.insert(id, updated);
    reply(json!({"revision":revision,"state":"claimed"}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SubmitBody {
    revision: i64,
    summary: String,
    evidence: Vec<WorkEvidence>,
}

async fn submit(
    State(state): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<SubmitBody>,
) -> Reply {
    let mut f = lock(&state)?;
    let (db, s) = admitted(&mut f, &headers, true)?;
    let scope = scope(s)?;
    let claim = s.claims.get(&id).ok_or(StatusCode::NOT_FOUND)?;
    if claim.revision() != body.revision {
        return Err(StatusCode::NOT_FOUND);
    }
    let submitted = db
        .submit_work(&scope, claim, &body.summary, &body.evidence)
        .map_err(status)?;
    s.claims.remove(&id);
    reply(json!({"submission":submitted.as_text(),"state":"in_review"}))
}

async fn submission(
    State(state): State<Shared>,
    Path((id, sid)): Path<(String, String)>,
    headers: HeaderMap,
) -> Reply {
    let mut f = lock(&state)?;
    let (db, s) = admitted(&mut f, &headers, false)?;
    let result = db
        .read_work_submission(
            &scope(s)?,
            WorkItemId::parse(&id).map_err(status)?,
            SubmissionId::parse(&sid).map_err(status)?,
        )
        .map_err(status)?;
    reply(
        json!({"id":result.id.as_text(),"worker":result.worker.as_text(),"revision":result.revision,"summary":result.summary,"evidence":result.evidence}),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewBody {
    submission: String,
    revision: i64,
    note: String,
}

async fn review(
    State(state): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<ReviewBody>,
) -> Reply {
    let mut f = lock(&state)?;
    let (db, s) = admitted(&mut f, &headers, true)?;
    db.approve_work(
        &scope(s)?,
        WorkItemId::parse(&id).map_err(status)?,
        SubmissionId::parse(&body.submission).map_err(status)?,
        body.revision,
        &body.note,
    )
    .map_err(status)?;
    reply(json!({"state":"approved"}))
}

async fn approval(
    State(state): State<Shared>,
    Path((id, sid)): Path<(String, String)>,
    headers: HeaderMap,
) -> Reply {
    let mut f = lock(&state)?;
    let (db, s) = admitted(&mut f, &headers, false)?;
    let result = db
        .read_work_approval(
            &scope(s)?,
            WorkItemId::parse(&id).map_err(status)?,
            SubmissionId::parse(&sid).map_err(status)?,
        )
        .map_err(status)?;
    reply(
        json!({"submission":result.submission.as_text(),"reviewer":result.reviewer.as_text(),"revision":result.revision,"note":result.note}),
    )
}

async fn history(State(state): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Reply {
    let mut f = lock(&state)?;
    let (db, s) = admitted(&mut f, &headers, false)?;
    let rows = db
        .work_history(&scope(s)?, WorkItemId::parse(&id).map_err(status)?)
        .map_err(status)?;
    reply(
        json!({"history":rows.into_iter().map(|e|json!({"revision":e.revision,"actor":e.actor.as_text(),"membership_revision":e.membership_revision,"event":e.event})).collect::<Vec<_>>()}),
    )
}

fn router(fixture: Fixture) -> Router {
    Router::new()
        .route("/fixture/api/session", post(login).get(session))
        .route("/fixture/api/logout", post(logout))
        .route("/fixture/api/workspaces", get(workspaces))
        .route("/fixture/api/workspaces/select", post(select))
        .route("/fixture/api/workspaces/membership", post(membership))
        .route("/fixture/api/issues", get(issues).post(create_issue))
        .route("/fixture/api/issues/{id}", get(issue))
        .route("/fixture/api/issues/{id}/claim", post(claim))
        .route("/fixture/api/issues/{id}/renew", post(renew))
        .route("/fixture/api/issues/{id}/submit", post(submit))
        .route("/fixture/api/issues/{id}/review", post(review))
        .route("/fixture/api/issues/{id}/submission/{sid}", get(submission))
        .route("/fixture/api/issues/{id}/approval/{sid}", get(approval))
        .route("/fixture/api/issues/{id}/history", get(history))
        .with_state(Arc::new(Mutex::new(fixture)))
}

struct Client {
    token: String,
    agent: bool,
}
async fn request(
    app: &Router,
    method: &str,
    path: &str,
    client: Option<&Client>,
    origin: &str,
    body: Option<Value>,
) -> Response {
    let mut builder = Request::builder()
        .method(method)
        .uri(format!("/fixture/api{path}"))
        .header(header::ORIGIN, origin);
    if let Some(c) = client {
        builder = if c.agent {
            builder.header(header::AUTHORIZATION, format!("Bearer {}", c.token))
        } else {
            builder.header(header::COOKIE, format!("{COOKIE}{}", c.token))
        };
    }
    let body = if let Some(v) = body {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
        Body::from(v.to_string())
    } else {
        Body::empty()
    };
    app.clone()
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap()
}
async fn call(
    app: &Router,
    method: &str,
    path: &str,
    client: &Client,
    body: Option<Value>,
    expected: StatusCode,
) -> Value {
    let response = request(app, method, path, Some(client), ORIGIN, body).await;
    assert_eq!(response.status(), expected, "{method} {path}");
    if expected.is_success() {
        serde_json::from_slice(&to_bytes(response.into_body(), 1_000_000).await.unwrap()).unwrap()
    } else {
        Value::Null
    }
}
async fn sign_in(app: &Router, secret: &EnrollmentSecret, agent: bool, name: &str) -> Client {
    let response = request(
        app,
        "POST",
        "/session",
        None,
        ORIGIN,
        Some(json!({"credential":secret.expose_secret()})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .map(|v| v.to_str().unwrap().to_owned());
    let data: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1_000_000).await.unwrap()).unwrap();
    let token = if agent {
        assert!(cookie.is_none());
        assert_eq!(data["agent"], name);
        data["fixture_token"].as_str().unwrap().to_owned()
    } else {
        let cookie = cookie.unwrap();
        assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
        assert_eq!(data["human"], name);
        assert!(data.get("fixture_token").is_none());
        cookie
            .split(';')
            .next()
            .unwrap()
            .strip_prefix(COOKIE)
            .unwrap()
            .to_owned()
    };
    Client { token, agent }
}

struct Enrolled {
    id: PrincipalId,
    secret: EnrollmentSecret,
}
fn provision(f: &mut Fixture, name: &str, kind: PrincipalKind) -> Enrolled {
    let (id, secret) = f.db.provision_principal(kind, name).unwrap();
    f.identities.insert(
        id.as_text(),
        Identity {
            name: name.to_owned(),
            agent: kind == PrincipalKind::Agent,
        },
    );
    Enrolled { id, secret }
}
struct Scenario {
    _dir: tempfile::TempDir,
    app: Router,
    alice: Enrolled,
    bob: Enrolled,
    worker_a: Enrolled,
    worker_b: Enrolled,
    x: WorkspaceId,
    y: WorkspaceId,
}
fn scenario() -> Scenario {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    let mut f = Fixture {
        db: Repository::create(&path.join("workspace-pilot.sqlite3")).unwrap(),
        identities: HashMap::new(),
        sessions: HashMap::new(),
    };
    let alice = provision(&mut f, "Alice", PrincipalKind::Human);
    let bob = provision(&mut f, "Bob", PrincipalKind::Human);
    let worker_a = provision(&mut f, "Agent A", PrincipalKind::Agent);
    let worker_b = provision(&mut f, "Agent B", PrincipalKind::Agent);
    let a = f.db.authenticate(alice.secret.expose_secret()).unwrap();
    let b = f.db.authenticate(bob.secret.expose_secret()).unwrap();
    let x = f.db.create_workspace(&a, "Team").unwrap();
    let y = f.db.create_workspace(&b, "Team").unwrap();
    let ax = f.db.select_scope(&a, x).unwrap();
    let by = f.db.select_scope(&b, y).unwrap();
    f.db.share(&ax, worker_a.id, Role::Member).unwrap();
    f.db.share(&by, worker_b.id, Role::Member).unwrap();
    Scenario {
        _dir: dir,
        app: router(f),
        alice,
        bob,
        worker_a,
        worker_b,
        x,
        y,
    }
}
async fn select_workspace(app: &Router, client: &Client, id: WorkspaceId, expected: StatusCode) {
    call(
        app,
        "POST",
        "/workspaces/select",
        client,
        Some(json!({"workspace":id.as_text()})),
        expected,
    )
    .await;
}
async fn grant(app: &Router, owner: &Client, id: PrincipalId, role: &str) {
    call(
        app,
        "POST",
        "/workspaces/membership",
        owner,
        Some(json!({"principal":id.as_text(),"role":role})),
        StatusCode::OK,
    )
    .await;
}
async fn new_item(app: &Router, author: &Client, key: &str) -> String {
    call(
        app,
        "POST",
        "/issues",
        author,
        Some(json!({"project":"Demo","key":key,"title":"Same title"})),
        StatusCode::CREATED,
    )
    .await["id"]
        .as_str()
        .unwrap()
        .to_owned()
}
fn evidence(revision: i64) -> Value {
    json!({"revision":revision,"summary":"Fixture work","evidence":[{"reference":"local fixture","summary":"Reviewed result"}]})
}

#[tokio::test]
async fn two_named_sessions_issue_flow_and_stale_approval_denied() {
    let s = scenario();
    let app = &s.app;
    let alice = sign_in(app, &s.alice.secret, false, "Alice").await;
    let bob = sign_in(app, &s.bob.secret, false, "Bob").await;
    let agent_a = sign_in(app, &s.worker_a.secret, true, "Agent A").await;
    let agent_b = sign_in(app, &s.worker_b.secret, true, "Agent B").await;
    let unauth = request(app, "GET", "/issues", None, ORIGIN, None).await;
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);
    let bad = request(
        app,
        "POST",
        "/session",
        None,
        ORIGIN,
        Some(json!({"credential":s.alice.id.as_text()})),
    )
    .await;
    assert_eq!(bad.status(), StatusCode::UNAUTHORIZED);
    let wrong_transport = Client {
        token: alice.token.clone(),
        agent: true,
    };
    call(
        app,
        "GET",
        "/session",
        &wrong_transport,
        None,
        StatusCode::UNAUTHORIZED,
    )
    .await;
    assert_eq!(
        call(app, "GET", "/session", &alice, None, StatusCode::OK).await["name"],
        "Alice"
    );
    assert_eq!(
        call(app, "GET", "/session", &bob, None, StatusCode::OK).await["name"],
        "Bob"
    );
    assert_eq!(
        call(app, "GET", "/session", &agent_a, None, StatusCode::OK).await["name"],
        "Agent A"
    );
    assert_eq!(
        call(app, "GET", "/session", &agent_b, None, StatusCode::OK).await["name"],
        "Agent B"
    );
    assert_eq!(
        call(app, "GET", "/workspaces", &alice, None, StatusCode::OK).await["workspaces"],
        json!([{"id":s.x.as_text(),"name":"Team"}])
    );
    assert_eq!(
        call(app, "GET", "/workspaces", &bob, None, StatusCode::OK).await["workspaces"],
        json!([{"id":s.y.as_text(),"name":"Team"}])
    );
    select_workspace(app, &alice, s.y, StatusCode::NOT_FOUND).await;
    select_workspace(app, &alice, s.x, StatusCode::OK).await;
    select_workspace(app, &bob, s.y, StatusCode::OK).await;
    select_workspace(app, &agent_a, s.x, StatusCode::OK).await;
    select_workspace(app, &agent_b, s.y, StatusCode::OK).await;
    let cross_origin = request(
        app,
        "POST",
        "/issues",
        Some(&alice),
        "http://different.invalid",
        Some(json!({"project":"Demo","key":"NO","title":"Blocked"})),
    )
    .await;
    assert_eq!(cross_origin.status(), StatusCode::FORBIDDEN);
    let asserted = request(
        app,
        "POST",
        "/issues",
        Some(&alice),
        ORIGIN,
        Some(json!({"project":"Demo","key":"NO","title":"Blocked","actor":s.bob.id.as_text()})),
    )
    .await;
    assert_eq!(asserted.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let x = new_item(app, &alice, "DEMO-1").await;
    let y = new_item(app, &bob, "DEMO-1").await;
    assert_ne!(x, y);
    assert_eq!(
        call(app, "GET", "/issues", &alice, None, StatusCode::OK).await["issues"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        call(app, "GET", "/issues", &bob, None, StatusCode::OK).await["issues"][0]["id"],
        y
    );
    call(
        app,
        "GET",
        &format!("/issues/{x}"),
        &bob,
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
    call(
        app,
        "GET",
        &format!("/issues/{x}/history"),
        &bob,
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
    call(
        app,
        "POST",
        &format!("/issues/{x}/claim"),
        &agent_b,
        Some(json!({"revision":1,"seconds":120})),
        StatusCode::NOT_FOUND,
    )
    .await;
    let claimed = call(
        app,
        "POST",
        &format!("/issues/{x}/claim"),
        &agent_a,
        Some(json!({"revision":1,"seconds":120})),
        StatusCode::OK,
    )
    .await;
    assert_eq!(claimed["revision"], 2);
    assert!(claimed.get("generation").is_none());
    let renewed = call(
        app,
        "POST",
        &format!("/issues/{x}/renew"),
        &agent_a,
        Some(json!({"revision":2,"seconds":120})),
        StatusCode::OK,
    )
    .await;
    assert_eq!(renewed["revision"], 3);
    assert!(renewed.get("generation").is_none());
    call(
        app,
        "POST",
        &format!("/issues/{x}/submit"),
        &agent_a,
        Some(evidence(2)),
        StatusCode::NOT_FOUND,
    )
    .await;
    let submitted = call(
        app,
        "POST",
        &format!("/issues/{x}/submit"),
        &agent_a,
        Some(evidence(3)),
        StatusCode::OK,
    )
    .await;
    let sid = submitted["submission"].as_str().unwrap();
    let approval_body = json!({"submission":sid,"revision":4,"note":"Independent fixture review"});
    call(
        app,
        "POST",
        &format!("/issues/{x}/review"),
        &agent_a,
        Some(approval_body.clone()),
        StatusCode::NOT_FOUND,
    )
    .await;
    grant(app, &alice, s.bob.id, "viewer").await;
    select_workspace(app, &bob, s.x, StatusCode::OK).await;
    let result = call(
        app,
        "GET",
        &format!("/issues/{x}/submission/{sid}"),
        &bob,
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(result["summary"], "Fixture work");
    assert_eq!(result["worker"], s.worker_a.id.as_text());
    call(
        app,
        "POST",
        &format!("/issues/{x}/review"),
        &bob,
        Some(approval_body.clone()),
        StatusCode::NOT_FOUND,
    )
    .await;
    grant(app, &alice, s.bob.id, "member").await;
    call(app, "GET", "/session", &bob, None, StatusCode::UNAUTHORIZED).await;
    let reviewer = sign_in(app, &s.bob.secret, false, "Bob").await;
    select_workspace(app, &reviewer, s.x, StatusCode::OK).await;
    grant(app, &alice, s.bob.id, "revoked").await;
    grant(app, &alice, s.bob.id, "member").await;
    call(
        app,
        "POST",
        &format!("/issues/{x}/review"),
        &reviewer,
        Some(approval_body.clone()),
        StatusCode::UNAUTHORIZED,
    )
    .await;
    select_workspace(app, &reviewer, s.x, StatusCode::UNAUTHORIZED).await;
    call(
        app,
        "GET",
        "/workspaces",
        &reviewer,
        None,
        StatusCode::UNAUTHORIZED,
    )
    .await;
    let fresh = sign_in(app, &s.bob.secret, false, "Bob").await;
    select_workspace(app, &fresh, s.x, StatusCode::OK).await;
    call(
        app,
        "POST",
        &format!("/issues/{x}/review"),
        &fresh,
        Some(approval_body),
        StatusCode::OK,
    )
    .await;
    let approval = call(
        app,
        "GET",
        &format!("/issues/{x}/approval/{sid}"),
        &alice,
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(approval["reviewer"], s.bob.id.as_text());
    assert_eq!(approval["revision"], 5);
    let details = call(
        app,
        "GET",
        &format!("/issues/{x}"),
        &alice,
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(details["state"], "approved");
    let history = call(
        app,
        "GET",
        &format!("/issues/{x}/history"),
        &alice,
        None,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        history["history"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["event"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["created", "claimed", "renewed", "submitted", "approved"]
    );
    call(
        app,
        "GET",
        &format!("/issues/{x}/approval/{sid}"),
        &agent_b,
        None,
        StatusCode::NOT_FOUND,
    )
    .await;
    let signed_out = request(app, "POST", "/logout", Some(&reviewer), ORIGIN, None).await;
    assert_eq!(signed_out.status(), StatusCode::OK);
    assert!(
        signed_out.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .contains("Max-Age=0")
    );
    call(
        app,
        "GET",
        "/session",
        &reviewer,
        None,
        StatusCode::UNAUTHORIZED,
    )
    .await;
    // Positive sign-out controls: both previously valid transports are revoked.
    call(app, "GET", "/session", &fresh, None, StatusCode::OK).await;
    call(app, "POST", "/logout", &fresh, None, StatusCode::OK).await;
    call(
        app,
        "GET",
        "/session",
        &fresh,
        None,
        StatusCode::UNAUTHORIZED,
    )
    .await;
    call(app, "GET", "/session", &agent_b, None, StatusCode::OK).await;
    call(app, "POST", "/logout", &agent_b, None, StatusCode::OK).await;
    call(
        app,
        "GET",
        "/session",
        &agent_b,
        None,
        StatusCode::UNAUTHORIZED,
    )
    .await;
}

#[tokio::test]
async fn agent_session_regrant_cannot_reuse_old_claim_or_queued_submit() {
    let s = scenario();
    let app = &s.app;
    let alice = sign_in(app, &s.alice.secret, false, "Alice").await;
    let worker = sign_in(app, &s.worker_a.secret, true, "Agent A").await;
    select_workspace(app, &alice, s.x, StatusCode::OK).await;
    select_workspace(app, &worker, s.x, StatusCode::OK).await;
    let id = new_item(app, &alice, "DEMO-2").await;
    call(
        app,
        "POST",
        &format!("/issues/{id}/claim"),
        &worker,
        Some(json!({"revision":1,"seconds":120})),
        StatusCode::OK,
    )
    .await;
    grant(app, &alice, s.worker_a.id, "revoked").await;
    grant(app, &alice, s.worker_a.id, "member").await;
    call(
        app,
        "POST",
        &format!("/issues/{id}/renew"),
        &worker,
        Some(json!({"revision":2,"seconds":120})),
        StatusCode::UNAUTHORIZED,
    )
    .await;
    call(
        app,
        "POST",
        &format!("/issues/{id}/submit"),
        &worker,
        Some(evidence(2)),
        StatusCode::UNAUTHORIZED,
    )
    .await;
    select_workspace(app, &worker, s.x, StatusCode::UNAUTHORIZED).await;
    let fresh = sign_in(app, &s.worker_a.secret, true, "Agent A").await;
    select_workspace(app, &fresh, s.x, StatusCode::OK).await;
    call(
        app,
        "POST",
        &format!("/issues/{id}/submit"),
        &fresh,
        Some(evidence(2)),
        StatusCode::NOT_FOUND,
    )
    .await;
    assert_eq!(
        call(
            app,
            "GET",
            &format!("/issues/{id}"),
            &fresh,
            None,
            StatusCode::OK
        )
        .await["revision"],
        2
    );
    let claim = call(
        app,
        "POST",
        &format!("/issues/{id}/claim"),
        &fresh,
        Some(json!({"revision":2,"seconds":120})),
        StatusCode::OK,
    )
    .await;
    assert_eq!(claim["revision"], 3);
    call(
        app,
        "POST",
        &format!("/issues/{id}/submit"),
        &fresh,
        Some(evidence(2)),
        StatusCode::NOT_FOUND,
    )
    .await;
    call(
        app,
        "POST",
        &format!("/issues/{id}/submit"),
        &fresh,
        Some(evidence(3)),
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        call(
            app,
            "GET",
            &format!("/issues/{id}"),
            &alice,
            None,
            StatusCode::OK
        )
        .await["state"],
        "in_review"
    );
}
