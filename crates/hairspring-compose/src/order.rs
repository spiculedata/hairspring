//! The order of the services in the plan: each after those it waits for, by name where that leaves a choice, the test last.
use serde_json::Value;

fn waits_for<'a>(project: &'a Value, name: &str) -> impl Iterator<Item = &'a str> {
    let services = project["services"][name]["depends_on"].as_object();
    services
        .into_iter()
        .flatten()
        .map(|(name, _)| name.as_str())
}

pub(crate) fn of<'a>(project: &'a Value, test: &str) -> Result<Vec<&'a str>, String> {
    let mut left: Vec<&str> = project["services"]
        .as_object()
        .into_iter()
        .flat_map(|services| services.keys().map(String::as_str))
        .collect();
    left.sort_by_key(|name| (*name == test, *name));
    let mut order: Vec<&str> = Vec::new();
    while !left.is_empty() {
        let is_ready = |name: &&str| {
            waits_for(project, name).all(|other| other != *name && !left.contains(&other))
        };
        let Some(next) = left.iter().position(is_ready) else {
            return Err("services wait for each other in a circle".into());
        };
        order.push(left.remove(next));
    }
    Ok(order)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_service_comes_after_those_it_waits_for_and_the_test_is_last() {
        let project = json!({"services": {
            "a": {"depends_on": {"z": {}}}, "check": {}, "m": {}, "z": {"depends_on": {"m": {}}}
        }});
        assert_eq!(of(&project, "check").unwrap(), ["m", "z", "a", "check"]);
    }

    #[test]
    fn a_circle_is_an_error() {
        for project in [
            json!({"services": {"a": {"depends_on": {"b": {}}}, "b": {"depends_on": {"a": {}}}}}),
            json!({"services": {"a": {"depends_on": {"a": {}}}}}),
        ] {
            assert!(of(&project, "a").is_err());
        }
    }
}
