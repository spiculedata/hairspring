//! The paths at which something is mounted in one service.
use std::collections::BTreeSet;

/// Folders and files that the guest makes itself in every service.
const GUESTS_OWN: [&str; 5] = [
    "/dev",
    "/etc/hostname",
    "/etc/hosts",
    "/etc/resolv.conf",
    "/",
];
const KERNELS: [&str; 2] = ["/proc", "/sys"];
/// The guest makes the pipes here on which a test asks for quiet. A pack does not know whether its target has faults, so this holds for all.
const PIPES: &str = "/dev/hs";
/// The guest puts the present seed here, in every service.
const HAIRSPRINGS: &str = "/run/hairspring";

/// `path` without empty parts, `.` or a `/` at its end. None when it is not a full path or has `..` in it.
pub(crate) fn clean_path(path: &str) -> Option<String> {
    if !path.starts_with('/') || path.contains('\0') {
        return None;
    }
    let parts: Vec<&str> = path
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    (!parts.contains(&"..")).then(|| format!("/{}", parts.join("/")))
}

#[derive(Default)]
pub(crate) struct Places(BTreeSet<String>);

impl Places {
    /// The path as it goes into the plan. The path is not shown in a message: it can be a piece of a password with a `:` in it.
    pub(crate) fn take(&mut self, path: &str) -> Result<String, String> {
        let path = clean_path(path)
            .ok_or("something is mounted at a place that is not a full path without `..`")?;
        let below = |folder: &&str| path == **folder || path.starts_with(&format!("{folder}/"));
        if GUESTS_OWN.contains(&path.as_str()) || KERNELS.iter().any(below) {
            return Err(
                "something is mounted over a place that the guest makes itself: `/`, `/dev`, `/proc`, `/sys`, `/etc/hosts`, `/etc/hostname` or `/etc/resolv.conf`"
                    .into(),
            );
        }
        if below(&PIPES) {
            return Err(
                "something is mounted at `/dev/hs`, which belongs to Hairspring: a test asks there for a time without faults. Use another path"
                    .into(),
            );
        }
        if below(&HAIRSPRINGS) {
            return Err(
                "something is mounted at `/run/hairspring`, which belongs to Hairspring: it holds the seed. Use another path"
                    .into(),
            );
        }
        if !self.0.insert(path.clone()) {
            return Err("two things are mounted at the same place".into());
        }
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_written_in_one_way() {
        for (path, clean) in [
            ("/a", "/a"),
            ("//a/./b//", "/a/b"),
            ("/", "/"),
            ("/a/...", "/a/..."),
        ] {
            assert_eq!(clean_path(path).as_deref(), Some(clean));
        }
        for bad in ["", "a", "./a", "/a/../b", "/..", "/a\0"] {
            assert_eq!(clean_path(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_place_can_be_taken_once_and_the_guests_own_never() {
        let mut places = Places::default();
        assert_eq!(places.take("/data/").unwrap(), "/data");
        assert!(places.take("/data").unwrap_err().contains("same place"));
        assert!(places.take("/data/more").is_ok());
        assert!(places.take("/dev/shm").is_ok());
        assert!(places.take("/system").is_ok());
        for bad in ["/", "/dev", "/proc", "/proc/x", "/sys/fs", "/etc/hosts"] {
            assert!(places.take(bad).unwrap_err().contains("itself"), "{bad}");
        }
        for bad in ["/dev/hs", "/dev//hs/", "/dev/hs/faults"] {
            let said = places.take(bad).unwrap_err();
            assert!(said.contains("without faults"), "{bad}: {said}");
        }
        assert!(places.take("/dev/hsx").is_ok());
        for bad in [
            "/run/hairspring",
            "/run//hairspring/",
            "/run/hairspring/seed",
        ] {
            assert!(places.take(bad).unwrap_err().contains("the seed"), "{bad}");
        }
        assert!(places.take("/run").is_ok() && places.take("/run/hairsprings").is_ok());
        assert!(!places.take("hunter2@x").unwrap_err().contains("hunter2"));
    }
}
