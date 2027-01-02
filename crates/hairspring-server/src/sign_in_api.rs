//! Signing in to the web UI and out again, and the rules by which a request counts as a signed-in browser's.
//!
//! A browser adds a cookie by itself, also to a request that another site caused, so a cookie is only looked at on a
//! request that carries the page key and does not come from elsewhere. See [`crate::sessions`] for the two halves.
use crate::auth::{Caller, Via};
use crate::error::ApiError;
use crate::sessions::{is_secret, Live, Moment};
use crate::{api, AppState};
use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

pub(crate) const SESSION_PATH: &str = "/api/session";
pub(crate) const ALL_SESSIONS_PATH: &str = "/api/session/all";
/// Carries the page key.
const UI_HEADER: &str = "x-hairspring-ui";
const FETCH_SITE: &str = "sec-fetch-site";
/// The `code` of an answer that says that this server keeps no sessions: it has no tokens, or they are switched off.
const SIGN_IN_OFF: &str = "sign_in_off";
/// The `code` of a sign-in, or a sign-out, that does not show that it comes from this server's own page.
const NOT_THIS_PAGE: &str = "not_this_page";

/// Where a page was loaded from, as its browser says in `Origin`.
#[derive(Debug, PartialEq, Eq)]
struct Site {
    secure: bool,
    host: String,
    port: u16,
}

/// `host`, `host:port` or `[v6]:port`, with the scheme's port when none is named.
fn host_and_port(authority: &str, secure: bool) -> Option<(String, u16)> {
    let default = if secure { 443 } else { 80 };
    let after_address = authority.rfind(']').map_or(0, |i| i + 1);
    let (host, port) = match authority[after_address..].rfind(':') {
        Some(i) => {
            let (host, port) = authority.split_at(after_address + i);
            (host, port[1..].parse().ok()?)
        }
        None => (authority, default),
    };
    (!host.is_empty()).then(|| (host.to_ascii_lowercase(), port))
}

impl Site {
    fn of(headers: &HeaderMap) -> Option<Site> {
        let origin = headers.get(header::ORIGIN)?.to_str().ok()?;
        let (secure, authority) = match origin.split_once("://")? {
            ("https", a) => (true, a),
            ("http", a) => (false, a),
            _ => return None,
        };
        let (host, port) = host_and_port(authority, secure)?;
        Some(Site { secure, host, port })
    }

    fn is_host_of(&self, headers: &HeaderMap) -> bool {
        headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .and_then(|h| host_and_port(h, self.secure))
            .is_some_and(|(host, port)| host == self.host && port == self.port)
    }

    /// The port keeps two servers on one host from overwriting each other's cookie.
    fn cookie_name(&self) -> String {
        let prefix = if self.secure { "__Host-" } else { "" };
        format!("{prefix}hairspring-{}", self.port)
    }

    /// A `Set-Cookie` value. Made of the port, a fixed text and `value`; nothing of a request's text is in it.
    fn cookie_line(&self, value: &str, end: &str) -> String {
        let secure = if self.secure { "; Secure" } else { "" };
        let name = self.cookie_name();
        format!("{name}={value}; Path=/; HttpOnly; SameSite=Strict{secure}{end}")
    }
}

/// Whether a request shows that it comes from a page of this server. A browser says where a request comes from in
/// `Sec-Fetch-Site`; over plain http (other than to localhost) it does not, and then `Origin` must name this host. A
/// read may lack both, since a browser sends neither with one of its own page.
fn is_own_page(method: &Method, headers: &HeaderMap) -> bool {
    if let Some(site) = headers.get(FETCH_SITE) {
        return site == "same-origin";
    }
    if headers.contains_key(header::ORIGIN) {
        return Site::of(headers).is_some_and(|s| s.is_host_of(headers));
    }
    method.is_safe()
}

/// The well-formed values of the cookie `name`, from every `Cookie` header. Nothing is decoded.
fn cookie_values<'a>(headers: &'a HeaderMap, name: &str) -> Vec<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .flat_map(|h| h.as_bytes().split(|b| *b == b';'))
        .filter_map(|pair| {
            let pair = trim_blanks(pair);
            let at = pair.iter().position(|b| *b == b'=')?;
            let value = &pair[at + 1..];
            (pair[..at] == *name.as_bytes() && is_secret(value)).then_some(value)
        })
        .filter_map(|value| std::str::from_utf8(value).ok())
        .collect()
}

fn trim_blanks(mut s: &[u8]) -> &[u8] {
    while let [b' ' | b'\t', rest @ ..] = s {
        s = rest;
    }
    while let [rest @ .., b' ' | b'\t'] = s {
        s = rest;
    }
    s
}

/// The live session whose two halves a request of this server's own page carries.
pub(crate) fn session_of(s: &AppState, method: &Method, headers: &HeaderMap) -> Option<Live> {
    let page_key = headers.get(UI_HEADER)?.to_str().ok()?;
    if !is_secret(page_key.as_bytes()) || !is_own_page(method, headers) {
        return None;
    }
    let live = s
        .sessions
        .find(page_key, |name| cookie_values(headers, name), Moment::now())?;
    s.auth.by_digest(&live.token).map(|_| live)
}

/// Whether a request is a live session signing itself out, which no limit refuses: a page that floods the address, or
/// another user of the same token, could otherwise keep a person signed in. Only the session may decide the answer. So
/// "everywhere" is exempt without an `Authorization` header only; with one, its token decides, and a guess would be told.
pub(crate) fn is_signing_out(s: &AppState, method: &Method, path: &str, h: &HeaderMap) -> bool {
    let own = path == SESSION_PATH
        || (path == ALL_SESSIONS_PATH && !h.contains_key(header::AUTHORIZATION));
    own && method == Method::DELETE && !s.auth.is_open() && session_of(s, method, h).is_some()
}

fn check_on(s: &AppState) -> Result<(), ApiError> {
    if s.auth.is_open() || !s.sessions.enabled() {
        return Err(ApiError::coded(
            StatusCode::NOT_FOUND,
            "this server keeps no browser sign-ins",
            SIGN_IN_OFF,
        ));
    }
    Ok(())
}

fn not_this_page() -> ApiError {
    ApiError::coded(
        StatusCode::FORBIDDEN,
        "the browser did not show that this request comes from this server's own page; a proxy in front of the server must pass on the Host header with its port",
        NOT_THIS_PAGE,
    )
}

fn with_cookie(mut res: Response, line: &str) -> Result<Response, ApiError> {
    let value = HeaderValue::from_str(line).map_err(ApiError::internal)?;
    res.headers_mut().insert(header::SET_COOKIE, value);
    Ok(res)
}

/// `POST /api/session`: a bearer token in, a session out. Only the `Authorization` header is looked at for who it is:
/// a session can neither make a session nor lengthen one.
pub async fn sign_in(
    State(s): State<AppState>,
    method: Method,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    check_on(&s)?;
    let caller = s.auth.bearer(&headers).ok_or_else(ApiError::unauthorized)?;
    let Via::Bearer(token) = caller.via else {
        return Err(ApiError::unauthorized());
    };
    let site = Site::of(&headers)
        .filter(|_| is_own_page(&method, &headers))
        .ok_or_else(not_this_page)?;
    let new = s
        .sessions
        .create(token, site.cookie_name(), Moment::now())
        .map_err(|e| ApiError::internal(format!("cannot make a session: {e}")))?;
    if let Some(before) = session_of(&s, &method, &headers) {
        s.sessions.end(before.id);
    }
    caller.log_action("signed in to the web UI");
    let mut body = api::me_body(&s, &caller);
    body["session"] = json!({
        "page_key": new.page_key,
        "ends_in_secs": s.sessions.ends_after().as_secs(),
        "idle_secs": s.sessions.idle_after().as_secs(),
    });
    with_cookie(
        Json(body).into_response(),
        &site.cookie_line(&new.cookie_value, ""),
    )
}

/// The answer to a sign-out: what was ended, and the cookie cleared for a browser.
fn signed_out(headers: &HeaderMap, ended: Value) -> Result<Response, ApiError> {
    let res = Json(json!({ "ended": ended })).into_response();
    match Site::of(headers) {
        Some(site) => with_cookie(res, &site.cookie_line("", "; Max-Age=0")),
        None => Ok(res),
    }
}

/// `DELETE /api/session`: ends the session of this browser. Without a live one it still clears the cookie, so that it
/// can be repeated. An `Authorization` header beside it changes nothing.
pub async fn sign_out(
    State(s): State<AppState>,
    method: Method,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    check_on(&s)?;
    if !is_own_page(&method, &headers) {
        return Err(not_this_page());
    }
    let live = session_of(&s, &method, &headers);
    if let Some(caller) = live.and_then(|l| s.auth.by_session(&l)) {
        caller.log_action("signed out of the web UI");
    }
    let ended = live.is_some_and(|l| s.sessions.end(l.id));
    signed_out(&headers, json!(ended))
}

/// `DELETE /api/session/all`: ends every session made from the caller's token. The token itself stays valid.
pub async fn sign_out_everywhere(
    State(s): State<AppState>,
    caller: Result<Caller, ApiError>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    check_on(&s)?;
    let caller = caller?;
    let token = match &caller.via {
        Via::Open => return Err(ApiError::unauthorized()),
        Via::Bearer(token) => *token,
        Via::Session(live) => live.token,
    };
    let ended = s.sessions.end_all_of(token);
    caller.log_action("signed out of the web UI everywhere");
    signed_out(&headers, json!(ended))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_authority_is_split_at_its_port_and_not_inside_an_address() {
        let split = |a, secure| host_and_port(a, secure);
        assert_eq!(split("Box", false), Some(("box".into(), 80)));
        assert_eq!(split("box", true), Some(("box".into(), 443)));
        assert_eq!(split("box:81", true), Some(("box".into(), 81)));
        assert_eq!(split("[::1]", false), Some(("[::1]".into(), 80)));
        assert_eq!(split("[::1]:81", false), Some(("[::1]".into(), 81)));
        for bad in ["", ":80", "box:", "box:x", "box:65536", "box:80; Domain=x"] {
            assert_eq!(split(bad, false), None, "{bad}");
        }
    }
}
