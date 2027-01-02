//! Searching the kept output of a run's trials. The service decides what a parameter may be and bounds each request;
//! this module checks the role and the run id, and lets only a few searches run at once.
use crate::api::{blocking, ApiQuery};
use crate::auth::Caller;
use crate::error::ApiError;
use crate::limits::CallerStreams;
use crate::read_api::{limit, listing, param, read_run_id, Params};
use crate::{caller_key, AppState};
use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use hairspring_mcp::OutputPlace;
use hairspring_service::{OutputQuery, ServiceError};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::Semaphore;

/// Searches that may run at once. Each holds a blocking thread and a store connection for up to a few seconds, so
/// without this a reader with many requests could leave none for anybody else.
const MAX_SEARCHES: usize = 4;
/// Of those, the most for one caller, so that one cannot keep everybody else from searching.
const MAX_SEARCHES_PER_CALLER: usize = 2;
/// What a refused search is told to wait: about as long as one takes at most.
const RETRY_AFTER_SECS: u64 = 2;

/// The places for searches, in all and for each caller.
pub struct SearchSlots {
    all: Arc<Semaphore>,
    callers: Arc<CallerStreams>,
}

impl Default for SearchSlots {
    fn default() -> SearchSlots {
        SearchSlots {
            all: Arc::new(Semaphore::new(MAX_SEARCHES)),
            callers: Arc::new(CallerStreams::new(MAX_SEARCHES_PER_CALLER)),
        }
    }
}

impl SearchSlots {
    /// A place for a search of the caller `key`, free again when it is dropped.
    fn take(&self, key: String) -> Result<OutputPlace, ApiError> {
        self.place(key)
            .map_err(|why| ApiError::too_many_requests(why, RETRY_AFTER_SECS))
    }

    /// The same, with the reason for a refusal as one short line.
    pub(crate) fn place(&self, key: String) -> Result<OutputPlace, String> {
        let busy =
            |what: &str| format!("too many output searches are running{what}; try again shortly");
        let own = self
            .callers
            .try_acquire(key)
            .ok_or_else(|| busy(" for this caller"))?;
        let shared = self.all.clone().try_acquire_owned().map_err(|_| busy(""))?;
        Ok(Box::new((own, shared)))
    }
}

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

/// Runs a search if there is a place for it and refuses it with `429` if not. The place moves into the blocking task, so
/// it stays taken until the search ends, even if the client goes away.
pub(crate) async fn in_slot<T: Send + 'static>(
    slots: &SearchSlots,
    key: String,
    run: impl FnOnce() -> Result<T, ServiceError> + Send + 'static,
) -> Result<T, ApiError> {
    let slot = slots.take(key)?;
    blocking(move || {
        let _slot = slot;
        run()
    })
    .await
}

/// The lines that have the text, in pages. See `hairspring_service::OutputHitsPage`.
pub async fn search(
    State(s): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    caller: Caller,
    headers: HeaderMap,
    Path(id): Path<String>,
    ApiQuery(p): ApiQuery<Params>,
) -> Result<Response, ApiError> {
    read_run_id(&caller, &id)?;
    let q = query(&p)?;
    let key = caller_key(&s, peer, &headers, &caller);
    let page = in_slot(&s.output_searches.clone(), key, move || {
        s.svc.output_hits(&id, &q)
    })
    .await?;
    listing(&headers, page, "hits")
}

/// Which trials have the text, which do not and which cannot be told, in pages. See
/// `hairspring_service::OutputSeedsPage`.
pub async fn seeds(
    State(s): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    caller: Caller,
    headers: HeaderMap,
    Path(id): Path<String>,
    ApiQuery(p): ApiQuery<Params>,
) -> Result<Response, ApiError> {
    read_run_id(&caller, &id)?;
    let q = query(&p)?;
    let key = caller_key(&s, peer, &headers, &caller);
    let page = in_slot(&s.output_searches.clone(), key, move || {
        s.svc.output_seeds(&id, &q)
    })
    .await?;
    listing(&headers, page, "trials")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Auth;
    use axum::http::StatusCode;
    use hairspring_service::Role;
    use std::sync::mpsc;
    use std::time::Duration;

    fn status<T>(r: Result<T, ApiError>) -> StatusCode {
        r.err().map_or(StatusCode::OK, |e| e.status)
    }

    #[tokio::test]
    async fn a_search_keeps_its_place_until_it_ends_even_if_its_client_leaves() {
        let slots = Arc::new(SearchSlots::default());
        let _other = slots.take("a".into()).expect("a place");
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (finish_tx, finish_rx) = mpsc::channel::<()>();
        let first = tokio::spawn({
            let slots = slots.clone();
            async move {
                in_slot(&slots, "a".into(), move || {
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
        let refused = in_slot(&slots, "a".into(), || Ok(())).await;
        assert_eq!(status(refused), StatusCode::TOO_MANY_REQUESTS);
        finish_tx.send(()).unwrap();
        while slots.all.available_permits() < MAX_SEARCHES - 1 {
            tokio::task::yield_now().await;
        }
        assert!(in_slot(&slots, "a".into(), || Ok(())).await.is_ok());
    }

    #[test]
    fn one_caller_has_two_places_and_all_callers_together_four() {
        let slots = SearchSlots::default();
        let _a = [slots.take("a".into()), slots.take("a".into())];
        assert_eq!(
            status(slots.take("a".into())),
            StatusCode::TOO_MANY_REQUESTS
        );
        let mut b = vec![slots.take("b".into()), slots.take("b".into())];
        assert!(b.iter().all(Result::is_ok), "the others are not kept out");
        assert_eq!(
            status(slots.take("c".into())),
            StatusCode::TOO_MANY_REQUESTS
        );
        b.pop();
        assert_eq!(status(slots.take("c".into())), StatusCode::OK);
    }

    #[tokio::test]
    async fn the_mcp_tools_that_read_much_output_draw_on_the_same_places() {
        let state = crate::tests::state_with(Duration::from_secs(60), Auth::open());
        let peer: SocketAddr = "192.0.2.7:1".parse().unwrap();
        let ask = |tool: &'static str| {
            let state = state.clone();
            async move {
                let caller = Caller {
                    role: Role::Read,
                    key: "open".into(),
                    label: None,
                    via: crate::auth::Via::Open,
                };
                let mut headers = HeaderMap::new();
                headers.insert("content-type", "application/json".parse().unwrap());
                let args = serde_json::json!({"run_id": "run_0123456789abcdef", "q": "a"});
                let body = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                    "params": {"name": tool, "arguments": args}});
                let sent = crate::api::mcp(
                    State(state),
                    ConnectInfo(peer),
                    caller,
                    headers,
                    body.to_string(),
                );
                let bytes = axum::body::to_bytes(sent.await.unwrap().into_body(), 9999).await;
                String::from_utf8(bytes.unwrap().to_vec()).unwrap()
            }
        };
        let key = crate::ratelimit::anonymous_key(peer.ip());
        let taken = [(); MAX_SEARCHES_PER_CALLER]
            .map(|()| state.output_searches.take(key.clone()).expect("a place"));
        for tool in ["search_output", "get_bugs"] {
            let refused = ask(tool).await;
            assert!(refused.contains("\"code\":\"output_busy\""), "{refused}");
            assert!(refused.contains("running for this caller"), "{refused}");
        }
        drop(taken);
        for tool in ["search_output", "get_bugs"] {
            assert!(ask(tool).await.contains("no such run"), "{tool}");
        }
        let all = state.output_searches.all.available_permits();
        assert_eq!(all, MAX_SEARCHES, "each place was given back");
    }

    #[tokio::test]
    async fn every_endpoint_that_reads_kept_output_waits_for_a_place() {
        let state = crate::tests::state_with(Duration::from_secs(60), Auth::open());
        let peer: SocketAddr = "192.0.2.7:1".parse().unwrap();
        let ask = |end: &'static str| {
            let state = state.clone();
            async move {
                let caller = Caller {
                    role: Role::Read,
                    key: "open".into(),
                    label: None,
                    via: crate::auth::Via::Open,
                };
                let id = Path("run_0123456789abcdef".to_owned());
                let q = ApiQuery(Params::from([("q".to_owned(), "a".to_owned())]));
                let (state, peer) = (State(state), ConnectInfo(peer));
                if end == "bugs" {
                    let found = crate::bugs_api::bugs(state, peer, caller, HeaderMap::new(), id);
                    return status(found.await);
                }
                status(match end {
                    "search" => search(state, peer, caller, HeaderMap::new(), id, q).await,
                    _ => seeds(state, peer, caller, HeaderMap::new(), id, q).await,
                })
            }
        };
        // Without tokens a caller is its address, and this one has all its places taken.
        let key = crate::ratelimit::anonymous_key(peer.ip());
        let taken = [(); MAX_SEARCHES_PER_CALLER]
            .map(|()| state.output_searches.take(key.clone()).expect("a place"));
        for end in ["search", "seeds", "bugs"] {
            assert_eq!(ask(end).await, StatusCode::TOO_MANY_REQUESTS, "{end}");
        }
        drop(taken);
        for end in ["search", "seeds", "bugs"] {
            assert_eq!(ask(end).await, StatusCode::NOT_FOUND, "{end}: no such run");
        }
    }
}
