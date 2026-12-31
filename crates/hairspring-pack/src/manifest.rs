//! `manifest.json`: what is in a pack.
use serde_json::{json, Value};

pub const NAME: &str = "manifest.json";
pub const FORMAT: &str = "hairspring-compose-pack";
pub const VERSION: u32 = 1;
const UNKNOWN: &str = "its manifest has something that this version does not know";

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

/// The hash becomes the name of a member, which messages show.
fn sha256(value: &Value) -> Result<String, String> {
    let is_digit = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    let hash = text(value)?;
    match hash.len() == 64 && hash.bytes().all(is_digit) {
        true => Ok(hash),
        false => Err("its manifest has a hash that is none".into()),
    }
}

/// The fields of `value`, which must be exactly `names`.
fn fields<'a, const N: usize>(
    value: &'a Value,
    names: [&str; N],
) -> Result<[&'a Value; N], String> {
    let object = value.as_object().filter(|o| o.len() == N);
    let object = object.ok_or(UNKNOWN)?;
    let mut found = [&Value::Null; N];
    for (place, name) in names.iter().enumerate() {
        found[place] = object.get(*name).ok_or(UNKNOWN)?;
    }
    Ok(found)
}

fn text(value: &Value) -> Result<String, String> {
    Ok(value.as_str().ok_or(UNKNOWN)?.to_string())
}

fn list<T>(value: &Value, read: fn(&Value) -> Result<T, String>) -> Result<Vec<T>, String> {
    value.as_array().ok_or(UNKNOWN)?.iter().map(read).collect()
}

impl Manifest {
    /// Reads the manifest of a pack. One of another version, or with a field that this one does not have, is refused.
    pub fn parse(bytes: &[u8]) -> Result<Manifest, String> {
        let value: Value = serde_json::from_slice(bytes).map_err(|_| UNKNOWN)?;
        if value["format"] != FORMAT {
            return Err("it is not a pack of `hairspring compose pack`".into());
        }
        if value["version"] != VERSION {
            return Err(format!(
                "it is of another version than {VERSION}, which this build reads"
            ));
        }
        let names = [
            "format", "version", "members", "notices", "services", "test", "faults",
        ];
        let [_, _, members, notices, services, test, faults] = fields(&value, names)?;
        if !faults.is_null() {
            return Err(UNKNOWN.into());
        }
        Ok(Manifest {
            members: list(members, |value| {
                let [name, size, hash] = fields(value, ["name", "size", "sha256"])?;
                Ok(Member {
                    name: text(name)?,
                    size: size.as_u64().ok_or(UNKNOWN)?,
                    sha256: sha256(hash)?,
                })
            })?,
            notices: list(notices, text)?,
            services: list(services, |value| {
                let [name, image, member] = fields(value, ["name", "image", "member"])?;
                Ok(ServiceImage {
                    service: text(name)?,
                    image: text(image)?,
                    member: text(member)?,
                })
            })?,
            test: text(test)?,
        })
    }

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
