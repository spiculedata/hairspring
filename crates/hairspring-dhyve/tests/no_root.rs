//! The backend runs its VM programs as the ordinary user: no `sudo`, a host that is checked before anything starts, the
//! socket a destroyed VM leaves is removed (and only that one), and the warnings an unprivileged `bhyve` writes are not a
//! failure.
mod common;
use common::{quick, tiny_bounds, user_spec, Rig, AMPLE_SECS};
use hairspring_dhyve::error::InfraKind;
use hairspring_dhyve::fwcfg::Inputs;
use hairspring_dhyve::host::HostConfig;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;

const INPUTS: Inputs = Inputs::new(7, 0);

fn starts_and_destroys(rig: &Rig) -> usize {
    rig.calls()
        .iter()
        .filter(|c| c.starts_with("bhyve"))
        .count()
}

fn mode(path: &std::path::Path, bits: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(bits)).unwrap();
}

#[test]
fn a_prepare_and_a_trial_leave_no_socket_of_their_own_and_touch_no_other_entry() {
    let rig = Rig::new("nr-sockets");
    // Entries that are not any VM of this run: a socket of another name, and a plain file.
    drop(UnixListener::bind(rig.host.run_dir.join("vmvx_20200101T0000Z_XB_r01")).unwrap());
    std::fs::write(rig.host.run_dir.join("notes"), b"x").unwrap();
    let session = rig.session();
    let prepared = session.prepare(INPUTS).unwrap();
    assert_eq!(
        rig.sockets(),
        ["notes", "vmvx_20200101T0000Z_XB_r01"],
        "the prepare's socket is gone and the others are not"
    );
    session.restore_trial(&prepared, 0, INPUTS).unwrap();
    assert_eq!(rig.sockets(), ["notes", "vmvx_20200101T0000Z_XB_r01"]);
}

#[test]
fn unprivileged_warnings_in_the_run_log_are_not_a_failure_and_stay_far_below_the_bound() {
    let rig = Rig::new("nr-warnings");
    let session = rig.session().with_keep_all();
    session.prepare(INPUTS).unwrap();
    let log = std::fs::read_dir(rig.host.state_dir.join("runs"))
        .unwrap()
        .flatten()
        .flat_map(|stamp| std::fs::read_dir(stamp.path()).unwrap().flatten())
        .map(|run| run.path().join("run.log"))
        .find(|p| p.is_file())
        .expect("the prepare's run log is kept");
    let text = std::fs::read_to_string(&log).unwrap();
    assert_eq!(
        text.matches("bhyve: failed to open /dev/pci: Permission denied")
            .count(),
        64
    );
    assert!(text.contains("bhyve: pci_lpc_get_sel: Unable to find host selector of LPC bridge."));
    assert!((text.len() as u64) < common::tiny_bounds().run_log_bytes / 8);
}

fn refused_before_anything_starts(rig: &Rig) -> InfraKind {
    let err = rig.session().prepare(INPUTS).unwrap_err();
    assert_eq!(
        starts_and_destroys(rig),
        0,
        "nothing was started or destroyed: {:?}",
        rig.calls()
    );
    assert!(
        !rig.host.state_dir.exists(),
        "a refused prepare leaves no lock, stamp or directory behind"
    );
    err.kind
}

#[test]
fn a_missing_device_is_refused_as_an_unloaded_module_naming_the_path_and_the_fix() {
    let rig = Rig::new("nr-no-device");
    std::fs::remove_file(&rig.host.vmmctl).unwrap();
    let err = rig.session().prepare(INPUTS).unwrap_err();
    assert_eq!(err.kind, InfraKind::VmmNotLoaded);
    assert!(err.detail.contains(&rig.host.vmmctl.display().to_string()));
    assert!(
        err.detail.contains("dhyve-module.sh load --user NAME"),
        "{err}"
    );
    assert_eq!(starts_and_destroys(&rig), 0);
}

#[test]
fn a_device_this_user_cannot_open_is_refused() {
    let rig = Rig::new("nr-closed-device");
    mode(&rig.host.vmmctl, 0o000);
    assert_eq!(refused_before_anything_starts(&rig), InfraKind::HostAccess);
}

#[test]
fn a_missing_socket_directory_is_refused() {
    let rig = Rig::new("nr-no-dir");
    std::fs::remove_dir(&rig.host.run_dir).unwrap();
    assert_eq!(refused_before_anything_starts(&rig), InfraKind::HostAccess);
}

#[test]
fn a_group_or_other_writable_socket_directory_is_refused() {
    for bits in [0o770, 0o707, 0o777] {
        let rig = Rig::new("nr-open-dir");
        mode(&rig.host.run_dir, bits);
        assert_eq!(
            refused_before_anything_starts(&rig),
            InfraKind::HostAccess,
            "{bits:o}"
        );
    }
}

#[test]
fn a_socket_directory_that_is_a_link_is_refused() {
    let rig = Rig::new("nr-link-dir");
    let real = rig.root.join("real-run");
    std::fs::rename(&rig.host.run_dir, &real).unwrap();
    std::os::unix::fs::symlink(&real, &rig.host.run_dir).unwrap();
    assert_eq!(refused_before_anything_starts(&rig), InfraKind::HostAccess);
}

fn tree(dir: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            out.push(format!(
                "{} {}",
                p.display(),
                std::fs::metadata(&p).map_or(0, |m| m.len())
            ));
            if p.is_dir() {
                stack.push(p);
            }
        }
    }
    out.sort();
    out
}

#[test]
fn a_refused_trial_writes_nothing_to_the_state_directory() {
    let rig = Rig::new("nr-trial-nothing");
    let session = rig.session();
    let prepared = session.prepare(INPUTS).unwrap();
    mode(&rig.host.run_dir, 0o777);
    let before = tree(&rig.host.state_dir);
    session.restore_trial(&prepared, 0, INPUTS).unwrap_err();
    assert_eq!(tree(&rig.host.state_dir), before);
}

#[test]
fn a_refused_chain_slice_starts_nothing_and_writes_nothing() {
    let rig = Rig::new("nr-chain");
    let session = rig.session().with_chain_saves();
    let prepared = session.prepare(INPUTS).unwrap();
    let (before_calls, before_tree) = (rig.calls().len(), tree(&rig.host.state_dir));
    mode(&rig.host.run_dir, 0o777);
    let err = session.chain_slice(&prepared, INPUTS).unwrap_err();
    assert_eq!(err.fault.map(|f| f.kind), Some(InfraKind::HostAccess));
    assert_eq!(rig.calls().len(), before_calls, "no program was run");
    assert_eq!(tree(&rig.host.state_dir), before_tree);
}

#[test]
fn every_vm_is_started_in_a_process_group_of_its_own() {
    let rig = Rig::new("nr-group");
    let session = rig.session();
    let prepared = session.prepare(INPUTS).unwrap();
    session.restore_trial(&prepared, 0, INPUTS).unwrap();
    let groups = rig.groups();
    assert_eq!(groups.len(), 2, "{groups:?}");
    assert!(
        groups.iter().all(|g| g.ends_with("leader=true")),
        "{groups:?}"
    );
}

#[test]
fn a_trial_is_refused_too_when_the_host_changed_after_the_prepare() {
    let rig = Rig::new("nr-trial");
    let session = rig.session();
    let prepared = session.prepare(INPUTS).unwrap();
    let before = starts_and_destroys(&rig);
    mode(&rig.host.run_dir, 0o777);
    let err = session.restore_trial(&prepared, 0, INPUTS).unwrap_err();
    assert_eq!(err.kind, InfraKind::HostAccess);
    assert_eq!(starts_and_destroys(&rig), before);
}

#[test]
fn an_old_sudo_setting_stops_the_driver_with_a_message_that_says_to_remove_it() {
    let rig = Rig::new("nr-old-sudo");
    let output = common::drive_binary_with(
        &rig,
        &["--control", "1", "--other", "2"],
        &[("HAIRSPRING_DHYVE_SUDO", "/usr/local/bin/sudo")],
    );
    let text = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{text}");
    assert!(text.contains("remove HAIRSPRING_DHYVE_SUDO"), "{text}");
    assert_eq!(starts_and_destroys(&rig), 0);
}

#[test]
fn the_default_host_names_the_real_device_and_directory() {
    let host = HostConfig::new(
        "/b".into(),
        "/c".into(),
        "/l".into(),
        "/s".into(),
        "/k".into(),
        "/i".into(),
    );
    assert_eq!(host.vmmctl.to_str(), Some("/dev/vmmctl"));
    assert_eq!(host.run_dir.to_str(), Some("/var/run/bhyve"));
    let _ = quick();
}

/// Nothing in the backend's source runs `sudo` or ends a process by name.
#[test]
fn the_source_neither_runs_sudo_nor_signals_by_name() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![src];
    let mut offenders = Vec::new();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                for banned in ["pkill", "killall", "\"sudo\"", "SUDO_PROGRAM"] {
                    if text.contains(banned) {
                        offenders.push(format!("{}: {banned}", path.display()));
                    }
                }
            }
        }
    }
    assert!(offenders.is_empty(), "{offenders:?}");
}

/// A run of a user's program builds an image first: a refused host stops it before that, and before any lock or stamp.
#[test]
fn a_refused_run_of_a_users_program_writes_nothing_and_runs_nothing() {
    use hairspring_engine::backend::{Backend, RunRequest};
    let rig = Rig::new("nr-setup");
    let spec = user_spec(&rig, AMPLE_SECS);
    mode(&rig.host.run_dir, 0o777);
    let outcome =
        hairspring_dhyve::DhyveBackend::with_settings(rig.host.clone(), quick(), tiny_bounds())
            .run(
                &spec,
                &RunRequest::new("demo", 1),
                Default::default(),
                &mut |_| true,
            )
            .unwrap();
    let text = format!("{outcome:?}");
    assert!(text.contains("mode 0700"), "{text}");
    assert!(rig.calls().is_empty(), "{:?}", rig.calls());
    assert!(!rig.host.state_dir.exists());
}

/// The three session drivers make a records directory and a steps log first thing: a refused host stops them before that.
#[test]
fn a_refused_session_driver_of_any_kind_writes_nothing_and_runs_nothing() {
    for extra in [
        &["--control", "1", "--other", "1"][..],
        &["--chain", "--control", "10", "--other", "2"][..],
        &["--crash"][..],
    ] {
        let rig = Rig::new("nr-driver");
        mode(&rig.host.run_dir, 0o777);
        let output = common::drive_binary(&rig, extra);
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!output.status.success(), "{extra:?}: {text}");
        assert!(text.contains("mode 0700"), "{extra:?}: {text}");
        assert!(
            !rig.host.state_dir.exists(),
            "{extra:?}: a refused session leaves nothing behind"
        );
        assert!(rig.calls().is_empty(), "{extra:?}: {:?}", rig.calls());
    }
}

/// A program the rootfs does not hold is refused at once, before the lock, the image or any VM.
#[test]
fn a_program_that_cannot_start_is_refused_before_any_vm_or_file() {
    use hairspring_engine::backend::{Backend, RunRequest};
    use hairspring_engine::config::TargetKind;
    let rig = Rig::new("nr-program");
    let mut spec = user_spec(&rig, AMPLE_SECS);
    if let TargetKind::Process { command, .. } = &mut spec.kind {
        *command = vec!["/no-such-program".to_string()];
    }
    let started = std::time::Instant::now();
    let outcome =
        hairspring_dhyve::DhyveBackend::with_settings(rig.host.clone(), quick(), tiny_bounds())
            .run(
                &spec,
                &RunRequest::new("demo", 1),
                Default::default(),
                &mut |_| true,
            )
            .unwrap();
    let text = format!("{outcome:?}");
    assert!(
        text.contains("/no-such-program is not in the rootfs"),
        "{text}"
    );
    assert!(text.contains(&rig.rootfs().display().to_string()), "{text}");
    assert!(rig.calls().is_empty(), "{:?}", rig.calls());
    assert!(!rig.host.state_dir.exists());
    assert!(started.elapsed() < std::time::Duration::from_secs(30));
}
