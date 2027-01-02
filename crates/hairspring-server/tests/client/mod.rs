//! The HTTP client of the tests.
//!
//! The server answers some requests before it has read their body, such as one without a valid token, and then closes the connection.
//! A client that sends its body all the same can lose the answer: the body resets the connection. macOS then reports `Invalid
//! argument` (code 22) from setting a read timeout on that socket. So this client asks first (`Expect: 100-continue`) and sends the
//! body when the server wants it. Nothing is sent twice, and every error is still one.
use std::time::Duration;
use ureq::http::{header, HeaderValue, Request, Response};
use ureq::middleware::MiddlewareNext;
use ureq::{Agent, Body, Error, SendBody};

pub fn agent(timeout: Duration) -> Agent {
    Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        // The server asks for the body as soon as it reads it, so a wait ends with that or with the answer.
        .timeout_await_100(Some(timeout))
        .middleware(ask_before_the_body)
        .build()
        .into()
}

fn ask_before_the_body(
    mut request: Request<SendBody>,
    next: MiddlewareNext,
) -> Result<Response<Body>, Error> {
    if request.method() == "POST" {
        let ask = HeaderValue::from_static("100-continue");
        request.headers_mut().insert(header::EXPECT, ask);
    }
    next.handle(request)
}
