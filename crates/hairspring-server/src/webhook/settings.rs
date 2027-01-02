//! What the operator sets for the message that is sent when a run ends. No error and no debug text repeats the secret, or more
//! of the address than its scheme and host: services that take such messages often put a key in the path.
use axum::http::Uri;
use hairspring_store::RunState;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

/// The shortest secret that is accepted.
pub const MIN_SECRET_CHARS: usize = 16;
const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(5);
const PAUSES: [Duration; 2] = [Duration::from_secs(5), Duration::from_secs(30)];

/// Checks an address and gives its scheme and host, with the port when it names one.
fn checked(raw: &str, https_or_loopback: bool) -> Result<String, String> {
    let uri: Uri = raw
        .parse()
        .map_err(|_| "it is not a valid address".to_string())?;
    let (Some(scheme), Some(authority)) = (uri.scheme_str(), uri.authority()) else {
        return Err("it must start with https:// or http:// and name a host".to_string());
    };
    if scheme != "https" && scheme != "http" {
        return Err("it must start with https:// or http://".to_string());
    }
    if authority.as_str().contains('@') {
        return Err("it must not hold a user name or a password".to_string());
    }
    if raw.contains('#') {
        return Err("it must not have a part after `#`".to_string());
    }
    if authority.host().is_empty() {
        return Err("it names no host".to_string());
    }
    if https_or_loopback && scheme == "http" && !crate::is_loopback_host(authority.as_str()) {
        return Err(
            "http:// is accepted only for this machine (a loopback address); use https://"
                .to_string(),
        );
    }
    Ok(format!("{scheme}://{authority}"))
}

/// Where the message goes: an https address, or an http one on this machine.
#[derive(Clone)]
pub struct WebhookUrl {
    full: String,
    shown: String,
}

impl WebhookUrl {
    pub fn parse(raw: &str) -> Result<WebhookUrl, String> {
        let full = raw.trim().to_string();
        let shown = checked(&full, true)?;
        Ok(WebhookUrl { full, shown })
    }

    pub(super) fn full(&self) -> &str {
        &self.full
    }

    /// The scheme and the host, which may be shown.
    pub fn shown(&self) -> &str {
        &self.shown
    }

    pub(super) fn on_this_machine(&self) -> bool {
        self.shown.starts_with("http://")
    }
}

impl fmt::Debug for WebhookUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "WebhookUrl({}/...)", self.shown)
    }
}

/// The address under which people open this server, for the link in the message.
#[derive(Clone, Debug)]
pub struct PublicUrl(String);

impl PublicUrl {
    pub fn parse(raw: &str) -> Result<PublicUrl, String> {
        let raw = raw.trim();
        checked(raw, false)?;
        if raw.contains('?') {
            return Err("it must not have a part after `?`".to_string());
        }
        Ok(PublicUrl(raw.trim_end_matches('/').to_string()))
    }

    pub(super) fn of_run(&self, run_id: &str) -> String {
        format!("{}/runs/{run_id}", self.0)
    }
}

/// What the message is signed with.
#[derive(Clone)]
pub struct WebhookSecret(Arc<str>);

impl WebhookSecret {
    pub fn parse(raw: &str) -> Result<WebhookSecret, String> {
        let secret = raw.trim();
        if secret.chars().count() < MIN_SECRET_CHARS {
            return Err(format!(
                "the secret must have at least {MIN_SECRET_CHARS} characters"
            ));
        }
        if secret.chars().any(char::is_control) {
            return Err("the secret must be a single line of text".to_string());
        }
        Ok(WebhookSecret(secret.into()))
    }

    pub(super) fn bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

impl fmt::Debug for WebhookSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("WebhookSecret(..)")
    }
}

/// Which runs a message is sent for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum WebhookOn {
    /// Runs that failed or ended in an error.
    #[default]
    Failed,
    /// Every run, however it ended.
    All,
}

impl WebhookOn {
    pub fn as_str(self) -> &'static str {
        match self {
            WebhookOn::Failed => "failed",
            WebhookOn::All => "all",
        }
    }

    pub(super) fn wants(self, state: RunState) -> bool {
        self == WebhookOn::All || matches!(state, RunState::Failed | RunState::Error)
    }
}

/// The message that is sent when a run ends.
#[derive(Clone, Debug)]
pub struct Webhook {
    pub url: WebhookUrl,
    pub secret: WebhookSecret,
    pub on: WebhookOn,
    /// For the link to the run. The address the server listens on when not set, which must then name a host.
    pub public_url: Option<PublicUrl>,
    /// The most that one attempt may take, from looking up the host to the answer.
    pub attempt_timeout: Duration,
    /// How long is waited before each further attempt; one attempt more than there are pauses is made.
    pub pauses: Vec<Duration>,
}

impl Webhook {
    pub fn new(url: WebhookUrl, secret: WebhookSecret) -> Webhook {
        Webhook {
            url,
            secret,
            on: WebhookOn::default(),
            public_url: None,
            attempt_timeout: ATTEMPT_TIMEOUT,
            pauses: PAUSES.to_vec(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_is_accepted_anywhere_and_http_only_on_this_machine() {
        for ok in [
            "https://hooks.example.com/T0/secret-part?x=1",
            "https://10.0.0.5:8443/in",
            "http://127.0.0.1:9000/in",
            "http://[::1]:9000/in",
            "http://localhost/in",
        ] {
            assert!(WebhookUrl::parse(ok).is_ok(), "{ok}");
        }
        for refused in [
            "http://hooks.example.com/in",
            "http://10.0.0.5/in",
            "http://localhost.example.com/in",
            "http://127.0.0.1.example.com/in",
            "http://0.0.0.0/in",
            "ftp://127.0.0.1/in",
            "file:///etc/passwd",
            "hooks.example.com/in",
            "/in",
            "",
            "https://user:pass@example.com/in",
            "http://127.0.0.1@example.com/in",
            "https://example.com/in#part",
            "https://exa mple.com/in",
            "https://example.com/in\r\nX: y",
        ] {
            assert!(WebhookUrl::parse(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn nothing_shown_holds_the_path_or_the_secret() {
        let url = WebhookUrl::parse("https://example.com:8443/T0/KEY?k=KEY").unwrap();
        let secret = WebhookSecret::parse("KEY-0123456789abcdef\n").unwrap();
        assert_eq!(url.shown(), "https://example.com:8443");
        assert!(!format!("{:?}", Webhook::new(url, secret)).contains("KEY"));
        for bad in [
            "http://example.com/KEY",
            "https://KEY@example.com/",
            "KEY/KEY",
        ] {
            let why = WebhookUrl::parse(bad).unwrap_err();
            assert!(!why.contains("KEY"), "{why}");
        }
    }

    #[test]
    fn a_short_secret_or_one_of_several_lines_is_refused() {
        for bad in [
            "",
            "   ",
            "fifteen-letters",
            "0123456789abcdef\nsecond line",
        ] {
            let why = WebhookSecret::parse(bad).unwrap_err();
            assert!(bad.trim().is_empty() || !why.contains(bad), "{why}");
        }
        assert_eq!(
            WebhookSecret::parse(" 0123456789abcdef\n").unwrap().bytes(),
            b"0123456789abcdef"
        );
    }

    #[test]
    fn the_link_is_under_the_public_address() {
        let link = |raw: &str| PublicUrl::parse(raw).map(|u| u.of_run("run_1"));
        let at = "https://hairspring.example.com";
        assert_eq!(link(at).unwrap(), format!("{at}/runs/run_1"));
        assert_eq!(
            link(&format!("{at}/lab/")).unwrap(),
            format!("{at}/lab/runs/run_1")
        );
        assert!(link("http://hairspring.internal:7878").is_ok());
        for bad in [
            "hairspring.example.com",
            "javascript:alert(1)",
            "https://example.com/?a=b",
            "https://u:p@example.com",
        ] {
            assert!(link(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn failed_includes_runs_that_ended_in_an_error() {
        let sent = |on: WebhookOn| {
            let all = [
                RunState::Passed,
                RunState::Inconclusive,
                RunState::Failed,
                RunState::Error,
                RunState::Cancelled,
            ];
            all.map(|s| on.wants(s))
        };
        assert_eq!(sent(WebhookOn::Failed), [false, false, true, true, false]);
        assert_eq!(sent(WebhookOn::All), [true; 5]);
    }
}
