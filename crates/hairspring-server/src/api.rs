//! REST handlers for humans, the web UI and CI. Every handler authenticates through
//! [`Caller`], checks its role first, validates identifiers, and runs storage and
//! engine work on the blocking pool.
use crate::auth::Caller;
use crate::error::ApiError;
use crate::limits::answer_after_body;
use crate::ndjson::list_response;
use crate::read_api::{limit, param, Params};
use crate::{caller_key, AppState};
use axum::body::Body;
use axum::extract::rejection::JsonRejection;
use axum::extract::{ConnectInfo, FromRequest, FromRequestParts, Path, Query, Request, State};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use hairspring_engine::config::Budget;
use hairspring_engine::mode::RunMode;
use hairspring_mcp::validate;
use hairspring_service::{
    FailureListQuery, Role, RunListQuery, ServiceError, StartBranch, StartRun,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::{json, Value};
use std::net::SocketAddr;

/// Runs blocking service work off the async executor.
pub async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, ServiceError> + Send + 'static,
) -> Result<T, ApiError> {
    match tokio::task::spawn_blocking(f).await {
        Ok(result) => result.map_err(ApiError::from),
        Err(e) => Err(ApiError::internal(format!("task failed: {e}"))),
    }
}

/// JSON body extractor that reports every problem as 400 (or 413 when too large).
pub struct ApiJson<T>(pub T);

impl<T: DeserializeOwned> FromRequest<AppState> for ApiJson<T> {
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &AppState) -> Result<Self, ApiError> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(v)) => Ok(ApiJson(v)),
            Err(rej) => Err(reject(rej)),
        }
    }
}

/// Query-string extractor that reports a string it cannot parse as a 400 in the usual JSON error shape, with a fixed
/// message that does not repeat the caller's text.
pub struct ApiQuery<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequestParts<S> for ApiQuery<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        Query::<T>::from_request_parts(parts, state)
            .await
            .map(|Query(v)| ApiQuery(v))
            .map_err(|_| ApiError::bad_request("invalid query string"))
    }
}

fn reject(rej: JsonRejection) -> ApiError {
    let status = match rej.status() {
        StatusCode::UNPROCESSABLE_ENTITY => StatusCode::BAD_REQUEST,
        other => other,
    };
    // serde's text can quote the caller's input at any length (an unknown variant), so it is one short line.
    let detail = rej.body_text();
    let first_line = detail.lines().next().unwrap_or("malformed JSON");
    ApiError::new(
        status,
        hairspring_service::sanitize::public_text(&format!("invalid request body: {first_line}")),
    )
}

/// Liveness for probes, open to everyone. The organisation name, when one is configured, is added only for a caller
/// the other endpoints would answer: a valid token (any role), or any caller when the server has no tokens.
///
/// A request without an `Authorization` header is never limited, so probes keep working. One that carries the header
/// goes through the same admission rule as the limited endpoints ([`crate::admit`]): a valid token counts against its
/// own bucket, anything else against the client address's anonymous bucket, and a valid token is not admitted while
/// that address bucket is over the limit. When the request is not admitted the name is left out and the answer is
/// still 200. Health cannot be used to guess tokens faster than the limit allows, and one token polling it cannot
/// spend the address's budget and lock other tokens on that address out.
pub async fn health(
    State(s): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    method: axum::http::Method,
    headers: HeaderMap,
) -> Json<Value> {
    let mut body = json!({ "status": "ok", "version": env!("CARGO_PKG_VERSION") });
    if let Some(name) = &s.organisation {
        let client = crate::client_ip(&s, peer, &headers);
        if may_see_organisation(&s, client, &method, &headers) {
            body["organisation"] = json!(name.as_ref());
        }
    }
    Json(body)
}

fn may_see_organisation(
    s: &AppState,
    client: std::net::IpAddr,
    method: &axum::http::Method,
    headers: &HeaderMap,
) -> bool {
    if s.auth.is_open() {
        return true;
    }
    let caller = crate::auth::identify(s, method, "/api/health", headers);
    // A wrong token is a guess and is counted. A request without one is not, and neither is half a session.
    if caller.is_none() && !headers.contains_key(header::AUTHORIZATION) {
        return false;
    }
    crate::admit(s, client, caller.as_ref()) && caller.is_some()
}

/// Who the caller is and what they may do, so a client can hide or explain actions instead of guessing from a 403.
/// It carries the role name and what that role allows, whether the server is in open mode, the operator's label for
/// the caller's own token when it has one, whether the caller may start a confirmation (`can.confirm`, with what one
/// costs under `confirm`), the longest a run may be given (`run.max_wall_secs`, for a caller who may start one), when a
/// browser's sign-in ends, and nothing that identifies or could stand in for the token.
pub async fn me(State(s): State<AppState>, caller: Caller) -> Json<Value> {
    Json(me_body(&s, &caller))
}

pub(crate) fn me_body(s: &AppState, caller: &Caller) -> Value {
    let can = |needed: Role| caller.role.allows(needed);
    let can_confirm = s.confirms.enabled() && can(Role::Run);
    let mut body = json!({
        "role": caller.role.as_str(),
        "open_mode": s.auth.is_open(),
        "can": {
            "read": can(Role::Read),
            "run": can(Role::Run),
            "admin": can(Role::Admin),
            "confirm": can_confirm,
        },
        "roles": [Role::Read.as_str(), Role::Run.as_str(), Role::Admin.as_str()],
    });
    if can(Role::Run) {
        body["run"] = json!({ "max_wall_secs": s.engine.wall_cap_secs() });
    }
    if can_confirm {
        body["confirm"] = crate::confirm_api::limits_for_me(&s.confirms);
    }
    if s.experiments.enabled() && can(Role::Admin) {
        body["can"]["exec"] = json!(true);
        body["exec"] = crate::experiment_api::limits_for_me();
    }
    if let Some(label) = &caller.label {
        body["label"] = json!(label);
    }
    if let crate::auth::Via::Session(live) = &caller.via {
        body["session"] = json!({ "ends_in_secs": live.ends_in.as_secs() });
    }
    body
}

pub async fn targets(
    State(s): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    caller.need(Role::Read)?;
    // It reads the pack of a target that starts several services.
    let targets = blocking(move || Ok(s.svc.list_targets(&s.engine))).await?;
    let value = json!({ "targets": targets });
    list_response(&headers, value, "targets")
}

/// Runs, newest first, in pages. Every parameter is optional and checked by the service, which is the one place that
/// decides what a value may be: `state`, `target`, `mode`, `cursor`, `limit`.
pub async fn list_runs(
    State(s): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    ApiQuery(p): ApiQuery<Params>,
) -> Result<Response, ApiError> {
    caller.need(Role::Read)?;
    let q = RunListQuery {
        state: param(&p, "state"),
        target: param(&p, "target"),
        mode: param(&p, "mode"),
        cursor: param(&p, "cursor"),
        limit: limit(&p)?,
    };
    let page = blocking(move || s.svc.run_page(&q)).await?;
    list_response(
        &headers,
        serde_json::to_value(page).unwrap_or_default(),
        "runs",
    )
}

/// A bounded lookup of ids and names for the web UI's search box: `q` only, no paging. The service decides what text
/// may be searched and what is looked at; an error names `q` and never repeats it.
pub async fn search(
    State(s): State<AppState>,
    caller: Caller,
    ApiQuery(p): ApiQuery<Params>,
) -> Result<Json<Value>, ApiError> {
    caller.need(Role::Read)?;
    let q = param(&p, "q");
    let results = blocking(move || s.svc.search(&s.engine, q.as_deref())).await?;
    Ok(Json(serde_json::to_value(results).unwrap_or_default()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateRun {
    target: String,
    seed: Option<u64>,
    budget: Option<BudgetBody>,
    /// `search` (the default: stop at the first confirmed failure) or `sweep` (run the whole trial budget).
    mode: Option<RunMode>,
    /// Run the one `seed` with the target's faults left out and all else as it is.
    #[serde(default)]
    without_faults: bool,
}

/// A budget as a caller sends it. A limit left out is the default one, as in [`Budget`], but that it was left out is
/// kept: a sweep whose caller named `max_trials` is not a pass unless they all ran.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BudgetBody {
    #[serde(default, deserialize_with = "given")]
    max_steps: Option<u64>,
    #[serde(default, deserialize_with = "given")]
    max_trials: Option<u64>,
    #[serde(default, deserialize_with = "given")]
    wall_secs: Option<u64>,
}

/// A limit that is there must be a number: `null` is refused and does not read as left out.
fn given<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    u64::deserialize(d).map(Some)
}

impl BudgetBody {
    fn budget(&self) -> Budget {
        let default = Budget::default();
        Budget {
            max_steps: self.max_steps.unwrap_or(default.max_steps),
            max_trials: self.max_trials.unwrap_or(default.max_trials),
            wall_secs: self.wall_secs.unwrap_or(default.wall_secs),
        }
    }
}

pub async fn create_run(
    State(s): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<CreateRun>,
) -> Result<Response, ApiError> {
    caller.need(Role::Run)?;
    let who = caller.who();
    let run = blocking(move || {
        let budget = body.budget.as_ref().map(BudgetBody::budget);
        if body.without_faults {
            let (Some(seed), None) = (body.seed, body.mode) else {
                return Err(ServiceError::InvalidRequest(
                    "`without_faults` runs one seed: give `seed` and no `mode`".into(),
                ));
            };
            return s
                .svc
                .start_without_faults(&s.engine, &body.target, seed, budget);
        }
        let trials_named = body.budget.as_ref().is_some_and(|b| b.max_trials.is_some());
        s.svc.start_run_in(
            &s.engine,
            &StartRun {
                target: body.target,
                seed: body.seed,
                budget,
            },
            body.mode.unwrap_or_default(),
            trials_named,
        )
    })
    .await?;
    eprintln!("hairspring-server: run {} created by {who}", run.id);
    Ok((StatusCode::CREATED, Json(json!({ "run": run }))).into_response())
}

pub async fn get_run(
    State(s): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    caller.need(Role::Read)?;
    if !validate::run_id(&id) {
        return Err(ApiError::not_found());
    }
    let detail = blocking(move || s.svc.get_run(&id))
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(serde_json::to_value(detail).unwrap_or_default()))
}

/// The points and branches of a run (experimental): whether other seeds can be run from a moment of one of its trials, and
/// the branches there are, newest first.
pub async fn run_points(
    State(s): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
    ApiQuery(p): ApiQuery<Params>,
) -> Result<Json<Value>, ApiError> {
    caller.need(Role::Read)?;
    if !validate::run_id(&id) {
        return Err(ApiError::not_found());
    }
    let limit = limit(&p)?;
    let points = blocking(move || s.svc.run_points(&s.engine, &id, limit))
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(serde_json::to_value(points).unwrap_or_default()))
}

/// Starts a run of other seeds from a chosen moment of a trial of the run (experimental). It needs the role that starting any
/// run needs.
pub async fn start_branch(
    State(s): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<StartBranch>,
) -> Result<Response, ApiError> {
    caller.need(Role::Run)?;
    if !validate::run_id(&id) {
        return Err(ApiError::not_found());
    }
    let who = caller.who();
    let key = caller.key.clone();
    let from = id.clone();
    let run = blocking(move || s.svc.start_branch(&s.engine, &id, &body, &key)).await?;
    eprintln!(
        "hairspring-server: run {} created by {who} as a branch of {from}",
        run.id
    );
    Ok((StatusCode::CREATED, Json(json!({ "run": run }))).into_response())
}

/// The body is not used, but it is read: see [`answer_after_body`].
pub async fn cancel_run(
    State(s): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
    body: Body,
) -> Response {
    let res = cancel(s, caller, id).await.into_response();
    answer_after_body(body, res).await
}

async fn cancel(s: AppState, caller: Caller, id: String) -> Result<Json<Value>, ApiError> {
    caller.need(Role::Run)?;
    if !validate::run_id(&id) {
        return Err(ApiError::not_found());
    }
    let cancelled = blocking(move || s.svc.cancel_run(&id)).await?;
    Ok(Json(json!({ "cancelled": cancelled })))
}

pub async fn list_failures(
    State(s): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    ApiQuery(p): ApiQuery<Params>,
) -> Result<Response, ApiError> {
    caller.need(Role::Read)?;
    let q = FailureListQuery {
        run: param(&p, "run"),
        property: param(&p, "property"),
        status: param(&p, "status"),
        cursor: param(&p, "cursor"),
        limit: limit(&p)?,
    };
    let page = blocking(move || s.svc.failure_page(&q)).await?;
    list_response(
        &headers,
        serde_json::to_value(page).unwrap_or_default(),
        "failures",
    )
}

pub async fn get_failure(
    State(s): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    caller.need(Role::Read)?;
    if !validate::failure_id(&id) {
        return Err(ApiError::not_found());
    }
    let f = blocking(move || s.svc.get_failure(&id))
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(serde_json::to_value(f).unwrap_or_default()))
}

pub async fn get_bundle(
    State(s): State<AppState>,
    caller: Caller,
    Path(hash): Path<String>,
) -> Result<Response, ApiError> {
    caller.need(Role::Read)?;
    if !validate::bundle_hash(&hash) {
        return Err(ApiError::not_found());
    }
    let text = blocking(move || s.svc.get_bundle(&hash))
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], text).into_response())
}

#[derive(Deserialize)]
pub struct ReplayBody {
    bundle: String,
    /// Replay even when the host's dynamic loader differs from the recording. Off unless asked for.
    #[serde(default)]
    allow_environment_change: bool,
}

/// Runs a replay on the blocking pool if a slot is free, and refuses it with `429` now if not. A replay holds a
/// blocking thread for as long as the target runs, so only a few may run at once and the rest are not queued. The
/// permit moves into the blocking task, so the slot stays taken until the replay ends, even if the client goes away.
async fn replay_in_slot<T: Send + 'static>(
    slots: &hairspring_mcp::ReplaySlots,
    run: impl FnOnce() -> Result<T, ServiceError> + Send + 'static,
) -> Result<T, ApiError> {
    let permit = slots.try_acquire().ok_or_else(|| {
        ApiError::too_many_requests(
            "too many replays are running; try again shortly",
            hairspring_mcp::REPLAY_RETRY_AFTER_SECS,
        )
    })?;
    blocking(move || {
        let _permit = permit;
        run()
    })
    .await
}

pub async fn replay(
    State(s): State<AppState>,
    caller: Caller,
    ApiJson(body): ApiJson<ReplayBody>,
) -> Result<Json<Value>, ApiError> {
    caller.need(Role::Run)?; // replay executes target code, so it needs more than read access

    // Logged from inside the slot, so a replay refused for want of a slot (429) is not logged as started.
    let line = caller.action_line("replay started");
    let options = hairspring_service::ReplayOptions {
        allow_environment_change: body.allow_environment_change,
    };
    let out = replay_in_slot(&s.replays, move || {
        eprintln!("{line}");
        s.svc.replay_bundle_with(&s.engine, &body.bundle, options)
    })
    .await?;
    Ok(Json(serde_json::to_value(out).unwrap_or_default()))
}

/// The workers, each with its state, trust, capabilities and held jobs, and the queue behind them. The list is bounded
/// by the server's worker limit, so it is not paged. Worker ids act as lease credentials for the worker endpoints, so
/// only `run`+ callers may see them. Nothing here reads a secret, a secret digest, a job payload or guest output.
pub async fn workers(
    State(s): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    caller.need(Role::Read)?;
    let reveal_ids = caller.role.allows(Role::Run);
    let overview = blocking(move || s.svc.workers_overview()).await?;
    let items: Vec<Value> = overview
        .workers
        .into_iter()
        .map(|w| {
            let mut v = serde_json::to_value(w).unwrap_or_default();
            if !reveal_ids {
                if let Some(o) = v.as_object_mut() {
                    o.remove("id");
                }
            }
            v
        })
        .collect();
    list_response(
        &headers,
        json!({ "workers": items, "queue": overview.queue }),
        "workers",
    )
}

/// MCP over HTTP: one JSON-RPC message (or batch) per POST.
pub async fn mcp(
    State(s): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    caller: Caller,
    headers: HeaderMap,
    body: String,
) -> Result<Response, ApiError> {
    // Browsers can send text/plain and form posts cross-site without a preflight; JSON-RPC must be application/json.
    let is_json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| {
            ct.trim()
                .to_ascii_lowercase()
                .starts_with("application/json")
        });
    if !is_json {
        return Err(ApiError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Content-Type must be application/json",
        ));
    }
    let role = caller.role;
    let mcp = s.mcp.clone();
    let key = caller_key(&s, peer, &headers, &caller);
    let slots = s.output_searches.clone();
    let reply = tokio::task::spawn_blocking(move || {
        let output_place = &|| slots.place(key.clone());
        mcp.handle_message_from(&body, hairspring_mcp::Caller { role, output_place })
    })
    .await
    .map_err(|e| ApiError::internal(format!("task failed: {e}")))?;
    Ok(match reply {
        Some(text) => ([(header::CONTENT_TYPE, "application/json")], text).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    })
}

#[derive(Deserialize)]
pub struct TrustBody {
    trusted: bool,
}

/// Marks a worker's data as trusted or not. Claims need trusted workers; every other view shows untrusted data,
/// labelled.
pub async fn set_worker_trust(
    State(s): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
    ApiJson(b): ApiJson<TrustBody>,
) -> Result<Json<Value>, ApiError> {
    caller.need(Role::Admin)?;
    crate::worker_api::check_worker(&id).map_err(|_| ApiError::not_found())?;
    let (worker, trusted) = (id.clone(), b.trusted);
    blocking(move || s.svc.set_worker_trust(&id, b.trusted)).await?;
    caller.log_action(&format!("worker {worker} trust set to {trusted}"));
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hairspring_mcp::ReplaySlots;
    use std::sync::mpsc;
    use tokio::sync::oneshot;

    #[tokio::test]
    async fn a_second_replay_is_refused_while_the_first_runs_even_after_its_client_disconnects() {
        // Arrange: one slot, and a first replay that runs until it is told to finish.
        let slots = ReplaySlots::new(1);
        let (started_tx, started_rx) = oneshot::channel();
        let (finish_tx, finish_rx) = mpsc::channel::<()>();
        let first = tokio::spawn({
            let slots = slots.clone();
            async move {
                replay_in_slot(&slots, move || {
                    let _ = started_tx.send(());
                    let _ = finish_rx.recv();
                    Ok(())
                })
                .await
            }
        });
        started_rx.await.expect("the first replay started");

        // Act: the first client disconnects (its request future is dropped), then a second replay arrives.
        first.abort();
        let second = replay_in_slot(&slots, || Ok(())).await;

        // Assert: the second is refused, because the first target is still running.
        let refused = second.expect_err("no slot is free");
        assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);

        // Once the first replay ends, its slot comes back.
        finish_tx.send(()).unwrap();
        while slots.try_acquire().is_none() {
            tokio::task::yield_now().await;
        }
    }
}
