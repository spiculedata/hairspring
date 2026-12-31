//! What a store does with the records of experiments, the same on both backends.
use hairspring_store::*;

fn new(run: &str, what: &str) -> NewExperiment {
    NewExperiment {
        run_id: run.into(),
        trial: 3,
        who: "ops (t:ab)".into(),
        request_json: format!("{{\"command\":[\"{what}\"]}}"),
    }
}

pub fn a_record_is_begun_and_ended_once(store: &dyn Store) {
    // Nothing is there, and reading makes nothing.
    assert_eq!(store.get_experiment("exp_0").unwrap(), None);
    assert!(store.list_experiments("run_a", 10).unwrap().is_empty());
    assert!(!store.end_experiment("exp_0", "{}", 1).unwrap());

    let first = store.begin_experiment(&new("run_a", "ls"), 100).unwrap();
    assert!(first.id.starts_with("exp_"), "{}", first.id);
    assert_eq!((first.started_at, first.finished_at), (100, None));
    assert_eq!(first.end_json, None);
    assert_eq!(store.get_experiment(&first.id).unwrap().unwrap(), first);

    assert!(store
        .end_experiment(&first.id, "{\"code\":0}", 200)
        .unwrap());
    assert!(!store
        .end_experiment(&first.id, "{\"code\":1}", 300)
        .unwrap());
    let ended = store.get_experiment(&first.id).unwrap().unwrap();
    assert_eq!(ended.end_json.as_deref(), Some("{\"code\":0}"));
    assert_eq!(ended.finished_at, Some(200));

    // The run is only named: it need not be there, so removing old runs neither fails on a record nor removes it.
    let second = store.begin_experiment(&new("run_a", "ps"), 101).unwrap();
    store.begin_experiment(&new("run_b", "id"), 102).unwrap();
    let ids = |limit| -> Vec<String> {
        let all = store.list_experiments("run_a", limit).unwrap();
        all.into_iter().map(|e| e.id).collect()
    };
    assert_eq!(ids(10), [second.id.clone(), first.id]);
    assert_eq!(ids(1), [second.id]);
}
