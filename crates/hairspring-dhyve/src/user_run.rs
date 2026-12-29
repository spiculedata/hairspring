//! Setting a run of a user's program up: the files that say what to run, the tree, the image they make with the base, and
//! a session whose guest image is that image. Nothing here starts a VM.
use crate::error::{InfraError, InfraKind};
use crate::host::HostConfig;
use crate::image::build_image;
use crate::rootwalk::walk_for;
use crate::session::Session;
use crate::userdata::user_files;
use crate::vmname::Stamp;
use hairspring_core::environment::sha256_file;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What a target gives a run of a user's program.
pub(crate) struct Program<'a> {
    pub command: &'a [String],
    pub env: &'a BTreeMap<String, String>,
    pub cwd: Option<&'a str>,
    pub rootfs: &'a str,
}

/// Removes the image when the run ends, on every path.
struct ImageFile(PathBuf);

impl Drop for ImageFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A run's session, with the built image as its guest image, and what to record about the run.
pub(crate) struct UserRun {
    pub session: Session,
    /// The base, kernel and built image, by SHA-256, as bundle parameters.
    pub params: Vec<(&'static str, String)>,
    _image: ImageFile,
}

fn image_stamp(session: &Session) -> Result<Stamp, InfraError> {
    if let Some(stamp) = &session.host.session_stamp {
        return Ok(stamp.clone());
    }
    session
        .lock()?
        .allocate_stamp()
        .map_err(|e| InfraError::new(InfraKind::FileOperation, e.to_string()))
}

fn hashed(what: &str, path: &Path) -> Result<String, InfraError> {
    sha256_file(path).map_err(|e| InfraError::io(what, &e))
}

/// Builds the image for `program` from `session`'s base image and returns the session to run it with.
pub(crate) fn set_up(session: &Session, program: &Program) -> Result<UserRun, InfraError> {
    session.check_access()?;
    let files = user_files(program.command, program.env, program.cwd)
        .map_err(|m| InfraError::new(InfraKind::Settings, m))?;
    let tree = walk_for(Path::new(program.rootfs), session.host.shape.memory_mib())
        .map_err(|e| InfraError::new(InfraKind::RootFs, e.to_string()))?;
    // Before any VM is started: the guest would find this out only at the end of a prepare.
    crate::program_check::check_program(&tree, program.rootfs, &program.command[0])
        .map_err(|m| InfraError::new(InfraKind::RootFs, m))?;
    let stamp = image_stamp(session)?;
    let target = session.layout.image_path(&stamp);
    let base = session.host.initrd.clone();
    build_image(&base, &target, &files, &tree)?;
    let image = ImageFile(target.clone());
    let params = vec![
        ("base_initrd_sha256", hashed("read the base image", &base)?),
        (
            "kernel_sha256",
            hashed("read the kernel", &session.host.kernel)?,
        ),
        ("image_sha256", hashed("read the built image", &target)?),
    ];
    let host = HostConfig {
        initrd: target,
        ..session.host.clone()
    };
    let session = Session {
        host,
        user_guest: true,
        ..session.clone()
    };
    Ok(UserRun {
        session,
        params,
        _image: image,
    })
}
