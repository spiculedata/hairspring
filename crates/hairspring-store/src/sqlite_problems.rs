//! The problems of a target on SQLite. See [`crate::problems`].
use crate::problems::*;
use crate::run_ways::{NewRunWays, RunPlace, Sql};
use crate::types::{Result, RunState};
use rusqlite::{params, params_from_iter, types::Value, Connection, Row, Transaction};

const SQL: Sql = Sql { postgres: false };

/// Keeps the problems of a run beside its ways, in the same transaction.
pub(crate) fn insert(
    tx: &Transaction<'_>,
    new: &NewRunWays,
    target: &str,
    created_at: i64,
) -> Result<()> {
    let mut row = tx.prepare(INSERT)?;
    let mut failure = tx.prepare(INSERT_FAILURE)?;
    for p in &new.problems {
        row.execute(params![
            new.run_id,
            p.problem,
            target,
            created_at,
            p.name,
            p.told_apart,
            new.from_branch,
            p.trials as i64,
            p.first_seq.map(|s| s as i64),
            p.failures.len() as i64
        ])?;
        for id in &p.failures {
            failure.execute(params![new.run_id, p.problem, id, target, created_at])?;
        }
    }
    if new.problems_left_out > 0 {
        let left = new.problems_left_out as i64;
        let none: Option<i64> = None;
        row.execute(params![
            new.run_id, "", target, created_at, "", 0, 0, left, none, 0
        ])?;
    }
    Ok(())
}

fn place(r: &Row<'_>) -> rusqlite::Result<RunPlace> {
    Ok(RunPlace {
        run_id: r.get(0)?,
        created_at: r.get(1)?,
        order: r.get(2)?,
    })
}

/// The version of the rules and then the target, when there is one.
fn asked(rules: u32, target: Option<&str>) -> Vec<Value> {
    let target = target.map(|t| Value::from(t.to_string()));
    std::iter::once(Value::from(i64::from(rules)))
        .chain(target)
        .collect()
}

pub(crate) fn list(
    c: &Connection,
    target: Option<&str>,
    rules: u32,
    offset: u64,
    limit: u32,
) -> Result<Vec<ProblemRow>> {
    let mut page = c.prepare(&SQL.problems(target.is_some(), offset, limit))?;
    let mut ends = [
        c.prepare(&SQL.problem_end(false))?,
        c.prepare(&SQL.problem_end(true))?,
    ];
    let mut rows = page.query(params_from_iter(asked(rules, target)))?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let (target, problem): (String, String) = (r.get(0)?, r.get(1)?);
        let count = |i: usize| -> rusqlite::Result<u64> { Ok(r.get::<_, i64>(i)? as u64) };
        let mut end = |i: usize| {
            ends[i].query_row(params![rules, target, problem], |e| {
                Ok((place(e)?, e.get::<_, String>(3)?))
            })
        };
        let ((first, _), (last, name)) = (end(0)?, end(1)?);
        out.push(ProblemRow {
            name,
            first,
            last,
            runs: count(2)?,
            trials: count(3)?,
            runs_without_trials: count(4)?,
            runs_from_branch: count(5)?,
            failures: count(6)?,
            told_apart: r.get(7)?,
            target,
            problem,
        });
    }
    Ok(out)
}

pub(crate) fn runs(
    c: &Connection,
    target: &str,
    problem: &str,
    rules: u32,
    offset: u64,
    limit: u32,
) -> Result<Vec<ProblemRun>> {
    let mut page = c.prepare(&SQL.problem_runs(offset, limit))?;
    let mut failures = c.prepare(&SQL.failures_of_run())?;
    let mut rows = page.query(params![rules, target, problem])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let run = place(r)?;
        let ids = failures.query_map(params![run.run_id, problem], |f| f.get(0))?;
        let state: String = r.get(3)?;
        out.push(ProblemRun {
            failures: ids.collect::<rusqlite::Result<_>>()?,
            run,
            state: RunState::parse(&state).unwrap_or(RunState::Error),
            from_branch: r.get(4)?,
            trials: r.get::<_, i64>(5)? as u64,
            first_seq: r.get::<_, Option<i64>>(6)?.map(|s| s as u64),
        });
    }
    Ok(out)
}

pub(crate) fn checked_failures(
    c: &Connection,
    target: &str,
    problem: &str,
    rules: u32,
    limit: u32,
) -> Result<Vec<String>> {
    let mut stmt = c.prepare(&SQL.checked_failures(limit))?;
    let ids = stmt.query_map(params![rules, target, problem], |r| r.get(0))?;
    Ok(ids.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn without(
    c: &Connection,
    target: Option<&str>,
    rules: u32,
    limit: u32,
) -> Result<Vec<RunPlace>> {
    let mut stmt = c.prepare(&SQL.without_problems(target.is_some(), limit))?;
    let rows = stmt.query_map(params_from_iter(asked(rules, target)), place)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn count(c: &Connection, target: Option<&str>, rules: u32) -> Result<ProblemCount> {
    let sql = SQL.count_problem_runs(target.is_some());
    Ok(
        c.query_row(&sql, params_from_iter(asked(rules, target)), |r| {
            let count = |i: usize| -> rusqlite::Result<u64> { Ok(r.get::<_, i64>(i)? as u64) };
            Ok(ProblemCount {
                runs: count(0)?,
                not_looked_at: count(1)?,
                in_part: count(2)?,
                with_more: count(3)?,
            })
        })?,
    )
}

pub(crate) fn of_run(c: &Connection, run_id: &str, rules: u32) -> Result<(Vec<RunProblem>, u64)> {
    let mut failures = c.prepare(&SQL.failures_of_run())?;
    let mut stmt = c.prepare(&SQL.of_run())?;
    let rows = stmt.query_map(params![rules, run_id], |r| {
        let problem: String = r.get(0)?;
        let ids = failures.query_map(params![run_id, problem], |f| f.get(0))?;
        Ok(RunProblem {
            failures: ids.collect::<rusqlite::Result<_>>()?,
            problem,
            name: r.get(1)?,
            told_apart: r.get(2)?,
            trials: r.get::<_, i64>(3)? as u64,
            first_seq: r.get::<_, Option<i64>>(4)?.map(|s| s as u64),
        })
    })?;
    Ok(without_the_rest(rows.collect::<rusqlite::Result<_>>()?))
}
