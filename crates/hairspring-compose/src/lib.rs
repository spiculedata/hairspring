//! Reads a Docker Compose project and answers every key that `docker compose config` prints for it: taken, no effect (a
//! notice) or refused. A printed key that is not in the table is refused. A project that can be taken can also be packed into
//! one file for the machine that will run it. Experimental and off by default. Nothing here starts a container, or builds or
//! pulls an image. Packing creates a container of each image to read its files, and removes it again.
//!
//! `docker compose config` reads the file ([`docker`]), so this crate has no YAML reader and Compose's own rules for
//! variables, `extends`, `env_file` and several files apply. The table of answers is in [`keys`]. The format of the file that
//! [`pack`] writes is in the crate `hairspring-pack`.
mod across;
mod container;
pub mod docker;
mod engine;
mod export;
mod folder;
mod image;
pub mod keys;
mod mounts;
mod near;
mod order;
mod owners;
pub mod pack;
mod parts;
mod places;
mod report;
mod room;
mod runner;
mod services;
mod settings;
#[cfg(test)]
mod test_tar;
mod tmpfs;
mod trouble;
mod user;
mod walk;
mod work;
mod written;

pub use report::{Line, Report};
pub use runner::Limits;
pub use walk::check;
