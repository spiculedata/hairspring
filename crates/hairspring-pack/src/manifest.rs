//! `manifest.json`: what is in a pack.
use serde_json::{json, Value};

pub const NAME: &str = "manifest.json";
pub const FORMAT: &str = "hairspring-compose-pack";
pub const VERSION: u32 = 1;

/// One member of the pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

/// Which image a service has: its name in the Compose file, and the member with its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceImage {
    pub service: String,
    pub image: String,
    pub member: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// Every other member, in the order of the pack.
    pub members: Vec<Member>,
    pub notices: Vec<String>,
    pub services: Vec<ServiceImage>,
    /// The service that is the test.
    pub test: String,
}

impl Manifest {
    pub fn to_json(&self) -> String {
        let members: Vec<Value> = self
            .members
            .iter()
            .map(|m| json!({"name": m.name, "size": m.size, "sha256": m.sha256}))
            .collect();
        let services: Vec<Value> = self
            .services
            .iter()
            .map(|s| json!({"name": s.service, "image": s.image, "member": s.member}))
            .collect();
        let manifest = json!({
            "format": FORMAT,
            "version": VERSION,
            "members": members,
            "notices": self.notices,
            "services": services,
            "test": self.test,
            "faults": null,
        });
        format!("{manifest:#}\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_has_the_fields_of_version_1_and_no_other() {
        let manifest = Manifest {
            members: vec![Member {
                name: "plan.txt".into(),
                size: 3,
                sha256: "ab".into(),
            }],
            notices: vec!["a \"notice\"".into()],
            services: vec![ServiceImage {
                service: "db".into(),
                image: "postgres:16".into(),
                member: "images/ab.cpio".into(),
            }],
            test: "check".into(),
        };
        let read: Value = serde_json::from_str(&manifest.to_json()).unwrap();
        assert_eq!(
            read,
            json!({
                "format": "hairspring-compose-pack", "version": 1,
                "members": [{"name": "plan.txt", "size": 3, "sha256": "ab"}],
                "notices": ["a \"notice\""],
                "services": [{"name": "db", "image": "postgres:16", "member": "images/ab.cpio"}],
                "test": "check", "faults": null
            })
        );
    }
}
