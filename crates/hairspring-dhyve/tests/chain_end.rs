//! The chain's END-code table (the chain design), the c2 gates (`compare_chain`) and
//! the re-check of c1 before a c2 restore. Files are written under the target directory.
use hairspring_dhyve::chain_end::{compare_chain, ChainChecks, ChainEnd};
use hairspring_dhyve::checkpoint::{CheckpointRecord, RestoreKeys};
use hairspring_dhyve::ckptmeta::{memsize, synthetic, synthetic_with_area};
use hairspring_dhyve::director::ChainOutcome;
use hairspring_dhyve::vmname::Stamp;
use hairspring_dhyve::wire::Message;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT: AtomicU32 = AtomicU32::new(0);

fn scratch() -> PathBuf {
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ce{}_{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn keys(stop_seq: u64) -> RestoreKeys {
    RestoreKeys::from_event(&Message {
        kind: 1,
        stop_seq,
        branch_count: 395_000,
        ..Message::default()
    })
}

/// A checkpoint in `dir` whose memory file is `memory` and whose meta is `meta`, read back as a record.
fn write(dir: &Path, memory: &[u8], meta: &str, stop_seq: u64) -> CheckpointRecord {
    std::fs::create_dir_all(dir).unwrap();
    let (_, kern) = synthetic(0x1000);
    std::fs::write(dir.join("boot"), memory).unwrap();
    std::fs::write(dir.join("boot.kern"), kern).unwrap();
    std::fs::write(dir.join("boot.meta"), meta).unwrap();
    CheckpointRecord::read(&Stamp::from_counter(1), dir, keys(stop_seq)).unwrap()
}

struct Pair {
    root: PathBuf,
    c1: CheckpointRecord,
    c2: CheckpointRecord,
}

fn pair() -> Pair {
    let root = scratch();
    let (meta, _) = synthetic(0x1000);
    let c1 = write(&root.join("c1"), b"fake memory", &meta, 1);
    let c2 = write(&root.join("c2"), b"fake mem.c2", &meta, 2);
    Pair { root, c1, c2 }
}

impl Drop for Pair {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn every_row_of_the_table_has_its_label_and_its_one_end_code() {
    let rows: [(ChainEnd, Option<&str>, &str); 18] = [
        (ChainEnd::StartRule, None, "END:WCAP"),
        (
            ChainEnd::CapReached,
            Some("CHAIN-INFRA:cap reached"),
            "END:CHAIN-CAP",
        ),
        (
            ChainEnd::CapDuringSave,
            Some("CHAIN-INFRA:cap reached during R6"),
            "END:CHAIN-CAP",
        ),
        (
            ChainEnd::NoSecondStop,
            Some("CHAIN-INFRA:no second stop"),
            "END:CHAIN-FAIL",
        ),
        (
            ChainEnd::SecondStopNotAsRequired,
            Some("CHAIN-INFRA:second stop not as required"),
            "END:CHAIN-FAIL",
        ),
        (
            ChainEnd::SocketEnded,
            Some("CHAIN-INFRA:socket ended"),
            "END:CHAIN-FAIL",
        ),
        (
            ChainEnd::SaveFailed,
            Some("CHAIN-INFRA:R6 failed"),
            "END:CHAIN-FAIL",
        ),
        (
            ChainEnd::FilesAbsent,
            Some("CHAIN-INFRA:files absent"),
            "END:CHAIN-FAIL",
        ),
        (
            ChainEnd::ShutdownFailed,
            Some("CHAIN-INFRA:shutdown failed"),
            "END:CHAIN-FAIL",
        ),
        (
            ChainEnd::WrongStop,
            Some("CHAIN-INFRA:stopped at the wrong count"),
            "END:CHAIN-FAIL",
        ),
        (
            ChainEnd::OtherInfra,
            Some("CHAIN-INFRA:other"),
            "END:CHAIN-FAIL",
        ),
        (
            ChainEnd::C1ChangedInSlice,
            Some("CHAIN-INFRA:c1 changed"),
            "END:CKPT-CHANGED",
        ),
        (ChainEnd::C1ChangedBeforeRestore, None, "END:CKPT-CHANGED"),
        (ChainEnd::C2Size, Some("C2-FAIL:size"), "END:C2-CHECK"),
        (ChainEnd::C2Memsize, Some("C2-FAIL:memsize"), "END:C2-CHECK"),
        (ChainEnd::C2Module, Some("C2-FAIL:module"), "END:C2-CHECK"),
        (ChainEnd::C2Changed, Some("C2-FAIL:sha"), "END:C2-CHANGED"),
        (ChainEnd::ThirdSave, None, "END:REPREPARE"),
    ];
    for (end, label, code) in rows {
        assert_eq!(end.label(), label, "{end:?}");
        assert_eq!(end.code(), code, "{end:?}");
    }
}

#[test]
fn a_kill_is_a_cap_during_r6_only_when_the_save_was_running() {
    assert_eq!(ChainEnd::of_cap(false), ChainEnd::CapReached);
    assert_eq!(ChainEnd::of_cap(true), ChainEnd::CapDuringSave);
}

#[test]
fn a_directors_outcome_maps_to_the_row_that_names_it() {
    assert_eq!(
        ChainEnd::of_outcome(ChainOutcome::NoSecondStop),
        Some(ChainEnd::NoSecondStop)
    );
    assert_eq!(
        ChainEnd::of_outcome(ChainOutcome::WrongSeq),
        Some(ChainEnd::SecondStopNotAsRequired)
    );
    assert_eq!(
        ChainEnd::of_outcome(ChainOutcome::NotHeld),
        Some(ChainEnd::SecondStopNotAsRequired)
    );
    assert_eq!(
        ChainEnd::of_outcome(ChainOutcome::CallbackFailed),
        Some(ChainEnd::SaveFailed)
    );
    assert_eq!(
        ChainEnd::of_outcome(ChainOutcome::Stopped),
        Some(ChainEnd::OtherInfra)
    );
    assert_eq!(ChainEnd::of_outcome(ChainOutcome::ShutDown), None);
}

#[test]
fn memsize_is_read_from_the_basic_metadata() {
    let (meta, _) = synthetic(1);
    assert_eq!(memsize(&meta), Ok(268_435_456));
    assert!(memsize("{}").is_err());
    assert!(memsize("not json").is_err());
}

#[test]
fn a_c2_of_the_same_memory_size_and_memsize_passes_and_kern_and_meta_sizes_gate_nothing() {
    let p = pair();
    assert_eq!(compare_chain(&p.c1, &p.c2), Ok(()));
    // Longer `.kern` and `.meta` files are recorded only, not gated.
    let mut meta = synthetic(0x1000).0;
    meta.push_str("    ");
    let longer = write(&p.root.join("c2b"), b"fake mem.c2", &meta, 2);
    assert_eq!(compare_chain(&p.c1, &longer), Ok(()));
}

#[test]
fn a_c2_memory_file_of_another_size_fails_the_size_gate() {
    let p = pair();
    let (meta, _) = synthetic(0x1000);
    let c2 = write(&p.root.join("c2b"), b"fake memory c2, longer", &meta, 2);
    assert_eq!(compare_chain(&p.c1, &c2), Err(ChainEnd::C2Size));
}

#[test]
fn a_c2_with_another_memsize_fails_the_memsize_gate() {
    let p = pair();
    let meta = synthetic(0x1000).0.replace("268435456", "134217728");
    let c2 = write(&p.root.join("c2b"), b"fake mem.c2", &meta, 2);
    assert_eq!(compare_chain(&p.c1, &c2), Err(ChainEnd::C2Memsize));
}

#[test]
fn a_c2_of_another_module_fails_the_module_gate() {
    let p = pair();
    let meta = synthetic(0x1000).0.replace("1155", "1139");
    std::fs::write(p.c2.dir.join("boot.meta"), meta).unwrap();
    assert_eq!(compare_chain(&p.c1, &p.c2), Err(ChainEnd::C2Module));
    // A known version is not enough: it must be the one that made c1.
    let (meta, kern) = synthetic_with_area(0x1000);
    std::fs::write(p.c2.dir.join("boot.meta"), meta).unwrap();
    std::fs::write(p.c2.dir.join("boot.kern"), kern).unwrap();
    assert_eq!(compare_chain(&p.c1, &p.c2), Err(ChainEnd::C2Module));
}

#[test]
fn a_c1_hash_failure_found_by_the_check_is_c1_changed_and_not_a_c2_gate() {
    // c1's files changed, and c2 also fails the size gate; the answer is c1 changed, END:CKPT-CHANGED.
    let p = pair();
    let (meta, _) = synthetic(0x1000);
    let c2 = write(&p.root.join("c2b"), b"fake memory c2, longer", &meta, 2);
    std::fs::write(p.c1.dir.join("boot"), b"changed.....").unwrap();
    let end = compare_chain(&p.c1, &c2).unwrap_err();
    assert_eq!(end, ChainEnd::C1ChangedInSlice);
    assert_eq!(end.code(), "END:CKPT-CHANGED");
    // And with only c1 changed, with nothing else wrong.
    assert_eq!(compare_chain(&p.c1, &p.c2), Err(ChainEnd::C1ChangedInSlice));
}

#[test]
fn c1_is_rechecked_before_a_c2_restore_by_default_and_a_change_is_ckpt_changed() {
    // The re-check is a setting, on by default.
    let p = pair();
    let checks = ChainChecks::default();
    assert!(checks.recheck_c1_before_c2_restore);
    assert_eq!(checks.before_c2_restore(&p.c1, &p.c2), Ok(()));
    std::fs::write(p.c1.dir.join("boot.kern"), b"changed").unwrap();
    let end = checks.before_c2_restore(&p.c1, &p.c2).unwrap_err();
    assert_eq!(end, ChainEnd::C1ChangedBeforeRestore);
    assert_eq!(end.code(), "END:CKPT-CHANGED");
    assert_eq!(
        end.label(),
        None,
        "the CHAIN= label already recorded is not changed"
    );
}

#[test]
fn with_the_recheck_off_a_changed_c1_is_not_looked_for_but_a_changed_c2_always_is() {
    let p = pair();
    let off = ChainChecks {
        recheck_c1_before_c2_restore: false,
    };
    std::fs::write(p.c1.dir.join("boot"), b"changed.....").unwrap();
    assert_eq!(off.before_c2_restore(&p.c1, &p.c2), Ok(()));
    std::fs::write(p.c2.dir.join("boot"), b"changed.....").unwrap();
    let end = off.before_c2_restore(&p.c1, &p.c2).unwrap_err();
    assert_eq!(end, ChainEnd::C2Changed);
    assert_eq!(end.code(), "END:C2-CHANGED");
}
