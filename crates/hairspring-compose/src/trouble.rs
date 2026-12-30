//! Docker's messages can quote a value from the user's files, and a value can be a password. So none of its text is passed
//! on: this turns it into sentences of our own, with a file or a line only where that cannot be a value.
use crate::report::clean;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub(crate) const SEE_DOCKER: &str = "Run `docker compose config` with the same files to see Docker's own words. They can show values from your files";

const NO_PLUGIN: &str =
    "this `docker` has no Compose plugin, or one that is too old for this command";
const REMOTE: &str =
    "it names a file from another computer (a Git or OCI address), and this command fetches nothing";
const VARIABLES: &str = "a file with variables cannot be read";
const NOT_YAML: &str = "a file is not valid YAML";
const NOT_ALLOWED: &str = "a key or a value is not one that Compose allows";

/// How a message of Docker's starts, and what it means. Only the start is looked at, because the rest can be text from the
/// user's files.
const STARTS: &[(&str, &str)] = &[
    ("docker: 'compose' is not a docker command", NO_PLUGIN),
    ("unknown flag: ", NO_PLUGIN),
    ("unknown shorthand flag: ", NO_PLUGIN),
    ("git remote resource is disabled", REMOTE),
    ("OCI remote resource is disabled", REMOTE),
    ("invalid interpolation format for ", "a `$` in it is not used in a way Compose knows. A `$` that is meant as itself is written `$$`"),
    ("dependency cycle detected", "services wait for each other in a circle"),
    ("env file /", "a file named in `env_file` cannot be read"),
    ("failed to read ", VARIABLES),
    ("failed to parse ", NOT_YAML),
    ("yaml: ", NOT_YAML),
    ("validating ", NOT_ALLOWED),
    ("top-level object must be a mapping", "a file is not a Compose file"),
];

/// The same for what follows `service "NAME" `.
const SERVICE: &[(&str, &str)] = &[
    (
        "has neither an image nor a build context",
        "a service has neither an `image` nor a `build`. The file may need another file beside it",
    ),
    (
        "depends on undefined service ",
        "a service waits for one that is not there",
    ),
    (
        "refers to undefined ",
        "a service uses a volume, network, secret or config that the file does not declare",
    ),
];

/// The message itself: the first line that is not a warning. Lines after it can be the user's.
fn message(stderr: &str) -> &str {
    let is_log = |line: &str| line.starts_with("time=") || line.starts_with("WARN[");
    stderr
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !is_log(line))
        .unwrap_or_default()
}

fn kind(message: &str) -> Option<&'static str> {
    let starting = |table: &'static [(&str, &'static str)], text: &str| {
        let found = table.iter().find(|(start, _)| text.starts_with(start));
        found.map(|(_, kind)| *kind)
    };
    if let Some(kind) = starting(STARTS, message) {
        return Some(kind);
    }
    if let Some((name, rest)) = message
        .strip_prefix("service \"")
        .and_then(|rest| rest.split_once("\" "))
    {
        let is_name = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
        return starting(SERVICE, rest).filter(|_| name.chars().all(is_name));
    }
    if let Some(rest) = message.strip_prefix("error while interpolating ") {
        let (_, rest) = rest.split_once(": required variable ")?;
        let (name, _) = rest.split_once(" is missing a value")?;
        return (!name.contains(' ')).then_some(
            "a variable that the file says must have a value (`${NAME:?...}`) has none",
        );
    }
    let names_a_file = ["open /", "stat /"].iter().any(|s| message.starts_with(s));
    match message.rsplit_once(": ") {
        Some((_, "no such file or directory")) if names_a_file => {
            Some("a file that it names does not exist")
        }
        Some((_, "permission denied")) if names_a_file => {
            Some("a file that it names may not be read")
        }
        _ => None,
    }
}

/// Why Docker refused the project. `files` are the Compose files.
pub(crate) fn failure(stderr: &str, files: &[PathBuf]) -> String {
    let message = message(stderr);
    let kind = kind(message).unwrap_or("for a reason that this command does not know");
    if kind == REMOTE {
        return format!("Docker does not accept this project: {kind}. `docker compose config` by itself would fetch it");
    }
    let place = place(message, files).unwrap_or_default();
    format!("Docker does not accept this project: {kind}{place}. {SEE_DOCKER}")
}

/// The file and line at the start of a message.
fn place(message: &str, files: &[PathBuf]) -> Option<String> {
    let starts = ["failed to read ", "failed to parse ", "validating "];
    if let Some(rest) = starts.iter().find_map(|s| message.strip_prefix(s)) {
        let (path, rest) = known_file(rest)?;
        let line = line_number(rest).or_else(|| line_number(rest.strip_prefix("yaml: ")?));
        return Some(match line {
            Some(line) => format!(" ({}, line {line})", clean(path)),
            None => format!(" ({})", clean(path)),
        });
    }
    let line = line_number(message.strip_prefix("yaml: ")?)?;
    Some(match only_file(files) {
        Some(file) => format!(" ({}, line {line})", clean(&file.display().to_string())),
        None => format!(" (line {line} of one of the files given, or of one that they name)"),
    })
}

/// The path before a `: `, when there is such a file. A path can have a `: ` in it too.
fn known_file(text: &str) -> Option<(&str, &str)> {
    text.match_indices(": ")
        .map(|(at, colon)| (&text[..at], &text[at + colon.len()..]))
        .find(|(path, _)| Path::new(path).is_absolute() && Path::new(path).is_file())
}

/// The one Compose file there can be: one was given, and it names no other.
fn only_file(files: &[PathBuf]) -> Option<&PathBuf> {
    let [file] = files else { return None };
    let text = std::fs::read(file).ok()?;
    let text = String::from_utf8_lossy(&text);
    (!text.contains("include") && !text.contains("extends")).then_some(file)
}

fn line_number(text: &str) -> Option<u32> {
    text.strip_prefix("line ")?.split_once(':')?.0.parse().ok()
}

/// In any line, whatever is before it: a warning that was missed would let a project pass.
/// `The "NAME" variable is not set.`, whose quotes have a backslash when Docker does not write to a terminal.
fn unset_variable(line: &str) -> Option<String> {
    let plain = line.replace("\\\"", "\"");
    let (before, _) = plain.split_once("\" variable is not set")?;
    let (_, name) = before.rsplit_once("The \"")?;
    Some(name.to_string())
}

/// One sentence for each file with variables that have no value. The name is not shown: in `abc$secret` it is a piece of a
/// password. The line is.
pub(crate) fn unset(stderr: &str, files: &[PathBuf]) -> Vec<String> {
    let mut names: BTreeSet<String> = stderr.lines().filter_map(unset_variable).collect();
    let mut sentences = Vec::new();
    let mut found = BTreeSet::new();
    for file in files {
        let text = std::fs::read(file).unwrap_or_default();
        let uses = uses(&String::from_utf8_lossy(&text));
        let mut lines = BTreeSet::new();
        for name in &names {
            if let Some(at) = uses.get(name) {
                lines.extend(at);
                found.insert(name.clone());
            }
        }
        let numbers: Vec<String> = lines.iter().map(usize::to_string).collect();
        let file = clean(&file.display().to_string());
        match numbers.as_slice() {
            [] => {}
            [one] => sentences.push(format!(
                "line {one} of {file} uses a variable that has no value. {GIVE_VALUE}"
            )),
            many => sentences.push(format!(
                "lines {} of {file} use variables that have no value. {GIVE_VALUE}",
                many.join(", ")
            )),
        }
    }
    names.retain(|name| !found.contains(name));
    if !names.is_empty() {
        sentences.push(format!(
            "this project uses a variable that has no value, and this command did not find the place. {GIVE_VALUE}. {SEE_DOCKER}"
        ));
    }
    sentences
}
const GIVE_VALUE: &str = "Give it one here or in a file named with --env-file; a `$` that is meant as itself is written `$$`";

/// The variables a file uses (`$NAME`, `${NAME...}`) and the lines they are on. `$$` is a plain `$`.
fn uses(text: &str) -> BTreeMap<String, BTreeSet<usize>> {
    let mut uses: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim_start().starts_with('#') {
            continue;
        }
        let mut rest = line;
        while let Some(at) = rest.find('$') {
            rest = &rest[at + 1..];
            if let Some(after) = rest.strip_prefix('$') {
                rest = after;
                continue;
            }
            let name = rest.strip_prefix('{').unwrap_or(rest);
            let end = name
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(name.len());
            uses.entry(name[..end].to_string())
                .or_default()
                .insert(index + 1);
        }
    }
    uses
}

/// What Docker said although it accepted the project: how much, not what.
pub(crate) fn remarks(stderr: &str) -> Option<String> {
    let others = stderr
        .lines()
        .filter(|l| !l.trim().is_empty() && unset_variable(l).is_none())
        .filter(|l| !l.contains("the attribute `version` is obsolete"))
        .count();
    (others > 0).then(|| {
        let lines = if others == 1 { "line" } else { "lines" };
        format!("Docker printed {others} {lines} about this project, which is not shown here. {SEE_DOCKER}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn warning(name: &str) -> String {
        format!("time=\"2026\" level=warning msg=\"The \\\"{name}\\\" variable is not set. Defaulting to a blank string.\"\n")
    }

    struct File(PathBuf);

    impl File {
        fn new(name: &str, text: &str) -> File {
            let path =
                std::env::temp_dir().join(format!("hs-trouble-{name}-{}", std::process::id()));
            // `create_new`: never write to a file that somebody else has put there.
            let file = std::fs::File::create_new(&path);
            std::io::Write::write_all(&mut file.unwrap(), text.as_bytes()).unwrap();
            File(path)
        }
    }

    impl Drop for File {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    const UNKNOWN: &str = "does not know";

    #[test]
    fn no_failure_text_of_docker_is_passed_on() {
        let file = File::new("vars", "x");
        let path = file.0.display();
        for (stderr, kind) in [
            ("invalid interpolation format for services.web.environment.PW.\nYou may need to escape any $ with another $.\nhunter2${\n".to_string(), "written `$$`"),
            (format!("failed to read {path}: line 2: unexpected character \"/\" in variable name \"hunter2/abc\"\n"), "with variables cannot be read"),
            ("error: hunter2 is odd\n".into(), UNKNOWN),
            ("failed to read /no/hunter2: line 2: bad".into(), "with variables cannot be read"),
            ("yaml: line hunter2: bad".into(), "not valid YAML"),
            ("validating /p/compose.yaml: services.web.x 'hunter2' does not match".into(), "not one that Compose allows"),
            ("service \"web\" refers to undefined volume hunter2: invalid compose project".into(), "does not declare"),
            ("error while interpolating services.web.image: required variable IMG is missing a value: hunter2".into(), "`${NAME:?...}`"),
        ] {
            let said = failure(&stderr, &[]);
            assert!(!said.contains("hunter2"), "{said}");
            assert!(said.contains(kind), "{stderr}: {said}");
            assert!(said.contains("docker compose config"), "{said}");
        }
    }

    #[test]
    fn a_kind_is_read_from_dockers_words_and_not_from_the_users() {
        for (stderr, kind) in [
            ("error while interpolating services.web.image: required variable IMG is missing a value: remote resource is disabled", "`${NAME:?...}`"),
            ("validating /p/env file/compose.yaml: services.web additional properties 'foo' not allowed", "not one that Compose allows"),
            ("failed to read /p/s.env: required variable B is missing a value: permission denied", "with variables cannot be read"),
            ("odd: yaml: line 3: permission denied", UNKNOWN),
            ("odd service \"a\" depends on undefined service \"b\"", UNKNOWN),
            ("service \"a b\" depends on undefined service", UNKNOWN),
            ("time=\"x\" level=warning msg=\"validating things\"\nodd", UNKNOWN),
            ("odd\nvalidating /p: x", UNKNOWN),
        ] {
            let said = failure(stderr, &[]);
            assert!(said.contains(kind), "{stderr}: {said}");
        }
    }

    #[test]
    fn nobody_is_sent_to_a_command_that_would_fetch() {
        for loader in ["git", "OCI"] {
            let said = failure(
                &format!("{loader} remote resource is disabled by \"X\""),
                &[],
            );
            assert!(!said.contains(SEE_DOCKER), "{said}");
            assert!(said.contains("by itself would fetch it"), "{said}");
        }
    }

    #[test]
    fn a_file_and_line_are_given_where_they_cannot_be_a_value() {
        let file = File::new("place: odd", "services: {}");
        let path = file.0.display();
        let said = failure(&format!("failed to read {path}: line 12: bad\n"), &[]);
        assert!(said.contains(&format!("({path}, line 12)")), "{said}");
    }

    #[test]
    fn a_yaml_error_names_the_file_only_when_there_can_be_no_other() {
        let error = "yaml: line 7: did not find expected key\n";
        let alone = File::new("alone", "services: {");
        let path = alone.0.display();
        let said = failure(error, std::slice::from_ref(&alone.0));
        assert!(said.contains(&format!("({path}, line 7)")), "{said}");
        let more = File::new("more", "include: [x.yaml]");
        for files in [vec![more.0.clone()], vec![alone.0.clone(), more.0.clone()]] {
            let said = failure(error, &files);
            assert!(
                said.contains("line 7 of one of the files given, or of one that they name"),
                "{said}"
            );
        }
    }

    #[test]
    fn an_unset_variable_is_given_by_its_line_and_never_by_name() {
        let file = File::new(
            "unset",
            "a: 1\n# ${topsecret}\npw: abc$topsecret\nb: $$topsecret\nc: \"${topsecret:-x} ${OTHER}\"\n",
        );
        let said = unset(&warning("topsecret"), std::slice::from_ref(&file.0));
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with("lines 3, 5 of "), "{said:?}");
        assert!(said[0].contains("written `$$`"), "{said:?}");
        assert!(!said[0].contains("topsecret"), "{said:?}");
    }

    #[test]
    fn an_unset_variable_from_another_file_is_not_named_either() {
        let file = File::new("elsewhere", "a: 1\n");
        let said = unset(
            &(warning("topsecret") + &warning("other")),
            std::slice::from_ref(&file.0),
        );
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("did not find the place"), "{said:?}");
        assert!(!said[0].contains("not in one"), "{said:?}");
        assert!(!said[0].contains("topsecret"), "{said:?}");
    }

    #[test]
    fn both_ways_docker_writes_a_warning_are_read() {
        let terminal = "WARN[0000] The \"DB\" variable is not set. Defaulting to a blank string. ";
        assert_eq!(unset_variable(terminal).as_deref(), Some("DB"));
        assert_eq!(unset_variable(&warning("DB")).as_deref(), Some("DB"));
    }

    #[test]
    fn other_remarks_are_counted_and_not_quoted() {
        assert_eq!(remarks(&warning("A")), None);
        assert_eq!(
            remarks("msg=\"x: the attribute `version` is obsolete\""),
            None
        );
        let said = remarks("something with hunter2\n").unwrap();
        assert!(said.contains("1 line about"), "{said}");
        assert!(!said.contains("hunter2"), "{said}");
    }
}
