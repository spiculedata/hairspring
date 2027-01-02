//! The ways of a run on PostgreSQL. See [`crate::run_ways`].
use crate::run_ways::*;
use crate::types::{Result, RunState};
use postgres::{GenericClient, Row};
use std::collections::{BTreeMap, BTreeSet};

const SQL: Sql = Sql { postgres: true };

/// Whether the tables are there and this role may read and write them. Asked of the system catalogs, which show a table
/// whatever the role may do with it.
pub(crate) fn usable<C: GenericClient>(c: &mut C) -> Result<bool> {
    let may = ["SELECT", "INSERT", "DELETE"]
        .map(|right| format!("has_table_privilege(current_user, c.oid, '{right}')"))
        .join(" AND ");
    let sql = format!(
        "SELECT COUNT(*) FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = current_schema() AND c.relkind = 'r' AND c.relname = ANY($1) AND {may}"
    );
    let found: i64 = c.query_one(&sql, &[&&TABLES[..]])?.get(0);
    Ok(found == TABLES.len() as i64)
}

/// Makes the tables when they are missing and this role owns the others and may create tables. Called when a store is opened,
/// under the lock of the migrations. A role that may not is not refused: it only keeps nothing.
pub(crate) fn create<C: GenericClient>(c: &mut C) -> Result<()> {
    let sql = "SELECT (SELECT COUNT(*) FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
                 WHERE n.nspname = current_schema() AND c.relname = ANY($1)), \
               has_schema_privilege(current_user, current_schema(), 'CREATE') AND EXISTS (SELECT 1 FROM pg_class c \
                 JOIN pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = current_schema() \
                 AND c.relname = 'runs' AND pg_has_role(current_user, c.relowner, 'USAGE'))";
    // Each pair by itself: a build that had the first only may have made it as another role, whose index cannot be made again.
    for (tables, make) in [
        (["run_ways", "run_way_signs"], create_sql("BIGINT")),
        (
            ["run_problems", "run_problem_failures"],
            crate::problems::create_sql("BIGINT"),
        ),
    ] {
        let row = c.query_one(sql, &[&&tables[..]])?;
        let (there, may_create): (i64, bool) = (row.get(0), row.get(1));
        if there < tables.len() as i64 && may_create {
            c.batch_execute(&make)?;
        }
    }
    Ok(())
}

fn place(r: &Row) -> RunPlace {
    RunPlace {
        run_id: r.get(0),
        created_at: r.get(1),
        order: r.get(2),
    }
}

fn anchor<C: GenericClient>(c: &mut C, run_id: &str) -> Result<Option<Anchor>> {
    let row = c.query_opt(&SQL.anchor(), &[&run_id])?;
    Ok(row.map(|r| Anchor {
        target: r.get(0),
        created_at: r.get(1),
        order: r.get(2),
    }))
}

/// Replaces what is kept of the run. False, with nothing changed, for a run that is gone or has not ended. The run row is
/// locked first, so two that write the same run follow each other and a run is not removed in between.
pub(crate) fn put(c: &mut postgres::Client, new: &NewRunWays) -> Result<bool> {
    let mut tx = c.transaction()?;
    let sql = "SELECT target, created_at, state FROM runs WHERE id=$1 FOR NO KEY UPDATE";
    let Some(run) = tx.query_opt(sql, &[&new.run_id])? else {
        return Ok(false);
    };
    let (target, created_at): (String, i64) = (run.get(0), run.get(1));
    let state: String = run.get(2);
    if !RunState::parse(&state).is_some_and(|s| s.is_terminal()) {
        return Ok(false);
    }
    let before = tx.query_opt(&SQL.tries(), &[&new.run_id, &i64::from(new.rules)])?;
    let Some(tries) = tries_now(new, before.map(|r| r.get(0))) else {
        return Ok(true);
    };
    for table in TABLES {
        let sql = format!("DELETE FROM {table} WHERE run_id=$1");
        tx.execute(&sql, &[&new.run_id])?;
    }
    tx.execute(
        "INSERT INTO run_ways(run_id,rules,whole,answered,reports_lost,tries,summary_json) VALUES ($1,$2,$3,$4,$5,$6,$7)",
        &[
            &new.run_id,
            &i64::from(new.rules),
            &i64::from(new.whole),
            &i64::from(new.answered),
            &i64::from(new.reports_lost),
            &tries,
            &new.summary_json,
        ],
    )?;
    let signs: Vec<&str> = new.signs.iter().map(String::as_str).collect();
    tx.execute(
        "INSERT INTO run_way_signs(run_id,sign,target,created_at) SELECT $1, s, $2, $3 FROM UNNEST($4::TEXT[]) AS s",
        &[&new.run_id, &target, &created_at, &signs],
    )?;
    crate::pg_problems::insert(&mut tx, new, &target, created_at)?;
    tx.commit()?;
    Ok(true)
}

pub(crate) fn summary<C: GenericClient>(
    c: &mut C,
    run_id: &str,
    rules: u32,
) -> Result<Option<KeptRunWays>> {
    if !usable(c)? {
        return Ok(None);
    }
    let row = c.query_opt(&SQL.summary(), &[&run_id, &i64::from(rules)])?;
    Ok(row.map(|r| KeptRunWays {
        summary_json: r.get(0),
        tries: r.get::<_, i64>(1) as u32,
    }))
}

pub(crate) fn signs<C: GenericClient>(
    c: &mut C,
    run_id: &str,
    rules: u32,
) -> Result<BTreeSet<String>> {
    if !usable(c)? {
        return Ok(BTreeSet::new());
    }
    let rows = c.query(&SQL.signs(), &[&run_id, &i64::from(rules)])?;
    Ok(rows.iter().map(|r| r.get(0)).collect())
}

pub(crate) fn earlier<C: GenericClient>(
    c: &mut C,
    run_id: &str,
    offset: u64,
    limit: u32,
) -> Result<Vec<EarlierRun>> {
    let Some(a) = anchor(c, run_id)? else {
        return Ok(Vec::new());
    };
    let rows = c.query(
        &SQL.earlier(offset, limit),
        &[&a.target, &a.created_at, &a.order],
    )?;
    Ok(rows
        .iter()
        .map(|r| {
            let state: String = r.get(1);
            EarlierRun {
                id: r.get(0),
                state: RunState::parse(&state).unwrap_or(RunState::Error),
                config_json: r.get(2),
            }
        })
        .collect())
}

pub(crate) fn is_earlier<C: GenericClient>(c: &mut C, run_id: &str, other: &str) -> Result<bool> {
    let Some(a) = anchor(c, run_id)? else {
        return Ok(false);
    };
    let row = c.query_one(
        &SQL.is_earlier(),
        &[&a.target, &a.created_at, &a.order, &other],
    )?;
    Ok(row.get(0))
}

pub(crate) fn count<C: GenericClient>(c: &mut C, run_id: &str, rules: u32) -> Result<EarlierCount> {
    let Some(a) = anchor(c, run_id)? else {
        return Ok(EarlierCount::default());
    };
    let all = c.query_one(&SQL.count_all(), &[&a.target, &a.created_at, &a.order])?;
    let runs: i64 = all.get(0);
    let (looked_at, in_part, with_answers, reports_lost): (i64, i64, i64, i64) = match usable(c)? {
        true => {
            let row = c.query_one(
                &SQL.count_looked_at(),
                &[&a.target, &a.created_at, &a.order, &i64::from(rules)],
            )?;
            (row.get(0), row.get(1), row.get(2), row.get(3))
        }
        false => (0, 0, 0, 0),
    };
    Ok(EarlierCount {
        runs: runs as u64,
        not_looked_at: (runs - looked_at).max(0) as u64,
        in_part: in_part as u64,
        with_answers: with_answers as u64,
        reports_lost: reports_lost as u64,
    })
}

pub(crate) fn without_ways<C: GenericClient>(
    c: &mut C,
    run_id: &str,
    rules: u32,
    limit: u32,
) -> Result<Vec<RunPlace>> {
    let Some(a) = anchor(c, run_id)? else {
        return Ok(Vec::new());
    };
    let rows = match usable(c)? {
        true => c.query(
            &SQL.without_ways(limit),
            &[&a.target, &a.created_at, &a.order, &i64::from(rules)],
        )?,
        false => c.query(&SQL.newest(limit), &[&a.target, &a.created_at, &a.order])?,
    };
    Ok(rows.iter().map(place).collect())
}

pub(crate) fn first_with_signs<C: GenericClient>(
    c: &mut C,
    run_id: &str,
    rules: u32,
    signs: &[String],
) -> Result<BTreeMap<String, RunPlace>> {
    let mut found = BTreeMap::new();
    let (Some(a), true) = (anchor(c, run_id)?, usable(c)?) else {
        return Ok(found);
    };
    let first = c.prepare(&SQL.first_with_sign())?;
    for sign in signs {
        let args: [&(dyn postgres::types::ToSql + Sync); 5] =
            [&a.target, &a.created_at, &a.order, &i64::from(rules), sign];
        if let Some(r) = c.query_opt(&first, &args)? {
            found.insert(sign.clone(), place(&r));
        }
    }
    Ok(found)
}

/// Removes what is kept of runs that are gone.
pub(crate) fn sweep(c: &mut postgres::Client) -> Result<()> {
    if !usable(c)? {
        return Ok(());
    }
    let mut tx = c.transaction()?;
    for table in TABLES {
        let sql = format!(
            "DELETE FROM {table} WHERE run_id IN ({})",
            SQL.of_gone_runs()
        );
        tx.execute(&sql, &[])?;
    }
    Ok(tx.commit()?)
}
