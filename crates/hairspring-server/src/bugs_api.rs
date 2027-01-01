//! A run's failures by what failed (experimental). One request reads the kept output of many trials, so the service bounds its
//! size and time, and it takes one of the few places that searches of kept output have.
use crate::auth::Caller;
use crate::error::ApiError;
use crate::output_api::in_slot;
use crate::read_api::read_run_id;
use crate::{caller_key, AppState};
use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::Json;
use hairspring_service::{BugLimits, RunBugs};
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
