//! One build works with either version of the VM module, whose saves have different sizes: each is told before anything is started, a
//! save goes only to the version that made it, and a version that cannot be told is refused. The stand-in writes the sizes of real
//! saves (`fixtures/real_saves.json`).
mod common;
use common::{quick, tiny_bounds, user_spec, Rig, AMPLE_SECS};
use hairspring_core::bundle::Bundle;
use hairspring_dhyve::ckptmeta::{save_form, SaveForm};
use hairspring_dhyve::error::InfraKind;
use hairspring_dhyve::fwcfg::Inputs;
use hairspring_dhyve::DhyveBackend;
use hairspring_engine::backend::{Backend, ReplayOptions, RunRequest};
use hairspring_engine::config::{Budget, TargetSpec};
use hairspring_engine::confirm::ConfirmRequest;
use hairspring_engine::report::{ReplayOutcome, RunOutcome, RunStatus};
use hairspring_engine::EngineError;
use std::path::PathBuf;

const REAL_SAVES: &str = include_str!("fixtures/real_saves.json");
const INPUTS: Inputs = Inputs::new(7, 0);
const INSTALLED: &str = "module=installed";
const NEXT: &str = "module=next";
/// One line of the module list for both versions, so that only what the running module answers tells them apart.
const SAME_LINE: &str = "kld_line= 7 1 0xffffffff82100000 34d090 vmm.ko";
const PART: &str = "vmm_save_bytes";

/// A rig whose whole input is known, with the same module file whatever is loaded.
fn rig(name: &str, module: &str, modes: &[&str]) -> Rig {
    let mut rig = Rig::new(name);
    rig.host.keep_saves = 4;
    std::fs::write(rig.root.join("vmm.ko"), b"module").unwrap();
    for (name, value) in [
        ("hw.model", "A CPU"),
        ("kern.osrelease", "15.2"),
        ("kern.boottime", "{ sec = 1 }"),
    ] {
        std::fs::write(rig.fake.join(format!("sysctl-{name}")), value).unwrap();
    }
    rig.modes(modes);
    load(&rig, &[module]);
    rig
}

fn load(rig: &Rig, lines: &[&str]) {
    let path = format!("kld_path={}", rig.root.join("vmm.ko").display());
    let mut all = vec![path.as_str(), SAME_LINE];
    all.extend(lines);
    rig.ctl(&all);
}

fn backend(rig: &Rig) -> DhyveBackend {
    DhyveBackend::with_settings(rig.host.clone(), quick(), tiny_bounds())
}

fn run(rig: &Rig, spec: &TargetSpec) -> (RunOutcome, Vec<String>) {
    let b = backend(rig);
    let budget = Budget {
        max_trials: 1,
        ..Budget::default()
    };
    let out = b
        .run(spec, &RunRequest::new("demo", 100), budget, &mut |_| true)
        .unwrap();
    (out, b.notices())
}

fn prepares(rig: &Rig) -> usize {
    rig.starts().iter().filter(|l| l.contains("_r01 ")).count()
}

fn kept(rig: &Rig) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(rig.host.state_dir.join("kept")) else {
        return Vec::new();
    };
    entries.flatten().map(|e| e.path()).collect()
}

fn form_in(dir: &std::path::Path) -> SaveForm {
    let meta = std::fs::read_to_string(dir.join("boot.meta")).unwrap();
    save_form(&meta, &std::fs::read(dir.join("boot.kern")).unwrap()).unwrap()
}

fn replay(
    rig: &Rig,
    spec: &TargetSpec,
    bundle: &Bundle,
    allow: bool,
) -> Result<ReplayOutcome, EngineError> {
    let options = ReplayOptions {
        allow_environment_change: allow,
    };
    backend(rig).replay_with(spec, bundle, options)
}

fn found(rig: &Rig, spec: &TargetSpec) -> Bundle {
    let (out, _) = run(rig, spec);
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    rig.forget_calls();
    Bundle::decode(&out.failure.unwrap().bundle).unwrap()
}

/// The known sizes are those of saves that the two versions really wrote.
#[test]
fn the_known_sizes_are_those_of_real_saves() {
    let saves: Vec<serde_json::Value> = serde_json::from_str(REAL_SAVES).unwrap();
    let forms: Vec<SaveForm> = saves
        .iter()
        .map(|save| {
            let entry = |name: &str| {
                let all = save["meta"]["kern_structs"].as_array().unwrap();
                all.iter().find(|e| e["device"] == name).unwrap().clone()
            };
            let mut kern = vec![0u8; save["kern_bytes"].as_u64().unwrap() as usize];
            let vm = entry("vm")["file_offset"].as_u64().unwrap() as usize;
            for (at, name) in [(228, "vm_format"), (232, "vm_area_bytes")] {
                let word = save[name].as_u64().unwrap() as u32;
                kern[vm + at..][..4].copy_from_slice(&word.to_le_bytes());
            }
            let form = save_form(&save["meta"].to_string(), &kern).unwrap();
            assert_eq!(entry("vmcx")["size"], form.vmcx_bytes());
            form
        })
        .collect();
    assert_eq!(forms, [SaveForm::Bytes1155, SaveForm::Bytes1171]);
}

#[test]
fn a_run_works_with_either_version_and_its_saves_are_of_that_version() {
    for (module, form) in [
        (INSTALLED, SaveForm::Bytes1155),
        (NEXT, SaveForm::Bytes1171),
    ] {
        let rig = rig("tm-either", module, &["user"; 4]);
        let (out, _) = run(&rig, &user_spec(&rig, AMPLE_SECS));
        assert_eq!(out.status, RunStatus::Passed, "{module}: {:?}", out.error);
        assert_eq!(out.trials, 1);
        assert_eq!(form_in(&kept(&rig)[0]), form);
    }
}

/// Installing the next version and going back: the save of each serves only that one.
#[test]
fn a_kept_save_of_the_other_version_is_never_used_and_serves_again_after_going_back() {
    let rig = rig("tm-back", INSTALLED, &["user"; 12]);
    let spec = user_spec(&rig, AMPLE_SECS);
    for (module, prepared, saves) in [
        (INSTALLED, 1, 1),
        (NEXT, 2, 2),
        (INSTALLED, 2, 2),
        (NEXT, 2, 2),
    ] {
        load(&rig, &[module]);
        let (out, notices) = run(&rig, &spec);
        assert_eq!(out.status, RunStatus::Passed, "{module}: {:?}", out.error);
        assert_eq!(
            (prepares(&rig), kept(&rig).len()),
            (prepared, saves),
            "{notices:?}"
        );
    }
}

/// A save that lies under this input's name and is of the other version, as a build that knew only one could have left.
#[test]
fn a_save_of_the_other_version_under_this_inputs_name_is_prepared_again() {
    let rig = rig("tm-moved", INSTALLED, &["user"; 12]);
    let spec = user_spec(&rig, AMPLE_SECS);
    run(&rig, &spec);
    let ours = kept(&rig)[0].clone();
    load(&rig, &[NEXT]);
    run(&rig, &spec);
    let theirs = kept(&rig).into_iter().find(|d| *d != ours).unwrap();
    std::fs::remove_dir_all(&ours).unwrap();
    std::fs::rename(theirs, &ours).unwrap();
    load(&rig, &[INSTALLED]);
    rig.forget_calls();
    let (out, notices) = run(&rig, &spec);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    assert_eq!(prepares(&rig), 1);
    assert!(
        notices.iter().any(
            |l| l.contains("it was made by another version of the vmm module; preparing again")
        ),
        "{notices:?}"
    );
    assert_eq!(form_in(&ours), SaveForm::Bytes1155);
}

#[test]
fn a_finding_of_the_other_version_is_a_changed_environment() {
    for (then, now) in [(INSTALLED, NEXT), (NEXT, INSTALLED)] {
        let rig = rig("tm-finding", then, &["user", "user exit=3"]);
        let spec = user_spec(&rig, AMPLE_SECS);
        let bundle = found(&rig, &spec);
        // Only the newer version is named, so that the ids and the findings of earlier builds stay what they were.
        let named = bundle.params.get(PART).map(String::as_str);
        assert_eq!(named, (then == NEXT).then_some("1171"));
        assert!(replay(&rig, &spec, &bundle, false).unwrap().reproduced);

        load(&rig, &[now]);
        rig.forget_calls();
        let said = replay(&rig, &spec, &bundle, false).unwrap_err();
        assert!(
            matches!(said, EngineError::EnvironmentMismatch(_)),
            "{said:?}"
        );
        let said = said.to_string();
        assert!(
            said.contains("the version of the vmm module changed"),
            "{said}"
        );
        assert!(
            !said.contains("the kernel module changed"),
            "the file is the same: {said}"
        );
        assert!(backend(&rig)
            .confirm(
                &spec,
                None,
                &bundle,
                &ConfirmRequest::default(),
                &mut |_| true
            )
            .is_err());
        assert!(rig.starts().is_empty(), "nothing was run");

        rig.modes(&["user", "user"]);
        let out = replay(&rig, &spec, &bundle, true).unwrap();
        assert!(out.environment_changed && !out.reproduced, "{out:?}");
        assert!(
            out.inconclusive.is_some(),
            "no change of behaviour is claimed: {out:?}"
        );
    }
}

#[test]
fn a_version_that_cannot_be_told_is_refused_with_the_reason_before_anything_starts() {
    for module in ["module=mixed", "module=stock", "module=silent"] {
        let rig = rig("tm-untold", INSTALLED, &["user", "user exit=3"]);
        let spec = user_spec(&rig, AMPLE_SECS);
        let bundle = found(&rig, &spec);
        load(&rig, &[module]);
        let why = "which version of the vmm module is loaded cannot be told";
        let (out, _) = run(&rig, &spec);
        assert_eq!(out.status, RunStatus::Error, "{module}");
        let said = out.error.unwrap();
        assert!(said.contains(why), "{said}");
        for allow in [false, true] {
            let said = replay(&rig, &spec, &bundle, allow).unwrap_err().to_string();
            assert!(said.contains(why), "{said}");
        }
        assert!(rig.starts().is_empty(), "{module}: {:?}", rig.starts());
    }
}

#[test]
fn a_save_that_is_not_what_the_loaded_version_writes_is_refused_and_not_kept() {
    for lines in [
        &[NEXT, "writes=installed"][..],
        &[INSTALLED, "writes=next"],
        &[INSTALLED, "cpu_entry=long"],
        &[NEXT, "cpu_entry=short"],
        &[NEXT, "vmcx_size=1172"],
        &[INSTALLED, "vmcx_size=1154"],
    ] {
        let rig = rig("tm-size", INSTALLED, &["user"; 4]);
        load(&rig, lines);
        let (out, _) = run(&rig, &user_spec(&rig, AMPLE_SECS));
        assert_eq!(out.status, RunStatus::Error, "{lines:?}");
        let said = out.error.unwrap();
        assert!(said.contains(InfraKind::ModuleMismatch.text()), "{said}");
        assert_eq!(rig.starts().len(), 1, "{lines:?}: only the prepare");
        assert!(kept(&rig).is_empty(), "{lines:?}");
    }
}

#[test]
fn a_version_exchanged_after_the_prepare_gets_no_save_of_the_other() {
    let rig = rig("tm-exchanged", INSTALLED, &["", ""]);
    let session = rig.session();
    let prepared = session.prepare(INPUTS).unwrap();
    load(&rig, &[NEXT]);
    let starts = rig.starts().len();
    let e = session.restore_trial(&prepared, 0, INPUTS).unwrap_err();
    assert_eq!(e.kind, InfraKind::VmmChanged);
    assert_eq!(rig.starts().len(), starts);
}
