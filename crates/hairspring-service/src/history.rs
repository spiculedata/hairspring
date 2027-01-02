//! The properties of a target over its newest finished runs (experimental), from the statistics each run stored when it ended.
use crate::bugs::is_apart;
use crate::list_pages::target_name;
use crate::properties::status_name;
use crate::view::GUEST_NOTE;
use crate::{Result, Service};
use hairspring_props::honesty::{rate_cell, RateCell};
use hairspring_props::PropertyStatus;
use hairspring_store::{RunFilter, RunRecord};
use serde::Serialize;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// Most runs shown.
const MAX_RUNS: usize = 12;
/// Newest runs that are looked through to find as many finished ones.
const MAX_LOOKED_THROUGH: u32 = 50;
/// Most properties shown; all are counted.
const MAX_PROPERTIES: usize = 50;
/// After this long no further run is read. A run can have thousands of properties.
const MAX_TIME: Duration = Duration::from_secs(3);

/// A property in one run.
#[derive(Debug, Clone, Serialize)]
pub struct HistoryCell {
    pub status: &'static str,
    pub rate: RateCell,
}

#[derive(Debug, Clone, Serialize)]
pub struct HistoryGuest {
    pub id: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct HistoryProperty {
    /// One for each of the runs, in their order; null when the run does not list the property.
    pub cells: Vec<Option<HistoryCell>>,
    pub guest: HistoryGuest,
}

#[derive(Debug, Clone, Serialize)]
pub struct HistoryRun {
    pub run_id: String,
    pub state: &'static str,
    pub mode: String,
    pub created_at: i64,
    /// Not an ordinary run of the target: it left the faults out, or started from a point of a trial.
    pub apart: bool,
    pub trials: u64,
    /// Trials that timed out or could not be judged.
    pub inconclusive: u64,
    /// False when the run stored no property: it named none, or nobody knows.
    pub properties_recorded: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct TargetHistory {
    pub target: String,
    /// Newest first.
    pub runs: Vec<HistoryRun>,
    /// Older finished runs may exist, or some were not read for lack of time.
    pub more_runs: bool,
    /// Properties in any of `runs`; `properties` has the first, those that failed before the others.
    pub total: u64,
    pub properties: Vec<HistoryProperty>,
    pub guest_note: &'static str,
}

/// A property that failed in one of the runs comes before one that was only missed, and that before the others.
fn rank(status: PropertyStatus) -> u8 {
    match status {
        PropertyStatus::Violation => 0,
        PropertyStatus::Unmet => 1,
        PropertyStatus::Unrated | PropertyStatus::Pass => 2,
    }
}

struct Line {
    rank: u8,
    cells: Vec<Option<HistoryCell>>,
}

impl Service {
    /// The newest finished runs of a target with the standing of each property in them. A target that never ran has none.
    pub fn target_history(&self, target: &str) -> Result<TargetHistory> {
        let target = target_name(target)?;
        let began = Instant::now();
        let (finished, mut more_runs) = self.newest_finished(&target)?;
        let mut runs = Vec::new();
        let mut lines: BTreeMap<String, Line> = BTreeMap::new();
        for run in finished {
            if began.elapsed() > MAX_TIME {
                more_runs = true;
                break;
            }
            let at = runs.len();
            runs.push(self.history_run(run, at, &mut lines)?);
        }
        let total = lines.len() as u64;
        let mut ordered: Vec<(String, Line)> = lines.into_iter().collect();
        ordered.sort_by_key(|(_, line)| line.rank);
        let width = runs.len();
        let shown = ordered.into_iter().take(MAX_PROPERTIES);
        Ok(TargetHistory {
            target,
            more_runs,
            total,
            properties: shown
                .map(|(id, mut line)| {
                    line.cells.resize(width, None);
                    HistoryProperty {
                        cells: line.cells,
                        guest: HistoryGuest { id },
                    }
                })
                .collect(),
            runs,
            guest_note: GUEST_NOTE,
        })
    }

    fn newest_finished(&self, target: &str) -> Result<(Vec<RunRecord>, bool)> {
        let filter = RunFilter {
            target: Some(target.to_owned()),
            ..RunFilter::default()
        };
        let newest = self.store.list_runs_page(&filter, 0, MAX_LOOKED_THROUGH)?;
        let all_seen = newest.len() < MAX_LOOKED_THROUGH as usize;
        let mut finished: Vec<RunRecord> = newest
            .into_iter()
            .filter(|r| r.state.is_terminal())
            .collect();
        let more = !all_seen || finished.len() > MAX_RUNS;
        finished.truncate(MAX_RUNS);
        Ok((finished, more))
    }

    /// Puts the run's properties into `lines`, at the place `at`.
    fn history_run(
        &self,
        run: RunRecord,
        at: usize,
        lines: &mut BTreeMap<String, Line>,
    ) -> Result<HistoryRun> {
        let stats = self.stats_of(&run)?;
        for (_, stat) in stats.iter() {
            let line = lines.entry(stat.id.clone()).or_insert_with(|| Line {
                rank: u8::MAX,
                cells: Vec::new(),
            });
            line.rank = line.rank.min(rank(stat.status));
            line.cells.resize(at, None);
            line.cells.push(Some(HistoryCell {
                status: status_name(stat.status),
                rate: rate_cell(stat, run.stopped_at_first_failure),
            }));
        }
        Ok(HistoryRun {
            state: run.state.as_str(),
            apart: is_apart(&run.config_json),
            mode: run.mode,
            created_at: run.created_at,
            trials: run.trials,
            inconclusive: run.inconclusive,
            properties_recorded: !stats.is_empty(),
            run_id: run.id,
        })
    }
}
