//! Reads a Docker Compose project and answers every key that `docker compose config` prints for it: taken, no effect (a
//! notice) or refused. A printed key that is not in the table is refused. Experimental and off by default. Nothing here
//! starts a container, or builds or pulls an image, and nothing is packed yet.
//!
//! `docker compose config` reads the file ([`docker`]), so this crate has no YAML reader and Compose's own rules for
//! variables, `extends`, `env_file` and several files apply. The table of answers is in [`keys`].
pub mod docker;
pub mod keys;
mod mounts;
mod report;
mod runner;
mod trouble;
mod walk;
mod written;

pub use report::{Line, Report};
pub use runner::Limits;
pub use walk::check;
