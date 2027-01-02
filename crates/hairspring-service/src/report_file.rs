//! A finished run as a file that other tools read: what `hairspring test --format junit` and `--format sarif` write.
use crate::{Result, Service};
use hairspring_engine::format::{to_junit, to_sarif};
use hairspring_engine::report::RunOutcome;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportFormat {
    Junit,
    Sarif,
}

/// The answer to a request for a run's report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunReport {
    Text(String),
    /// A run that still goes on has no result, and must not be taken for one that failed.
    NotFinished,
}

impl ReportFormat {
    pub fn parse(name: &str) -> Option<ReportFormat> {
        [ReportFormat::Junit, ReportFormat::Sarif]
            .into_iter()
            .find(|f| f.as_str() == name)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ReportFormat::Junit => "junit",
            ReportFormat::Sarif => "sarif",
        }
    }

    /// The file for these targets and how each ended. The command line and the server both write it with this.
    pub fn write(self, results: &[(String, RunOutcome)]) -> String {
        match self {
            ReportFormat::Junit => to_junit(results),
            ReportFormat::Sarif => to_sarif(results) + "\n",
        }
    }
}

impl Service {
    /// The report of one stored run. `None` for an unknown run.
    pub fn run_report(&self, run_id: &str, format: ReportFormat) -> Result<Option<RunReport>> {
        let Some(run) = self.store.get_run(run_id)? else {
            return Ok(None);
        };
        if !run.state.is_terminal() {
            return Ok(Some(RunReport::NotFinished));
        }
        let outcome = self.outcome(run_id)?;
        Ok(outcome.map(|o| RunReport::Text(format.write(&[(run.target, o)]))))
    }
}
