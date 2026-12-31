//! The END-code table of a crash-point session (crash-point mode): the codes and labels carry the slice or point index, the c(pk)
//! gates have their own codes, and chain mode keeps every code and label it has. Files are written under the
//! target directory.
use hairspring_dhyve::chain_end::{ChainChecks, ChainEnd, EndMode};
use hairspring_dhyve::checkpoint::{CheckpointRecord, RestoreKeys};
use hairspring_dhyve::ckptmeta::synthetic;
use hairspring_dhyve::vmname::Stamp;
use hairspring_dhyve::wire::Message;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT: AtomicU32 = AtomicU32::new(0);

fn scratch() -> PathBuf {
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("cr{}_{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &Path, memory: &[u8], stop_seq: u64) -> CheckpointRecord {
    std::fs::create_dir_all(dir).unwrap();
    let (meta, kern) = synthetic(0x1000);
    std::fs::write(dir.join("boot"), memory).unwrap();
    std::fs::write(dir.join("boot.kern"), kern).unwrap();
    std::fs::write(dir.join("boot.meta"), meta).unwrap();
    let keys = RestoreKeys::from_event(&Message {
        kind: 1,
        stop_seq,
        branch_count: 395_000,
        ..Message::default()
    });
    CheckpointRecord::read(&Stamp::from_counter(1), dir, keys).unwrap()
}

struct Set {
    root: PathBuf,
    c1: CheckpointRecord,
    points: Vec<CheckpointRecord>,
}

fn set() -> Set {
    let root = scratch();
    let c1 = write(&root.join("c1"), b"fake memory", 1);
    let points = (1..=3)
        .map(|k| {
            write(
                &root.join(format!("p{k}")),
                format!("fake mem.p{k}").as_bytes(),
                1 + k,
            )
        })
        .collect();
    Set { root, c1, points }
}

impl Drop for Set {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn rows() -> Vec<(ChainEnd, Option<&'static str>, &'static str)> {
    vec![
        (ChainEnd::StartRule, None, "END:WCAP"),
        (
            ChainEnd::CapReached,
            Some("CHAIN-INFRA:cap reached k={k}"),
            "END:CHAIN-CAP",
        ),
        (
            ChainEnd::CapDuringSave,
            Some("CHAIN-INFRA:cap reached during R6 k={k}"),
            "END:CHAIN-CAP",
        ),
        (
            ChainEnd::NoSecondStop,
            Some("CHAIN-INFRA:no second stop k={k}"),
            "END:CHAIN-FAIL",
        ),
        (
            ChainEnd::SecondStopNotAsRequired,
            Some("CHAIN-INFRA:second stop not as required k={k}"),
            "END:CHAIN-FAIL",
        ),
        (
            ChainEnd::SocketEnded,
            Some("CHAIN-INFRA:socket ended k={k}"),
            "END:CHAIN-FAIL",
        ),
        (
            ChainEnd::SaveFailed,
            Some("CHAIN-INFRA:R6 failed k={k}"),
            "END:CHAIN-FAIL",
        ),
        (
            ChainEnd::FilesAbsent,
            Some("CHAIN-INFRA:files absent k={k}"),
            "END:CHAIN-FAIL",
        ),
        (
            ChainEnd::ShutdownFailed,
            Some("CHAIN-INFRA:shutdown failed k={k}"),
            "END:CHAIN-FAIL",
        ),
        (
            ChainEnd::WrongStop,
            Some("CHAIN-INFRA:stopped at the wrong count k={k}"),
            "END:CHAIN-FAIL",
        ),
        (
            ChainEnd::OtherInfra,
            Some("CHAIN-INFRA:other k={k}"),
            "END:CHAIN-FAIL",
        ),
        (
            ChainEnd::C1ChangedInSlice,
            Some("CHAIN-INFRA:c1 changed k={k}"),
            "END:CKPT-CHANGED",
        ),
        (ChainEnd::C1ChangedBeforeRestore, None, "END:CKPT-CHANGED"),
        (ChainEnd::C2Size, Some("CP-FAIL:size k={k}"), "END:CP-CHECK"),
        (
            ChainEnd::C2Memsize,
            Some("CP-FAIL:memsize k={k}"),
            "END:CP-CHECK",
        ),
        (
            ChainEnd::C2Module,
            Some("CP-FAIL:module k={k}"),
            "END:CP-CHECK",
        ),
        (
            ChainEnd::C2Changed,
            Some("CP-FAIL:sha k={k}"),
            "END:CP-CHANGED",
        ),
        (ChainEnd::ThirdSave, None, "END:REPREPARE"),
    ]
}

#[test]
fn every_row_of_the_crash_table_has_its_code_and_its_label_with_k() {
    for (end, label, code) in rows() {
        for k in 1..=3u8 {
            let want = label.map(|l| l.replace("{k}", &k.to_string()));
            assert_eq!(end.label_in(EndMode::Crash, k), want, "{end:?} k={k}");
            assert_eq!(end.code_in(EndMode::Crash), code, "{end:?}");
        }
    }
}

/// The rows chain mode has, as they are written in the chain design's table: no `k`, `C2-` for the second checkpoint.
const CHAIN_MODE_LABEL_END: [(ChainEnd, Option<&str>, &str); 18] = [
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

#[test]
fn chain_mode_labels_and_codes_are_unchanged_byte_for_byte() {
    for (end, label, code) in CHAIN_MODE_LABEL_END {
        assert_eq!(end.label(), label, "{end:?}");
        assert_eq!(end.code(), code, "{end:?}");
        for k in [0, 1, 3] {
            assert_eq!(
                end.label_in(EndMode::Chain, k).as_deref(),
                label,
                "{end:?} k={k}"
            );
            assert_eq!(end.code_in(EndMode::Chain), code, "{end:?}");
        }
    }
}

#[test]
fn a_change_to_c1_before_a_restore_is_found_first_and_has_no_label() {
    let s = set();
    std::fs::write(s.c1.dir.join("boot"), b"changed").unwrap();
    let refs: Vec<&CheckpointRecord> = s.points.iter().collect();
    for point in 0..3 {
        let got = ChainChecks::default().before_point_restore(&s.c1, &refs, point);
        assert_eq!(got, Err((ChainEnd::C1ChangedBeforeRestore, 0)));
    }
    // With the c1 recheck off, c1 is not looked at.
    let off = ChainChecks {
        recheck_c1_before_c2_restore: false,
    };
    assert_eq!(off.before_point_restore(&s.c1, &refs, 1), Ok(()));
}

#[test]
fn a_changed_cp2_ends_cp_changed_before_a_restore_of_point_2() {
    let s = set();
    std::fs::write(s.points[1].dir.join("boot"), b"changed").unwrap();
    let refs: Vec<&CheckpointRecord> = s.points.iter().collect();
    let got = ChainChecks::default().before_point_restore(&s.c1, &refs, 1);
    assert_eq!(got, Err((ChainEnd::C2Changed, 2)));
    let (end, j) = got.unwrap_err();
    assert_eq!(end.code_in(EndMode::Crash), "END:CP-CHANGED");
    assert_eq!(
        end.label_in(EndMode::Crash, j).as_deref(),
        Some("CP-FAIL:sha k=2")
    );
}

#[test]
fn a_changed_cp1_is_found_before_a_restore_of_point_3() {
    let s = set();
    std::fs::write(s.points[0].dir.join("boot.meta"), b"changed").unwrap();
    let refs: Vec<&CheckpointRecord> = s.points.iter().collect();
    // The restore of point 3 is the one being asked; the changed one is point 1, and the label says so.
    let got = ChainChecks::default().before_point_restore(&s.c1, &refs, 2);
    assert_eq!(got, Err((ChainEnd::C2Changed, 1)));
    // The point being restored is looked at first: with both changed, a restore of point 3 reports point 3.
    std::fs::write(s.points[2].dir.join("boot"), b"changed").unwrap();
    let both = ChainChecks::default().before_point_restore(&s.c1, &refs, 2);
    assert_eq!(both, Err((ChainEnd::C2Changed, 3)));
}

#[test]
fn nothing_changed_passes_for_every_point() {
    let s = set();
    let refs: Vec<&CheckpointRecord> = s.points.iter().collect();
    for point in 0..3 {
        assert_eq!(
            ChainChecks::default().before_point_restore(&s.c1, &refs, point),
            Ok(())
        );
    }
}
