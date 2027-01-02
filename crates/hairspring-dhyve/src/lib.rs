//! dhyve backend for Hairspring: experimental, off by default, and not covered by the support matrix.
//!
//! `probe()` says whether this machine could run it, by reading facts (`gather`) and judging them (`assess`). The run
//! path is the smallest test shape: one prepare (a cold boot to a stop, a checkpoint, a shutdown) and then one restore
//! for each trial. It never loads or unloads a kernel module, and it only ever starts the pinned VM programs, through
//! the argument lists in [`commands`]. The determinism class is [`DETERMINISM_CLASS`].
//!
//! The modules below the backend are public so that the session driver and the tests against the fake can use them;
//! they are not a stable interface.
pub mod access;
mod ask;
mod assess;
#[cfg(test)]
mod assess_tests;
mod backend;
mod behaviour;
mod bounded;
mod branch;
pub mod chain;
pub mod chain_end;
pub mod checkpoint;
pub mod ckptmeta;
pub mod commands;
mod compose_crash;
mod compose_cut;
mod compose_errors;
mod compose_faults;
mod compose_image;
mod compose_judge;
mod compose_log;
#[cfg(feature = "driver")]
pub mod compose_tool;
mod confirm;
pub mod director;
pub mod driver;
pub mod driver_chain;
pub mod driver_crash;
mod ending;
pub mod error;
mod facts;
pub mod final_state;
pub mod frames;
pub mod fwcfg;
mod gather;
mod group;
pub mod gzip;
pub mod host;
pub mod hostlock;
pub mod image;
pub mod image_info;
pub mod input_id;
pub mod judge;
mod kept;
pub mod layout;
mod leftover;
pub mod logs;
pub mod middle_stop;
pub mod pins;
pub mod prepare;
mod prepare_logs;
pub mod program_check;
#[cfg(any(target_os = "freebsd", test))]
mod read;
mod ready_errors;
mod ready_seed;
pub mod rootwalk;
mod run;
pub mod runlog;
pub mod safe_open;
mod seal;
mod second_go;
pub mod serial;
pub mod session;
pub mod shape;
pub mod signal;
mod spawn;
mod start_order;
mod startcheck;
pub mod steps;
#[cfg(any(test, feature = "fake-vmm"))]
pub mod test_pack;
mod timeline;
pub mod trial;
mod trial_record;
pub mod user_judge;
mod user_run;
pub mod userdata;
mod vm_end;
pub mod vmargs;
pub mod vmm_version;
pub mod vmname;
mod way;
pub mod wire;

pub use assess::assess;
pub use backend::{DhyveBackend, BACKEND_ID, DETERMINISM_CLASS};
pub use facts::{AccessFact, BinaryFact, CpuFact, DhyveFacts, ModuleFact};
pub use gather::gather;
pub use hairspring_pack::cpio;
pub use image_info::{NOTICE_1A, NOTICE_BOTH, NOTICE_PREEMPT, RDRAND_NOTICE};
pub use prepare_logs::prepare_log_verdict;
