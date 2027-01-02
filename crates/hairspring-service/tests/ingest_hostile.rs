//! Hostile input: every case sends a batch a compromised worker might send and expects it refused: a bad row is
//! stored as a marked stand-in, a bad batch not at all.
mod common;

use common::*;
use hairspring_engine::config::MAX_TRIALS_CAP;
use hairspring_engine::kept_output::{
    output_json, output_json_with, End, Printed, MAX_ENDS, MAX_SERVICES, MAX_SERVICE_NAME_BYTES,
};
use hairspring_engine::trial_log::{counter, one_line, ReportedVerdict, TrialReport};
use hairspring_props::{AssertKind, DigestEntry, TrialDigest, Witness};
use hairspring_service::{LeasedJob, Service, ServiceError, ROW_REFUSED_REASON};
use hairspring_store::Store;
use std::sync::Arc;

/// The whole batch is refused and nothing is stored.
fn batch_refused(svc: &Service, store: &Arc<dyn Store>, job: &LeasedJob, batch: &[TrialReport]) {
    let err = svc.ingest_trials(&job.job_id, &local(), batch).unwrap_err();
    assert!(matches!(err, ServiceError::InvalidRequest(_)), "{err}");
    assert_eq!(store.count_trials(&job.run_id).unwrap(), 0);
    assert!(store.get_catalog(&job.run_id).unwrap().is_empty());
}

/// The row is refused: a marked stand-in that counts for nothing is stored, and nothing else of what it said
/// but its new ids. Gives how many of these the server holds.
fn refused(row: TrialReport) -> usize {
    let (svc, store, engine) = setup();
    let job = lease(&svc, &engine, &local());
    let (seq, updates) = (row.seq, row.catalog.len());
    let receipt = svc.ingest_trials(&job.job_id, &local(), &[row]).unwrap();
    assert_eq!((receipt.inserted, receipt.refused), (1, 1));
    let stored = store.get_trial(&job.run_id, seq).unwrap().unwrap();
    assert!(
        stored.reason.starts_with(ROW_REFUSED_REASON),
        "{}",
        stored.reason
    );
    assert!(!stored.rated && stored.detail_ref.is_none() && stored.output_ref.is_none());
    assert_eq!((stored.behaviour_hash, stored.schedule_fp), (None, None));
    // Its ids are kept only when they are good by themselves, all or none.
    let held = store.get_catalog(&job.run_id).unwrap();
    assert!(held.is_empty() || (held.len() == updates && held[0].prop_id == "a.id"));
    held.len()
}

fn one(seed: u64) -> TrialReport {
    Recorder::new().pass(seed, &props("a.id", AssertKind::Always, 3, 0))
}

#[test]
fn hostile_digests_are_refused() {
    let good = one(1);
    let mut garbage = good.clone();
    garbage.digest = vec![9, 9, 9];
    refused(garbage);
    let mut forged_version = good.clone();
    forged_version.digest[0] = 7;
    refused(forged_version);
    let mut empty = good.clone();
    empty.digest = Vec::new();
    refused(empty);
    // An index the catalog does not hold.
    let mut past = good.clone();
    let mut d = TrialDigest::decode(&past.digest).unwrap();
    d.entries[0].idx = 5;
    past.digest = d.encode();
    refused(past);
    // Counts that do not add up.
    let mut bad_counts = good.clone();
    let mut d = TrialDigest::decode(&bad_counts.digest).unwrap();
    d.entries[0].hits += 1;
    bad_counts.digest = d.encode();
    refused(bad_counts);
    // More witnesses than allowed.
    let mut many = good.clone();
    let entries: Vec<DigestEntry> = (0..65)
        .map(|i| DigestEntry {
            idx: if i == 0 { 0 } else { i },
            kind: AssertKind::Always,
            catalogued: true,
            conflicted: false,
            hits: 1,
            trues: 0,
            falses: 1,
            witness: Some(Witness {
                proc: "p1".into(),
                thread: "w".into(),
                ord: 1,
                vals: [0; 4],
            }),
            decl: None,
        })
        .collect();
    many.digest = TrialDigest {
        entries,
        ..TrialDigest::default()
    }
    .encode();
    refused(many);
    // An excluded trial carries no entries.
    let mut excluded = good.clone();
    let mut d = TrialDigest::decode(&excluded.digest).unwrap();
    d.flags.excluded = true;
    excluded.digest = d.encode();
    refused(excluded);
}

#[test]
fn hostile_catalog_updates_are_refused() {
    let good = one(1);
    let mutate = |f: &dyn Fn(&mut TrialReport)| {
        let mut r = good.clone();
        f(&mut r);
        r
    };
    let oversize = mutate(&|r| r.catalog[0].row.id = "x".repeat(129));
    let control = mutate(&|r| r.catalog[0].row.id = "a\u{1}b".to_string());
    let bidi = mutate(&|r| r.catalog[0].row.msg = "evil \u{202e} text".to_string());
    let long_msg = mutate(&|r| r.catalog[0].row.msg = "m".repeat(513));
    let gap = mutate(&|r| r.catalog[0].idx = 3);
    let nul = mutate(&|r| r.catalog[0].row.msg = "a\0b".to_string());
    for r in [oversize, control, bidi, long_msg, gap, nul] {
        assert_eq!(refused(r), 0);
    }
    let mut twice = good.clone();
    let mut again = twice.catalog[0].clone();
    again.idx = 1;
    twice.catalog.push(again);
    assert_eq!(refused(twice), 0);
}

#[test]
fn hostile_row_fields_are_refused() {
    let (svc, store, engine) = setup();
    let job = lease(&svc, &engine, &local());
    let good = one(1);
    type Mutation = Box<dyn Fn(&mut TrialReport)>;
    let cases: Vec<(&str, Mutation)> = vec![
        ("a long reason", Box::new(|r| r.reason = "r".repeat(501))),
        (
            "a reason with a newline",
            Box::new(|r| r.reason = "a\nb".to_string()),
        ),
        (
            "a reason with an escape",
            Box::new(|r| r.reason = "a\u{1b}[31m".to_string()),
        ),
        (
            "a bidi reason",
            Box::new(|r| r.reason = "a\u{202e}b".to_string()),
        ),
        (
            "a hash with punctuation",
            Box::new(|r| r.behaviour_hash = Some("x'; --".to_string())),
        ),
        (
            "a long fingerprint",
            Box::new(|r| r.schedule_fp = Some("a".repeat(65))),
        ),
        (
            "a fingerprint too short for a filter to find",
            Box::new(|r| r.schedule_fp = Some("a".repeat(15))),
        ),
        (
            "a fingerprint that is not hex",
            Box::new(|r| r.schedule_fp = Some("g".repeat(16))),
        ),
        (
            "an upper case fingerprint",
            Box::new(|r| r.schedule_fp = Some("A".repeat(16))),
        ),
        (
            "counters past the signed range",
            Box::new(|r| r.syscalls = u64::MAX),
        ),
        (
            "an elapsed time past the signed range",
            Box::new(|r| r.elapsed_ms = u64::MAX),
        ),
        (
            "a pass that timed out",
            Box::new(|r| {
                let mut d = TrialDigest::decode(&r.digest).unwrap();
                d.flags.inconclusive = true;
                r.digest = d.encode();
            }),
        ),
        (
            "a pass whose property failed",
            Box::new(|r| {
                let mut d = TrialDigest::decode(&r.digest).unwrap();
                d.entries[0].falses = 1;
                d.entries[0].hits = d.entries[0].trues + 1;
                r.digest = d.encode();
            }),
        ),
    ];
    for (what, f) in cases {
        println!("{what}");
        let mut r = good.clone();
        f(&mut r);
        refused(r);
    }
    for seq in [MAX_TRIALS_CAP, u64::MAX] {
        let mut r = good.clone();
        r.seq = seq;
        batch_refused(&svc, &store, &job, &[r]);
    }
}

#[test]
fn hostile_detail_and_output_are_refused() {
    let (svc, _store, engine) = setup();
    let job = lease(&svc, &engine, &local());
    let good = one(1);
    let detail = |s: String| {
        let mut r = good.clone();
        r.detail = Some(s);
        r
    };
    let output = |s: String| {
        let mut r = good.clone();
        r.output = Some(s);
        r
    };
    let cases = vec![
        detail("not json".to_string()),
        detail("{\"v\":9}".to_string()),
        detail(" ".repeat(256 * 1024 + 1)),
        output("not json".to_string()),
        output("[1,2]".to_string()),
        output("{\"stdout\":1}".to_string()),
        output("{\"stdout\":\"a\",\"stderr\":\"b\",\"extra\":\"c\"}".to_string()),
        output(format!(
            "{{\"stdout\":\"{}\",\"stderr\":\"\"}}",
            "a".repeat(128 * 1024)
        )),
    ];
    for r in cases {
        refused(r);
    }
    let mut ok = good.clone();
    ok.output = Some("{\"stdout\":\"fine\",\"stderr\":\"\"}".to_string());
    svc.ingest_trials(&job.job_id, &local(), &[ok]).unwrap();
}

#[test]
fn a_kept_output_may_carry_omitted_byte_counts_and_is_stored() {
    let (svc, store, engine) = setup();
    let job = lease(&svc, &engine, &local());
    let mut report = one(1);
    report.output = Some(
        serde_json::json!({
            "stdout": "head\n[... 1951459 bytes omitted ...]\ntail\n",
            "stderr": "",
            "stdout_omitted_bytes": 1_951_459u64,
            "stderr_omitted_bytes": 0u64,
        })
        .to_string(),
    );
    svc.ingest_trials(&job.job_id, &local(), &[report]).unwrap();
    assert_eq!(store.count_trials(&job.run_id).unwrap(), 1);
}

#[test]
fn a_kept_output_may_hold_other_services_and_say_that_more_was_lost() {
    let (svc, store, engine) = setup();
    let job = lease(&svc, &engine, &local());
    let half = Printed {
        stdout: b"half",
        stderr: b"",
        incomplete: true,
        cut_at_ns: Some(7),
    };
    let mut report = one(1);
    report.output = Some(output_json(half, &[("db", half)]));
    svc.ingest_trials(&job.job_id, &local(), &[report]).unwrap();
    assert_eq!(store.count_trials(&job.run_id).unwrap(), 1);
}

#[test]
fn a_kept_output_may_say_how_services_ended() {
    let (svc, store, engine) = setup();
    let job = lease(&svc, &engine, &local());
    let ends = [("db", End::Code(255)), ("check", End::Signal(9))];
    let most = [("db", End::Code(0)); MAX_ENDS];
    let mut rec = Recorder::new();
    let reports: Vec<_> = [&ends[..], &most[..], &[]]
        .iter()
        .zip(1..)
        .map(|(ends, seq)| {
            let mut report = rec.pass(seq, &props("a.id", AssertKind::Always, 3, 0));
            report.output = Some(output_json_with(
                Printed::default(),
                &[],
                Some(ends),
                &Default::default(),
            ));
            report
        })
        .collect();
    svc.ingest_trials(&job.job_id, &local(), &reports).unwrap();
    assert_eq!(store.count_trials(&job.run_id).unwrap(), 3);
}

#[test]
fn an_end_that_is_not_a_name_and_one_number_is_refused() {
    let good = r#"{"name":"a","code":0}"#;
    let too_many = vec![good; MAX_ENDS + 1].join(",");
    for ends in [
        "{}",
        "null",
        "[1]",
        r#"[{"name":"a"}]"#,
        r#"[{"code":0}]"#,
        r#"[{"name":"","code":0}]"#,
        r#"[{"name":"a\nb","code":0}]"#,
        r#"[{"name":"a","code":-1}]"#,
        r#"[{"name":"a","code":256}]"#,
        r#"[{"name":"a","code":"0"}]"#,
        r#"[{"name":"a","code":0,"signal":9}]"#,
        r#"[{"name":"a","code":0,"why":"x"}]"#,
        &format!("[{too_many}]"),
    ] {
        let mut report = one(1);
        report.output = Some(format!(r#"{{"stdout":"","stderr":"","ends":{ends}}}"#));
        refused(report);
    }
}

#[test]
fn omitted_byte_counts_must_be_non_negative_integers_and_nothing_else_is_allowed() {
    let output = |extra: &str| {
        let mut r = one(1);
        r.output = Some(format!("{{\"stdout\":\"a\",\"stderr\":\"b\",{extra}}}"));
        r
    };
    for extra in [
        "\"stdout_omitted_bytes\":-1",
        "\"stdout_omitted_bytes\":1.5",
        "\"stderr_omitted_bytes\":\"7\"",
        "\"stdout_omitted_bytes\":null",
        "\"stdout_omitted_bytes\":[1]",
        "\"other_omitted_bytes\":1",
        "\"incomplete\":false",
        "\"services\":{}",
        "\"services\":[{\"stdout\":\"no name\"}]",
        "\"services\":[{\"name\":\"\"}]",
        "\"services\":[{\"name\":\"a\\nb\"}]",
        "\"services\":[{\"name\":\"a\",\"services\":[]}]",
        "\"services\":[{\"name\":\"a\",\"stdout\":1}]",
        "\"incomplete\":\"yes\"",
        "\"faults\":[]",
        "\"faults\":{\"window_ns\":1}",
        "\"faults\":{\"window_ns\":1,\"planned\":[],\"more\":1}",
        "\"faults\":{\"window_ns\":1,\"start\":\"<b>\",\"planned\":[]}",
        "\"faults\":{\"window_ns\":1,\"planned\":[{\"number\":1,\"kind\":\"?\",\"service\":\"a\",\"start_ns\":1,\"length_ns\":1}]}",
        "\"faults\":{\"window_ns\":1,\"planned\":[{\"number\":1,\"kind\":\"delay\",\"service\":\"a\",\"start_ns\":1,\"length_ns\":1,\"amount\":4294967296}]}",
        "\"faults\":{\"window_ns\":1,\"planned\":[{\"number\":1,\"kind\":\"loss\",\"service\":\"a\",\"start_ns\":1,\"length_ns\":1,\"amount\":501}]}",
        "\"order\":{}",
        "\"order\":[0]",
        "\"order\":[0,0]",
        "\"order\":[-2,1]",
        "\"events\":[]",
        "\"events\":{\"list\":[]}",
        "\"events\":{\"list\":[],\"lost\":-1}",
        "\"events\":{\"list\":[{\"seq\":1,\"at_ns\":1,\"kind\":\"stop\",\"service\":\"a\\nb\"}],\"lost\":0}",
        "\"events\":{\"list\":[{\"seq\":1,\"at_ns\":1,\"kind\":\"<b>\"}],\"lost\":0}",
    ] {
        refused(output(extra));
    }
    // Each of them is sound, and there are not too many: only their bytes are.
    let event =
        serde_json::json!({"seq": 1, "at_ns": 1, "kind": "stop", "detail": "x".repeat(200)});
    let events = serde_json::json!({"list": vec![event; 300], "lost": 0}).to_string();
    assert!(events.len() > 64 * 1024 + 64);
    refused(output(&format!("\"events\":{events}")));
}

#[test]
fn an_oversized_batch_is_refused() {
    let (svc, store, engine) = setup();
    let job = lease(&svc, &engine, &local());
    let mut rec = Recorder::new();
    let batch: Vec<_> = (0..257)
        .map(|i| rec.pass(i, &props("a.id", AssertKind::Always, 1, 0)))
        .collect();
    batch_refused(&svc, &store, &job, &batch);
}

#[test]
fn only_the_lease_holder_may_send_trials_and_only_while_the_run_is_open() {
    let (svc, store, engine) = setup();
    let job = lease(&svc, &engine, &local());
    let stranger = svc.register_worker("stranger", "{}").unwrap();
    let err = svc
        .ingest_trials(&job.job_id, &stranger.id, &[one(1)])
        .unwrap_err();
    assert!(matches!(err, ServiceError::InvalidRequest(_)));
    assert_eq!(store.count_trials(&job.run_id).unwrap(), 0);
    svc.cancel_run(&job.run_id).unwrap();
    let err = svc
        .ingest_trials(&job.job_id, &local(), &[one(1)])
        .unwrap_err();
    assert!(matches!(err, ServiceError::InvalidRequest(_)));
    assert_eq!(store.count_trials(&job.run_id).unwrap(), 0);
}

fn rejected_with(svc: &Service, job: &LeasedJob, worker: &str, secret: Option<&str>) {
    let err = svc
        .ingest_trials_with_secret(&job.job_id, worker, secret, &[one(1)])
        .unwrap_err();
    assert!(matches!(err, ServiceError::InvalidRequest(_)), "{err}");
}

#[test]
fn a_trusted_workers_id_is_useless_without_its_secret() {
    let (svc, store, engine) = setup();
    let (owner, secret) = svc.register_remote_worker("owner", "{}").unwrap();
    svc.set_worker_trust(&owner.id, true).unwrap();
    let job = lease(&svc, &engine, &owner.id);
    // Another caller names the trusted worker's id.
    rejected_with(&svc, &job, &owner.id, None);
    rejected_with(&svc, &job, &owner.id, Some("not-the-secret"));
    rejected_with(&svc, &job, &owner.id, Some(""));
    // A second registered worker's own secret does not work under the owner's id either.
    let (_, other_secret) = svc.register_remote_worker("other", "{}").unwrap();
    rejected_with(&svc, &job, &owner.id, Some(&other_secret));
    assert_eq!(store.count_trials(&job.run_id).unwrap(), 0);
    // The owner, with its secret, is accepted and its rows count as trusted.
    svc.ingest_trials_with_secret(&job.job_id, &owner.id, Some(&secret), &[one(1)])
        .unwrap();
    assert!(svc.run_trust(&job.run_id).unwrap().unwrap().all_trusted);
}

#[test]
fn a_worker_registered_without_a_secret_cannot_send_trials_remotely() {
    let (svc, _, engine) = setup();
    let plain = svc.register_worker("plain", "{}").unwrap();
    let job = lease(&svc, &engine, &plain.id);
    rejected_with(&svc, &job, &plain.id, None);
    rejected_with(&svc, &job, &plain.id, Some("anything"));
}

#[test]
fn another_workers_secret_replayed_under_a_new_worker_id_is_refused() {
    let (svc, _, engine) = setup();
    let (_, victim_secret) = svc.register_remote_worker("victim", "{}").unwrap();
    let (attacker, _) = svc.register_remote_worker("attacker", "{}").unwrap();
    let job = lease(&svc, &engine, &attacker.id);
    rejected_with(&svc, &job, &attacker.id, Some(&victim_secret));
}

#[test]
fn the_local_prefix_cannot_be_claimed_by_a_remote_secret_holder() {
    let (svc, _, engine) = setup();
    let (_, secret) = svc.register_remote_worker("remote", "{}").unwrap();
    let job = lease(&svc, &engine, &local());
    // A worker id that merely starts with the local prefix is not registered and has no secret.
    let err = svc
        .ingest_trials_with_secret(&job.job_id, "local-not-ours", Some(&secret), &[one(1)])
        .unwrap_err();
    assert!(matches!(err, ServiceError::InvalidRequest(_)), "{err}");
}

#[test]
fn failure_text_in_a_declaration_is_held_to_the_same_limits_as_event_text() {
    use hairspring_props::{Decl, Loc};
    let good = one(1);
    for (msg, file) in [
        ("bidi \u{202e} text", "f.c"),
        ("line\nbreak", "f.c"),
        ("ansi \u{1b}[31m", "f.c"),
        ("ok", "evil\u{202e}.c"),
    ] {
        let mut r = good.clone();
        let mut d = TrialDigest::decode(&r.digest).unwrap();
        d.entries[0].decl = Some(Decl {
            msg: msg.to_string(),
            loc: Some(Loc {
                file: file.to_string(),
                line: 1,
                func: None,
            }),
        });
        // The codec refuses what it is asked to read; build the bytes by hand-encoding then corrupting nothing:
        // decoding must fail, so the service must too.
        r.digest = d.encode();
        refused(r);
    }
}

#[test]
fn the_other_services_of_an_output_and_their_names_are_limited() {
    let (svc, store, engine) = setup();
    let job = lease(&svc, &engine, &local());
    let with = |count: usize, name: &str| {
        let list = vec![serde_json::json!({ "name": name, "stdout": "a" }); count];
        let mut r = one(1);
        r.output = Some(serde_json::json!({ "stdout": "a", "services": list }).to_string());
        r
    };
    let longest = "n".repeat(MAX_SERVICE_NAME_BYTES);
    refused(with(MAX_SERVICES + 1, "db"));
    refused(with(1, &format!("{longest}n")));
    svc.ingest_trials(&job.job_id, &local(), &[with(MAX_SERVICES, &longest)])
        .unwrap();
    assert_eq!(store.count_trials(&job.run_id).unwrap(), 1);
}

/// What a guest chose reaches a row only through these two, so no guest can have a batch refused with them.
#[test]
fn a_reason_and_a_counter_made_from_a_guests_words_are_taken() {
    let (svc, store, engine) = setup();
    let job = lease(&svc, &engine, &local());
    let mut r = one(1);
    let text = "HAIRSPRING_VIOLATION: a\u{200b}b\u{202e}c\u{0}\n\u{1b}[31m".repeat(40);
    r.verdict = ReportedVerdict::Violation;
    r.reason = one_line(&text);
    r.work_ops = counter(u64::MAX);
    svc.ingest_trials(&job.job_id, &local(), &[r]).unwrap();
    assert_eq!(store.count_trials(&job.run_id).unwrap(), 1);
}

#[test]
fn a_trial_whose_output_the_worker_dropped_is_marked_as_over_the_allowance() {
    let (svc, store, engine) = setup();
    let job = lease(&svc, &engine, &local());
    let mut dropped = one(1);
    (dropped.output, dropped.detail) = (None, None);
    let plain = TrialReport {
        seq: 1,
        ..dropped.clone()
    };
    dropped.kept_dropped = true;
    let wire = serde_json::to_string(&plain).unwrap();
    assert!(
        !wire.contains("kept_dropped"),
        "only a trial that lost it has the key"
    );
    for r in [dropped, plain] {
        let sent: TrialReport = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        svc.ingest_trials(&job.job_id, &local(), &[sent]).unwrap();
    }
    let kept = |seq: u64| store.get_trial(&job.run_id, seq).unwrap().unwrap().kept;
    assert_eq!(
        (kept(0).as_str(), kept(1).as_str()),
        ("dropped_cap", "none")
    );
}
