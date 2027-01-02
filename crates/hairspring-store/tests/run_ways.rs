//! What is kept of the ways a run failed: made by the first run that is looked at, and by nothing else.
#[path = "common/problems.rs"]
mod problems;
#[path = "common/run_ways.rs"]
mod run_ways;
use hairspring_store::*;
use std::collections::BTreeSet;
use std::sync::Arc;

#[test]
fn sqlite_keeps_the_ways_of_a_run() {
    run_ways::all(&|| Arc::new(SqliteStore::open_in_memory().unwrap()));
    problems::all(&|| Arc::new(SqliteStore::open_in_memory().unwrap()));
}

fn new_run(target: &str) -> NewRun {
    NewRun {
        target: target.into(),
        backend: "sim".into(),
        seed: 1,
        config_json: "{}".into(),
    }
}

fn failed_run(store: &dyn Store) -> String {
    let id = store.create_run(&new_run("t"), 1).unwrap().id;
    let ended = store.finish_run(&id, RunState::Failed, 1, 1, None, 2);
    assert!(ended.unwrap());
    id
}

fn ways_of(run_id: &str) -> NewRunWays {
    NewRunWays {
        run_id: run_id.into(),
        rules: 1,
        whole: true,
        answered: true,
        reports_lost: false,
        out_of_time: false,
        summary_json: "{}".into(),
        signs: BTreeSet::from(["x".to_string()]),
        ..Default::default()
    }
}

/// A database of an earlier build gets the tables when it is opened, and its version stays, so that build still opens it.
#[test]
fn opening_a_database_makes_the_tables_and_keeps_its_version() {
    let dir = std::env::temp_dir().join(new_id("hs-ways"));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("h.db");
    let open = || SqliteStore::open(&path).unwrap();
    let ask = |s: &SqliteStore, sql: &str| -> i64 {
        s.with_connection(|c| c.query_row(sql, [], |r| r.get(0)).unwrap())
    };
    let store = open();
    let version = ask(&store, "PRAGMA user_version");
    let id = failed_run(&store);
    store.with_connection(|c| {
        c.execute_batch("DROP TABLE run_ways; DROP TABLE run_way_signs")
            .unwrap()
    });
    drop(store);
    let store = open();
    assert_eq!(ask(&store, "PRAGMA user_version"), version);
    assert!(store.put_run_ways(&ways_of(&id)).unwrap());
    drop(store);
    assert!(open().get_run_ways(&id, 1).unwrap().is_some());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// An earlier build's `gc` removes a run and leaves these rows. Nobody reads them, and the next `gc` of this build removes them.
#[test]
fn rows_of_a_run_that_an_earlier_build_removed_are_cleared() {
    let store = SqliteStore::open_in_memory().unwrap();
    let id = failed_run(&store);
    assert!(store.put_run_ways(&ways_of(&id)).unwrap());
    let now = failed_run(&store);
    store.with_connection(|c| c.execute("DELETE FROM runs WHERE id=?", [&id]).unwrap());
    let asked = ["x".to_string()];
    assert!(store
        .first_runs_with_signs(&now, 1, &asked)
        .unwrap()
        .is_empty());
    let rows = || -> i64 {
        let sql = "SELECT (SELECT COUNT(*) FROM run_ways) + (SELECT COUNT(*) FROM run_way_signs)";
        store.with_connection(|c| c.query_row(sql, [], |r| r.get(0)).unwrap())
    };
    store.retention_delete(&[], 0, true).unwrap();
    assert_eq!(rows(), 2, "a dry run removes nothing");
    store.retention_delete(&[], 0, false).unwrap();
    assert_eq!(rows(), 0);
}

/// The first run with a sign is one seek, however many runs have it.
#[test]
fn the_first_run_with_a_sign_is_found_through_its_index() {
    let store = SqliteStore::open_in_memory().unwrap();
    let plan = store.explain_first_run_with_sign();
    assert!(
        plan.iter().any(|p| p.contains("run_way_signs_first")),
        "{plan:?}"
    );
    assert!(!plan.iter().any(|p| p.starts_with("SCAN")), "{plan:?}");
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_keeps_the_same_also_when_several_ask_at_once() {
    let Ok(url) = std::env::var("HAIRSPRING_TEST_PG_URL") else {
        eprintln!("skipped: set HAIRSPRING_TEST_PG_URL to run the PostgreSQL tests");
        return;
    };
    let schemas = std::cell::RefCell::new(Vec::new());
    let make = || {
        let schema = new_id("ways").replace('-', "_");
        let store = PgStore::connect_in_schema(&url, &schema, 4).unwrap();
        schemas.borrow_mut().push(schema);
        store
    };
    run_ways::all(&|| Arc::new(make()));
    problems::all(&|| Arc::new(make()));
    let store = make();
    let id = failed_run(&store);
    let ways = NewRunWays {
        signs: (0..500).map(|i| format!("s{i}")).collect(),
        ..ways_of(&id)
    };
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| assert!(store.put_run_ways(&ways).unwrap()));
        }
    });
    assert_eq!(store.run_way_signs(&id, 1).unwrap(), ways.signs);
    drop(store);
    let mut admin = postgres::Client::connect(&url, postgres::NoTls).unwrap();
    for schema in schemas.borrow().iter() {
        let sql = format!("DROP SCHEMA \"{schema}\" CASCADE");
        admin.batch_execute(&sql).unwrap();
    }
}

/// A role that may only read and write the rows of the other tables opens the store, keeps nothing and is not refused; it keeps
/// them once it is granted the tables.
#[cfg(feature = "postgres")]
#[test]
fn a_postgres_role_without_rights_on_the_tables_keeps_nothing_and_goes_on() {
    let Ok(url) = std::env::var("HAIRSPRING_TEST_PG_URL") else {
        eprintln!("skipped: set HAIRSPRING_TEST_PG_URL to run the PostgreSQL tests");
        return;
    };
    let schema = new_id("waysrole").replace('-', "_");
    let role = format!("hs_ways_{}", &new_id("u").replace('-', "_")[..12]);
    let id = failed_run(&PgStore::connect_in_schema(&url, &schema, 1).unwrap());
    let mut admin = postgres::Client::connect(&url, postgres::NoTls).unwrap();
    let mut sql = |text: String| admin.batch_execute(&text).unwrap();
    // As an earlier build left it, with a role that even has CREATE: the tables are the owner's to make.
    sql(format!(
        "DROP TABLE \"{schema}\".run_problems; DROP TABLE \"{schema}\".run_problem_failures;
         DROP TABLE \"{schema}\".run_ways; DROP TABLE \"{schema}\".run_way_signs;
         CREATE ROLE \"{role}\" LOGIN;
         GRANT USAGE, CREATE ON SCHEMA \"{schema}\" TO \"{role}\";
         GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA \"{schema}\" TO \"{role}\";
         GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA \"{schema}\" TO \"{role}\";"
    ));
    let mut config: postgres::Config = url.parse().unwrap();
    config.user(&role);
    let host = match &config.get_hosts()[0] {
        postgres::config::Host::Tcp(h) => h.clone(),
        other => panic!("{other:?}"),
    };
    let (port, db) = (config.get_ports()[0], config.get_dbname().unwrap());
    let as_role = format!("postgres://{role}@{host}:{port}/{db}");
    let open = || PgStore::connect_in_schema(&as_role, &schema, 1).unwrap();
    let keeps_nothing = |s: &PgStore| {
        assert!(!s.keeps_run_ways().unwrap());
        assert!(s.put_run_ways(&ways_of(&id)).is_err());
        assert!(s.get_run_ways(&id, 1).unwrap().is_none());
        let now = failed_run(s);
        assert_eq!(s.count_earlier_runs(&now, 1).unwrap().runs, 1);
        let left = s.earlier_runs_without_ways(&now, 1, 9).unwrap();
        assert_eq!(left[0].run_id, id);
        let gone = s.retention_delete(&[now], 1_000, false).unwrap();
        assert!(gone.error.is_none(), "{:?}", gone.error);
    };
    keeps_nothing(&open());
    // The owner opens it and has the tables; the role sees them and has no right to them.
    drop(PgStore::connect_in_schema(&url, &schema, 1).unwrap());
    keeps_nothing(&open());
    // As granted for a build that had the first two only.
    for (tables, all) in [
        (["run_ways", "run_way_signs"], false),
        (["run_problems", "run_problem_failures"], true),
    ] {
        let [a, b] = tables.map(|t| format!("\"{schema}\".{t}"));
        sql(format!(
            "GRANT SELECT, INSERT, DELETE ON {a}, {b} TO \"{role}\""
        ));
        if !all {
            keeps_nothing(&open());
        }
    }
    let store = open();
    assert!(store.keeps_run_ways().unwrap() && store.put_run_ways(&ways_of(&id)).unwrap());
    drop(store);
    sql(format!(
        "DROP OWNED BY \"{role}\"; DROP ROLE \"{role}\"; DROP SCHEMA \"{schema}\" CASCADE"
    ));
}
