//! Setting a run of a user's program up: the files that say what to run, the tree, the image they make with the base, and
//! a session whose guest image is that image. Nothing here starts a VM.
use crate::compose_faults::{FaultPlan, FAULTS_MARK, NEW_FAULTS_MARK, PARTITION_MARK};
use crate::compose_judge::Project;
use crate::error::{InfraError, InfraKind};
use crate::host::HostConfig;
use crate::image::build_image;
use crate::rootwalk::walk_for;
use crate::session::Session;
use crate::shape::Load;
use crate::userdata::user_files;
use crate::vmname::Stamp;
use crate::{compose_errors, compose_image, ready_errors};
use hairspring_core::environment::sha256_file;
use hairspring_core::faults::FaultKind;
use hairspring_engine::crash_checks::CrashChecks;
use hairspring_engine::fault_config::Faults;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What a target gives a run of a user's program.
pub(crate) struct Program<'a> {
    pub command: &'a [String],
    pub env: &'a BTreeMap<String, String>,
    pub cwd: Option<&'a str>,
    pub rootfs: &'a str,
    /// Save the program once it says `ready` (experimental).
    pub ready: bool,
    /// Let the program's launcher take a new seed at a chosen moment (experimental).
    pub branch_points: bool,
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
    /// What the run says at its start about its files (see `VmShape::start_notes`).
    pub start_notes: Vec<String>,
    /// What packing the project left out or changed, to be repeated beside a finding.
    pub notices: Vec<String>,
    _image: ImageFile,
}

impl UserRun {
    /// The hash of the built image, as `set_up` read it back from its file.
    pub(crate) fn image_sha256(&self) -> Option<String> {
        let part = self.params.iter().find(|(name, _)| *name == "image_sha256");
        part.map(|(_, sha)| sha.clone())
    }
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
    // Before the tree is read or any file is written: an older guest image would ignore the mode.
    let files = if program.ready {
        crate::ready_errors::check_image(&session.host.initrd)?;
        files.with_ready_mode()
    } else {
        files
    };
    let files = if program.branch_points {
        crate::branch::check_image(&session.host.initrd)?;
        files.with_branch_points()
    } else {
        files
    };
    let tree = walk_for(Path::new(program.rootfs), session.host.shape.memory_mib())
        .map_err(|e| InfraError::new(InfraKind::RootFs, e.to_string()))?;
    // Before any VM is started: the guest would find this out only at the end of a prepare.
    crate::program_check::check_program(&tree, program.rootfs, &program.command[0])
        .map_err(|m| InfraError::new(InfraKind::RootFs, m))?;
    let stamp = image_stamp(session)?;
    let target = session.layout.image_path(&stamp);
    let base = session.host.initrd.clone();
    let archive_bytes = build_image(
        &base,
        &target,
        &files,
        &tree,
        session.host.shape.memory_mib(),
    )?;
    let image = ImageFile(target.clone());
    let params = vec![
        ("base_initrd_sha256", hashed("read the base image", &base)?),
        (
            "kernel_sha256",
            hashed("read the kernel", &session.host.kernel)?,
        ),
        ("image_sha256", hashed("read the built image", &target)?),
        ("archive_encoding", crate::gzip::ENCODING.to_string()),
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
    let totals = tree.totals();
    let start_notes = session.host.shape.start_notes(Load {
        tree_bytes: totals.bytes,
        entries: totals.entries,
        archive_bytes,
    });
    Ok(UserRun {
        session,
        params,
        start_notes,
        notices: Vec::new(),
        _image: image,
    })
}

/// Builds the image for the Compose project in the file `pack` and returns the session to run it with.
pub(crate) fn set_up_compose(
    session: &Session,
    pack: &str,
    branch_points: bool,
    faults: Option<&Faults>,
    checks: CrashChecks,
    without_faults: bool,
) -> Result<UserRun, InfraError> {
    session.check_access()?;
    let base = session.host.compose_initrd.clone();
    let base = base.ok_or_else(compose_errors::no_base_image)?;
    let marks = [compose_errors::SUPERVISOR_MARK, ready_errors::INIT_MARK];
    if !ready_errors::image_has(&base, &marks)? {
        return Err(compose_errors::wrong_base_image());
    }
    if branch_points {
        crate::branch::check_image(&base)?;
    }
    if faults.is_some() && !ready_errors::image_has(&base, &[FAULTS_MARK])? {
        return Err(compose_errors::base_image_without_faults());
    }
    if faults.is_some() && branch_points && !ready_errors::image_has(&base, &[NEW_FAULTS_MARK])? {
        return Err(compose_errors::base_image_without_new_faults());
    }
    let may_split = |f: &Faults| f.settings().kinds.contains(&FaultKind::Partition);
    if faults.is_some_and(may_split) && !ready_errors::image_has(&base, &[PARTITION_MARK])? {
        return Err(compose_errors::base_image_without_partitions());
    }
    let mut pack = compose_image::check(Path::new(pack))?;
    pack.branch_points = branch_points;
    let fault_plan = faults.map(|f| FaultPlan::new(f, &pack.plan)).transpose()?;
    let fault_plan = fault_plan.map(|plan| plan.leaving_out(without_faults));
    pack.has_faults = fault_plan.is_some();
    let memory_mib = session.host.shape.memory_mib();
    let target = session.layout.image_path(&image_stamp(session)?);
    let archive_bytes = pack.build_image(&base, &target, memory_mib)?;
    let image = ImageFile(target.clone());
    let project = Project {
        faults: fault_plan,
        checks,
        ..Project::new(&pack, hashed("read the guest image", &base)?)
    };
    let kernel = hashed("read the kernel", &session.host.kernel)?;
    let params = vec![
        ("base_initrd_sha256", project.base_sha256.clone()),
        ("pack_sha256", project.pack_sha256.clone()),
        ("kernel_sha256", kernel),
        ("image_sha256", hashed("read the built image", &target)?),
        ("archive_encoding", crate::image::PLAIN_ENCODING.to_string()),
        ("services", project.names.join(",")),
        ("test_service", project.names[project.test].clone()),
    ];
    let session = Session {
        host: HostConfig {
            initrd: target,
            ..session.host.clone()
        },
        user_guest: true,
        project: Some(Arc::new(project)),
        ..session.clone()
    };
    let start_notes = session.host.shape.start_notes(pack.load(archive_bytes));
    Ok(UserRun {
        session,
        params,
        start_notes,
        notices: pack.notices,
        _image: image,
    })
}
