//! A run's failures by what failed (experimental). One request reads the kept output of many trials, so the service bounds its
//! size and time, and it takes one of the few places that searches of kept output have.
use crate::api::ApiQuery;
use crate::auth::Caller;
use crate::error::ApiError;
use crate::output_api::in_slot;
use crate::read_api::{param, read_run_id, Params};
use crate::{caller_key, AppState};
use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::Json;
use hairspring_mcp::validate;
use hairspring_service::{
    BugLimits, EarlierLimits, EarlierWays, ProblemExamples, ProblemPage, ProblemQuery, Role,
    RunBugs, ServiceError, TargetHistory, NOT_EARLIER,
};
use std::net::SocketAddr;

pub async fn bugs(
    State(s): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    caller: Caller,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<RunBugs>, ApiError> {
    read_run_id(&caller, &id)?;
    let key = caller_key(&s, peer, &headers, &caller);
    let found = in_slot(&s.output_searches.clone(), key, move || {
        s.svc.run_bugs(&s.engine, &id, BugLimits::default())
    })
    .await?;
    found.map(Json).ok_or_else(ApiError::not_found)
}

/// The ways the run failed beside those of the earlier runs of its target. `with` names the one to compare with. The first
/// request looks at stored trials, as [`bugs`] does; what it found is kept for the next.
pub async fn earlier(
    State(s): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    caller: Caller,
    headers: HeaderMap,
    Path(id): Path<String>,
    ApiQuery(p): ApiQuery<Params>,
) -> Result<Json<EarlierWays>, ApiError> {
    read_run_id(&caller, &id)?;
    let with = param(&p, "with");
    if with.as_deref().is_some_and(|id| !validate::run_id(id)) {
        return Err(ServiceError::InvalidRequest(NOT_EARLIER.into()).into());
    }
    let key = caller_key(&s, peer, &headers, &caller);
    let found = in_slot(&s.output_searches.clone(), key, move || {
        s.svc
            .earlier_ways(&id, with.as_deref(), EarlierLimits::default())
    })
    .await?;
    found.map(Json).ok_or_else(ApiError::not_found)
}

/// The properties of a target over its newest finished runs.
pub async fn history(
    State(s): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    caller: Caller,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Result<Json<TargetHistory>, ApiError> {
    caller.need(Role::Read)?;
    let key = caller_key(&s, peer, &headers, &caller);
    let found = in_slot(&s.output_searches.clone(), key, move || {
        s.svc.target_history(&name)
    })
    .await?;
    Ok(Json(found))
}

fn limit(p: &Params) -> Result<Option<u32>, ApiError> {
    let bad = |_| ServiceError::InvalidRequest("`limit` is not valid".into());
    Ok(param(p, "limit")
        .map(|v| v.parse())
        .transpose()
        .map_err(bad)?)
}

/// What failed in the runs of all targets, or of the one named. A request for the first page looks at stored trials of runs that
/// nobody has looked at, as [`earlier`] does.
pub async fn problems(
    State(s): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    caller: Caller,
    headers: HeaderMap,
    ApiQuery(p): ApiQuery<Params>,
) -> Result<Json<ProblemPage>, ApiError> {
    caller.need(Role::Read)?;
    let query = ProblemQuery {
        target: param(&p, "target"),
        cursor: param(&p, "cursor"),
        limit: limit(&p)?,
    };
    let key = caller_key(&s, peer, &headers, &caller);
    let slots = s.output_searches.clone();
    let page = in_slot(&slots, key, move || {
        s.svc.problem_page(&query, EarlierLimits::default())
    });
    Ok(Json(page.await?))
}

/// The runs of the target that have one of them.
pub async fn problem(
    State(s): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    caller: Caller,
    headers: HeaderMap,
    Path(problem): Path<String>,
    ApiQuery(p): ApiQuery<Params>,
) -> Result<Json<ProblemExamples>, ApiError> {
    caller.need(Role::Read)?;
    let (target, cursor) = (param(&p, "target").unwrap_or_default(), param(&p, "cursor"));
    let limit = limit(&p)?;
    let key = caller_key(&s, peer, &headers, &caller);
    let slots = s.output_searches.clone();
    let found = in_slot(&slots, key, move || {
        s.svc
            .problem_examples(&target, &problem, cursor.as_deref(), limit)
    });
    found.await?.map(Json).ok_or_else(ApiError::not_found)
}
