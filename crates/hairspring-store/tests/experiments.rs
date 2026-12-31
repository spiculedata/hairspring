//! The table of experiments: made by the first one that is recorded, and by nothing else.
#[path = "common/experiments.rs"]
mod experiments;
use hairspring_store::*;

fn tables(store: &SqliteStore) -> i64 {
    let sql = "SELECT COUNT(*) FROM sqlite_master WHERE name LIKE 'experiments%'";
    store.with_connection(|c| c.query_row(sql, [], |r| r.get(0)).unwrap())
}

#[test]
fn sqlite_keeps_a_record_of_each_experiment() {
    experiments::a_record_is_begun_and_ended_once(&SqliteStore::open_in_memory().unwrap());
}

#[test]
fn a_database_without_an_experiment_has_no_table_for_them_and_one_with_it_opens_again() {
    let dir = std::env::temp_dir().join(new_id("hs-experiments"));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("h.db");
    let store = SqliteStore::open(&path).unwrap();
    store.list_experiments("run_a", 1).unwrap();
    assert_eq!(tables(&store), 0);
    let new = NewExperiment {
        run_id: "run_a".into(),
        trial: 0,
        who: "open".into(),
        request_json: "{}".into(),
    };
    let id = store.begin_experiment(&new, 1).unwrap().id;
    assert_eq!(tables(&store), 2, "the table and its index");
    drop(store);
    let store = SqliteStore::open(&path).unwrap();
    assert!(store.get_experiment(&id).unwrap().is_some());
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn something_else_of_that_name_is_an_error_and_not_a_record() {
    let store = SqliteStore::open_in_memory().unwrap();
    store.with_connection(|c| c.execute_batch("CREATE TABLE experiments (x)").unwrap());
    let new = NewExperiment {
        run_id: "run_a".into(),
        trial: 0,
        who: "open".into(),
        request_json: "{}".into(),
    };
    assert!(store.begin_experiment(&new, 1).is_err());
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_keeps_the_same_record_when_several_begin_at_once() {
    let Ok(url) = std::env::var("HAIRSPRING_TEST_PG_URL") else {
        eprintln!("skipped: set HAIRSPRING_TEST_PG_URL to run the PostgreSQL tests");
        return;
    };
    let schema = new_id("experiments").replace('-', "_");
    let store = PgStore::connect_in_schema(&url, &schema, 4).unwrap();
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                let new = NewExperiment {
                    run_id: "run_c".into(),
                    trial: 0,
                    who: "open".into(),
                    request_json: "{}".into(),
                };
                store.begin_experiment(&new, 1).unwrap();
            });
        }
    });
    assert_eq!(store.list_experiments("run_c", 10).unwrap().len(), 4);
    experiments::a_record_is_begun_and_ended_once(&store);
    let mut admin = postgres::Client::connect(&url, postgres::NoTls).unwrap();
    admin
        .batch_execute(&format!("DROP SCHEMA \"{schema}\" CASCADE"))
        .unwrap();
}
