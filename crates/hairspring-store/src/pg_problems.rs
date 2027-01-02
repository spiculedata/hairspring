//! The problems of a target on PostgreSQL. See [`crate::problems`]. A role that may not use the tables has none.
use crate::pg_run_ways::usable;
use crate::problems::*;
use crate::run_ways::{NewRunWays, RunPlace, Sql};
use crate::types::{Result, RunState};
use postgres::types::ToSql;
use postgres::{GenericClient, Row};

const SQL: Sql = Sql { postgres: true };

/// Keeps the problems of a run beside its ways, in the same transaction.
pub(crate) fn insert<C: GenericClient>(
    tx: &mut C,
    new: &NewRunWays,
    target: &str,
    created_at: i64,
) -> Result<()> {
    let row = tx.prepare(&INSERT.replace('?', "$"))?;
    let failure = tx.prepare(&INSERT_FAILURE.replace('?', "$"))?;
    let branch = i64::from(new.from_branch);
    for p in &new.problems {
        let args: [&(dyn ToSql + Sync); 10] = [
            &new.run_id,
            &p.problem,
            &target,
            &created_at,
            &p.name,
            &i64::from(p.told_apart),
            &branch,
            &(p.trials as i64),
            &p.first_seq.map(|s| s as i64),
            &(p.failures.len() as i64),
        ];
        tx.execute(&row, &args)?;
        for id in &p.failures {
            tx.execute(
                &failure,
                &[&new.run_id, &p.problem, id, &target, &created_at],
            )?;
        }
    }
    if new.problems_left_out > 0 {
        let (left, zero, none) = (new.problems_left_out as i64, 0i64, None::<i64>);
        let args: [&(dyn ToSql + Sync); 10] = [
            &new.run_id,
            &"",
            &target,
            &created_at,
            &"",
            &zero,
            &zero,
            &left,
            &none,
            &zero,
        ];
        tx.execute(&row, &args)?;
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

fn count_in(r: &Row, i: usize) -> u64 {
    r.get::<_, i64>(i) as u64
}

/// Runs a query whose values are the version of the rules and then the target, when there is one.
fn ask<C: GenericClient>(
    c: &mut C,
    sql: &str,
    rules: u32,
    target: Option<&str>,
) -> Result<Vec<Row>> {
    let rules = i64::from(rules);
    Ok(match &target {
        Some(target) => c.query(sql, &[&rules, target])?,
        None => c.query(sql, &[&rules])?,
    })
}

/// Reads in one snapshot, so that a run removed meanwhile does not take a row out of the page.
pub(crate) fn list(
    c: &mut postgres::Client,
    target: Option<&str>,
    rules: u32,
    offset: u64,
    limit: u32,
) -> Result<Vec<ProblemRow>> {
    if !usable(c)? {
        return Ok(Vec::new());
    }
    let mut tx = c
        .build_transaction()
        .isolation_level(postgres::IsolationLevel::RepeatableRead)
        .read_only(true)
        .start()?;
    let rows = ask(
        &mut tx,
        &SQL.problems(target.is_some(), offset, limit),
        rules,
        target,
    )?;
    let ends = [
        tx.prepare(&SQL.problem_end(false))?,
        tx.prepare(&SQL.problem_end(true))?,
    ];
    let mut out = Vec::new();
    for r in &rows {
        let (target, problem): (String, String) = (r.get(0), r.get(1));
        let args: [&(dyn ToSql + Sync); 3] = [&i64::from(rules), &target, &problem];
        let (first, last) = (
            tx.query_one(&ends[0], &args)?,
            tx.query_one(&ends[1], &args)?,
        );
        out.push(ProblemRow {
            name: last.get(3),
            first: place(&first),
            last: place(&last),
            runs: count_in(r, 2),
            trials: count_in(r, 3),
            runs_without_trials: count_in(r, 4),
            runs_from_branch: count_in(r, 5),
            failures: count_in(r, 6),
            told_apart: count_in(r, 7) != 0,
            target,
            problem,
        });
    }
    Ok(out)
}

pub(crate) fn runs<C: GenericClient>(
    c: &mut C,
    target: &str,
    problem: &str,
    rules: u32,
    offset: u64,
    limit: u32,
) -> Result<Vec<ProblemRun>> {
    if !usable(c)? {
        return Ok(Vec::new());
    }
    let sql = SQL.problem_runs(offset, limit);
    let rows = c.query(&sql, &[&i64::from(rules), &target, &problem])?;
    let failures = c.prepare(&SQL.failures_of_run())?;
    let mut out = Vec::new();
    for r in &rows {
        let run = place(r);
        let ids = c.query(&failures, &[&run.run_id, &problem])?;
        let state: String = r.get(3);
        out.push(ProblemRun {
            failures: ids.iter().map(|f| f.get(0)).collect(),
            run,
            state: RunState::parse(&state).unwrap_or(RunState::Error),
            from_branch: count_in(r, 4) != 0,
            trials: count_in(r, 5),
            first_seq: r.get::<_, Option<i64>>(6).map(|s| s as u64),
        });
    }
    Ok(out)
}

pub(crate) fn checked_failures<C: GenericClient>(
    c: &mut C,
    target: &str,
    problem: &str,
    rules: u32,
    limit: u32,
) -> Result<Vec<String>> {
    if !usable(c)? {
        return Ok(Vec::new());
    }
    let sql = SQL.checked_failures(limit);
    let rows = c.query(&sql, &[&i64::from(rules), &target, &problem])?;
    Ok(rows.iter().map(|r| r.get(0)).collect())
}

pub(crate) fn without<C: GenericClient>(
    c: &mut C,
    target: Option<&str>,
    rules: u32,
    limit: u32,
) -> Result<Vec<RunPlace>> {
    if !usable(c)? {
        return Ok(Vec::new());
    }
    let sql = SQL.without_problems(target.is_some(), limit);
    Ok(ask(c, &sql, rules, target)?.iter().map(place).collect())
}

pub(crate) fn count<C: GenericClient>(
    c: &mut C,
    target: Option<&str>,
    rules: u32,
) -> Result<ProblemCount> {
    if !usable(c)? {
        return Ok(ProblemCount::default());
    }
    let rows = ask(c, &SQL.count_problem_runs(target.is_some()), rules, target)?;
    let r = &rows[0];
    Ok(ProblemCount {
        runs: count_in(r, 0),
        not_looked_at: count_in(r, 1),
        in_part: count_in(r, 2),
        with_more: count_in(r, 3),
    })
}

pub(crate) fn of_run<C: GenericClient>(
    c: &mut C,
    run_id: &str,
    rules: u32,
) -> Result<(Vec<RunProblem>, u64)> {
    if !usable(c)? {
        return Ok((Vec::new(), 0));
    }
    let rows = c.query(&SQL.of_run(), &[&i64::from(rules), &run_id])?;
    let failures = c.prepare(&SQL.failures_of_run())?;
    let mut out = Vec::new();
    for r in &rows {
        let problem: String = r.get(0);
        let ids = c.query(&failures, &[&run_id, &problem])?;
        out.push(RunProblem {
            failures: ids.iter().map(|f| f.get(0)).collect(),
            problem,
            name: r.get(1),
            told_apart: count_in(r, 2) != 0,
            trials: count_in(r, 3),
            first_seq: r.get::<_, Option<i64>>(4).map(|s| s as u64),
        });
    }
    Ok(without_the_rest(out))
}
