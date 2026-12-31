//! Fetching the output a trial kept, with the reason when there is none. What a record holds is read by
//! `hairspring_engine::output_record`.
use crate::{Result, Service};
use hairspring_engine::output_record::{self, Gap, OutputRecord};
use hairspring_store::KeptState;

/// A trial's kept output, or why there is none to read.
#[derive(Debug)]
pub(crate) struct Fetched {
    pub output: std::result::Result<OutputRecord, Gap>,
    /// Bytes read from the store, whether or not they were a record. `None` when nothing was read.
    pub bytes: Option<u64>,
}

impl Fetched {
    /// Why something may be missing; `None` when all that was asked for is here.
    pub(crate) fn gap(&self) -> Option<Gap> {
        match &self.output {
            Ok(record) => record.gap,
            Err(gap) => Some(*gap),
        }
    }
}

fn no_record(kept: KeptState) -> Gap {
    match kept {
        KeptState::DroppedCap => Gap::OverAllowance,
        KeptState::NotKept | KeptState::Kept => Gap::NotKept,
    }
}

impl Service {
    /// The `wanted` streams of a trial, by the reference and the state its row holds, never by anything a caller sent.
    pub(crate) fn kept_output(
        &self,
        output_ref: Option<&str>,
        kept: KeptState,
        wanted: &[&'static str],
    ) -> Result<Fetched> {
        let Some(hash) = output_ref else {
            return Ok(Fetched {
                output: Err(no_record(kept)),
                bytes: None,
            });
        };
        let Some(bytes) = self.store.get_blob(hash)? else {
            return Ok(Fetched {
                output: Err(Gap::Unreadable),
                bytes: None,
            });
        };
        Ok(Fetched {
            output: output_record::read(&bytes, wanted).ok_or(Gap::Unreadable),
            bytes: Some(bytes.len() as u64),
        })
    }
}
