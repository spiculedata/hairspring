//! The same attacks where the rate limit, an open event stream or the log is part of it.
use super::*;

/// A server whose limit is [`LIMIT`] requests, with a browser signed in before anything was counted.
async fn limited(token: &str) -> (AppState, Browser) {
    let mut s = state_with(Duration::from_secs(60), spec());
    let browser = sign_in(&s, token).await;
    s.limiter = Arc::new(crate::RateLimiter::new(LIMIT));
    (s, browser)
}

#[tokio::test]
async fn a_session_spends_its_tokens_allowance_and_not_its_addresss() {
    let (s, b) = limited(RUN).await;
    for _ in 0..LIMIT {
        assert_eq!(me(&s, &b.headers()).await, StatusCode::OK);
    }
    assert_eq!(me(&s, &b.headers()).await, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        me(&s, &vec![bearer(RUN)]).await,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(me(&s, &vec![bearer(READ)]).await, StatusCode::OK);
}

#[tokio::test]
async fn half_a_session_spends_the_addresss_allowance_and_not_the_tokens() {
    let (s, b) = limited(RUN).await;
    for _ in 0..=LIMIT {
        me(&s, &vec![("cookie", b.cookie.clone())]).await;
    }
    assert_eq!(me(&s, &b.headers()).await, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        me(&s, &vec![bearer("wrong-token-0123456789abcdef")]).await,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn a_live_session_may_sign_out_over_both_limits_and_a_bearer_guess_learns_nothing() {
    for path in ["/api/session", "/api/session/all"] {
        let (s, b) = limited(RUN).await;
        for _ in 0..=LIMIT {
            me(&s, &b.headers()).await;
            me(&s, &vec![]).await;
        }
        for token in [RUN, "wrong-token-0123456789abcdef"] {
            let h = vec![bearer(token), origin(ORIGIN)];
            let got = send(&s, "DELETE", path, &h).await.status();
            assert_eq!(got, StatusCode::TOO_MANY_REQUESTS, "{path} {token}");
            let got = send(&s, "POST", "/api/session", &h).await.status();
            assert_eq!(got, StatusCode::TOO_MANY_REQUESTS, "{token}");
        }
        let dead = Browser {
            page_key: "c".repeat(64),
            ..b.clone()
        };
        let got = send(&s, "DELETE", path, &dead.with(vec![origin(ORIGIN)]))
            .await
            .status();
        assert_eq!(got, StatusCode::TOO_MANY_REQUESTS, "{path}");
        let got = send(&s, "DELETE", path, &b.with(vec![origin(ORIGIN)]))
            .await
            .status();
        assert_eq!(got, StatusCode::OK, "{path}");
    }
}

#[tokio::test]
async fn a_guess_beside_a_live_session_is_still_limited_at_sign_out() {
    // The holder of a low token must not use their own session to get guesses of a higher one past the limit.
    let (s, b) = limited(READ).await;
    for _ in 0..=LIMIT {
        me(&s, &vec![]).await;
    }
    for token in [ADMIN, "wrong-token-0123456789abcdef"] {
        let h = b.with(vec![bearer(token), origin(ORIGIN)]);
        let got = send(&s, "DELETE", "/api/session/all", &h).await.status();
        assert_eq!(got, StatusCode::TOO_MANY_REQUESTS, "{token}");
    }
}

#[tokio::test]
async fn the_organisation_name_is_for_a_signed_in_browser_too() {
    let mut s = server();
    s.organisation = Some("Acme".into());
    let b = sign_in(&s, READ).await;
    let of = |v: Value| v["organisation"].as_str().map(str::to_string);
    let health = |h: Headers<'static>| {
        let s = s.clone();
        async move { of(json(send(&s, "GET", "/api/health", &h).await).await) }
    };
    assert_eq!(health(b.headers()).await.as_deref(), Some("Acme"));
    assert_eq!(health(vec![("cookie", b.cookie.clone())]).await, None);
    assert_eq!(health(vec![]).await, None);
}

#[tokio::test]
async fn a_server_without_tokens_or_with_sessions_off_keeps_none() {
    let mut off = server();
    off.sessions = Arc::new(Sessions::new(Duration::ZERO, HOUR));
    let mut open = state_with(Duration::from_secs(60), Auth::open());
    open.limiter = Arc::new(crate::RateLimiter::new(0));
    for (s, host) in [(off, HOST), (open, "127.0.0.1:7878")] {
        for (method, path) in [
            ("POST", "/api/session"),
            ("DELETE", "/api/session"),
            ("DELETE", "/api/session/all"),
        ] {
            let h = vec![
                bearer(RUN),
                origin(&format!("http://{host}")),
                ("host", host.to_string()),
            ];
            let res = send(&s, method, path, &h).await;
            assert_eq!(res.status(), StatusCode::NOT_FOUND, "{method} {path}");
            assert!(set_cookie(res.headers()).is_none());
            assert_eq!(json(res).await["code"], "sign_in_off");
        }
    }
}

#[tokio::test]
async fn refusals_and_answers_say_nothing_of_a_session() {
    let s = server();
    let b = sign_in(&s, RUN).await;
    let value = b.cookie.split('=').nth(1).unwrap().to_string();
    let live = text(send(&s, "GET", "/api/me", &b.headers()).await).await;
    send(&s, "DELETE", "/api/session", &b.with(vec![origin(ORIGIN)])).await;
    let ended = text(send(&s, "GET", "/api/me", &b.headers()).await).await;
    let never = text(send(&s, "GET", "/api/me", &vec![]).await).await;
    assert_eq!(ended, never);
    for t in [live, ended] {
        assert!(!t.contains(&value) && !t.contains(&b.page_key), "{t}");
    }
}

#[tokio::test]
async fn the_pages_cannot_be_framed() {
    let res = send(&server(), "GET", "/", &vec![]).await;
    assert_eq!(res.headers()[header::X_FRAME_OPTIONS], "DENY");
    let csp = res.headers()[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap();
    assert!(csp.contains("frame-ancestors 'none'"));
}

/// A run that is going on, and the stream of its events as a signed-in browser reads it.
async fn streaming(s: &AppState, b: &Browser) -> (String, axum::body::BodyDataStream) {
    let store = s.svc.store().clone();
    let new = hairspring_store::NewRun {
        target: "t".into(),
        backend: "sim".into(),
        seed: 1,
        config_json: "{}".into(),
    };
    let run = store.create_run(&new, 1).unwrap();
    store.mark_running(&run.id, 2).unwrap();
    let res = send(
        s,
        "GET",
        &format!("/api/runs/{}/events", run.id),
        &b.headers(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    (run.id, res.into_body().into_data_stream())
}

/// Reads to the end of a stream; `false` when it is still open after a few seconds.
async fn closes(stream: &mut axum::body::BodyDataStream) -> bool {
    let all = async { while stream.next().await.is_some() {} };
    tokio::time::timeout(Duration::from_secs(5), all)
        .await
        .is_ok()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_quiet_stream_closes_when_its_session_ends() {
    let s = server();
    let (b, other) = (sign_in(&s, READ).await, sign_in(&s, READ).await);
    let (_, mut stream) = streaming(&s, &b).await;
    send(&s, "DELETE", "/api/session", &b.with(vec![origin(ORIGIN)])).await;
    assert!(closes(&mut stream).await);
    assert_eq!(me(&s, &other.headers()).await, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_busy_stream_closes_when_its_session_ends() {
    let mut s = server();
    s.sse_slots = Arc::new(tokio::sync::Semaphore::new(4));
    let b = sign_in(&s, READ).await;
    let (run, mut stream) = streaming(&s, &b).await;
    let (store, going) = (
        s.svc.store().clone(),
        Arc::new(std::sync::atomic::AtomicBool::new(true)),
    );
    let flag = going.clone();
    let writer = std::thread::spawn(move || {
        while flag.load(std::sync::atomic::Ordering::SeqCst) {
            store.add_event(&run, "progress", "{}", 3).unwrap();
        }
    });
    assert!(stream.next().await.is_some());
    send(&s, "DELETE", "/api/session", &b.with(vec![origin(ORIGIN)])).await;
    let closed = closes(&mut stream).await;
    going.store(false, std::sync::atomic::Ordering::SeqCst);
    writer.join().unwrap();
    assert!(closed);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_is_use_of_a_session_and_a_stream_is_not() {
    let s = server();
    let b = sign_in(&s, READ).await;
    s.sessions.age(3 * HOUR);
    let (_, stream) = streaming(&s, &b).await;
    drop(stream);
    let id = s
        .sessions
        .find(
            &b.page_key,
            |_| vec![b.cookie.split('=').nth(1).unwrap()],
            Moment::now(),
        )
        .unwrap()
        .id;
    s.sessions.age(HOUR);
    assert!(s.sessions.token_of(id, Moment::now()).is_none());

    let b = sign_in(&s, READ).await;
    for _ in 0..3 {
        s.sessions.age(3 * HOUR);
        assert_eq!(me(&s, &b.headers()).await, StatusCode::OK);
    }
    s.sessions.age(3 * HOUR);
    assert_eq!(
        me(&s, &b.headers()).await,
        StatusCode::UNAUTHORIZED,
        "the fixed end"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_closes_at_either_end_of_its_session_and_when_its_token_is_gone() {
    let mut s = server();
    s.sse_slots = Arc::new(tokio::sync::Semaphore::new(4));
    // Unused for the idle time.
    let b = sign_in(&s, READ).await;
    let (_, mut stream) = streaming(&s, &b).await;
    s.sessions.age(4 * HOUR);
    assert!(closes(&mut stream).await);

    // Used all along, until the fixed end.
    let b = sign_in(&s, READ).await;
    let (_, mut stream) = streaming(&s, &b).await;
    for _ in 0..3 {
        s.sessions.age(3 * HOUR);
        assert_eq!(me(&s, &b.headers()).await, StatusCode::OK);
    }
    s.sessions.age(3 * HOUR);
    assert!(closes(&mut stream).await);

    // A session whose token is not configured.
    let b = sign_in(&s, READ).await;
    let id = s
        .sessions
        .find(&b.page_key, |_| vec![b.value()], Moment::now())
        .unwrap()
        .id;
    assert!(crate::sse::is_live(&s, id));
    s.auth = Arc::new(Auth::from_spec(&format!("{RUN}:run")).unwrap());
    assert!(!crate::sse::is_live(&s, id));
}

#[tokio::test]
async fn nobody_else_signs_a_person_out_everywhere() {
    let s = server();
    let b = sign_in(&s, RUN).await;
    let one_half = |h: (&'static str, String)| vec![h, origin(ORIGIN)];
    for h in [
        b.with(vec![origin("http://evil.test")]),
        b.with(vec![("sec-fetch-site", "same-site".to_string())]),
        b.headers(),
        one_half(("cookie", b.cookie.clone())),
        one_half(("x-hairspring-ui", b.page_key.clone())),
    ] {
        let res = send(&s, "DELETE", "/api/session/all", &h).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{h:?}");
        assert!(set_cookie(res.headers()).is_none());
    }
    for half in [
        ("cookie", b.cookie.clone()),
        ("x-hairspring-ui", b.page_key.clone()),
    ] {
        let res = send(&s, "DELETE", "/api/session", &one_half(half)).await;
        assert_eq!(json(res).await["ended"], false);
    }
    assert_eq!(me(&s, &b.headers()).await, StatusCode::OK);
}

#[tokio::test]
async fn a_log_line_names_the_token_by_label_and_key_and_holds_nothing_of_the_session() {
    use sha2::{Digest, Sha256};
    let s = server();
    let b = sign_in(&s, RUN).await;
    let mut headers = HeaderMap::new();
    headers.insert(header::COOKIE, b.cookie.parse().unwrap());
    headers.insert("x-hairspring-ui", b.page_key.parse().unwrap());
    let get = axum::http::Method::GET;
    let caller = crate::auth::identify(&s, &get, "/api/me", &headers).unwrap();
    let line = caller.action_line("signed in to the web UI");
    assert!(line.contains("ci bot (t:"), "{line}");
    for half in [b.value(), &b.page_key] {
        let digest: String = Sha256::digest(half.as_bytes())
            .iter()
            .map(|x| format!("{x:02x}"))
            .collect();
        assert!(!line.contains(&half[..16]) && !line.contains(&digest[..16]));
    }
}

#[tokio::test]
async fn asking_for_health_counts_on_the_sessions_token_and_goes_without_the_name_beyond_it() {
    let (mut s, b) = limited(READ).await;
    s.organisation = Some("Acme".into());
    for n in 0..LIMIT + 2 {
        let res = send(&s, "GET", "/api/health", &b.headers()).await;
        assert_eq!(res.status(), StatusCode::OK);
        let named = json(res).await.get("organisation").is_some();
        assert_eq!(named, n < LIMIT, "{n}");
    }
    let got = me(&s, &vec![bearer(READ)]).await;
    assert_eq!(got, StatusCode::TOO_MANY_REQUESTS);
}
