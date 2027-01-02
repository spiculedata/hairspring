//! Attacks on the web UI's sign-in, each against the whole router.
use crate::sessions::{Moment, Sessions};
use crate::tests::{state_with, LIMIT};
use crate::{router, AppState, Auth};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, HeaderMap, Request, StatusCode};
use axum::response::Response;
use futures_util::StreamExt;
use serde_json::Value;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

mod limits_and_streams;

const READ: &str = "read-token-0123456789abcdef";
const RUN: &str = "run-token-0123456789abcdef";
const ADMIN: &str = "admin-token-0123456789abcdef";
const HOST: &str = "box.test:7878";
const ORIGIN: &str = "http://box.test:7878";
const HOUR: Duration = Duration::from_secs(3600);

type Headers<'a> = Vec<(&'a str, String)>;

fn spec() -> Auth {
    Auth::from_spec(&format!("{READ}:read,{RUN}:run ci bot,{ADMIN}:admin")).unwrap()
}

/// A server with tokens, sessions and no rate limit.
fn server() -> AppState {
    let mut s = state_with(Duration::from_secs(60), spec());
    s.limiter = Arc::new(crate::RateLimiter::new(0));
    s
}

async fn send(s: &AppState, method: &str, path: &str, headers: &Headers<'_>) -> Response {
    let mut b = Request::builder().method(method).uri(path);
    if !headers.iter().any(|(n, _)| *n == "host") {
        b = b.header(header::HOST, HOST);
    }
    for (n, v) in headers {
        b = b.header(*n, v);
    }
    let mut req = b.body(Body::empty()).unwrap();
    let peer: SocketAddr = "192.0.2.7:4000".parse().unwrap();
    req.extensions_mut().insert(ConnectInfo(peer));
    router(s.clone()).oneshot(req).await.unwrap()
}

async fn text(res: Response) -> String {
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    String::from_utf8_lossy(&bytes).into_owned()
}

async fn json(res: Response) -> Value {
    serde_json::from_str(&text(res).await).unwrap()
}

fn bearer(token: &str) -> (&'static str, String) {
    ("authorization", format!("Bearer {token}"))
}

fn origin(o: &str) -> (&'static str, String) {
    ("origin", o.to_string())
}

/// What a signed-in browser holds.
#[derive(Clone, Debug)]
struct Browser {
    cookie: String,
    page_key: String,
}

impl Browser {
    /// The headers the UI's own requests carry.
    fn headers(&self) -> Headers<'static> {
        vec![
            ("cookie", self.cookie.clone()),
            ("x-hairspring-ui", self.page_key.clone()),
        ]
    }
    fn value(&self) -> &str {
        self.cookie.split('=').nth(1).unwrap()
    }
    fn with(&self, more: Headers<'static>) -> Headers<'static> {
        [self.headers(), more].concat()
    }
}

fn set_cookie(h: &HeaderMap) -> Option<String> {
    h.get(header::SET_COOKIE)
        .map(|v| v.to_str().unwrap().to_string())
}

async fn sign_in_from(s: &AppState, token: &str, from: &str) -> (Browser, String) {
    let res = send(
        s,
        "POST",
        "/api/session",
        &vec![
            bearer(token),
            origin(from),
            ("sec-fetch-site", "same-origin".into()),
        ],
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let line = set_cookie(res.headers()).expect("a cookie");
    let body = json(res).await;
    let browser = Browser {
        cookie: line.split(';').next().unwrap().to_string(),
        page_key: body["session"]["page_key"].as_str().unwrap().to_string(),
    };
    (browser, line)
}

async fn sign_in(s: &AppState, token: &str) -> Browser {
    sign_in_from(s, token, ORIGIN).await.0
}

async fn me(s: &AppState, headers: &Headers<'_>) -> StatusCode {
    send(s, "GET", "/api/me", headers).await.status()
}

#[tokio::test]
async fn signing_in_gives_a_cookie_scripts_cannot_read_and_later_requests_need_no_token() {
    let s = server();
    let (b, line) = sign_in_from(&s, RUN, ORIGIN).await;
    let value = b
        .cookie
        .strip_prefix("hairspring-7878=")
        .expect("named by port");
    assert_eq!(value.len(), 64);
    assert_eq!(
        line,
        format!("hairspring-7878={value}; Path=/; HttpOnly; SameSite=Strict")
    );

    let res = send(&s, "GET", "/api/me", &b.headers()).await;
    assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
    let who = json(res).await;
    assert_eq!(who["role"], "run");
    assert_eq!(who["label"], "ci bot");
    let left = who["session"]["ends_in_secs"].as_u64().unwrap();
    assert!((12 * 3600 - 5..=12 * 3600).contains(&left), "{left}");
    assert!(who["session"].get("page_key").is_none());
}

#[tokio::test]
async fn over_https_the_cookie_is_secure_and_bound_to_the_host() {
    let s = server();
    for (from, name) in [
        ("https://box.test", "__Host-hairspring-443"),
        ("https://box.test:8443", "__Host-hairspring-8443"),
        ("https://[2001:db8::1]:8443", "__Host-hairspring-8443"),
    ] {
        let (b, line) = sign_in_from(&s, READ, from).await;
        assert!(b.cookie.starts_with(&format!("{name}=")), "{line}");
        assert!(
            line.ends_with("; Path=/; HttpOnly; SameSite=Strict; Secure"),
            "{line}"
        );
        assert!(!line.to_ascii_lowercase().contains("domain"));
        assert_eq!(me(&s, &b.headers()).await, StatusCode::OK);
        // The same value under the name that plain http can set is not this session's cookie.
        let plain = b.cookie.replace("__Host-", "");
        let moved = vec![("cookie", plain), ("x-hairspring-ui", b.page_key.clone())];
        assert_eq!(me(&s, &moved).await, StatusCode::UNAUTHORIZED);
    }
}

#[tokio::test]
async fn a_sign_in_that_did_not_come_from_this_servers_page_makes_no_session() {
    let s = server();
    let cases: Vec<Headers> = vec![
        vec![],
        vec![("sec-fetch-site", "same-origin".into())],
        vec![origin("null")],
        vec![origin("null"), ("sec-fetch-site", "same-origin".into())],
        vec![origin("http://evil.test")],
        vec![origin("http://box.test:7878.evil.test")],
        vec![origin("http://box.test:9999")],
        vec![origin("ftp://box.test:7878")],
        vec![origin("http://box.test:99999")],
        vec![origin("http://box.test:7878; Domain=x")],
        vec![origin(ORIGIN), ("sec-fetch-site", "cross-site".into())],
        vec![origin(ORIGIN), ("sec-fetch-site", "same-site".into())],
        vec![origin(ORIGIN), ("sec-fetch-site", "none".into())],
    ];
    for case in cases {
        let res = send(
            &s,
            "POST",
            "/api/session",
            &[vec![bearer(RUN)], case.clone()].concat(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{case:?}");
        assert!(set_cookie(res.headers()).is_none(), "{case:?}");
    }
}

#[tokio::test]
async fn without_fetch_metadata_the_origin_must_be_the_host_with_default_ports_left_out() {
    let s = server();
    for (host, from, ok) in [
        ("box.test:7878", "http://BOX.test:7878", true),
        ("box.test", "http://box.test:80", true),
        ("box.test:443", "https://box.test", true),
        ("box.test", "http://box.test:7878", false),
        ("box.test:80", "https://box.test", false),
    ] {
        let h = vec![bearer(RUN), origin(from), ("host", host.to_string())];
        let status = send(&s, "POST", "/api/session", &h).await.status();
        assert_eq!(status == StatusCode::OK, ok, "{host} {from} {status}");
    }
}

#[tokio::test]
async fn a_wrong_token_makes_no_session_and_neither_does_a_session() {
    let s = server();
    let b = sign_in(&s, RUN).await;
    for h in [
        vec![bearer("wrong-token-0123456789abcdef"), origin(ORIGIN)],
        vec![origin(ORIGIN)],
        b.with(vec![origin(ORIGIN)]),
    ] {
        let res = send(&s, "POST", "/api/session", &h).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{h:?}");
        assert!(set_cookie(res.headers()).is_none());
    }
}

/// Every path in the router's source, with its parameters filled in, so that a route added later is covered.
fn all_paths() -> Vec<String> {
    let source = include_str!("lib.rs");
    let start = source.find("fn router(").unwrap();
    let end = start + source[start..].find(".fallback(").unwrap();
    source[start..end]
        .split('"')
        .filter(|t| t.starts_with("/api/") || *t == "/mcp")
        .map(|t| {
            t.split('/')
                .map(|part| if part.starts_with('{') { "1" } else { part })
                .collect::<Vec<_>>()
                .join("/")
        })
        .collect()
}

#[tokio::test]
async fn on_every_route_one_half_or_halves_of_two_sessions_are_worth_what_no_session_is() {
    let s = server();
    let (b, other) = (sign_in(&s, ADMIN).await, sign_in(&s, ADMIN).await);
    let halves: Vec<Headers> = vec![
        vec![("cookie", b.cookie.clone())],
        vec![
            ("cookie", b.cookie.clone()),
            ("x-hairspring-ui", "1".into()),
        ],
        vec![("x-hairspring-ui", b.page_key.clone())],
        vec![
            ("cookie", other.cookie.clone()),
            ("x-hairspring-ui", b.page_key.clone()),
        ],
    ];
    let paths = all_paths();
    assert!(paths.len() > 35, "{}", paths.len());
    for path in paths.iter().filter(|p| !p.starts_with("/api/session")) {
        for method in ["GET", "POST"] {
            let nobody = send(&s, method, path, &vec![]).await.status();
            for h in &halves {
                let got = send(&s, method, path, h).await.status();
                assert_eq!(got, nobody, "{method} {path} {h:?}");
            }
            let open = path == "/api/health" && method == "GET";
            assert!(
                open || nobody == 401 || nobody == 405,
                "{method} {path} {nobody}"
            );
        }
    }
    assert_eq!(me(&s, &b.headers()).await, StatusCode::OK);
}

#[tokio::test]
async fn on_every_route_a_request_another_site_caused_does_not_count_even_with_both_halves() {
    let s = server();
    let b = sign_in(&s, ADMIN).await;
    for path in all_paths()
        .iter()
        .filter(|p| !p.starts_with("/api/session"))
    {
        for method in ["GET", "POST"] {
            let nobody = send(&s, method, path, &vec![]).await.status();
            for more in [
                vec![("sec-fetch-site", "cross-site".to_string())],
                vec![("sec-fetch-site", "same-site".to_string()), origin(ORIGIN)],
                vec![("sec-fetch-site", "none".to_string())],
                vec![origin("http://evil.test")],
                vec![origin("null")],
            ] {
                let got = send(&s, method, path, &b.with(more.clone())).await.status();
                assert_eq!(got, nobody, "{method} {path} {more:?}");
            }
        }
    }
}

#[tokio::test]
async fn a_change_with_no_sign_of_where_it_came_from_is_refused_and_with_one_it_is_not() {
    let s = server();
    let b = sign_in(&s, ADMIN).await;
    let path = "/api/workers/1/trust";
    let refused = send(&s, "POST", path, &b.headers()).await.status();
    assert_eq!(refused, StatusCode::UNAUTHORIZED);
    for sign in [
        origin(ORIGIN),
        ("sec-fetch-site", "same-origin".to_string()),
    ] {
        let got = send(&s, "POST", path, &b.with(vec![sign.clone()]))
            .await
            .status();
        assert_ne!(got, StatusCode::UNAUTHORIZED, "{sign:?}");
        assert_ne!(got, StatusCode::FORBIDDEN, "{sign:?}");
    }
}

#[tokio::test]
async fn no_answer_grants_another_site_anything() {
    let s = server();
    let h = vec![
        origin("http://evil.test"),
        ("access-control-request-method", "GET".to_string()),
        (
            "access-control-request-headers",
            "x-hairspring-ui".to_string(),
        ),
    ];
    for path in ["/api/me", "/api/session", "/api/runs"] {
        let res = send(&s, "OPTIONS", path, &h).await;
        assert!(!res.status().is_success(), "{path} {}", res.status());
        assert!(!res
            .headers()
            .keys()
            .any(|k| k.as_str().starts_with("access-control")));
    }
}

#[tokio::test]
async fn mcp_and_the_worker_routes_take_a_bearer_token_only() {
    let s = server();
    let b = sign_in(&s, ADMIN).await;
    let same = vec![("sec-fetch-site", "same-origin".to_string())];
    let paths = all_paths();
    let only: Vec<_> = paths
        .iter()
        .filter(|p| *p == "/mcp" || p.starts_with("/api/worker/"))
        .collect();
    assert!(only.len() >= 8);
    for path in only {
        let got = send(&s, "POST", path, &b.with(same.clone())).await.status();
        assert_eq!(got, StatusCode::UNAUTHORIZED, "{path}");
        let got = send(&s, "POST", path, &vec![bearer(ADMIN)]).await.status();
        assert_ne!(got, StatusCode::UNAUTHORIZED, "{path}");
    }
}

#[tokio::test]
async fn a_bearer_header_alone_decides() {
    let s = server();
    let b = sign_in(&s, ADMIN).await;
    let wrong = b.with(vec![bearer("wrong-token-0123456789abcdef")]);
    assert_eq!(me(&s, &wrong).await, StatusCode::UNAUTHORIZED);
    let who = json(send(&s, "GET", "/api/me", &b.with(vec![bearer(READ)])).await).await;
    assert_eq!(who["role"], "read");
    assert!(who.get("session").is_none());
}

#[tokio::test]
async fn the_cookie_is_found_among_several_headers_odd_cookies_and_a_planted_one() {
    let s = server();
    let b = sign_in(&s, READ).await;
    let name = "hairspring-7878";
    let mut req = Request::builder().uri("/api/me").header(header::HOST, HOST);
    req = req
        .header(
            header::COOKIE,
            axum::http::HeaderValue::from_bytes(b"other=\xff\xfe; a").unwrap(),
        )
        .header(
            header::COOKIE,
            format!("{name}={}; x=1;\t{} ;", "0".repeat(64), b.cookie),
        )
        .header("x-hairspring-ui", &b.page_key);
    let mut req = req.body(Body::empty()).unwrap();
    req.extensions_mut()
        .insert(ConnectInfo("192.0.2.7:4000".parse::<SocketAddr>().unwrap()));
    assert_eq!(
        router(s.clone()).oneshot(req).await.unwrap().status(),
        StatusCode::OK
    );

    let value = b.cookie.split('=').nth(1).unwrap();
    for bad in [
        format!("{name}=\"{value}\""),
        format!("{name}={}", value.to_ascii_uppercase()),
        format!("{name} ={value}"),
        format!("{}={value}", name.to_ascii_uppercase()),
        format!("$Version=1, {name}={value}"),
        format!("{name}={value}0"),
    ] {
        if bad.contains(value) || value.to_ascii_uppercase() != value {
            let h = vec![
                ("cookie", bad.clone()),
                ("x-hairspring-ui", b.page_key.clone()),
            ];
            assert_eq!(me(&s, &h).await, StatusCode::UNAUTHORIZED, "{bad}");
        }
    }
}

#[tokio::test]
async fn each_sign_in_makes_new_values_ends_the_one_presented_and_adopts_none() {
    let s = server();
    let first = sign_in(&s, READ).await;
    let again = send(
        &s,
        "POST",
        "/api/session",
        &first.with(vec![bearer(RUN), origin(ORIGIN)]),
    )
    .await;
    assert_eq!(again.status(), StatusCode::OK);
    let cookie = set_cookie(again.headers()).unwrap();
    assert!(!cookie.starts_with(&first.cookie));
    assert_ne!(
        json(again).await["session"]["page_key"],
        first.page_key.as_str()
    );
    assert_eq!(me(&s, &first.headers()).await, StatusCode::UNAUTHORIZED);

    let planted = Browser {
        cookie: format!("hairspring-7878={}", "a".repeat(64)),
        page_key: "b".repeat(64),
    };
    send(
        &s,
        "POST",
        "/api/session",
        &planted.with(vec![bearer(RUN), origin(ORIGIN)]),
    )
    .await;
    assert_eq!(me(&s, &planted.headers()).await, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_token_that_is_gone_ends_its_sessions_and_a_changed_role_is_followed_at_once() {
    let mut s = server();
    let (run, admin) = (sign_in(&s, RUN).await, sign_in(&s, ADMIN).await);
    s.auth = Arc::new(Auth::from_spec(&format!("{RUN}:read")).unwrap());
    let who = json(send(&s, "GET", "/api/me", &run.headers()).await).await;
    assert_eq!(who["role"], "read");
    assert!(who.get("label").is_none());
    assert_eq!(me(&s, &admin.headers()).await, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn signing_out_ends_this_browser_and_can_be_repeated() {
    let s = server();
    let (b, other) = (sign_in(&s, RUN).await, sign_in(&s, RUN).await);
    for ended in [true, false] {
        let res = send(&s, "DELETE", "/api/session", &b.with(vec![origin(ORIGIN)])).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            set_cookie(res.headers()).unwrap(),
            "hairspring-7878=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0"
        );
        assert_eq!(json(res).await["ended"], ended);
        assert_eq!(me(&s, &b.headers()).await, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(me(&s, &other.headers()).await, StatusCode::OK);
}

#[tokio::test]
async fn signing_out_works_beside_a_bearer_header_and_not_for_another_site() {
    let s = server();
    let b = sign_in(&s, RUN).await;
    for site in [
        origin("http://evil.test"),
        ("sec-fetch-site", "same-site".to_string()),
    ] {
        let res = send(&s, "DELETE", "/api/session", &b.with(vec![site])).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert!(set_cookie(res.headers()).is_none());
    }
    assert_eq!(me(&s, &b.headers()).await, StatusCode::OK);
    let h = b.with(vec![origin(ORIGIN), bearer(READ)]);
    assert_eq!(
        json(send(&s, "DELETE", "/api/session", &h).await).await["ended"],
        true
    );
    assert_eq!(me(&s, &b.headers()).await, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn signing_out_everywhere_ends_the_sessions_of_this_token_only() {
    let s = server();
    let (a, b, other) = (
        sign_in(&s, RUN).await,
        sign_in(&s, RUN).await,
        sign_in(&s, READ).await,
    );
    let res = send(
        &s,
        "DELETE",
        "/api/session/all",
        &a.with(vec![origin(ORIGIN)]),
    )
    .await;
    assert!(set_cookie(res.headers()).unwrap().contains("Max-Age=0"));
    assert_eq!(json(res).await["ended"], 2);
    for gone in [&a, &b] {
        assert_eq!(me(&s, &gone.headers()).await, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(me(&s, &other.headers()).await, StatusCode::OK);
    // A script with the token can do the same, without a browser's headers.
    let c = sign_in(&s, RUN).await;
    assert_eq!(
        json(send(&s, "DELETE", "/api/session/all", &vec![bearer(RUN)]).await).await["ended"],
        1
    );
    assert_eq!(me(&s, &c.headers()).await, StatusCode::UNAUTHORIZED);
    assert_eq!(
        send(&s, "DELETE", "/api/session/all", &vec![])
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
}
