//! One signed message to an address of the operator's when a run ends. Off unless whoever starts the server sets it; no caller
//! of the API can set, change or see the address. See "A message when a run ends" in docs/deploy.md.
mod send;
mod settings;
mod sign;

use crate::auth::Caller;
use crate::error::ApiError;
use crate::AppState;
use axum::extract::State;
use axum::Json;
use hairspring_service::{Role, Service};
pub(crate) use send::Sender;
use serde_json::{json, Value};
pub use settings::{PublicUrl, Webhook, WebhookOn, WebhookSecret, WebhookUrl, MIN_SECRET_CHARS};
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::thread::JoinHandle;

/// The sending thread of a server, and what it works through.
pub(crate) struct Sending {
    pub(crate) sender: Arc<Sender>,
    thread: JoinHandle<()>,
}

impl Sending {
    /// Sends what waits, for a few seconds at most, and ends the thread.
    pub(crate) fn stop(self) {
        self.sender.stop();
        let _ = self.thread.join();
    }
}

/// Starts sending by `hook`, when there is one, for the runs that the service given back ends.
pub(crate) fn begin(
    hook: Option<Webhook>,
    listening_on: SocketAddr,
    svc: Service,
) -> io::Result<(Service, Option<Sending>)> {
    let Some(hook) = hook else {
        return Ok((svc, None));
    };
    let sender = Arc::new(Sender::new(hook, listening_on)?);
    let thread = sender.start(svc.clone())?;
    let told = sender.clone();
    let svc = svc.with_run_ended(Arc::new(move |run, state| told.run_ended(run, state)));
    Ok((svc, Some(Sending { sender, thread })))
}

/// Whether messages are sent, where to (scheme and host only) and how the last ones went, for an admin.
pub(crate) async fn status(
    State(s): State<AppState>,
    caller: Caller,
) -> Result<Json<Value>, ApiError> {
    caller.need(Role::Admin)?;
    Ok(Json(match &s.webhook {
        Some(sender) => sender.status(),
        None => json!({ "on": false }),
    }))
}
