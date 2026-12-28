//! The local account administrator can edit installation display preferences.
//! Agent, viewer and board operator roles stay on their existing surfaces.
use super::{Database, asset, human};
use crate::{
    config_reviews::{ReviewError, Reviews},
    config_store::{Intent, Plan, Status},
    settings::{Error, Installation, Preferences},
};
use axum::{
    Extension, Json, Router,
    body::to_bytes,
    extract::Request,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;
use std::{net::SocketAddr, sync::Arc};
use uuid::Uuid;

#[derive(Clone)]
pub(super) struct WebSettings(Arc<Context>);

struct Context {
    installation: Option<Installation>,
    address: SocketAddr,
    managed_listener: bool,
    reviews: Reviews<String, Pending>,
    workload: Arc<tokio::sync::Semaphore>,
}

struct Pending {
    intent: Intent,
    plan: Plan,
}

impl WebSettings {
    pub(super) fn new(
        installation: Option<Installation>,
        address: SocketAddr,
        managed_listener: bool,
    ) -> Self {
        Self(Arc::new(Context {
            installation,
            address,
            managed_listener,
            reviews: Reviews::default(),
            workload: Arc::new(tokio::sync::Semaphore::new(1)),
        }))
    }

    pub(super) fn revoke(&self, session: &String) {
        let _ = self.0.reviews.revoke(session);
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    revision: i64,
    preferences: Preferences,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ticket {
    ticket: Uuid,
}

fn problem(status: StatusCode, message: impl ToString) -> Response {
    (
        status,
        Json(json!({ "error": { "message": message.to_string() } })),
    )
        .into_response()
}

fn storage_error(error: Error) -> Response {
    let status = match error {
        Error::Invalid => StatusCode::BAD_REQUEST,
        Error::Unsafe => StatusCode::FORBIDDEN,
        Error::Conflict | Error::Incompatible => StatusCode::CONFLICT,
        Error::Unavailable | Error::Unconfirmed => StatusCode::SERVICE_UNAVAILABLE,
    };
    problem(status, error)
}

fn review_error(error: ReviewError) -> Response {
    let status = match error {
        ReviewError::Busy => StatusCode::TOO_MANY_REQUESTS,
        ReviewError::Expired => StatusCode::CONFLICT,
        ReviewError::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
    };
    problem(status, error)
}

async fn body<T: DeserializeOwned>(request: Request, limit: usize) -> Result<T, StatusCode> {
    if request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        != Some("application/json")
    {
        return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
    let bytes = to_bytes(request.into_body(), limit)
        .await
        .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
    let object = crate::strict_json::parse_object(&bytes).map_err(|_| StatusCode::BAD_REQUEST)?;
    serde_json::from_value(serde_json::Value::Object(object.into_map()))
        .map_err(|_| StatusCode::BAD_REQUEST)
}

fn owner(
    human: Option<Extension<Option<human::Human>>>,
    request: &Request,
    write: bool,
) -> impl Future<Output = Result<human::SettingsOwner, human::Denied>> + use<> {
    human::settings_owner(human.and_then(|Extension(value)| value), request, write)
}

fn local(context: &WebSettings) -> Result<&Installation, Error> {
    context.0.installation.as_ref().ok_or(Error::Unsafe)
}

fn status_result(result: Result<Status, Error>) -> Response {
    result.map_or_else(storage_error, |value| Json(value).into_response())
}

pub(super) async fn display(settings: Option<Extension<WebSettings>>) -> Json<Preferences> {
    let defaults = Preferences::default();
    let Some(Extension(settings)) = settings else {
        return Json(defaults);
    };
    let Ok(installation) = local(&settings) else {
        return Json(defaults);
    };
    Json(
        installation
            .saved()
            .await
            .map_or(defaults, |saved| saved.preferences),
    )
}

async fn read(
    human: Option<Extension<Option<human::Human>>>,
    settings: Option<Extension<WebSettings>>,
    request: Request,
) -> Response {
    if let Err(denied) = owner(human, &request, false).await {
        return denied.into_response();
    }
    let Some(Extension(settings)) = settings else {
        return storage_error(Error::Unavailable);
    };
    let saved = match local(&settings) {
        Ok(installation) => match installation.saved().await {
            Ok(saved) => Some(saved),
            Err(error) => return storage_error(error),
        },
        Err(_) => None,
    };
    Json(json!({
        "saved": saved,
        "listener": settings.0.address.to_string(),
        "managed_listener": settings.0.managed_listener
    }))
    .into_response()
}

async fn update(
    human: Option<Extension<Option<human::Human>>>,
    Extension(settings): Extension<WebSettings>,
    request: Request,
) -> Response {
    let session = match owner(human, &request, true).await {
        Ok(session) => session,
        Err(denied) => return denied.into_response(),
    };
    let edit: Edit = match body(request, 4096).await {
        Ok(edit) => edit,
        Err(status) => {
            return problem(status, "Expected a bounded workspace preferences document.");
        }
    };
    let installation = match local(&settings) {
        Ok(installation) => installation,
        Err(error) => return storage_error(error),
    };
    match installation
        .update(edit.revision, edit.preferences, async || {
            session.authorized().await
        })
        .await
    {
        Ok(saved) => Json(saved).into_response(),
        Err(error) => storage_error(error),
    }
}

async fn status(
    human: Option<Extension<Option<human::Human>>>,
    Extension(settings): Extension<WebSettings>,
    request: Request,
) -> Response {
    if let Err(denied) = owner(human, &request, false).await {
        return denied.into_response();
    }
    let installation = match local(&settings) {
        Ok(installation) => installation,
        Err(error) => return storage_error(error),
    };
    status_result(installation.status().await)
}

async fn preview(
    human: Option<Extension<Option<human::Human>>>,
    Extension(settings): Extension<WebSettings>,
    request: Request,
) -> Response {
    let session = match owner(human, &request, true).await {
        Ok(session) => session,
        Err(denied) => return denied.into_response(),
    };
    let intent: Intent = match body(request, 128 * 1024).await {
        Ok(intent) => intent,
        Err(status) => return problem(status, "Expected a bounded settings review."),
    };
    let Ok(_slot) = settings.0.workload.try_acquire() else {
        return storage_error(Error::Conflict);
    };
    let installation = match local(&settings) {
        Ok(installation) => installation,
        Err(error) => return storage_error(error),
    };
    let plan = match installation.preview(&intent).await {
        Ok(plan) => plan,
        Err(error) => return storage_error(error),
    };
    let public = plan.browser_review();
    let ticket = match settings
        .0
        .reviews
        .issue(session.key(), Pending { intent, plan })
    {
        Ok(ticket) => ticket,
        Err(error) => return review_error(error),
    };
    if !session.authorized().await {
        settings.revoke(&session.key());
        return human::Denied::Unauthorized.into_response();
    }
    Json(json!({ "ticket": ticket, "plan": public })).into_response()
}

async fn apply(
    human: Option<Extension<Option<human::Human>>>,
    Extension(settings): Extension<WebSettings>,
    request: Request,
) -> Response {
    let session = match owner(human, &request, true).await {
        Ok(session) => session,
        Err(denied) => return denied.into_response(),
    };
    let Ticket { ticket } = match body(request, 4096).await {
        Ok(ticket) => ticket,
        Err(status) => return problem(status, "Expected a settings review ticket."),
    };
    let Ok(slot) = settings.0.workload.clone().try_acquire_owned() else {
        return storage_error(Error::Conflict);
    };
    let pending = match settings.0.reviews.take(&session.key(), ticket) {
        Ok(pending) => pending,
        Err(error) => return review_error(error),
    };
    let installation = match local(&settings) {
        Ok(installation) => installation.clone(),
        Err(error) => return storage_error(error),
    };
    // Keep the exact reviewed operation alive across a disconnected tab.
    // Its native publication must finish after the portable side commits.
    let result = tokio::spawn(async move {
        let _slot = slot;
        installation
            .apply(&pending.intent, &pending.plan.confirmation, async || {
                session.authorized().await
            })
            .await
    })
    .await
    .unwrap_or(Err(Error::Unconfirmed));
    status_result(result)
}

async fn cancel(
    human: Option<Extension<Option<human::Human>>>,
    Extension(settings): Extension<WebSettings>,
    request: Request,
) -> Response {
    let session = match owner(human, &request, true).await {
        Ok(session) => session,
        Err(denied) => return denied.into_response(),
    };
    let Ticket { ticket } = match body(request, 4096).await {
        Ok(ticket) => ticket,
        Err(status) => return problem(status, "Expected a settings review ticket."),
    };
    match settings.0.reviews.take(&session.key(), ticket) {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => review_error(error),
    }
}

pub(super) fn owner_routes() -> Router<Database> {
    Router::new()
        .route("/api/human/settings", get(read).put(update))
        .route("/api/human/settings/storage", get(status))
        .route(
            "/api/human/settings/storage/preview",
            axum::routing::post(preview),
        )
        .route(
            "/api/human/settings/storage/apply",
            axum::routing::post(apply),
        )
        .route(
            "/api/human/settings/storage/cancel",
            axum::routing::post(cancel),
        )
        .route(
            "/config-storage.js",
            get(|| async {
                asset(
                    "text/javascript; charset=utf-8",
                    include_str!("../../web/platform-ui/config-storage.js"),
                )
            }),
        )
        .route(
            "/config-storage.css",
            get(|| async {
                asset(
                    "text/css; charset=utf-8",
                    include_str!("../../web/platform-ui/config-storage.css"),
                )
            }),
        )
}
