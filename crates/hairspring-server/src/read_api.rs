//! Read endpoints for a run's properties, trials and coverage.
//!
//! Every handler checks the read role first, validates the run id exactly as the other run endpoints do, and hands the
//! query text to the service unchanged: the service is the one place that decides what a parameter may be, so REST and
//! MCP accept the same inputs. Path indexes that are not plain numbers are a 404, like an id of the wrong shape.
//! Nothing here builds a response from guest text; the service puts it under a `guest` object.
use crate::api::blocking;
use crate::api::ApiQuery;
use crate::auth::Caller;
use crate::error::ApiError;
use crate::ndjson::list_response;
use crate::AppState;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap};
use axum::response::{IntoResponse, Response};
use axum::Json;
use hairspring_engine::output_record::MAX_SERVICES;
use hairspring_mcp::validate;
use hairspring_service::{BugLimits, PropertyQuery, Role, SeedQuery, StripQuery, TrialQuery};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// The query string as text, so the service (not the extractor) decides what each value may be.
pub(crate) type Params = BTreeMap<String, String>;

pub(crate) fn read_run_id(caller: &Caller, id: &str) -> Result<(), ApiError> {
    caller.need(Role::Read)?;
    if validate::run_id(id) {
        Ok(())
    } else {
        Err(ApiError::not_found())
    }
}

/// A path number of at most `max_digits` plain digits.
fn path_number<T: std::str::FromStr>(s: &str, max_digits: usize) -> Result<T, ApiError> {
    if s.is_empty() || s.len() > max_digits || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ApiError::not_found());
    }
    s.parse().map_err(|_| ApiError::not_found())
}

pub(crate) fn limit(p: &Params) -> Result<Option<u32>, ApiError> {
    p.get("limit")
        .map(|v| {
            if !v.is_empty() && v.len() <= 10 && v.bytes().all(|b| b.is_ascii_digit()) {
                v.parse()
                    .map_err(|_| ApiError::bad_request("`limit` is not valid"))
            } else {
                Err(ApiError::bad_request("`limit` is not valid"))
            }
        })
        .transpose()
}

pub(crate) fn param(p: &Params, key: &str) -> Option<String> {
    p.get(key).cloned()
}

fn json<T: Serialize>(v: Option<T>) -> Result<Json<Value>, ApiError> {
    let v = v.ok_or_else(ApiError::not_found)?;
    Ok(Json(serde_json::to_value(v).unwrap_or_default()))
}

/// A list in the form the caller asked for (`Accept`); a missing run is a 404 either way.
pub(crate) fn listing<T: Serialize>(
    headers: &HeaderMap,
    v: Option<T>,
    items_key: &str,
) -> Result<Response, ApiError> {
    let v = v.ok_or_else(ApiError::not_found)?;
    list_response(
        headers,
        serde_json::to_value(v).unwrap_or_default(),
        items_key,
    )
}

pub async fn properties(
    State(s): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    Path(id): Path<String>,
    ApiQuery(p): ApiQuery<Params>,
) -> Result<Response, ApiError> {
    read_run_id(&caller, &id)?;
    let q = PropertyQuery {
        status: param(&p, "status"),
        kind: param(&p, "kind"),
        q: param(&p, "q"),
        sort: param(&p, "sort"),
        cursor: param(&p, "cursor"),
        limit: limit(&p)?,
    };
    // A run's label is not something a caller can supply: until runs record one, none is declared.
    let page = blocking(move || s.svc.property_page(&id, &q, None)).await?;
    listing(&headers, page, "properties")
}

pub async fn property(
    State(s): State<AppState>,
    caller: Caller,
    Path((id, idx)): Path<(String, String)>,
    ApiQuery(p): ApiQuery<Params>,
) -> Result<Json<Value>, ApiError> {
    read_run_id(&caller, &id)?;
    let idx: u32 = path_number(&idx, 10)?;
    let q = SeedQuery {
        seeds: param(&p, "seeds"),
        cursor: param(&p, "cursor"),
        limit: limit(&p)?,
    };
    json(blocking(move || s.svc.property_detail(&id, idx, &q)).await?)
}

pub async fn trials(
    State(s): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    Path(id): Path<String>,
    ApiQuery(p): ApiQuery<Params>,
) -> Result<Response, ApiError> {
    read_run_id(&caller, &id)?;
    let q = TrialQuery {
        verdict: param(&p, "verdict"),
        fails: param(&p, "fails"),
        hits: param(&p, "hits"),
        misses: param(&p, "misses"),
        degraded: param(&p, "degraded"),
        perturbing: param(&p, "perturbing"),
        fp: param(&p, "fp"),
        seed: param(&p, "seed"),
        cursor: param(&p, "cursor"),
        limit: limit(&p)?,
    };
    let page = blocking(move || s.svc.trial_page(&id, &q)).await?;
    listing(&headers, page, "trials")
}

pub async fn trial(
    State(s): State<AppState>,
    caller: Caller,
    Path((id, seq)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    read_run_id(&caller, &id)?;
    let seq: u64 = path_number(&seq, 19)?;
    json(blocking(move || s.svc.trial_detail(&id, seq)).await?)
}

/// The `service` parameter: a service's number in the trial's record. 0, the default, is the test service.
fn service_number(p: &Params) -> Result<usize, ApiError> {
    let Some(text) = param(p, "service") else {
        return Ok(0);
    };
    let digits = (1..=2).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
    digits
        .then(|| text.parse().ok())
        .flatten()
        .filter(|n| *n <= MAX_SERVICES)
        .ok_or_else(|| ApiError::bad_request("`service` is not valid"))
}

/// A stream of a trial's kept output as a plain-text download. The file name is built from the run id, the sequence
/// number, the service number and the stream name, all of which this function has checked; nothing from the program under test is in it.
pub async fn trial_output(
    State(s): State<AppState>,
    caller: Caller,
    Path((id, seq, stream)): Path<(String, String, String)>,
    ApiQuery(p): ApiQuery<Params>,
) -> Result<Response, ApiError> {
    read_run_id(&caller, &id)?;
    let seq: u64 = path_number(&seq, 19)?;
    let service = service_number(&p)?;
    let run = id.clone();
    let name = match service {
        0 => stream.clone(),
        n => format!("service{n}-{stream}"),
    };
    let text = blocking(move || s.svc.trial_service_output(&id, seq, service, &stream))
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{run}-{seq}-{name}.txt\""),
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
            // The text is the program's own output. If a browser ever renders it, it gets no scripts and no origin.
            (header::CONTENT_SECURITY_POLICY, "sandbox".to_owned()),
        ],
        text,
    )
        .into_response())
}

/// The seed strip: a code per judged trial, in pages. See `hairspring_service::view::StripPage`.
pub async fn strip(
    State(s): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
    ApiQuery(p): ApiQuery<Params>,
) -> Result<Json<Value>, ApiError> {
    read_run_id(&caller, &id)?;
    let q = StripQuery {
        cursor: param(&p, "cursor"),
        limit: limit(&p)?,
    };
    json(blocking(move || s.svc.strip(&id, &q)).await?)
}

/// A run's failures by what failed (experimental). What one request reads is bounded by [`BugLimits`]; the answer says when
/// that was not everything.
pub async fn bugs(
    State(s): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    read_run_id(&caller, &id)?;
    json(blocking(move || s.svc.run_bugs(&id, BugLimits::default())).await?)
}

/// The stored confirmation checks of a failure, and where they leave it. A malformed id is a 404, like an unknown one.
/// The runner's own id is stored but never in the answer, and the free text it reported is under `guest`.
pub async fn failure_checks(
    State(s): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    caller.need(Role::Read)?;
    if !validate::failure_id(&id) {
        return Err(ApiError::not_found());
    }
    let checks = blocking(move || s.svc.failure_checks(&id)).await?;
    listing(&headers, checks, "checks")
}

pub async fn coverage(
    State(s): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    read_run_id(&caller, &id)?;
    let coverage = blocking(move || s.svc.coverage(&id)).await?;
    listing(&headers, coverage, "points")
}
