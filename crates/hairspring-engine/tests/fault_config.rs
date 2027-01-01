//! The `faults` table of a target: what may be written in it, which targets can have it, and what a command line changes.
use hairspring_core::faults::{FaultKind, Level, Settings, Start};
use hairspring_engine::config::{Config, TargetSpec};
use hairspring_engine::fault_config::{FaultChoice, Faults, RawFaults};

const DHYVE: &str = "[target.shop]\nkind = \"process\"\nbackend = \"dhyve\"\nrootfs = \"/srv/root\"\ncommand = [\"/bin/app\"]\n";
const NOT_HERE: &str = "only a target of kind = \"compose\" can have faults";

fn error_of(config: &str) -> String {
    Config::parse(config).unwrap_err().to_string()
}

fn settings(table: &str) -> Result<Settings, String> {
    toml::from_str::<RawFaults>(table)
        .map_err(|e| e.to_string())?
        .settings()
}

#[test]
fn a_process_target_with_faults_is_refused_because_nothing_carries_them_out() {
    let e = error_of(&format!("{DHYVE}[target.shop.faults]\nlevel = \"low\"\n"));
    assert!(e.contains(NOT_HERE) && e.contains("`shop`"), "{e}");
    // Off is refused too: a config never says something the run does not read.
    let e = error_of(&format!("{DHYVE}[target.shop.faults]\nlevel = \"off\"\n"));
    assert!(e.contains(NOT_HERE), "{e}");
    assert!(Config::parse(DHYVE).is_ok());
}

#[test]
fn no_other_kind_of_target_takes_faults_quietly() {
    for target in [
        "[target.a]\nkind = \"sim\"\nsim = \"x\"\n",
        "[target.a]\nkind = \"process\"\ncommand = [\"/bin/app\"]\n",
        "[target.a]\nkind = \"wasm\"\nmodule = \"m.wasm\"\n",
    ] {
        let e = error_of(&format!("{target}[target.a.faults]\nlevel = \"low\"\n"));
        assert!(e.contains(NOT_HERE), "{e}");
    }
}

/// The guest does not plan its faults anew yet when a seed starts from a moment inside a trial.
#[test]
fn no_target_has_both_faults_and_branch_points() {
    let compose =
        "[target.shop]\nkind = \"compose\"\nbackend = \"dhyve\"\npack = \"shop.hspack\"\n";
    let table = "[target.shop.faults]\nlevel = \"low\"\n";
    assert!(Config::parse(&format!("{compose}{table}")).is_ok());
    assert!(Config::parse(&format!("{DHYVE}branch_points = true\n")).is_ok());
    for (target, want) in [
        (compose, "both faults and `branch_points = true`"),
        (DHYVE, NOT_HERE),
    ] {
        let e = error_of(&format!("{target}branch_points = true\n{table}"));
        assert!(e.contains(want), "{e}");
    }
    // A table that puts no faults anywhere is none, and the command line cannot bring the two together either.
    let off = table.replace("low", "off");
    let points = Config::parse(&format!("{compose}branch_points = true\n{off}")).unwrap();
    let low = choice(Some(Level::Low), &[]);
    let e = points.targets["shop"].with_faults(&low).unwrap_err();
    assert!(e.to_string().contains("both faults and"), "{e}");
}

#[test]
fn a_mistake_in_the_table_is_said_first_and_no_value_is_repeated() {
    for (table, want) in [
        ("level = \"extreme\"", "off, low, medium, high"),
        (
            "kinds = [\"extreme\"]",
            "kill, restart, pause, cut, delay, loss",
        ),
        ("level = \"low\"\nkinds = [\"cut\", \"cut\"]", "twice"),
        ("level = \"low\"\nkinds = []", "no kind of fault"),
        ("start = \"extreme\"", "\"test\""),
        ("level = \"low\"\nwindow_ms = 50", "from 100 to 600000 ms"),
        (
            "[target.shop.faults.services]\ndb = \"extreme\"",
            "off, low, medium, high",
        ),
    ] {
        let e = error_of(&format!("{DHYVE}[target.shop.faults]\n{table}\n"));
        assert!(e.contains(want), "{table}: {e}");
        assert!(!e.contains("extreme") && !e.contains(NOT_HERE), "{e}");
    }
    assert!(
        error_of(&format!("{DHYVE}[target.shop.faults]\nspeed = 1\n")).contains("unknown field")
    );
}

#[test]
fn the_table_becomes_the_settings_of_the_plan() {
    assert_eq!(settings(""), Ok(Settings::default()));
    let got = settings(
        "level = \"medium\"\nkinds = [\"kill\", \"loss\"]\nwindow_ms = 3000\nquiet_ms = 0\nstart = \"asked\"\n[services]\ndb = \"off\"\nweb = \"high\"\n",
    )
    .unwrap();
    assert_eq!(
        got,
        Settings {
            level: Level::Medium,
            kinds: [FaultKind::Kill, FaultKind::Loss].into(),
            window_ms: 3000,
            quiet_ms: 0,
            start: Start::WhenAsked,
            services: [
                ("db".to_string(), Level::Off),
                ("web".to_string(), Level::High)
            ]
            .into(),
        }
    );
}

const SHOP: &str =
    "[target.shop]\nkind = \"compose\"\nbackend = \"dhyve\"\npack = \"shop.hspack\"\n";

fn shop(table: &str) -> Result<TargetSpec, String> {
    let config = format!("{SHOP}{table}\n");
    let config = Config::parse(&config).map_err(|e| e.to_string())?;
    Ok(config.targets["shop"].clone())
}

fn text(target: &TargetSpec) -> Option<String> {
    target.kind.faults().map(Faults::text)
}

const USUAL: &str = "kinds=restart,pause,cut window_ms=5000 quiet_ms=2000 start=test";

#[test]
fn a_compose_target_has_no_faults_unless_it_asks_for_them() {
    let plain = shop("").unwrap();
    assert_eq!(text(&plain), None);
    let json = serde_json::to_string(&plain.kind).unwrap();
    assert!(!json.contains("faults"), "{json}");
    for off in [
        "[target.shop.faults]",
        "[target.shop.faults]\nlevel = \"off\"",
        "[target.shop.faults]\nkinds = [\"cut\"]\n[target.shop.faults.services]\ndb = \"off\"",
    ] {
        assert_eq!(shop(off).unwrap().kind, plain.kind, "{off}");
    }
}

#[test]
fn kinds_that_are_left_out_are_the_usual_ones_that_the_guest_carries_out() {
    let on = shop("[target.shop.faults]\nlevel = \"low\"").unwrap();
    assert_eq!(text(&on), Some(format!("level=low {USUAL}")));
    let one = "[target.shop.faults]\nkinds = [\"cut\"]\nwindow_ms = 3000\n[target.shop.faults.services]\nweb = \"high\"";
    let one = shop(one).unwrap();
    assert_eq!(
        text(&one).unwrap(),
        "level=off kinds=cut window_ms=3000 quiet_ms=2000 start=test web=high"
    );
}

#[test]
fn what_the_guest_cannot_do_is_refused() {
    for (table, want) in [
        (
            "level = \"low\"\nstart = \"later\"",
            "`faults.start` must be",
        ),
        (
            "level = \"low\"\nwindow_ms = 14000",
            "`branch_limit` larger",
        ),
        ("level = \"extreme\"", "off, low, medium, high"),
    ] {
        let said = shop(&format!("[target.shop.faults]\n{table}")).unwrap_err();
        assert!(said.contains(want) && said.contains("`shop`"), "{said}");
        assert!(!said.contains("extreme"), "{said}");
    }
}

#[test]
fn faults_may_wait_until_the_test_asks_for_them() {
    let asked = shop("[target.shop.faults]\nlevel = \"low\"\nstart = \"asked\"").unwrap();
    assert!(text(&asked).unwrap().ends_with(" start=asked"));
}

#[test]
fn the_room_for_faults_is_that_of_the_target_s_own_branch_limit() {
    let table = |ms: u32| format!("[target.shop.faults]\nlevel = \"low\"\nwindow_ms = {ms}");
    assert!(shop(&table(13_000)).is_ok(), "15 s with the quiet time");
    assert!(shop(&table(13_001)).is_err());
    let smaller = |ms| shop(&format!("branch_limit = 2000000000\n{}", table(ms)));
    assert!(smaller(5000).is_ok() && smaller(5001).is_err());
}

#[test]
fn as_json_the_faults_have_the_keys_of_the_table_and_read_back() {
    let on =
        shop("[target.shop.faults]\nlevel = \"low\"\n[target.shop.faults.services]\ndb = \"off\"");
    let faults = on.unwrap().kind.faults().unwrap().clone();
    let json = serde_json::to_value(&faults).unwrap();
    assert_eq!(
        json,
        serde_json::json!({"level": "low", "kinds": ["restart", "pause", "cut"], "window_ms": 5000,
            "quiet_ms": 2000, "start": "test", "services": {"db": "off"}})
    );
    assert_eq!(serde_json::from_value::<Faults>(json).unwrap(), faults);
}

fn choice(level: Option<Level>, kinds: &[FaultKind]) -> FaultChoice {
    FaultChoice {
        level,
        kinds: (!kinds.is_empty()).then(|| kinds.iter().copied().collect()),
    }
}

#[test]
fn a_command_line_turns_faults_on_and_off_and_picks_kinds() {
    let plain = shop("").unwrap();
    let on = plain.with_faults(&choice(Some(Level::High), &[])).unwrap();
    assert_eq!(text(&on), Some(format!("level=high {USUAL}")));
    let cut = plain.with_faults(&choice(Some(Level::Low), &[FaultKind::Cut]));
    assert!(text(&cut.unwrap())
        .unwrap()
        .starts_with("level=low kinds=cut "));

    let table = "[target.shop.faults]\nlevel = \"low\"\nwindow_ms = 900\n[target.shop.faults.services]\ndb = \"high\"";
    let table = shop(table).unwrap();
    let off = table.with_faults(&choice(Some(Level::Off), &[])).unwrap();
    assert_eq!(off.kind, plain.kind, "the service with its own level too");
    let kept = table
        .with_faults(&choice(None, &[FaultKind::Pause]))
        .unwrap();
    assert_eq!(
        text(&kept).unwrap(),
        "level=low kinds=pause window_ms=900 quiet_ms=2000 start=test db=high"
    );
}

#[test]
fn a_command_line_is_refused_where_the_config_would_be() {
    let plain = shop("").unwrap();
    let said =
        |target: &TargetSpec, c: &FaultChoice| target.with_faults(c).unwrap_err().to_string();
    assert!(said(&plain, &choice(None, &[FaultKind::Cut])).contains("no level"));
    let sim = Config::parse("[target.a]\nkind = \"sim\"\nsim = \"x\"\n").unwrap();
    let said = said(&sim.targets["a"], &choice(Some(Level::Low), &[]));
    assert!(said.contains(NOT_HERE), "{said}");
}

/// A project with one database can't live without it, and the kinds that came later must not change what a seed means.
#[test]
fn a_kill_a_delay_and_a_loss_are_carried_out_only_when_they_are_asked_for() {
    let text = |target: &TargetSpec| target.kind.faults().unwrap().text();
    let usual = shop("[target.shop.faults]\nlevel = \"high\"").unwrap();
    assert!(text(&usual).contains(USUAL));
    let asked =
        shop("[target.shop.faults]\nlevel = \"high\"\nkinds = [\"kill\", \"delay\", \"loss\"]")
            .unwrap();
    assert!(
        text(&asked).contains("kinds=kill,delay,loss "),
        "{}",
        text(&asked)
    );
    let chosen = choice(Some(Level::Low), &[FaultKind::Kill]);
    let chosen = shop("").unwrap().with_faults(&chosen).unwrap();
    assert!(text(&chosen).starts_with("level=low kinds=kill "));
}
