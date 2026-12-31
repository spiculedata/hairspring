//! Searching the kept output of a run's trials. The service decides what a parameter may be and bounds each request;
//! this module checks the role and the run id, and lets only a few searches run at once.
use crate::api::{blocking, ApiQuery};
use crate::auth::Caller;
use crate::error::ApiError;
use crate::read_api::{limit, listing, param, read_run_id, Params};
use crate::AppState;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use hairspring_service::{OutputQuery, ServiceError};
use std::sync::Arc;
use tokio::sync::Semaphore;

/// Searches that may run at once. Each holds a blocking thread and a store connection for up to a few seconds, so
/// without this a reader with many requests could leave none for anybody else.
pub(crate) const MAX_SEARCHES: usize = 4;
/// What a refused search is told to wait: about as long as one takes at most.
const RETRY_AFTER_SECS: u64 = 2;

fn query(p: &Params) -> Result<OutputQuery, ApiError> {
    Ok(OutputQuery {
        text: param(p, "q"),
        ignore_case: param(p, "ignore_case"),
        verdict: param(p, "verdict"),
        stream: param(p, "stream"),
        seed: param(p, "seed"),
        context: param(p, "context"),
        cursor: param(p, "cursor"),
        limit: limit(p)?,
    })
}

/// Runs a search if a slot is free and refuses it with `429` if not. The permit moves into the blocking task, so the
/// slot stays taken until the search ends, even if the client goes away.
async fn in_slot<T: Send + 'static>(
    slots: &Arc<Semaphore>,
    run: impl FnOnce() -> Result<T, ServiceError> + Send + 'static,
) -> Result<T, ApiError> {
    let permit = slots.clone().try_acquire_owned().map_err(|_| {
        ApiError::too_many_requests(
            "too many output searches are running; try again shortly",
            RETRY_AFTER_SECS,
        )
    })?;
    blocking(move || {
        let _permit = permit;
        run()
    })
    .await
}

/// The lines that have the text, in pages. See `hairspring_service::OutputHitsPage`.
pub async fn search(
    State(s): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    Path(id): Path<String>,
    ApiQuery(p): ApiQuery<Params>,
) -> Result<Response, ApiError> {
    read_run_id(&caller, &id)?;
    let q = query(&p)?;
    let page = in_slot(&s.output_searches, move || s.svc.output_hits(&id, &q)).await?;
    listing(&headers, page, "hits")
}

/// Which trials have the text, which do not and which cannot be told, in pages. See
/// `hairspring_service::OutputSeedsPage`.
pub async fn seeds(
    State(s): State<AppState>,
    caller: Caller,
    headers: HeaderMap,
    Path(id): Path<String>,
    ApiQuery(p): ApiQuery<Params>,
) -> Result<Response, ApiError> {
    read_run_id(&caller, &id)?;
    let q = query(&p)?;
    let page = in_slot(&s.output_searches, move || s.svc.output_seeds(&id, &q)).await?;
    listing(&headers, page, "trials")
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;
    use std::sync::mpsc;

    #[tokio::test]
    async fn a_search_over_the_cap_is_refused_until_a_running_one_ends() {
        let slots = Arc::new(Semaphore::new(1));
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (finish_tx, finish_rx) = mpsc::channel::<()>();
        let first = tokio::spawn({
            let slots = slots.clone();
            async move {
                in_slot(&slots, move || {
                    let _ = started_tx.send(());
                    let _ = finish_rx.recv();
                    Ok(())
                })
                .await
            }
        });
        started_rx.await.expect("the first search started");
        // Its client goes away; the search itself is still running.
        first.abort();
        let refused = in_slot(&slots, || Ok(())).await.expect_err("no slot");
        assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);
        finish_tx.send(()).unwrap();
        while slots.available_permits() == 0 {
            tokio::task::yield_now().await;
        }
        assert!(in_slot(&slots, || Ok(())).await.is_ok());
    }
}
