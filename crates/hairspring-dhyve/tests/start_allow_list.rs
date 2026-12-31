//! The allow-list for a VM start checks the value of every option, not only its name. A start that is given a network
//! backend or a disk (either of which can make a library load a kernel module as root, or hand the guest a host device), a
//! path outside the run's own directory, or any value the builder does not produce, is refused.
use hairspring_dhyve::checkpoint::{CheckpointRecord, RestoreKeys};
use hairspring_dhyve::commands::{Approved, Commands, Refusal, SaveBudget};
use hairspring_dhyve::fwcfg::Inputs;
use hairspring_dhyve::host::HostConfig;
use hairspring_dhyve::layout::StateLayout;
use hairspring_dhyve::vmargs::{prepare_args, restore_args};
use hairspring_dhyve::vmname::{Stamp, VmName};
use std::path::PathBuf;
use std::sync::Arc;

struct Rig {
    host: HostConfig,
    commands: Commands,
    name: VmName,
    prepare: Vec<String>,
    restore: Vec<String>,
}

fn rig(tag: &str) -> Rig {
    let state = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("hsal-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&state);
    let host = HostConfig::new(
        "/w/bin/bhyve".into(),
        "/w/bin/bhyvectl".into(),
        "/w/lib".into(),
        state,
        "/w/img/kernel".into(),
        "/w/img/initrd".into(),
    );
    let stamp = Stamp::parse("20261201T0540Z").unwrap();
    let name = VmName::new(&stamp, 2).unwrap();
    let run = StateLayout::new(&host.state_dir, false).run_paths(&stamp, &name);
    let files = Inputs::new(1007, 0).write(&run.fwcfg_dir).unwrap();
    let record = CheckpointRecord {
        stamp: stamp.clone(),
        dir: StateLayout::new(&host.state_dir, false).checkpoint_dir(&stamp),
        hashes: ["a".into(), "b".into(), "c".into()],
        memory_seal: String::new(),
        keys: RestoreKeys {
            kind: hairspring_dhyve::wire::Kind::Ready,
            stop_seq: 1,
            branch_count: 395_000,
            vtime_ns: 777,
            probe_id: 0,
            probe_arg0: 0,
            vcpu_id: 0,
        },
        rip: 1,
    };
    Rig {
        commands: Commands::new(&host, &stamp),
        prepare: prepare_args(&host, &run, &files, &name),
        restore: restore_args(&host, &run, &files, &record, &name).unwrap(),
        name,
        host,
    }
}

fn approved(rig: &Rig, args: &[String]) -> Result<Approved, Refusal> {
    rig.commands.check(&rig.commands.bhyve(args))
}

/// `args` with the value that follows `flag` (the first one that starts with `prefix`) replaced by `value`.
fn with_value(args: &[String], flag: &str, prefix: &str, value: &str) -> Vec<String> {
    let mut out = args.to_vec();
    let at = (0..out.len() - 1)
        .find(|&i| out[i] == flag && out[i + 1].starts_with(prefix))
        .unwrap_or_else(|| panic!("no {flag} {prefix}"));
    out[at + 1] = value.to_string();
    out
}

#[test]
fn what_the_builder_produces_is_approved_for_both_shapes() {
    let rig = rig("good");
    assert_eq!(approved(&rig, &rig.prepare), Ok(Approved::Bhyve));
    assert_eq!(approved(&rig, &rig.restore), Ok(Approved::Bhyve));
}

#[test]
fn a_network_backend_or_a_disk_or_a_device_in_a_slot_or_a_console_is_refused() {
    let rig = rig("devices");
    for (flag, prefix, bad) in [
        (
            "-s",
            "31",
            "2,virtio-net,netgraph,path=ngctl,peerhook=ether,hook=vmlink",
        ),
        ("-s", "31", "2,virtio-net,tap0"),
        ("-s", "31", "2,virtio-net,vmnet0"),
        ("-s", "31", "3,virtio-blk,/dev/ada0"),
        ("-s", "31", "3,ahci-hd,/tmp/disk.img"),
        ("-s", "31", "31,lpc,extra"),
        ("-l", "com1", "com1,/dev/ttyu0"),
        ("-l", "com1", "com1,stdio"),
        ("-c", "1", "2"),
        ("-m", "256M", "64G"),
    ] {
        for args in [&rig.prepare, &rig.restore] {
            let hostile = with_value(args, flag, prefix, bad);
            assert_eq!(
                approved(&rig, &hostile),
                Err(Refusal::NotAllowed),
                "{flag} {bad}"
            );
        }
    }
}

#[test]
fn a_start_must_hold_the_guest_s_processor_to_the_set_core_and_to_no_other() {
    let rig = rig("guest-core");
    for args in [&rig.prepare, &rig.restore] {
        for bad in [
            "0:0", "0:2", "0:3", "1:1", "0:1,2", "0-1:1-2", "0:01", "0: 1", "1", "",
        ] {
            assert_eq!(
                approved(&rig, &with_value(args, "-p", "0:", bad)),
                Err(Refusal::NotAllowed),
                "{bad:?}"
            );
        }
        // Left out, the guest's processor would be on core 0 and nobody would be told.
        let at = args.iter().position(|a| a == "-p").unwrap();
        let mut without = args.to_vec();
        without.drain(at..at + 2);
        assert_eq!(approved(&rig, &without), Err(Refusal::NotAllowed));
        let mut twice = args.to_vec();
        twice.splice(at..at, ["-p".to_string(), "0:1".to_string()]);
        assert_eq!(approved(&rig, &twice), Err(Refusal::NotAllowed));
    }
    // The other way to give a core, as an option.
    let mut by_option = rig.prepare.clone();
    let at = by_option.len() - 1;
    by_option.splice(at..at, ["-o".to_string(), "vcpu.0.cpuset=0".to_string()]);
    assert_eq!(approved(&rig, &by_option), Err(Refusal::NotAllowed));
}

#[test]
fn a_start_for_another_core_than_the_session_s_is_refused() {
    let one = rig("core-one");
    for core in [2, 3] {
        let mut host = one.host.clone();
        host.core = core;
        let other = Commands::new(&host, &stamp());
        assert_eq!(
            other.check(&other.bhyve(&one.prepare)),
            Err(Refusal::NotAllowed)
        );
        let args = with_value(&one.prepare, "-p", "0:", &format!("0:{core}"));
        assert_eq!(other.check(&other.bhyve(&args)), Ok(Approved::Bhyve));
        // Half a change is refused too: the guest's processor moved and the process not.
        assert_eq!(
            one.commands.check(&one.commands.bhyve(&args)),
            Err(Refusal::NotAllowed)
        );
    }
}

#[test]
fn a_path_outside_the_run_or_the_session_is_refused_for_every_option_that_takes_one() {
    let rig = rig("paths");
    let outside = "/dev/ada0";
    for (flag, prefix, key) in [
        ("-o", "dhyve.director.control=", "dhyve.director.control"),
        ("-o", "dhyve.director.uart_log=", "dhyve.director.uart_log"),
        (
            "-o",
            "deterministic.state_manifest=",
            "deterministic.state_manifest",
        ),
        (
            "-o",
            "deterministic.state_regs=",
            "deterministic.state_regs",
        ),
        ("-o", "deterministic.state_mem=", "deterministic.state_mem"),
        (
            "-o",
            "deterministic.state_devices=",
            "deterministic.state_devices",
        ),
        ("-o", "linux.kernel=", "linux.kernel"),
        ("-o", "linux.initrd=", "linux.initrd"),
    ] {
        let hostile = with_value(&rig.prepare, flag, prefix, &format!("{key}={outside}"));
        assert_eq!(approved(&rig, &hostile), Err(Refusal::NotAllowed), "{key}");
    }
    let hostile = with_value(
        &rig.prepare,
        "-f",
        "name=opt/hs/seed",
        "name=opt/hs/seed,file=/etc/passwd",
    );
    assert_eq!(approved(&rig, &hostile), Err(Refusal::NotAllowed));
    let hostile = with_value(
        &rig.prepare,
        "-f",
        "name=opt/hs/seed",
        "name=opt/hs/other,file=/tmp/x",
    );
    assert_eq!(approved(&rig, &hostile), Err(Refusal::NotAllowed));
    let hostile = with_value(&rig.restore, "-r", "/", "/var/tmp/other/boot");
    assert_eq!(approved(&rig, &hostile), Err(Refusal::NotAllowed));
    let not_a_checkpoint = format!(
        "{}/ckpt/20261201T0540Z/boot.kern",
        rig.host.state_dir.display()
    );
    assert_eq!(
        approved(
            &rig,
            &with_value(&rig.restore, "-r", "/", &not_a_checkpoint)
        ),
        Err(Refusal::NotAllowed)
    );
}

#[test]
fn a_changed_value_of_a_fixed_option_is_refused() {
    let rig = rig("fixed");
    for (prefix, bad) in [
        ("dhyve.director.enabled=", "dhyve.director.enabled=false"),
        ("dhyve.log_mask=", "dhyve.log_mask=0xffff"),
        (
            "deterministic.max_branches=",
            "deterministic.max_branches=1",
        ),
        ("lpc.fwcfg=", "lpc.fwcfg=qemu,extra"),
        ("uuid=", "uuid=00000000-0000-0000-0000-000000000000"),
        ("linux.cmdline=", "linux.cmdline=init=/bin/sh"),
        (
            "dhyve.director.heuristic_ready_pattern=",
            "dhyve.director.heuristic_ready_pattern=x",
        ),
        ("deterministic.seed=", "deterministic.seed=-1"),
    ] {
        let hostile = with_value(&rig.prepare, "-o", prefix, bad);
        assert_eq!(approved(&rig, &hostile), Err(Refusal::NotAllowed), "{bad}");
    }
    let hostile = with_value(
        &rig.restore,
        "-o",
        "dhyve.director.restore.stop_seq=",
        "dhyve.director.restore.stop_seq=1;x",
    );
    assert_eq!(approved(&rig, &hostile), Err(Refusal::NotAllowed));
    let hostile = with_value(
        &rig.restore,
        "-o",
        "dhyve.director.restore.kind=",
        "dhyve.director.restore.kind=other",
    );
    assert_eq!(approved(&rig, &hostile), Err(Refusal::NotAllowed));
}

#[test]
fn an_extra_or_a_repeated_option_or_an_unknown_flag_is_refused() {
    let rig = rig("extra");
    let extra = |opt: &str| {
        let mut args = rig.prepare.clone();
        let last = args.pop().unwrap();
        args.extend(["-o".to_string(), opt.to_string(), last]);
        args
    };
    for opt in [
        "evil.option=1",
        "net.backend=netgraph",
        "dhyve.director.enabled=true",
        "uuid=x",
    ] {
        assert_eq!(
            approved(&rig, &extra(opt)),
            Err(Refusal::NotAllowed),
            "{opt}"
        );
    }
    let mut flag = rig.prepare.clone();
    let last = flag.pop().unwrap();
    flag.extend(["-S".to_string(), "x".to_string(), last]);
    assert_eq!(approved(&rig, &flag), Err(Refusal::NotAllowed));
    let mut dangling = rig.prepare.clone();
    let last = dangling.pop().unwrap();
    dangling.extend(["-o".to_string(), last]);
    assert_eq!(approved(&rig, &dangling), Err(Refusal::NotAllowed));
    let _ = &rig.name;
}

// The chained session keeps two checkpoints: c1 (the prepare's) and c2 (the slice's), a sibling directory of c1's.

fn stamp() -> Stamp {
    Stamp::parse("20261201T0540Z").unwrap()
}

fn c1_dir(rig: &Rig) -> PathBuf {
    StateLayout::new(&rig.host.state_dir, false).checkpoint_dir(&stamp())
}

fn c2_dir(rig: &Rig) -> PathBuf {
    StateLayout::new(&rig.host.state_dir, false).chain_checkpoint_dir(&stamp())
}

fn vm(run: u32) -> VmName {
    VmName::new(&stamp(), run).unwrap()
}

/// The prepare's commands (restore directory c1) and the session's one budget of two saves.
fn chained(tag: &str) -> (Rig, Arc<SaveBudget>) {
    let mut rig = rig(tag);
    let budget = Arc::new(SaveBudget::new());
    rig.commands = rig.commands.with_chain_saves(budget.clone());
    (rig, budget)
}

/// The slice's commands: a restore of c1, whose one save is c2.
fn slice_of(rig: &Rig, budget: &Arc<SaveBudget>) -> Commands {
    Commands::new(&rig.host, &stamp())
        .with_chain_saves(budget.clone())
        .with_checkpoint_dir(&c1_dir(rig))
}

/// The commands of a restore of c2.
fn on_c2(rig: &Rig, budget: &Arc<SaveBudget>) -> Commands {
    slice_of(rig, budget).with_checkpoint_dir(&c2_dir(rig))
}

/// A restore of `dir` as the builder gives it.
fn restore_of(rig: &Rig, dir: PathBuf, stop_seq: u64) -> Vec<String> {
    let run = StateLayout::new(&rig.host.state_dir, false).run_paths(&stamp(), &rig.name);
    let files = Inputs::new(1007, 0).write(&run.fwcfg_dir).unwrap();
    let record = CheckpointRecord {
        stamp: stamp(),
        dir,
        hashes: ["a".into(), "b".into(), "c".into()],
        memory_seal: String::new(),
        keys: RestoreKeys {
            kind: hairspring_dhyve::wire::Kind::Ready,
            stop_seq,
            branch_count: 395_000,
            vtime_ns: 777,
            probe_id: 0,
            probe_arg0: 0,
            vcpu_id: 0,
        },
        rip: 1,
    };
    restore_args(&rig.host, &run, &files, &record, &rig.name).unwrap()
}

/// `argv` with the checkpoint target replaced by `target`, written as it would be (`<target>/boot` unless `exact`).
fn saving_to(argv: &[String], target: &str) -> Vec<String> {
    let mut out = argv.to_vec();
    let at = out
        .iter()
        .position(|a| a.starts_with("--checkpoint="))
        .unwrap();
    out[at] = format!("--checkpoint={target}");
    out
}

/// Targets that are not this session's c1 or c2, each a slip a builder bug could make.
fn wrong_places(rig: &Rig) -> Vec<String> {
    let root = rig.host.state_dir.display();
    [
        "ckpt-c2",
        "ckpt-c2/other",
        "ckpt-c2/20261201T0540Z/..",
        "ckpt-c2/20261201T0540Z/../../ckpt/20261201T0540Z",
        "ckpt-c2/20261201T0540Z/sub",
        "ckpt-c2/20261201T0540Z/./sub/..",
        "ckpt-C2/20261201T0540Z",
        "ckpt-c2x/20261201T0540Z",
        "ckpt-c2-/20261201T0540Z",
        "ckpt/c2",
        "ckpt/other",
        "ckpt/20261201T0540Z/../20261201T0541Z",
        "ckpt/20261201T0540Z/ckpt-c2/20261201T0540Z",
        "elsewhere",
        "",
    ]
    .iter()
    .map(|relative| format!("{root}/{relative}/boot"))
    .chain([
        "/var/tmp/ckpt-c2/boot".to_string(),
        "ckpt-c2/20261201T0540Z/boot".to_string(),
    ])
    .collect()
}

#[test]
fn what_the_builder_produces_for_the_slice_and_for_c2_restores_is_approved() {
    let (rig, budget) = chained("a1");
    assert_eq!(
        rig.commands.check_run(&rig.commands.checkpoint(&vm(1))),
        Ok(Approved::Checkpoint)
    );
    let slice = slice_of(&rig, &budget);
    assert_eq!(
        slice.check_run(&slice.checkpoint_c2(&vm(1))),
        Ok(Approved::Checkpoint)
    );
    assert_eq!(slice.check(&slice.bhyve(&rig.restore)), Ok(Approved::Bhyve));
    let on_c2 = on_c2(&rig, &budget);
    let restore = restore_of(&rig, c2_dir(&rig), 2);
    assert_eq!(on_c2.check(&on_c2.bhyve(&restore)), Ok(Approved::Bhyve));
    assert_eq!(
        c2_dir(&rig),
        rig.host.state_dir.join("ckpt-c2").join("20261201T0540Z")
    );
    assert!(!c2_dir(&rig).starts_with(c1_dir(&rig)));
    let one = StateLayout::new(&rig.host.state_dir, true).chain_checkpoint_dir(&stamp());
    assert_eq!(one, rig.host.state_dir.join("ckpt-c2"));
}

#[test]
fn a_restore_from_any_directory_but_this_sessions_c1_or_c2_is_refused() {
    let (rig, budget) = chained("a2");
    let slice = slice_of(&rig, &budget);
    let on_c2 = on_c2(&rig, &budget);
    let of_c2 = restore_of(&rig, c2_dir(&rig), 2);
    // A restore is for the one directory its commands were given: the other one is refused.
    assert_eq!(slice.check(&slice.bhyve(&of_c2)), Err(Refusal::NotAllowed));
    assert_eq!(
        on_c2.check(&on_c2.bhyve(&rig.restore)),
        Err(Refusal::NotAllowed)
    );
    for target in wrong_places(&rig) {
        for commands in [&slice, &on_c2] {
            let hostile = with_value(&of_c2, "-r", "/", &target);
            assert_eq!(
                commands.check(&commands.bhyve(&hostile)),
                Err(Refusal::NotAllowed),
                "{target}"
            );
        }
    }
}

#[test]
fn a_checkpoint_into_the_restore_directory_is_refused_for_the_slice() {
    let (rig, budget) = chained("a3");
    let slice = slice_of(&rig, &budget);
    // The slice restores c1, so a save into c1 would overwrite what every control restore reads.
    assert_eq!(
        slice.check_run(&slice.checkpoint(&vm(1))),
        Err(Refusal::NotAllowed)
    );
    assert_eq!(
        slice.check(&slice.checkpoint(&vm(1))),
        Err(Refusal::NotAllowed)
    );
    // A restore of c2 saves into neither directory.
    let on_c2 = on_c2(&rig, &budget);
    assert_eq!(
        on_c2.check_run(&on_c2.checkpoint(&vm(1))),
        Err(Refusal::NotAllowed)
    );
    assert_eq!(
        on_c2.check_run(&on_c2.checkpoint_c2(&vm(1))),
        Err(Refusal::NotAllowed)
    );
    // The refusals used nothing up: the slice's own save is still there, and so is the prepare's.
    assert_eq!(
        slice.check_run(&slice.checkpoint_c2(&vm(1))),
        Ok(Approved::Checkpoint)
    );
    assert_eq!(
        rig.commands.check_run(&rig.commands.checkpoint(&vm(1))),
        Ok(Approved::Checkpoint)
    );
}

#[test]
fn a_checkpoint_anywhere_else_or_with_dotdot_is_still_refused() {
    let (rig, budget) = chained("a4");
    let slice = slice_of(&rig, &budget);
    for target in wrong_places(&rig) {
        for commands in [&slice, &rig.commands] {
            let argv = saving_to(&slice.checkpoint_c2(&vm(1)), &target);
            assert_eq!(
                commands.check_run(&argv),
                Err(Refusal::NotAllowed),
                "{target}"
            );
            assert_eq!(commands.check(&argv), Err(Refusal::NotAllowed), "{target}");
        }
    }
    // Not another file of the directory, and not another session's stamp.
    let other_file = saving_to(
        &slice.checkpoint_c2(&vm(1)),
        &format!("{}/boot.kern", c2_dir(&rig).display()),
    );
    assert_eq!(slice.check_run(&other_file), Err(Refusal::NotAllowed));
    let foreign = VmName::new(&Stamp::parse("20261202T0000Z").unwrap(), 1).unwrap();
    assert_eq!(
        slice.check_run(&slice.checkpoint_c2(&foreign)),
        Err(Refusal::NotAllowed)
    );
    // Without the chain's saves enabled, c2 is not a target at all, and c1 is as it was.
    let plain = Commands::new(&rig.host, &stamp());
    assert_eq!(
        plain.check_run(&plain.checkpoint_c2(&vm(1))),
        Err(Refusal::NotAllowed)
    );
    assert_eq!(
        plain.check_run(&plain.checkpoint(&vm(1))),
        Ok(Approved::Checkpoint)
    );
    assert_eq!(
        plain.check_run(&plain.checkpoint(&vm(1))),
        Ok(Approved::Checkpoint)
    );
}

#[test]
fn a_c2_directory_or_boot_file_that_is_a_link_is_refused_whatever_it_points_at() {
    let (rig, budget) = chained("a4link");
    let slice = slice_of(&rig, &budget);
    let (c1, c2) = (c1_dir(&rig), c2_dir(&rig));
    std::fs::create_dir_all(&c1).unwrap();
    std::fs::create_dir_all(c2.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&c1, &c2).unwrap();
    assert_eq!(
        slice.check_run(&slice.checkpoint_c2(&vm(1))),
        Err(Refusal::NotAllowed)
    );
    std::fs::remove_file(&c2).unwrap();
    std::fs::create_dir_all(&c2).unwrap();
    std::os::unix::fs::symlink(c1.join("boot"), c2.join("boot")).unwrap();
    assert_eq!(
        slice.check_run(&slice.checkpoint_c2(&vm(1))),
        Err(Refusal::NotAllowed)
    );
    // The root save writes all three files, so a link at any of them is refused.
    std::fs::remove_file(c2.join("boot")).unwrap();
    for file in ["boot.kern", "boot.meta"] {
        std::os::unix::fs::symlink(c1.join(file), c2.join(file)).unwrap();
        assert_eq!(
            slice.check_run(&slice.checkpoint_c2(&vm(1))),
            Err(Refusal::NotAllowed),
            "{file}"
        );
        std::fs::remove_file(c2.join(file)).unwrap();
    }
    // The state's own ckpt-c2 parent as a link is refused too.
    std::fs::remove_dir_all(c2.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&c1, c2.parent().unwrap()).unwrap();
    assert_eq!(
        slice.check_run(&slice.checkpoint_c2(&vm(1))),
        Err(Refusal::NotAllowed)
    );
    // Refusals used nothing up: a clean directory is approved once the links are gone.
    std::fs::remove_file(c2.parent().unwrap()).unwrap();
    assert_eq!(
        slice.check_run(&slice.checkpoint_c2(&vm(1))),
        Ok(Approved::Checkpoint)
    );
    let _ = std::fs::remove_dir_all(&rig.host.state_dir);
}

#[test]
fn a_plain_restore_approves_no_save_into_the_directory_it_restores_or_into_c2() {
    let rig = rig("plain");
    let restore = Commands::new(&rig.host, &stamp()).with_checkpoint_dir(&c1_dir(&rig));
    for argv in [restore.checkpoint(&vm(1)), restore.checkpoint_c2(&vm(1))] {
        assert_eq!(restore.check(&argv), Err(Refusal::NotAllowed));
        assert_eq!(restore.check_run(&argv), Err(Refusal::NotAllowed));
    }
    // A prepare, which restores nothing, still saves into its own directory.
    let prepare = Commands::new(&rig.host, &stamp());
    assert_eq!(
        prepare.check_run(&prepare.checkpoint(&vm(1))),
        Ok(Approved::Checkpoint)
    );
}

#[test]
fn a_third_r6_or_a_second_save_into_either_directory_is_refused() {
    let (rig, budget) = chained("a5");
    let slice = slice_of(&rig, &budget);
    // A second prepare cannot overwrite c1, whichever commands or VM name ask.
    assert_eq!(
        rig.commands.check_run(&rig.commands.checkpoint(&vm(1))),
        Ok(Approved::Checkpoint)
    );
    assert_eq!(
        rig.commands.check_run(&rig.commands.checkpoint(&vm(1))),
        Err(Refusal::NotAllowed)
    );
    assert_eq!(
        rig.commands.check_run(&rig.commands.checkpoint(&vm(2))),
        Err(Refusal::NotAllowed)
    );
    let another = Commands::new(&rig.host, &stamp()).with_chain_saves(budget.clone());
    assert_eq!(
        another.check_run(&another.checkpoint(&vm(1))),
        Err(Refusal::NotAllowed)
    );
    // The slice's one save goes through once, and then both are used.
    assert_eq!(
        slice.check_run(&slice.checkpoint_c2(&vm(1))),
        Ok(Approved::Checkpoint)
    );
    assert_eq!(
        slice.check_run(&slice.checkpoint_c2(&vm(1))),
        Err(Refusal::NotAllowed)
    );
    assert_eq!(
        slice.check_run(&slice.checkpoint_c2(&vm(2))),
        Err(Refusal::NotAllowed)
    );
    assert_eq!(
        another.check_run(&another.checkpoint_c2(&vm(3))),
        Err(Refusal::NotAllowed)
    );
    // Asking about a command does not use a save up; only running one does.
    let (fresh, budget) = chained("a5b");
    let slice = slice_of(&fresh, &budget);
    for _ in 0..3 {
        assert_eq!(
            slice.check(&slice.checkpoint_c2(&vm(1))),
            Ok(Approved::Checkpoint)
        );
    }
    assert_eq!(
        slice.check_run(&slice.checkpoint_c2(&vm(1))),
        Ok(Approved::Checkpoint)
    );
    // The other commands are not counted.
    assert_eq!(
        slice.check_run(&slice.destroy(&vm(2))),
        Ok(Approved::Destroy)
    );
    assert_eq!(
        slice.check_run(&slice.destroy(&vm(2))),
        Ok(Approved::Destroy)
    );
}

#[test]
fn a_save_whose_boot_file_already_exists_is_refused_and_uses_nothing_up() {
    let (rig, budget) = chained("a6");
    let slice = slice_of(&rig, &budget);
    let (c1, c2) = (c1_dir(&rig), c2_dir(&rig));
    for dir in [&c1, &c2] {
        std::fs::create_dir_all(dir).unwrap();
    }
    // A checkpoint is already there (a relaunched driver has a fresh budget, so only the file can say so).
    std::fs::write(c1.join("boot"), b"old").unwrap();
    std::fs::write(c2.join("boot"), b"old").unwrap();
    assert_eq!(
        rig.commands.check_run(&rig.commands.checkpoint(&vm(1))),
        Err(Refusal::NotAllowed)
    );
    assert_eq!(
        slice.check_run(&slice.checkpoint_c2(&vm(1))),
        Err(Refusal::NotAllowed)
    );
    // Without a chain budget the commands are what they always were: a save is approved whatever is on disk (the smallest
    // shape's behaviour is unchanged; a chained session is the one that looks at the file).
    let plain = Commands::new(&rig.host, &stamp());
    assert_eq!(
        plain.check_run(&plain.checkpoint(&vm(1))),
        Ok(Approved::Checkpoint)
    );
    // The refusals took nothing: once the files are gone, both saves are still there.
    std::fs::remove_file(c1.join("boot")).unwrap();
    std::fs::remove_file(c2.join("boot")).unwrap();
    assert_eq!(
        rig.commands.check_run(&rig.commands.checkpoint(&vm(1))),
        Ok(Approved::Checkpoint)
    );
    assert_eq!(
        slice.check_run(&slice.checkpoint_c2(&vm(1))),
        Ok(Approved::Checkpoint)
    );
    // Reading a plain check (not a run) says nothing about the file.
    std::fs::write(c2.join("boot"), b"old").unwrap();
    assert_eq!(
        slice.check(&slice.checkpoint_c2(&vm(1))),
        Ok(Approved::Checkpoint)
    );
}

#[test]
fn the_c2_save_is_allowed_only_for_a_restore_of_the_prepares_own_directory() {
    let (rig, budget) = chained("a7");
    let own = slice_of(&rig, &budget);
    assert_eq!(
        own.check(&own.checkpoint_c2(&vm(1))),
        Ok(Approved::Checkpoint)
    );
    let elsewhere = rig.host.state_dir.join("elsewhere");
    let spelled = rig
        .host
        .state_dir
        .join("ckpt/20261201T0540Z/../20261201T0540Z");
    for dir in [elsewhere, spelled, c2_dir(&rig)] {
        let other = Commands::new(&rig.host, &stamp())
            .with_chain_saves(budget.clone())
            .with_checkpoint_dir(&dir);
        assert_eq!(
            other.check_run(&other.checkpoint_c2(&vm(1))),
            Err(Refusal::NotAllowed),
            "{}",
            dir.display()
        );
    }
}

#[test]
fn any_of_the_three_files_already_there_refuses_a_chained_save() {
    for file in ["boot.kern", "boot.meta"] {
        let (rig, budget) = chained(&format!("a8{}", &file[5..]));
        let slice = slice_of(&rig, &budget);
        let c2 = c2_dir(&rig);
        std::fs::create_dir_all(&c2).unwrap();
        // A partial c2 that holds only one of the other files.
        std::fs::write(c2.join(file), b"partial").unwrap();
        assert_eq!(
            slice.check_run(&slice.checkpoint_c2(&vm(1))),
            Err(Refusal::NotAllowed),
            "{file}"
        );
    }
}

/// The rig of a target whose limit is counted from the checkpoint, and the lists the builder gives it for a checkpoint taken at
/// `count` branches: the prepare (no limit) and the restore (the count plus the budget).
fn from_checkpoint(tag: &str, count: u64) -> (Rig, Vec<String>, Vec<String>, u64) {
    let mut rig = rig(tag);
    rig.host = rig
        .host
        .clone()
        .with_shape(rig.host.shape.limited_from_checkpoint());
    let run = StateLayout::new(&rig.host.state_dir, false).run_paths(&stamp(), &rig.name);
    let files = Inputs::new(1007, 0).write(&run.fwcfg_dir).unwrap();
    let record = CheckpointRecord {
        stamp: stamp(),
        dir: c1_dir(&rig),
        hashes: ["a".into(), "b".into(), "c".into()],
        memory_seal: String::new(),
        keys: RestoreKeys {
            kind: hairspring_dhyve::wire::Kind::Ready,
            stop_seq: 1,
            branch_count: count,
            vtime_ns: 777,
            probe_id: 0,
            probe_arg0: 0,
            vcpu_id: 0,
        },
        rip: 1,
    };
    let limit = rig.host.shape.trial_limit(count).unwrap();
    let prepare = prepare_args(&rig.host, &run, &files, &rig.name);
    let restore = restore_args(&rig.host, &run, &files, &record, &rig.name).unwrap();
    rig.commands = Commands::new(&rig.host, &stamp());
    (rig, prepare, restore, limit)
}

fn restore_commands(rig: &Rig, limit: Option<u64>) -> Commands {
    Commands::new(&rig.host, &stamp())
        .with_checkpoint_dir(&c1_dir(rig))
        .with_start_limit(limit)
}

fn check(commands: &Commands, args: &[String]) -> Result<Approved, Refusal> {
    commands.check(&commands.bhyve(args))
}

const BUDGET: u64 = 4_000_000_000;
const AT_20_BILLION: u64 = 20_000_000_000;

#[test]
fn from_the_checkpoint_a_prepare_without_a_limit_and_a_restore_with_the_count_plus_the_budget_are_approved(
) {
    let (rig, prepare, restore, limit) = from_checkpoint("fc-good", AT_20_BILLION);
    assert_eq!(limit, AT_20_BILLION + BUDGET);
    let prepare_commands = Commands::new(&rig.host, &stamp()).with_start_limit(None);
    assert_eq!(check(&prepare_commands, &prepare), Ok(Approved::Bhyve));
    assert_eq!(
        check(&restore_commands(&rig, Some(limit)), &restore),
        Ok(Approved::Bhyve)
    );
}

#[test]
fn from_the_checkpoint_a_restore_without_the_limit_or_with_the_old_one_or_one_off_is_refused() {
    let (rig, _, restore, limit) = from_checkpoint("fc-restore", AT_20_BILLION);
    let commands = restore_commands(&rig, Some(limit));
    let without = {
        let at = restore
            .iter()
            .position(|a| a.starts_with("deterministic.max_branches="))
            .unwrap();
        let mut args = restore.clone();
        args.drain(at - 1..=at);
        args
    };
    assert_eq!(check(&commands, &without), Err(Refusal::NotAllowed));
    for bad in [BUDGET, limit - 1, limit + 1, AT_20_BILLION, 0] {
        let hostile = with_value(
            &restore,
            "-o",
            "deterministic.max_branches=",
            &format!("deterministic.max_branches={bad}"),
        );
        assert_eq!(
            check(&commands, &hostile),
            Err(Refusal::NotAllowed),
            "{bad}"
        );
    }
}

#[test]
fn from_the_checkpoint_a_prepare_with_a_limit_is_refused_and_so_is_a_restore_that_expects_none() {
    let (rig, _, restore, _) = from_checkpoint("fc-prepare", AT_20_BILLION);
    let prepare_commands = Commands::new(&rig.host, &stamp()).with_start_limit(None);
    let power_on = self::rig("fc-power-on");
    assert_eq!(
        check(&prepare_commands, &power_on.prepare),
        Err(Refusal::NotAllowed),
        "a prepare with a limit"
    );
    assert_eq!(
        check(&restore_commands(&rig, None), &restore),
        Err(Refusal::NotAllowed),
        "a restore when a start without a limit is expected"
    );
    assert_eq!(
        check(&prepare_commands, &restore),
        Err(Refusal::NotAllowed),
        "a restore given to the prepare's commands"
    );
}

#[test]
fn from_the_checkpoint_commands_that_were_never_told_the_limit_refuse_every_start() {
    let (rig, prepare, restore, _) = from_checkpoint("fc-unset", AT_20_BILLION);
    let unset = Commands::new(&rig.host, &stamp());
    assert_eq!(check(&unset, &prepare), Err(Refusal::NotAllowed));
    let unset = Commands::new(&rig.host, &stamp()).with_checkpoint_dir(&c1_dir(&rig));
    assert_eq!(check(&unset, &restore), Err(Refusal::NotAllowed));
}

#[test]
fn from_power_on_the_limit_told_to_the_commands_changes_nothing() {
    let rig = rig("fc-power-on-told");
    for told in [None, Some(1), Some(BUDGET)] {
        let commands = Commands::new(&rig.host, &stamp()).with_start_limit(told);
        assert_eq!(check(&commands, &rig.prepare), Ok(Approved::Bhyve));
    }
    assert_eq!(approved(&rig, &rig.prepare), Ok(Approved::Bhyve));
}
