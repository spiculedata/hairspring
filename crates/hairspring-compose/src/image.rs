//! Finds the images of the services on this computer, and reads their settings. Nothing is built or pulled.
use crate::engine::{self, ANSWER};
use crate::report::clean;
use serde_json::Value;
use std::sync::atomic::AtomicBool;

const PLATFORM: &str = "linux/amd64";

/// The settings an image gives its containers, as `docker image inspect` prints them.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Config {
    pub(crate) entrypoint: Vec<String>,
    pub(crate) command: Vec<String>,
    /// `NAME=value`.
    pub(crate) env: Vec<String>,
    pub(crate) user: String,
    pub(crate) working_dir: String,
    /// What runs the text form of a health check.
    pub(crate) shell: Vec<String>,
    pub(crate) healthcheck: Value,
    pub(crate) volumes: Vec<String>,
}

/// An image for the right processor.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Image {
    /// Its name in the Compose file.
    pub(crate) reference: String,
    pub(crate) id: String,
    /// Seconds since 1970, or 0.
    pub(crate) created: u32,
    pub(crate) config: Config,
}

/// How a service names its image, and whether Compose builds it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Wanted {
    pub(crate) reference: String,
    pub(crate) is_built: bool,
}

/// The image of a service. One that is only built has the name that Compose gives it.
pub(crate) fn wanted(project: &Value, name: &str, service: &Value) -> Result<Wanted, String> {
    let is_built = service["build"].is_object();
    let reference = match (service["image"].as_str(), project["name"].as_str()) {
        (Some(image), _) => image.to_string(),
        (None, Some(project)) if is_built => format!("{project}-{name}"),
        _ => return Err("it has no `image`".into()),
    };
    // Shown in messages as part of a command, so nothing that a shell or a terminal would act on may be in it.
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "/:@._-+".contains(c);
    if !reference.starts_with(|c: char| c.is_ascii_alphanumeric())
        || !reference.chars().all(is_plain)
    {
        return Err("its `image` is not the name of an image".into());
    }
    Ok(Wanted {
        reference,
        is_built,
    })
}

fn how_to_get(wanted: &Wanted) -> String {
    if wanted.is_built {
        format!("Run: DOCKER_DEFAULT_PLATFORM={PLATFORM} docker compose build (with the same files and profiles)")
    } else {
        format!(
            "Run: docker pull --platform {PLATFORM} {}",
            wanted.reference
        )
    }
}

fn strings(value: &Value) -> Result<Vec<String>, String> {
    let items = value.as_array().into_iter().flatten();
    items
        .map(|item| item.as_str().map(str::to_string))
        .collect::<Option<_>>()
        .ok_or_else(|| "its settings are not written in a form this command knows".into())
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

impl Config {
    fn read(config: &Value) -> Result<Config, String> {
        let volumes = config["Volumes"].as_object().into_iter();
        Ok(Config {
            entrypoint: strings(&config["Entrypoint"])?,
            command: strings(&config["Cmd"])?,
            env: strings(&config["Env"])?,
            user: text(&config["User"]),
            working_dir: text(&config["WorkingDir"]),
            shell: strings(&config["Shell"])?,
            healthcheck: config["Healthcheck"].clone(),
            volumes: volumes.flat_map(|v| v.keys().cloned()).collect(),
        })
    }
}

/// `2024-06-04T22:12:59.123Z` as seconds since 1970. None for another form, or a time that an archive cannot hold.
fn seconds(date: &str) -> Option<u32> {
    let number = |range: std::ops::Range<usize>| -> Option<i64> {
        let digits = date.get(range)?;
        let all_digits = digits.bytes().all(|b| b.is_ascii_digit());
        all_digits.then(|| digits.parse().ok()).flatten()
    };
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    if !(1..=12).contains(&month) || !date.ends_with('Z') {
        return None;
    }
    // The days since 1970 of a date, counted in years that start in March, so that a leap day is the last day.
    let year = if month < 3 { year - 1 } else { year };
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = 365 * year + year / 4 - year / 100 + year / 400 + day_of_year - 719_468;
    u32::try_from(days * 86_400 + hour * 3600 + minute * 60 + second).ok()
}

fn first(printed: &[u8]) -> Result<Value, String> {
    let printed: Value = serde_json::from_slice(printed)
        .map_err(|_| "`docker image inspect` printed something this command does not know")?;
    Ok(printed[0].clone())
}

fn inspect(
    reference: &str,
    platform: bool,
    stop: &AtomicBool,
) -> Result<Result<Value, String>, String> {
    let mut args = vec!["image", "inspect"];
    let option = format!("--platform={PLATFORM}");
    if platform {
        args.push(&option);
    }
    args.extend(["--", reference]);
    let output = engine::ask("image inspect", &args, ANSWER, stop)?;
    if output.status.success() {
        return first(&output.stdout).map(Ok);
    }
    Ok(Err(String::from_utf8_lossy(&output.stderr).into_owned()))
}

/// Looks an image up. The error says how to get one that is missing or for another processor.
pub(crate) fn find(wanted: &Wanted, stop: &AtomicBool) -> Result<Image, String> {
    let reference = &wanted.reference;
    // Docker can hold one image for several processors. Without the option it answers for this computer's.
    let found = match inspect(reference, true, stop)? {
        Ok(found) => found,
        Err(_) => match inspect(reference, false, stop)? {
            Ok(found) => found,
            Err(said) if said.contains("No such image") => {
                return Err(format!(
                    "the image {reference} is not on this computer, and this command does not pull or build it.\n       {}",
                    how_to_get(wanted)
                ))
            }
            Err(_) => {
                return Err(format!(
                    "Docker cannot look at the image {reference}. Run `docker image inspect {reference}` to see Docker's own words"
                ))
            }
        },
    };
    let (os, processor) = (text(&found["Os"]), text(&found["Architecture"]));
    if (os.as_str(), processor.as_str()) != ("linux", "amd64") {
        let is_for = if processor.is_empty() {
            "another platform".to_string()
        } else {
            clean(&format!("{os}/{processor}"))
        };
        return Err(format!(
            "the image {reference} is for {is_for}; Hairspring needs {PLATFORM}.\n       {}",
            how_to_get(wanted)
        ));
    }
    let id = found["Id"].as_str().filter(|id| !id.is_empty());
    Ok(Image {
        reference: reference.clone(),
        id: id.ok_or("Docker gives the image no id")?.to_string(),
        created: seconds(&text(&found["Created"])).unwrap_or(0),
        config: Config::read(&found["Config"])?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_service_that_is_only_built_has_the_name_compose_gives_it() {
        let project = json!({"name": "shop"});
        let name = |service: Value| wanted(&project, "web", &service);
        let built = name(json!({"build": {"context": "."}})).unwrap();
        assert_eq!(
            (built.reference.as_str(), built.is_built),
            ("shop-web", true)
        );
        let named = name(json!({"image": "a/b:1@sha256:ab"})).unwrap();
        assert_eq!(named.reference, "a/b:1@sha256:ab");
        for bad in ["--privileged", "a b", "a;b", "$(a)", "a\nb", ""] {
            assert!(name(json!({"image": bad})).is_err(), "{bad}");
        }
        assert!(name(json!({})).is_err());
    }

    #[test]
    fn a_date_is_read_as_seconds() {
        assert_eq!(seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            seconds("2024-02-29T12:30:15.123456789Z"),
            Some(1_709_209_815)
        );
        assert_eq!(seconds("2023-05-18T22:34:17Z"), Some(1_684_449_257));
        for bad in [
            "",
            "0001-01-01T00:00:00Z",
            "2024-13-01T00:00:00Z",
            "2024-01-01T00:00:00+01:00",
            "é024-01-01T00:00:00Z",
            "9999-01-01T00:00:00Z",
        ] {
            assert_eq!(seconds(bad), None, "{bad}");
        }
    }

    #[test]
    fn settings_that_are_not_there_are_empty_and_odd_ones_are_refused() {
        assert_eq!(Config::read(&json!({})), Ok(Config::default()));
        assert_eq!(Config::read(&Value::Null), Ok(Config::default()));
        assert!(Config::read(&json!({"Cmd": [1]})).is_err());
        let read = Config::read(&json!({"Cmd": ["a"], "Volumes": {"/data": {}}})).unwrap();
        assert_eq!(
            (read.command, read.volumes),
            (vec!["a".into()], vec!["/data".into()])
        );
    }
}
