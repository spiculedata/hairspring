//! A finished run as a JUnit or SARIF file: the file that `hairspring test --format` writes for it.
use crate::api::{blocking, ApiQuery};
use crate::auth::Caller;
use crate::error::ApiError;
use crate::read_api::{read_run_id, Params};
use crate::AppState;
use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use hairspring_service::{ReportFormat, RunReport};

/// The `code` of a report refused because the run still goes on.
const NOT_FINISHED_CODE: &str = "run_not_finished";

/// The content type and the ending of the file's name.
fn kind(format: ReportFormat) -> (&'static str, &'static str) {
    match format {
        ReportFormat::Junit => ("application/xml; charset=utf-8", "xml"),
        ReportFormat::Sarif => ("application/sarif+json; charset=utf-8", "sarif"),
    }
}

/// The file's name is built from the run id, which has been checked, and the format.
pub async fn report(
    State(s): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
    ApiQuery(p): ApiQuery<Params>,
) -> Result<Response, ApiError> {
    read_run_id(&caller, &id)?;
    let format = p
        .get("format")
        .and_then(|f| ReportFormat::parse(f))
        .ok_or_else(|| ApiError::bad_request("`format` must be junit or sarif"))?;
    let (content_type, ending) = kind(format);
    let name = format!("{id}-{}.{ending}", format.as_str());
    let text = match blocking(move || s.svc.run_report(&id, format)).await? {
        None => return Err(ApiError::not_found()),
        Some(RunReport::NotFinished) => {
            return Err(ApiError::coded(
                StatusCode::CONFLICT,
                "the run has not finished",
                NOT_FINISHED_CODE,
            ))
        }
        Some(RunReport::Text(text)) => text,
    };
    Ok((
        [
            (header::CONTENT_TYPE, content_type.to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
            // It holds text of the program under test. If a browser ever renders it, it gets no scripts and no origin.
            (header::CONTENT_SECURITY_POLICY, "sandbox".to_owned()),
        ],
        text,
    )
        .into_response())
}
