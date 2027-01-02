//! PostgreSQL implementation of [`Store`] for multi-worker deployments.
//!
//! Connections are plain TCP (`NoTls`): run Postgres on a private network or behind a TLS proxy.
//! Leasing uses `FOR UPDATE SKIP LOCKED`, so any number of workers can pull jobs concurrently.
use crate::checks::{CheckRecord, ConfirmationOutcome, NewConfirmation};
use crate::digest_allowance::DigestUse;
use crate::experiments::{ExperimentRecord, NewExperiment};
use crate::lineage::*;
use crate::pg_checks as checks;
use crate::pg_experiments;
use crate::pg_explorer as explorer;
use crate::pg_lineage as lineage;
use crate::pg_problems;
use crate::pg_run_end as run_end;
use crate::pg_run_inputs;
use crate::pg_run_ways;
use crate::pg_schema;
use crate::pg_tree_query as query;
use crate::pg_trials as trials;
use crate::problems::{ProblemCount, ProblemRow, ProblemRun, RunProblem};
use crate::run_inputs::{NewRunInputs, RunInputsOutcome, RunInputsRecord};
use crate::run_mode::mode_of_config;
use crate::run_ways::{EarlierCount, EarlierRun, KeptRunWays, NewRunWays, RunPlace};
use crate::trials::*;
use crate::types::*;
use crate::{new_id, sha256_hex, FailureFilter, RunFilter, Store, MAX_JOB_ATTEMPTS};
use postgres::{Client, Config, NoTls, Row};
use r2d2_postgres::{r2d2, PostgresConnectionManager};
use std::collections::{BTreeMap, BTreeSet};

type Pool = r2d2::Pool<PostgresConnectionManager<NoTls>>;

/// Serialises migrations across processes starting at the same time.
pub(crate) const MIGRATION_LOCK: i64 = 727_274;
const MAX_SCHEMA_NAME: usize = 63;

impl From<postgres::Error> for StoreError {
    /// An error the database raised carries its message and SQLSTATE (a deadlock is 40P01, a foreign key violation
    /// 23503), not only "db error". The detail and hint are left out: they can quote row values.
    fn from(e: postgres::Error) -> Self {
        match e.as_db_error() {
            Some(db) => StoreError::Backend(format!(
                "{e}: {} (SQLSTATE {})",
                db.message(),
                db.code().code()
            )),
            None => StoreError::Backend(e.to_string()),
        }
    }
}

impl From<r2d2::Error> for StoreError {
    fn from(e: r2d2::Error) -> Self {
        StoreError::Backend(format!("connection pool: {e}"))
    }
}

pub struct PgStore {
    pool: Pool,
    /// How subtree queries are answered; the store's own rule unless a caller changes it.
    query_rule: std::sync::Mutex<TreeQueryRule>,
}

/// Creates the schema when it does not exist. The caller holds the migration lock and has validated the name.
fn ensure_schema(admin: &mut postgres::Client, schema: &str) -> Result<()> {
    let exists: bool = admin
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM pg_namespace WHERE nspname = $1)",
            &[&schema],
        )?
        .get(0);
    if !exists {
        admin.batch_execute(&format!("CREATE SCHEMA \"{schema}\""))?;
    }
    Ok(())
}

pub(crate) fn valid_schema(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_SCHEMA_NAME
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub(crate) fn run_from_row(r: &Row) -> RunRecord {
    let state: String = r.get("state");
    RunRecord {
        id: r.get("id"),
        target: r.get("target"),
        backend: r.get("backend"),
        state: RunState::parse(&state).unwrap_or(RunState::Error),
        seed: r.get::<_, i64>("seed") as u64,
        config_json: r.get("config_json"),
        created_at: r.get("created_at"),
        started_at: r.get("started_at"),
        finished_at: r.get("finished_at"),
        steps: r.get::<_, i64>("steps") as u64,
        trials: r.get::<_, i64>("trials") as u64,
        error: r.get("error"),
        inconclusive: r.get::<_, i64>("inconclusive") as u64,
        distinct_schedules: r.get::<_, i64>("distinct_schedules") as u64,
        work: r.get::<_, i64>("work") as u64,
        mode: r.get("mode"),
        stopped_at_first_failure: r.get("stopped_at_first_failure"),
        property_summary_json: r.get("property_summary_json"),
        catalog_size: r.get::<_, i64>("catalog_size") as u64,
        ingest_incomplete: r.get("ingest_incomplete"),
        ingest_attempt: r.get::<_, i64>("ingest_attempt") as u64,
        build_id: r.get("build_id"),
    }
}

pub(crate) fn failure_from_row(r: &Row) -> FailureRecord {
    FailureRecord {
        id: r.get("id"),
        run_id: r.get("run_id"),
        target: r.get("target"),
        message: r.get("message"),
        original_len: r.get::<_, i64>("original_len") as usize,
        shrunk_len: r.get::<_, i64>("shrunk_len") as usize,
        bundle_hash: r.get("bundle_hash"),
        steps_json: r.get("steps_json"),
        created_at: r.get("created_at"),
    }
}

fn job_from_row(r: &Row) -> Job {
    let status: String = r.get("status");
    Job {
        id: r.get("id"),
        run_id: r.get("run_id"),
        kind: r.get("kind"),
        payload_json: r.get("payload_json"),
        status: JobStatus::parse(&status).unwrap_or(JobStatus::Failed),
        lease_owner: r.get("lease_owner"),
        lease_until: r.get("lease_until"),
        attempts: r.get::<_, i32>("attempts") as u32,
        last_error: r.get("last_error"),
        created_at: r.get("created_at"),
    }
}

impl PgStore {
    /// Connects to the `public` schema.
    pub fn connect(url: &str, pool_size: u32) -> Result<PgStore> {
        PgStore::connect_in_schema(url, "public", pool_size)
    }

    /// Connects, creating `schema` if needed and migrating it. The schema name is validated and quoted.
    pub fn connect_in_schema(url: &str, schema: &str, pool_size: u32) -> Result<PgStore> {
        if !valid_schema(schema) {
            return Err(StoreError::Backend("invalid schema name".to_string()));
        }
        // Parse errors are reported without echoing the URL (it contains the password).
        let mut cfg: Config = url
            .parse()
            .map_err(|_| StoreError::Backend("invalid database URL".to_string()))?;
        {
            let mut admin = cfg.connect(NoTls)?;
            // `CREATE SCHEMA IF NOT EXISTS` itself races when several processes start together. It is also DDL,
            // which needs a right a role that only uses an existing schema does not have, so it runs only when the
            // schema is missing.
            admin.execute("SELECT pg_advisory_lock($1)", &[&MIGRATION_LOCK])?;
            let created = ensure_schema(&mut admin, schema);
            admin.execute("SELECT pg_advisory_unlock($1)", &[&MIGRATION_LOCK])?;
            created?;
        }
        cfg.options(&format!("-c search_path=\"{schema}\""));
        let pool = r2d2::Pool::builder()
            .max_size(pool_size.max(1))
            .build(PostgresConnectionManager::new(cfg, NoTls))?;
        let store = PgStore {
            pool,
            query_rule: std::sync::Mutex::new(TreeQueryRule::StoreDefault),
        };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&self) -> Result<()> {
        let mut c = self.pool.get()?;
        let mut tx = c.transaction()?;
        // Transaction-scoped: released on commit or rollback, even if this connection dies mid-way.
        tx.execute("SELECT pg_advisory_xact_lock($1)", &[&MIGRATION_LOCK])?;
        pg_schema::migrate(&mut tx)?;
        pg_run_ways::create(&mut tx)?;
        tx.commit()?;
        Ok(())
    }

    /// Leases the oldest runnable job, of `only_run` when that is given and of any run otherwise.
    fn lease_oldest_job(
        &self,
        only_run: Option<&str>,
        worker_id: &str,
        lease_secs: u64,
        now: i64,
    ) -> Result<Option<Job>> {
        let mut c = self.client()?;
        let mut tx = c.transaction()?;
        let max_attempts = MAX_JOB_ATTEMPTS as i32;
        // SKIP LOCKED: concurrent workers each get a different job instead of queueing behind one another.
        let Some(row) = tx.query_opt(
            "SELECT id FROM jobs WHERE (status='queued' OR (status='running' AND lease_until < $1)) AND attempts < $2
             AND ($3::text IS NULL OR run_id = $3) ORDER BY created_at, seq LIMIT 1 FOR UPDATE SKIP LOCKED",
            &[&now, &max_attempts, &only_run],
        )?
        else {
            tx.commit()?;
            return Ok(None);
        };
        let id: String = row.get(0);
        let until = now.saturating_add((lease_secs as i64).saturating_mul(1000));
        let job = tx.query_one(
            "UPDATE jobs SET status='running', lease_owner=$1, lease_until=$2, attempts=attempts+1 WHERE id=$3 RETURNING *",
            &[&worker_id, &until, &id],
        )?;
        tx.commit()?;
        Ok(Some(job_from_row(&job)))
    }

    fn client(&self) -> Result<r2d2::PooledConnection<PostgresConnectionManager<NoTls>>> {
        Ok(self.pool.get()?)
    }

    fn rule(&self) -> TreeQueryRule {
        *self.query_rule.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The plan PostgreSQL chooses for a tree query in one form, one line per step, planned with real bound values
    /// for the given node. For tests that assert the plan; not part of the supported interface.
    #[doc(hidden)]
    pub fn explain_tree_query(
        &self,
        query: TreeQuery,
        form: TreeQueryForm,
        tree_id: &str,
        node: u64,
    ) -> Result<Vec<String>> {
        query::explain(&mut *self.client()?, query, form, tree_id, node)
    }

    /// The plan PostgreSQL chooses for [`Store::list_failures_page`] with this filter, one line per step, planned with
    /// the real bound values and not run. For tests that assert the plan; not part of the supported interface.
    #[doc(hidden)]
    pub fn explain_failures_page(
        &self,
        filter: &FailureFilter,
        offset: u64,
        limit: u32,
    ) -> Result<Vec<String>> {
        crate::pg_listing::explain_failures(&mut *self.client()?, filter, offset, limit)
    }

    /// The form the current rule gives subtree queries on this tree. For tests; not a supported interface.
    #[doc(hidden)]
    pub fn tree_query_form(&self, tree_id: &str) -> Result<TreeQueryForm> {
        let tree = lineage::get_tree(&mut *self.client()?, tree_id)?
            .ok_or_else(|| StoreError::NotFound(format!("tree {tree_id}")))?;
        Ok(query::form_for(self.rule(), tree.node_count))
    }
}

fn expect_changed(changed: u64, what: &str, id: &str) -> Result<()> {
    if changed == 0 {
        Err(StoreError::NotFound(format!("{what} {id}")))
    } else {
        Ok(())
    }
}

fn query_all<T>(
    c: &mut Client,
    sql: &str,
    params: &[&(dyn postgres::types::ToSql + Sync)],
    map: fn(&Row) -> T,
) -> Result<Vec<T>> {
    Ok(c.query(sql, params)?.iter().map(map).collect())
}

impl Store for PgStore {
    fn create_run(&self, new: &NewRun, now: i64) -> Result<RunRecord> {
        let id = new_id("run");
        let mut c = self.client()?;
        let row = c.query_one(
            "INSERT INTO runs(id,target,backend,state,seed,config_json,created_at,mode) VALUES ($1,$2,$3,$4,$5,$6,$7,$8) RETURNING *",
            &[&id, &new.target, &new.backend, &RunState::Queued.as_str(), &(new.seed as i64), &new.config_json, &now, &mode_of_config(&new.config_json)],
        )?;
        Ok(run_from_row(&row))
    }

    fn get_run(&self, id: &str) -> Result<Option<RunRecord>> {
        Ok(self
            .client()?
            .query_opt("SELECT * FROM runs WHERE id=$1", &[&id])?
            .map(|r| run_from_row(&r)))
    }

    fn list_runs(&self, limit: u32) -> Result<Vec<RunRecord>> {
        query_all(
            &mut *self.client()?,
            "SELECT * FROM runs ORDER BY created_at DESC, seq DESC LIMIT $1",
            &[&i64::from(limit)],
            run_from_row,
        )
    }

    fn list_runs_page(
        &self,
        filter: &RunFilter,
        offset: u64,
        limit: u32,
    ) -> Result<Vec<RunRecord>> {
        crate::pg_listing::list_runs(&mut *self.client()?, filter, offset, limit)
    }

    fn search(&self, q: &crate::SearchQuery) -> Result<crate::SearchHits> {
        crate::pg_search::run(&mut *self.client()?, q)
    }

    fn mark_running(&self, id: &str, now: i64) -> Result<()> {
        let n = self.client()?.execute(
            "UPDATE runs SET state=$1, started_at=COALESCE(started_at,$2) WHERE id=$3 AND state IN ('queued','running')",
            &[&RunState::Running.as_str(), &now, &id],
        )?;
        expect_changed(n, "run", id)
    }

    fn update_progress(&self, id: &str, steps: u64, trials: u64) -> Result<()> {
        let n = self.client()?.execute(
            "UPDATE runs SET steps=$1, trials=$2 WHERE id=$3 AND state IN ('queued','running')",
            &[&(steps as i64), &(trials as i64), &id],
        )?;
        if n == 0 && self.get_run(id)?.is_none() {
            return Err(StoreError::NotFound(format!("run {id}")));
        }
        Ok(())
    }

    fn finish_run(
        &self,
        id: &str,
        state: RunState,
        steps: u64,
        trials: u64,
        error: Option<&str>,
        now: i64,
    ) -> Result<bool> {
        let mut c = self.client()?;
        let n = c.execute(
            "UPDATE runs SET state=$1, steps=$2, trials=$3, error=$4, finished_at=$5 WHERE id=$6 AND state IN ('queued','running')",
            &[&state.as_str(), &(steps as i64), &(trials as i64), &error, &now, &id],
        )?;
        if n == 0
            && c.query_opt("SELECT 1 FROM runs WHERE id=$1", &[&id])?
                .is_none()
        {
            return Err(StoreError::NotFound(format!("run {id}")));
        }
        Ok(n > 0)
    }

    fn cancel_run(&self, id: &str, now: i64) -> Result<bool> {
        run_end::cancel(&mut *self.client()?, id, None, now)
    }

    fn cancel_run_with_event(&self, id: &str, event: &NewEvent<'_>, now: i64) -> Result<bool> {
        run_end::cancel(&mut *self.client()?, id, Some(event), now)
    }

    fn finish_run_as_error(
        &self,
        id: &str,
        reason: &str,
        event: &NewEvent<'_>,
        now: i64,
    ) -> Result<bool> {
        run_end::finish_as_error(&mut *self.client()?, id, reason, event, now)
    }

    fn add_failure(&self, new: &NewFailure, now: i64) -> Result<FailureRecord> {
        let id = new_id("fail");
        let row = self.client()?.query_one(
            "INSERT INTO failures(id,run_id,target,message,original_len,shrunk_len,bundle_hash,steps_json,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) RETURNING *",
            &[&id, &new.run_id, &new.target, &new.message, &(new.original_len as i64), &(new.shrunk_len as i64), &new.bundle_hash, &new.steps_json, &now],
        )?;
        Ok(failure_from_row(&row))
    }

    fn keep_failure(
        &self,
        job_id: &str,
        worker_id: &str,
        new: &NewFailure,
        now: i64,
    ) -> Result<KeepOutcome> {
        crate::pg_failures::keep(&mut *self.client()?, job_id, worker_id, new, now)
    }

    fn get_failure(&self, id: &str) -> Result<Option<FailureRecord>> {
        Ok(self
            .client()?
            .query_opt("SELECT * FROM failures WHERE id=$1", &[&id])?
            .map(|r| failure_from_row(&r)))
    }

    fn list_failures(&self, run_id: &str) -> Result<Vec<FailureRecord>> {
        query_all(
            &mut *self.client()?,
            "SELECT * FROM failures WHERE run_id=$1 ORDER BY created_at, seq",
            &[&run_id],
            failure_from_row,
        )
    }

    fn list_recent_failures(&self, limit: u32) -> Result<Vec<FailureRecord>> {
        query_all(
            &mut *self.client()?,
            "SELECT * FROM failures ORDER BY created_at DESC, seq DESC LIMIT $1",
            &[&i64::from(limit)],
            failure_from_row,
        )
    }

    fn list_failures_page(
        &self,
        filter: &FailureFilter,
        offset: u64,
        limit: u32,
    ) -> Result<Vec<FailureRecord>> {
        crate::pg_listing::list_failures(&mut *self.client()?, filter, offset, limit)
    }

    fn retention_scan(&self, cutoff_ms: i64) -> Result<Vec<crate::RetentionCandidate>> {
        crate::pg_retention::scan(&mut *self.client()?, cutoff_ms)
    }

    fn retention_lock(&self) -> Result<Option<crate::RetentionLock>> {
        crate::pg_retention::try_lock(self.client()?)
    }

    fn retention_delete(
        &self,
        run_ids: &[String],
        cutoff_ms: i64,
        dry_run: bool,
    ) -> Result<crate::RetentionReport> {
        crate::pg_retention::delete(&mut *self.client()?, run_ids, cutoff_ms, dry_run)
    }

    fn put_blob(&self, data: &[u8]) -> Result<String> {
        let hash = sha256_hex(data);
        self.client()?.execute(
            "INSERT INTO blobs(hash,data) VALUES ($1,$2) ON CONFLICT DO NOTHING",
            &[&hash, &data],
        )?;
        Ok(hash)
    }

    fn get_blob(&self, hash: &str) -> Result<Option<Vec<u8>>> {
        Ok(self
            .client()?
            .query_opt("SELECT data FROM blobs WHERE hash=$1", &[&hash])?
            .map(|r| r.get(0)))
    }

    fn enqueue_job(&self, run_id: &str, kind: &str, payload_json: &str, now: i64) -> Result<Job> {
        let id = new_id("job");
        let row = self.client()?.query_one(
            "INSERT INTO jobs(id,run_id,kind,payload_json,status,created_at) VALUES ($1,$2,$3,$4,$5,$6) RETURNING *",
            &[&id, &run_id, &kind, &payload_json, &JobStatus::Queued.as_str(), &now],
        )?;
        Ok(job_from_row(&row))
    }

    fn get_job(&self, id: &str) -> Result<Option<Job>> {
        Ok(self
            .client()?
            .query_opt("SELECT * FROM jobs WHERE id=$1", &[&id])?
            .map(|r| job_from_row(&r)))
    }

    fn lease_job(&self, worker_id: &str, lease_secs: u64, now: i64) -> Result<Option<Job>> {
        self.lease_oldest_job(None, worker_id, lease_secs, now)
    }

    fn lease_run_job(
        &self,
        run_id: &str,
        worker_id: &str,
        lease_secs: u64,
        now: i64,
    ) -> Result<Option<Job>> {
        self.lease_oldest_job(Some(run_id), worker_id, lease_secs, now)
    }

    fn heartbeat_job(&self, id: &str, worker_id: &str, lease_secs: u64, now: i64) -> Result<bool> {
        let until = now.saturating_add((lease_secs as i64).saturating_mul(1000));
        let n = self.client()?.execute(
            "UPDATE jobs SET lease_until=$1 WHERE id=$2 AND status='running' AND lease_owner=$3",
            &[&until, &id, &worker_id],
        )?;
        Ok(n > 0)
    }

    fn complete_job(&self, id: &str, worker_id: &str) -> Result<bool> {
        let n = self.client()?.execute("UPDATE jobs SET status='done', lease_until=NULL WHERE id=$1 AND status='running' AND lease_owner=$2", &[&id, &worker_id])?;
        Ok(n > 0)
    }

    fn fail_expired_jobs(&self, now: i64) -> Result<Vec<ExpiredJob>> {
        let rows = self.client()?.query(
            "UPDATE jobs SET status='failed', lease_until=NULL, last_error=COALESCE(last_error,'lease expired too many times')
             WHERE status='running' AND lease_until < $1 AND attempts >= $2 RETURNING id, run_id",
            &[&now, &(MAX_JOB_ATTEMPTS as i32)],
        )?;
        Ok(rows
            .iter()
            .map(|r| ExpiredJob {
                job_id: r.get(0),
                run_id: r.get(1),
            })
            .collect())
    }

    fn finish_job(
        &self,
        id: &str,
        worker_id: &str,
        result: &JobResult,
        now: i64,
    ) -> Result<FinishOutcome> {
        let mut c = self.client()?;
        let mut tx = c.transaction()?;
        let Some(job) = tx.query_opt(
            "SELECT run_id, status, lease_owner, attempts FROM jobs WHERE id=$1 FOR UPDATE",
            &[&id],
        )?
        else {
            return Ok(FinishOutcome::NotLeased);
        };
        let (run_id, status, owner, attempts): (String, String, Option<String>, i32) =
            (job.get(0), job.get(1), job.get(2), job.get(3));
        if status != JobStatus::Running.as_str() || owner.as_deref() != Some(worker_id) {
            return Ok(FinishOutcome::NotLeased);
        }
        let run_state: Option<String> = tx
            .query_opt("SELECT state FROM runs WHERE id=$1 FOR UPDATE", &[&run_id])?
            .map(|r| r.get(0));
        let open = run_state
            .as_deref()
            .and_then(RunState::parse)
            .is_some_and(|s| !s.is_terminal());
        if open {
            for f in result.failure.iter().chain(&result.more_failures) {
                crate::pg_failures::insert_once(&mut tx, &run_id, f, now)?;
            }
            tx.execute(
                "UPDATE runs SET state=$1, steps=$2, trials=$3, error=$4, finished_at=$5 WHERE id=$6",
                &[&result.state.as_str(), &(result.steps as i64), &(result.trials as i64), &result.error, &now, &run_id],
            )?;
            trials::discard_earlier_attempts(&mut tx, &run_id, i64::from(attempts))?;
            trials::write_run_stats(&mut tx, &run_id, &result.stats)?;
            tx.execute(
                "INSERT INTO events(run_id,ts,kind,payload_json) VALUES ($1,$2,'finished',$3)",
                &[&run_id, &now, &result.event_payload_json],
            )?;
        }
        tx.execute(
            "UPDATE jobs SET status='done', lease_until=NULL WHERE id=$1",
            &[&id],
        )?;
        tx.commit()?;
        Ok(if open {
            FinishOutcome::Applied
        } else {
            FinishOutcome::RunAlreadyFinal
        })
    }

    fn queued_job_count(&self) -> Result<u64> {
        Ok(self
            .client()?
            .query_one("SELECT COUNT(*) FROM jobs WHERE status='queued'", &[])?
            .get::<_, i64>(0) as u64)
    }

    fn leased_jobs(&self, now: i64, limit: u32) -> Result<Vec<LiveLease>> {
        let rows = self.client()?.query(
            "SELECT run_id, kind, lease_owner, lease_until, attempts FROM jobs WHERE status='running' AND lease_owner IS NOT NULL AND lease_until >= $1 ORDER BY created_at, seq LIMIT $2",
            &[&now, &i64::from(limit)],
        )?;
        Ok(rows
            .iter()
            .map(|r| LiveLease {
                run_id: r.get("run_id"),
                kind: r.get("kind"),
                lease_owner: r.get("lease_owner"),
                lease_until: r.get("lease_until"),
                attempts: r.get::<_, i32>("attempts") as u32,
            })
            .collect())
    }

    fn leased_job_count(&self, now: i64) -> Result<u64> {
        Ok(self
            .client()?
            .query_one(
                "SELECT COUNT(*) FROM jobs WHERE status='running' AND lease_owner IS NOT NULL AND lease_until >= $1",
                &[&now],
            )?
            .get::<_, i64>(0) as u64)
    }

    fn fail_job(&self, id: &str, worker_id: &str, error: &str, _now: i64) -> Result<bool> {
        let n = self.client()?.execute(
            "UPDATE jobs SET last_error=$1, lease_until=NULL, status = CASE WHEN attempts >= $2 THEN 'failed' ELSE 'queued' END
             WHERE id=$3 AND status='running' AND lease_owner=$4",
            &[&error, &(MAX_JOB_ATTEMPTS as i32), &id, &worker_id],
        )?;
        Ok(n > 0)
    }

    fn add_event(&self, run_id: &str, kind: &str, payload_json: &str, now: i64) -> Result<i64> {
        Ok(self
            .client()?
            .query_one(
                "INSERT INTO events(run_id,ts,kind,payload_json) VALUES ($1,$2,$3,$4) RETURNING id",
                &[&run_id, &now, &kind, &payload_json],
            )?
            .get(0))
    }

    fn list_events(&self, run_id: &str, after_id: i64, limit: u32) -> Result<Vec<EventRecord>> {
        let rows = self.client()?.query("SELECT id,run_id,ts,kind,payload_json FROM events WHERE run_id=$1 AND id>$2 ORDER BY id LIMIT $3", &[&run_id, &after_id, &i64::from(limit)])?;
        Ok(rows
            .iter()
            .map(|r| EventRecord {
                id: r.get(0),
                run_id: r.get(1),
                ts: r.get(2),
                kind: r.get(3),
                payload_json: r.get(4),
            })
            .collect())
    }

    fn last_event_payload(&self, run_id: &str, kind: &str) -> Result<Option<String>> {
        let row = self.client()?.query_opt(
            "SELECT payload_json FROM events WHERE run_id=$1 AND kind=$2 ORDER BY id DESC LIMIT 1",
            &[&run_id, &kind],
        )?;
        Ok(row.map(|r| r.get(0)))
    }

    fn ingest_trials(
        &self,
        job_id: &str,
        worker_id: &str,
        worker_trusted: bool,
        batch: &TrialBatch,
        _now: i64,
    ) -> Result<IngestOutcome> {
        trials::ingest(
            &mut *self.client()?,
            job_id,
            worker_id,
            worker_trusted,
            batch,
        )
    }

    fn count_trials(&self, run_id: &str) -> Result<u64> {
        trials::count_trials(&mut *self.client()?, run_id)
    }

    fn count_trials_with(&self, run_id: &str, verdict: TrialVerdict) -> Result<u64> {
        let row = self.client()?.query_one(
            "SELECT COUNT(*) FROM trials WHERE run_id=$1 AND verdict=$2",
            &[&run_id, &verdict.as_str()],
        )?;
        Ok(row.get::<_, i64>(0) as u64)
    }

    fn trials_with_reason_start(&self, run_id: &str, start: &str) -> Result<Vec<u64>> {
        trials::trials_with_reason_start(&mut *self.client()?, run_id, start)
    }

    fn get_trial(&self, run_id: &str, seq: u64) -> Result<Option<TrialRecord>> {
        trials::get_trial(&mut *self.client()?, run_id, seq)
    }

    fn list_trials(
        &self,
        run_id: &str,
        after_seq: Option<u64>,
        limit: u32,
    ) -> Result<Vec<TrialRecord>> {
        trials::list_trials(&mut *self.client()?, run_id, after_seq, limit)
    }

    fn list_trial_digests(
        &self,
        run_id: &str,
        after_seq: Option<u64>,
        limit: u32,
    ) -> Result<Vec<TrialDigestRow>> {
        trials::list_trial_digests(&mut *self.client()?, run_id, after_seq, limit)
    }

    fn list_trial_strip_rows(
        &self,
        run_id: &str,
        after_seq: Option<u64>,
        limit: u32,
    ) -> Result<Vec<TrialStripRow>> {
        trials::list_trial_strip_rows(&mut *self.client()?, run_id, after_seq, limit)
    }

    fn list_trial_output_rows(
        &self,
        run_id: &str,
        after_seq: Option<u64>,
        limit: u32,
    ) -> Result<Vec<TrialOutputRow>> {
        crate::pg_output_rows::list(&mut *self.client()?, run_id, after_seq, limit)
    }

    fn get_catalog(&self, run_id: &str) -> Result<Vec<CatalogRowRecord>> {
        trials::get_catalog(&mut *self.client()?, run_id)
    }

    fn list_run_properties(&self, run_id: &str) -> Result<Vec<RunPropertyRow>> {
        trials::list_run_properties(&mut *self.client()?, run_id)
    }

    fn run_contributors(&self, run_id: &str) -> Result<Vec<Contributor>> {
        trials::run_contributors(&mut *self.client()?, run_id)
    }

    fn add_confirmation_keeping(
        &self,
        new: &NewConfirmation,
        keep: &[String],
        now: i64,
    ) -> Result<ConfirmationOutcome> {
        checks::add(&mut *self.client()?, new, keep, now)
    }

    fn list_failure_checks(&self, failure_id: &str) -> Result<Vec<CheckRecord>> {
        checks::list(&mut *self.client()?, failure_id)
    }

    fn list_checks_of_failures(
        &self,
        failure_ids: &[&str],
    ) -> Result<BTreeMap<String, Vec<CheckRecord>>> {
        checks::list_many(&mut *self.client()?, failure_ids)
    }

    fn configs_of_runs(&self, run_ids: &[&str]) -> Result<BTreeMap<String, String>> {
        crate::pg_listing::configs_of(&mut *self.client()?, run_ids)
    }

    fn reporters_of(&self, run_id: &str, seeds: &[u64]) -> Result<BTreeMap<u64, String>> {
        explorer::reporters_of(&mut *self.client()?, run_id, seeds)
    }

    fn run_digest_use(&self, run_id: &str) -> Result<DigestUse> {
        explorer::load_digest_use(&mut *self.client()?, run_id)
    }

    fn run_coverage_json(&self, run_id: &str) -> Result<Option<String>> {
        explorer::run_coverage_json(&mut *self.client()?, run_id)
    }

    fn set_worker_trusted(&self, id: &str, trusted: bool) -> Result<()> {
        trials::set_worker_trusted(&mut *self.client()?, id, trusted)
    }

    fn register_worker_with_secret(
        &self,
        name: &str,
        caps_json: &str,
        secret_hash: &str,
        now: i64,
    ) -> Result<WorkerRecord> {
        let id = new_id("wrk");
        self.client()?.execute(
            "INSERT INTO workers(id,name,caps_json,registered_at,last_seen,secret_hash) VALUES ($1,$2,$3,$4,$4,$5)",
            &[&id, &name, &caps_json, &now, &secret_hash],
        )?;
        Ok(WorkerRecord {
            id,
            name: name.to_string(),
            caps_json: caps_json.to_string(),
            registered_at: now,
            last_seen: now,
            trusted: false,
        })
    }

    fn put_run_inputs(&self, new: &NewRunInputs, now: i64) -> Result<RunInputsOutcome> {
        pg_run_inputs::put(&mut *self.client()?, new, now)
    }

    fn get_run_inputs(&self, run_id: &str) -> Result<Option<RunInputsRecord>> {
        pg_run_inputs::get(&mut *self.client()?, run_id)
    }

    fn keeps_run_ways(&self) -> Result<bool> {
        pg_run_ways::usable(&mut *self.client()?)
    }

    fn put_run_ways(&self, new: &NewRunWays) -> Result<bool> {
        pg_run_ways::put(&mut *self.client()?, new)
    }

    fn get_run_ways(&self, run_id: &str, rules: u32) -> Result<Option<KeptRunWays>> {
        pg_run_ways::summary(&mut *self.client()?, run_id, rules)
    }

    fn run_way_signs(&self, run_id: &str, rules: u32) -> Result<BTreeSet<String>> {
        pg_run_ways::signs(&mut *self.client()?, run_id, rules)
    }

    fn earlier_runs(&self, run_id: &str, offset: u64, limit: u32) -> Result<Vec<EarlierRun>> {
        pg_run_ways::earlier(&mut *self.client()?, run_id, offset, limit)
    }

    fn is_earlier_run(&self, run_id: &str, other: &str) -> Result<bool> {
        pg_run_ways::is_earlier(&mut *self.client()?, run_id, other)
    }

    fn count_earlier_runs(&self, run_id: &str, rules: u32) -> Result<EarlierCount> {
        pg_run_ways::count(&mut *self.client()?, run_id, rules)
    }

    fn earlier_runs_without_ways(
        &self,
        run_id: &str,
        rules: u32,
        limit: u32,
    ) -> Result<Vec<RunPlace>> {
        pg_run_ways::without_ways(&mut *self.client()?, run_id, rules, limit)
    }

    fn first_runs_with_signs(
        &self,
        run_id: &str,
        rules: u32,
        signs: &[String],
    ) -> Result<BTreeMap<String, RunPlace>> {
        pg_run_ways::first_with_signs(&mut *self.client()?, run_id, rules, signs)
    }

    fn list_problems(
        &self,
        target: Option<&str>,
        rules: u32,
        offset: u64,
        limit: u32,
    ) -> Result<Vec<ProblemRow>> {
        pg_problems::list(&mut *self.client()?, target, rules, offset, limit)
    }

    fn problem_runs(
        &self,
        target: &str,
        problem: &str,
        rules: u32,
        offset: u64,
        limit: u32,
    ) -> Result<Vec<ProblemRun>> {
        pg_problems::runs(&mut *self.client()?, target, problem, rules, offset, limit)
    }

    fn checked_failures_of_problem(
        &self,
        target: &str,
        problem: &str,
        rules: u32,
        limit: u32,
    ) -> Result<Vec<String>> {
        pg_problems::checked_failures(&mut *self.client()?, target, problem, rules, limit)
    }

    fn runs_without_problems(
        &self,
        target: Option<&str>,
        rules: u32,
        limit: u32,
    ) -> Result<Vec<RunPlace>> {
        pg_problems::without(&mut *self.client()?, target, rules, limit)
    }

    fn run_problems(&self, run_id: &str, rules: u32) -> Result<(Vec<RunProblem>, u64)> {
        pg_problems::of_run(&mut *self.client()?, run_id, rules)
    }

    fn count_problem_runs(&self, target: Option<&str>, rules: u32) -> Result<ProblemCount> {
        pg_problems::count(&mut *self.client()?, target, rules)
    }

    fn begin_experiment(&self, new: &NewExperiment, now: i64) -> Result<ExperimentRecord> {
        pg_experiments::begin(&mut *self.client()?, new, now)
    }

    fn end_experiment(&self, id: &str, end_json: &str, now: i64) -> Result<bool> {
        pg_experiments::end(&mut *self.client()?, id, end_json, now)
    }

    fn get_experiment(&self, id: &str) -> Result<Option<ExperimentRecord>> {
        pg_experiments::get(&mut *self.client()?, id)
    }

    fn list_experiments(&self, run_id: &str, limit: u32) -> Result<Vec<ExperimentRecord>> {
        pg_experiments::list(&mut *self.client()?, run_id, limit)
    }

    fn put_run_identity(&self, identity: &RunIdentity) -> Result<IdentityOutcome> {
        lineage::put_identity(&mut *self.client()?, identity)
    }

    fn get_run_identity(&self, run_id: &str) -> Result<Option<RunIdentity>> {
        lineage::get_identity(&mut *self.client()?, run_id)
    }

    fn create_tree(&self, new: &NewTree, now: i64) -> Result<TreeOutcome> {
        lineage::create_tree(&mut *self.client()?, new, now)
    }

    fn get_tree(&self, id: &str) -> Result<Option<TreeRecord>> {
        lineage::get_tree(&mut *self.client()?, id)
    }

    fn tree_of_run(&self, run_id: &str) -> Result<Option<String>> {
        lineage::tree_of_run(&mut *self.client()?, run_id)
    }

    fn add_tree_node(&self, tree_id: &str, new: &NewNode, now: i64) -> Result<NodeOutcome> {
        lineage::add_node(&mut *self.client()?, tree_id, new, now)
    }

    fn get_tree_node(&self, tree_id: &str, node: u64) -> Result<Option<NodeRecord>> {
        lineage::get_node(&mut *self.client()?, tree_id, node)
    }

    fn tree_node_of_trial(&self, run_id: &str, seq: u64) -> Result<Option<NodeRecord>> {
        lineage::node_of_trial(&mut *self.client()?, run_id, seq)
    }

    fn set_node_verified(&self, tree_id: &str, node: u64, verified: Verified) -> Result<()> {
        lineage::set_verified(&mut *self.client()?, tree_id, node, verified)
    }

    fn set_tree_query_rule(&self, rule: TreeQueryRule) {
        *self.query_rule.lock().unwrap_or_else(|e| e.into_inner()) = rule;
    }

    fn tree_query_rule(&self) -> TreeQueryRule {
        self.rule()
    }

    fn subtree_descendants(
        &self,
        tree_id: &str,
        node: u64,
        after: Option<u64>,
        limit: u32,
    ) -> Result<NodePage> {
        query::descendants(
            &mut *self.client()?,
            self.rule(),
            tree_id,
            node,
            after,
            limit,
        )
    }

    fn subtree_tally(&self, tree_id: &str, node: u64) -> Result<Vec<VerdictCount>> {
        query::tally(&mut *self.client()?, self.rule(), tree_id, node)
    }

    fn subtree_first_failing(&self, tree_id: &str, node: u64) -> Result<Option<u64>> {
        query::first_failing(&mut *self.client()?, self.rule(), tree_id, node)
    }

    fn tree_children(
        &self,
        tree_id: &str,
        node: u64,
        after: Option<u64>,
        limit: u32,
    ) -> Result<NodePage> {
        query::children(&mut *self.client()?, tree_id, node, after, limit)
    }

    fn tree_ancestors(&self, tree_id: &str, node: u64) -> Result<Vec<NodeRecord>> {
        query::ancestors(&mut *self.client()?, tree_id, node)
    }

    fn add_tree_branch(&self, new: &NewBranch, now: i64) -> Result<BranchOutcome> {
        lineage::add_branch(&mut *self.client()?, new, now)
    }

    fn get_tree_branch(&self, run_id: &str) -> Result<Option<BranchRecord>> {
        lineage::get_branch(&mut *self.client()?, run_id)
    }

    fn find_tree_branch(&self, tree_id: &str, command_hash: &str) -> Result<Option<BranchRecord>> {
        lineage::find_branch(&mut *self.client()?, tree_id, command_hash)
    }

    fn tree_branches(&self, tree_id: &str, limit: u32) -> Result<Vec<BranchRecord>> {
        lineage::list_branches(&mut *self.client()?, tree_id, limit)
    }

    fn record_branch_verify(&self, run_id: &str, matched: bool) -> Result<()> {
        lineage::record_verify(&mut *self.client()?, run_id, matched)
    }

    fn set_worker_secret_hash(&self, id: &str, hash: &str) -> Result<()> {
        trials::set_worker_secret_hash(&mut *self.client()?, id, hash)
    }

    fn worker_secret_hash(&self, id: &str) -> Result<Option<String>> {
        trials::worker_secret_hash(&mut *self.client()?, id)
    }

    fn worker_trusted(&self, id: &str) -> Result<Option<bool>> {
        trials::worker_trusted(&mut *self.client()?, id)
    }

    fn register_worker(&self, name: &str, caps_json: &str, now: i64) -> Result<WorkerRecord> {
        let id = new_id("wrk");
        self.client()?.execute("INSERT INTO workers(id,name,caps_json,registered_at,last_seen) VALUES ($1,$2,$3,$4,$4)", &[&id, &name, &caps_json, &now])?;
        Ok(WorkerRecord {
            id,
            name: name.to_string(),
            caps_json: caps_json.to_string(),
            registered_at: now,
            last_seen: now,
            trusted: false,
        })
    }

    fn touch_worker(&self, id: &str, now: i64) -> Result<()> {
        let n = self
            .client()?
            .execute("UPDATE workers SET last_seen=$1 WHERE id=$2", &[&now, &id])?;
        expect_changed(n, "worker", id)
    }

    fn list_workers(&self) -> Result<Vec<WorkerRecord>> {
        let rows = self.client()?.query("SELECT id,name,caps_json,registered_at,last_seen,trusted FROM workers ORDER BY registered_at, seq", &[])?;
        Ok(rows
            .iter()
            .map(|r| WorkerRecord {
                id: r.get(0),
                name: r.get(1),
                caps_json: r.get(2),
                registered_at: r.get(3),
                last_seen: r.get(4),
                trusted: r.get(5),
            })
            .collect())
    }

    fn worker_count(&self) -> Result<u64> {
        Ok(self
            .client()?
            .query_one("SELECT COUNT(*) FROM workers", &[])?
            .get::<_, i64>(0) as u64)
    }

    fn prune_workers(&self, before: i64) -> Result<u64> {
        Ok(self
            .client()?
            .execute("DELETE FROM workers WHERE last_seen < $1", &[&before])?)
    }
}
