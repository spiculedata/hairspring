//! The ways of a run on SQLite. See [`crate::run_ways`].
use crate::run_ways::*;
use crate::sqlite_tx::write_tx;
use crate::types::{Result, RunState};
use rusqlite::{params, Connection, OptionalExtension, Row};
use std::collections::{BTreeMap, BTreeSet};

const SQL: Sql = Sql { postgres: false };

/// Makes the tables when they are missing. Called when a store is opened, after its schema was brought up to date.
pub(crate) fn create(c: &Connection) -> Result<()> {
    c.execute_batch(&create_sql("INTEGER"))?;
    Ok(c.execute_batch(&crate::problems::create_sql("INTEGER"))?)
}

fn place(r: &Row<'_>) -> rusqlite::Result<RunPlace> {
    Ok(RunPlace {
        run_id: r.get(0)?,
        created_at: r.get(1)?,
        order: r.get(2)?,
    })
}

fn anchor(c: &Connection, run_id: &str) -> Result<Option<Anchor>> {
    let row = c.query_row(&SQL.anchor(), [run_id], |r| {
        Ok(Anchor {
            target: r.get(0)?,
            created_at: r.get(1)?,
            order: r.get(2)?,
        })
    });
    Ok(row.optional()?)
}

/// Replaces what is kept of the run. False, with nothing changed, for a run that is gone or has not ended.
pub(crate) fn put(c: &mut Connection, new: &NewRunWays) -> Result<bool> {
    let tx = write_tx(c)?;
    let sql = "SELECT target, created_at, state FROM runs WHERE id=?";
    let run = tx.query_row(sql, [&new.run_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
        ))
    });
    let Some((target, created_at, state)) = run.optional()? else {
        return Ok(false);
    };
    if !RunState::parse(&state).is_some_and(|s| s.is_terminal()) {
        return Ok(false);
    }
    let before = tx.query_row(&SQL.tries(), params![new.run_id, new.rules], |r| r.get(0));
    let Some(tries) = tries_now(new, before.optional()?) else {
        return Ok(true);
    };
    for table in TABLES {
        tx.execute(
            &format!("DELETE FROM {table} WHERE run_id=?"),
            [&new.run_id],
        )?;
    }
    tx.execute(
        "INSERT INTO run_ways(run_id,rules,whole,answered,reports_lost,tries,summary_json) VALUES (?,?,?,?,?,?,?)",
        params![new.run_id, new.rules, new.whole, new.answered,
            new.reports_lost, tries, new.summary_json],
    )?;
    {
        let mut insert = tx
            .prepare("INSERT INTO run_way_signs(run_id,sign,target,created_at) VALUES (?,?,?,?)")?;
        for sign in &new.signs {
            insert.execute(params![new.run_id, sign, target, created_at])?;
        }
    }
    crate::sqlite_problems::insert(&tx, new, &target, created_at)?;
    tx.commit()?;
    Ok(true)
}

pub(crate) fn summary(c: &Connection, run_id: &str, rules: u32) -> Result<Option<KeptRunWays>> {
    let found = c.query_row(&SQL.summary(), params![run_id, rules], |r| {
        Ok(KeptRunWays {
            summary_json: r.get(0)?,
            tries: r.get(1)?,
        })
    });
    Ok(found.optional()?)
}

pub(crate) fn signs(c: &Connection, run_id: &str, rules: u32) -> Result<BTreeSet<String>> {
    let mut stmt = c.prepare(&SQL.signs())?;
    let rows = stmt.query_map(params![run_id, rules], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn earlier(
    c: &Connection,
    run_id: &str,
    offset: u64,
    limit: u32,
) -> Result<Vec<EarlierRun>> {
    let Some(a) = anchor(c, run_id)? else {
        return Ok(Vec::new());
    };
    let mut stmt = c.prepare(&SQL.earlier(offset, limit))?;
    let rows = stmt.query_map(params![a.target, a.created_at, a.order], |r| {
        let state: String = r.get(1)?;
        Ok(EarlierRun {
            id: r.get(0)?,
            state: RunState::parse(&state).unwrap_or(RunState::Error),
            config_json: r.get(2)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn is_earlier(c: &Connection, run_id: &str, other: &str) -> Result<bool> {
    let Some(a) = anchor(c, run_id)? else {
        return Ok(false);
    };
    let args = params![a.target, a.created_at, a.order, other];
    Ok(c.query_row(&SQL.is_earlier(), args, |r| r.get(0))?)
}

pub(crate) fn count(c: &Connection, run_id: &str, rules: u32) -> Result<EarlierCount> {
    let Some(a) = anchor(c, run_id)? else {
        return Ok(EarlierCount::default());
    };
    let args = params![a.target, a.created_at, a.order];
    let runs: i64 = c.query_row(&SQL.count_all(), args, |r| r.get(0))?;
    let (looked_at, in_part, with_answers, reports_lost): (i64, i64, i64, i64) = c.query_row(
        &SQL.count_looked_at(),
        params![a.target, a.created_at, a.order, rules],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    Ok(EarlierCount {
        runs: runs as u64,
        not_looked_at: (runs - looked_at).max(0) as u64,
        in_part: in_part as u64,
        with_answers: with_answers as u64,
        reports_lost: reports_lost as u64,
    })
}

pub(crate) fn without_ways(
    c: &Connection,
    run_id: &str,
    rules: u32,
    limit: u32,
) -> Result<Vec<RunPlace>> {
    let Some(a) = anchor(c, run_id)? else {
        return Ok(Vec::new());
    };
    let mut stmt = c.prepare(&SQL.without_ways(limit))?;
    let args = params![a.target, a.created_at, a.order, rules];
    let rows = stmt.query_map(args, place)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn first_with_signs(
    c: &Connection,
    run_id: &str,
    rules: u32,
    signs: &[String],
) -> Result<BTreeMap<String, RunPlace>> {
    let mut found = BTreeMap::new();
    let Some(a) = anchor(c, run_id)? else {
        return Ok(found);
    };
    let mut stmt = c.prepare(&SQL.first_with_sign())?;
    for sign in signs {
        let args = params![a.target, a.created_at, a.order, rules, sign];
        let first = stmt.query_row(args, place);
        if let Some(first) = first.optional()? {
            found.insert(sign.clone(), first);
        }
    }
    Ok(found)
}

/// Removes what is kept of runs that are gone.
pub(crate) fn sweep(c: &mut Connection) -> Result<()> {
    let tx = write_tx(c)?;
    for table in TABLES {
        let sql = format!(
            "DELETE FROM {table} WHERE run_id IN ({})",
            SQL.of_gone_runs()
        );
        tx.execute(&sql, [])?;
    }
    Ok(tx.commit()?)
}

/// The steps of SQLite's plan for finding the first run with a sign, for a test that asserts it.
pub(crate) fn explain_first_with_sign(c: &Connection) -> Result<Vec<String>> {
    let mut stmt = c.prepare(&format!("EXPLAIN QUERY PLAN {}", SQL.first_with_sign()))?;
    let steps = stmt.query_map(params!["t", 1, 1, 1, "s"], |r| r.get(3))?;
    Ok(steps.collect::<rusqlite::Result<_>>()?)
}
