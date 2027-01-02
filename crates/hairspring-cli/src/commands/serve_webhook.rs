//! The settings of `hairspring serve` for the message that is sent when a run ends.
use super::serve::loose_permissions_warning;
use crate::ctx::CmdResult;
use clap::{Args, ValueEnum};
use hairspring_server::{PublicUrl, Webhook, WebhookOn, WebhookSecret, WebhookUrl};
use std::path::PathBuf;

const URL_ENV: &str = "HAIRSPRING_WEBHOOK_URL";
const SECRET_ENV: &str = "HAIRSPRING_WEBHOOK_SECRET";

#[derive(Clone, Copy, ValueEnum)]
pub enum On {
    /// Runs that failed or ended in an error.
    Failed,
    /// Every run, however it ended.
    All,
}

#[derive(Args, Default)]
pub struct WebhookArgs {
    /// Address that gets one signed POST when a run ends: https, or http on this machine only. Off unless set; an empty
    /// value switches it off. It holds the run's id, target, status and counts and a link, and no program output. Alternative
    /// to the HAIRSPRING_WEBHOOK_URL environment variable, which is better for an address with a key in it: a
    /// command line can be read by other users of the machine.
    #[arg(long, value_name = "URL")]
    pub webhook_url: Option<String>,
    /// File with the secret that the message is signed with (at least 16 characters). Alternative to the
    /// HAIRSPRING_WEBHOOK_SECRET environment variable. One of the two is needed with an address.
    #[arg(long, value_name = "FILE")]
    pub webhook_secret_file: Option<PathBuf>,
    /// Which runs a message is sent for (default: failed).
    #[arg(long, value_name = "RUNS")]
    pub webhook_on: Option<On>,
    /// Address under which people open this server, for the link in the message, such as https://hairspring.example.com.
    /// Needed when `--addr` names no single address; otherwise the default is the address the server listens on.
    #[arg(long, value_name = "URL")]
    pub public_url: Option<String>,
}

/// The secret, from the file if one is named, else from the environment.
fn secret_from(args: &WebhookArgs, env: Option<String>) -> CmdResult<WebhookSecret> {
    let (text, source) = match (&args.webhook_secret_file, env) {
        (Some(path), _) => {
            if let Some(w) = loose_permissions_warning(path) {
                eprintln!("hairspring: {w}");
            }
            let text = std::fs::read_to_string(path)
                .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            (text, path.display().to_string())
        }
        (None, Some(text)) => (text, SECRET_ENV.to_string()),
        (None, None) => {
            return Err(format!(
                "a webhook needs a secret to sign with: --webhook-secret-file or {SECRET_ENV}"
            )
            .into())
        }
    };
    WebhookSecret::parse(&text).map_err(|e| format!("{source}: {e}").into())
}

/// The message to send when a run ends, or `None` when no address is set. An error names the setting it came from and repeats
/// neither the address nor the secret.
pub(crate) fn webhook_from(
    args: &WebhookArgs,
    env: impl Fn(&str) -> Option<String>,
) -> CmdResult<Option<Webhook>> {
    let (raw, source) = match (&args.webhook_url, env(URL_ENV)) {
        (Some(flag), _) => (flag.clone(), "--webhook-url"),
        (None, Some(value)) => (value, URL_ENV),
        (None, None) => (String::new(), URL_ENV),
    };
    if raw.trim().is_empty() {
        let unused = args.webhook_secret_file.is_some()
            || args.webhook_on.is_some()
            || args.public_url.is_some();
        if unused && args.webhook_url.is_none() {
            return Err(
                format!("--webhook-secret-file, --webhook-on and --public-url need an address for the message: --webhook-url or {URL_ENV}")
                    .into(),
            );
        }
        return Ok(None);
    }
    let url = WebhookUrl::parse(&raw).map_err(|e| format!("{source}: {e}"))?;
    let mut hook = Webhook::new(url, secret_from(args, env(SECRET_ENV))?);
    if let Some(On::All) = args.webhook_on {
        hook.on = WebhookOn::All;
    }
    let public_url = args.public_url.as_deref().map(PublicUrl::parse);
    hook.public_url = public_url
        .transpose()
        .map_err(|e| format!("--public-url: {e}"))?;
    Ok(Some(hook))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "KEY-0123456789abcdef";

    fn args(url: Option<&str>) -> WebhookArgs {
        WebhookArgs {
            webhook_url: url.map(str::to_owned),
            ..WebhookArgs::default()
        }
    }

    fn with_env(
        args: &WebhookArgs,
        url: Option<&str>,
        secret: Option<&str>,
    ) -> CmdResult<Option<Webhook>> {
        webhook_from(args, |name| match name {
            URL_ENV => url.map(str::to_owned),
            SECRET_ENV => secret.map(str::to_owned),
            _ => None,
        })
    }

    #[test]
    fn it_is_off_unless_an_address_is_set() {
        assert!(with_env(&args(None), None, None).unwrap().is_none());
        assert!(with_env(&args(None), None, Some(SECRET)).unwrap().is_none());
        let env = Some("https://env.example.com/in");
        assert!(with_env(&args(Some("")), env, None).unwrap().is_none());
    }

    #[test]
    fn the_flag_wins_over_the_environment() {
        let env = Some("https://env.example.com/in");
        let hook = with_env(&args(None), env, Some(SECRET)).unwrap().unwrap();
        assert_eq!(hook.url.shown(), "https://env.example.com");
        assert_eq!(hook.on, WebhookOn::Failed);
        let flag = args(Some("https://flag.example.com/in"));
        let hook = with_env(&flag, env, Some(SECRET)).unwrap().unwrap();
        assert_eq!(hook.url.shown(), "https://flag.example.com");
    }

    #[test]
    fn an_error_names_the_setting_and_repeats_neither_address_nor_secret() {
        let why =
            |args: &WebhookArgs, url, secret| with_env(args, url, secret).unwrap_err().to_string();
        let flag = why(&args(Some("http://example.com/KEY")), None, Some(SECRET));
        assert!(
            flag.starts_with("--webhook-url: ") && !flag.contains("KEY"),
            "{flag}"
        );
        let env = why(&args(None), Some("KEY"), Some(SECRET));
        assert!(
            env.starts_with("HAIRSPRING_WEBHOOK_URL: ") && !env.contains("KEY"),
            "{env}"
        );
        let good = args(Some("https://example.com/KEY"));
        let none = why(&good, None, None);
        assert!(
            none.contains("--webhook-secret-file") && !none.contains("KEY"),
            "{none}"
        );
        let short = why(&good, None, Some("KEY"));
        assert!(
            short.starts_with("HAIRSPRING_WEBHOOK_SECRET: ") && !short.contains("KEY"),
            "{short}"
        );
        let mut link = args(Some("https://example.com/KEY"));
        link.public_url = Some("example.com".to_string());
        assert!(why(&link, None, Some(SECRET)).starts_with("--public-url: "));
    }

    #[test]
    fn a_setting_without_an_address_is_an_error_and_not_ignored() {
        let mut only_on = args(None);
        only_on.webhook_on = Some(On::All);
        assert!(with_env(&only_on, None, Some(SECRET)).is_err());
        let mut only_file = args(None);
        only_file.webhook_secret_file = Some("/nowhere".into());
        assert!(with_env(&only_file, None, None).is_err());
        let mut only_link = args(None);
        only_link.public_url = Some("https://hairspring.example.com".to_string());
        assert!(with_env(&only_link, None, None).is_err());
    }

    #[test]
    fn the_secret_is_read_from_a_file_first() {
        let dir = std::env::temp_dir().join(format!("hairspring-webhook-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("secret");
        std::fs::write(&file, "0123456789abcdef-from-file\n").unwrap();
        let mut from_file = args(Some("https://example.com/in"));
        from_file.webhook_secret_file = Some(file.clone());
        assert!(with_env(&from_file, None, Some("short")).unwrap().is_some());
        std::fs::write(&file, "short\n").unwrap();
        let why = with_env(&from_file, None, Some(SECRET))
            .unwrap_err()
            .to_string();
        assert!(why.contains("at least 16"), "{why}");
        std::fs::remove_dir_all(&dir).ok();
    }
}
