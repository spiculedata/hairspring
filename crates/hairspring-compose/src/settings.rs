//! What a service runs with: the settings of its image, changed by those of the Compose file, by Docker's rules.
use crate::image::Config;
use hairspring_pack::plan::Health;
use serde_json::Value;

const FORM: &str = "is not written in a form this command knows";
/// What Docker gives a program that has no PATH of its own.
const PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
/// Set in the guest by Hairspring itself.
pub(crate) const SEED: &str = "HAIRSPRING_SEED";
const OURS: [&str; 2] = [SEED, "HAIRSPRING_PROC"];
const INTERVAL_NS: u64 = 30_000_000_000;
const TIMEOUT_NS: u64 = 30_000_000_000;
const RETRIES: u64 = 3;
const NS_IN_MS: u64 = 1_000_000;

/// A list of texts. None when the key is not set, which is not the same as an empty list.
pub(crate) fn texts(service: &Value, key: &str) -> Result<Option<Vec<String>>, String> {
    let form = || format!("`{key}` {FORM}");
    match &service[key] {
        Value::Null => Ok(None),
        Value::Array(items) => items
            .iter()
            .map(|item| item.as_str().map(str::to_string).ok_or_else(form))
            .collect::<Result<_, _>>()
            .map(Some),
        _ => Err(form()),
    }
}

/// The program and its arguments. An `entrypoint` in the file drops the image's command, unless it is empty.
pub(crate) fn command(service: &Value, image: &Config) -> Result<Vec<String>, String> {
    let entrypoint = texts(service, "entrypoint")?;
    let command = texts(service, "command")?.unwrap_or_default();
    let replaced = entrypoint.as_ref().is_some_and(|e| !e.is_empty());
    let command = if command.is_empty() && !replaced {
        image.command.clone()
    } else {
        command
    };
    // `entrypoint: [""]` empties it too.
    let entrypoint = match entrypoint {
        Some(own) if own == [""] => Vec::new(),
        Some(own) => own,
        None => image.entrypoint.clone(),
    };
    let all = [entrypoint, command].concat();
    match all.first() {
        None => Err("neither it nor its image has a command. Set `command`".into()),
        Some(program) if program.is_empty() => Err("its command starts with an empty text".into()),
        Some(_) => Ok(all),
    }
}

fn name_of(variable: &str) -> &str {
    variable.split_once('=').map_or(variable, |(name, _)| name)
}

/// The variables as `NAME=value`: the image's, then the file's. One that the file names without a value is left out, also when
/// the image has it. HOME is added later, when the user is known.
pub(crate) fn environment(
    service: &Value,
    image: &Config,
    hostname: &str,
) -> Result<Vec<String>, String> {
    let nothing = serde_json::Map::new();
    let own = match &service["environment"] {
        Value::Null => &nothing,
        Value::Object(map) => map,
        _ => return Err(format!("`environment` {FORM}")),
    };
    let usual = [format!("PATH={PATH}"), format!("HOSTNAME={hostname}")];
    let is_named = |variable: &&String| own.contains_key(name_of(variable));
    let image_has = |name: &str| image.env.iter().any(|v| name_of(v) == name);
    let mut all: Vec<String> = usual
        .iter()
        .filter(|v| !is_named(v) && !image_has(name_of(v)))
        .chain(image.env.iter().filter(|v| !is_named(v)))
        .cloned()
        .collect();
    for (name, value) in own {
        let value = match value {
            Value::Null => continue,
            Value::String(text) => text.clone(),
            Value::Number(number) => number.to_string(),
            Value::Bool(flag) => flag.to_string(),
            _ => return Err(format!("`environment` {FORM}")),
        };
        if name.is_empty() || name.contains('=') {
            return Err("a variable in `environment` has a name that Linux does not take".into());
        }
        all.push(format!("{name}={value}"));
    }
    if let Some(name) = OURS.iter().find(|o| all.iter().any(|v| name_of(v) == **o)) {
        return Err(format!(
            "{name} is set by Hairspring itself. Remove it from the service or its image"
        ));
    }
    Ok(all)
}

/// `1m30s`, `500ms` or `1.5h` in nanoseconds.
fn duration(text: &str) -> Option<u64> {
    let mut rest = text;
    let mut total = 0f64;
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
        let number: f64 = rest[..digits].parse().ok()?;
        rest = &rest[digits..];
        let end = rest
            .find(|c: char| c.is_ascii_digit() || c == '.')
            .unwrap_or(rest.len());
        total += number
            * match &rest[..end] {
                "h" => 3.6e12,
                "m" => 6e10,
                "s" => 1e9,
                "ms" => 1e6,
                "us" | "µs" => 1e3,
                "ns" => 1.0,
                _ => return None,
            };
        rest = &rest[end..];
    }
    (total <= u64::MAX as f64 / 2.0).then_some(total as u64)
}

/// A time of a health check: a text in the file, a number in an image. None when it is not set, or 0, which is the same.
fn time(check: &Value, key: &str) -> Result<Option<u64>, String> {
    let time = match &check[key] {
        Value::Null => Some(0),
        Value::String(text) => duration(text),
        number => number.as_u64(),
    };
    let time = time.ok_or_else(|| format!("`healthcheck.{key}` {FORM}"))?;
    Ok((time > 0).then_some(time))
}

fn milliseconds(ns: u64) -> u32 {
    u32::try_from(ns.div_ceil(NS_IN_MS)).unwrap_or(u32::MAX)
}

/// The program of a health check, or None when there is no check.
fn test(own: &Value, image: &Config) -> Result<Option<Vec<String>>, String> {
    let own = texts(own, "test")?.unwrap_or_default();
    let test = if own.is_empty() {
        texts(&image.healthcheck, "Test")?.unwrap_or_default()
    } else {
        own
    };
    let Some((kind, words)) = test.split_first() else {
        return Ok(None);
    };
    match (kind.as_str(), words) {
        ("NONE", _) => Ok(None),
        ("CMD", [program, ..]) if !program.is_empty() => Ok(Some(words.to_vec())),
        ("CMD-SHELL", [_]) => {
            let usual = ["/bin/sh".to_string(), "-c".to_string()];
            let shell = if image.shell.is_empty() {
                &usual[..]
            } else {
                &image.shell[..]
            };
            Ok(Some([shell, words].concat()))
        }
        _ => Err(format!("`healthcheck.test` {FORM}")),
    }
}

/// A number of bytes, as `docker compose config` prints a limit.
pub(crate) fn memory(value: &Value) -> Option<u64> {
    match value {
        Value::String(digits) => digits.parse().ok(),
        number => number.as_u64(),
    }
}

/// The most memory that the service may use. Docker refuses two limits that differ, and 0 is none.
pub(crate) fn memory_limit(service: &Value) -> Option<u64> {
    let of_deploy = &service["deploy"]["resources"]["limits"]["memory"];
    let limit = memory(of_deploy).or_else(|| memory(&service["mem_limit"]));
    limit.filter(|bytes| *bytes > 0)
}

/// The health check. What the file does not set comes from the image, each value by itself, and then from Docker's defaults.
///
/// The guest checks once a second. So that a service gets as long as with Docker, `interval` x `retries` is added to its start period.
pub(crate) fn health(service: &Value, image: &Config) -> Result<Option<Health>, String> {
    let own = &service["healthcheck"];
    if own["disable"] == true {
        return Ok(None);
    }
    let Some(args) = test(own, image)? else {
        return Ok(None);
    };
    let either = |key: &str, image_key: &str, usual: u64| -> Result<u64, String> {
        let of_image = time(&image.healthcheck, image_key)?;
        Ok(time(own, key)?.or(of_image).unwrap_or(usual))
    };
    let retries = either("retries", "Retries", RETRIES)?;
    let interval = either("interval", "Interval", INTERVAL_NS)?;
    let start_period = either("start_period", "StartPeriod", 0)?;
    let allowed = start_period.saturating_add(interval.saturating_mul(retries));
    Ok(Some(Health {
        timeout_ms: milliseconds(either("timeout", "Timeout", TIMEOUT_NS)?),
        retries: u32::try_from(retries).unwrap_or(u32::MAX),
        start_period_ms: milliseconds(allowed),
        args,
    }))
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
