//! The six small files a VM reads after its stop: seed, job, plan, override, trigger and runner. A target with faults has
//! `faults` after them, and a target with branch points has `look` at the end; no other target has these. Each file holds exactly
//! its field's width in ASCII, with no newline and no NUL. They are written before a VM starts and read back and hashed
//! (the gate) so a VM never starts on a file that is not what was meant.
use hairspring_core::faults::{Schedule, FIELD_BYTES};
use hairspring_core::point::encoding::sha256_hex;
use std::path::{Path, PathBuf};

/// The fields in the order they are given to the VM, with their widths.
pub const FIELDS: [(&str, usize); 6] = [
    ("seed", 20),
    ("job", 20),
    ("plan", 64),
    ("override", 34),
    ("trigger", 20),
    ("runner", 20),
];
/// The field of a target with faults, always [`FIELD_BYTES`] long.
pub const FAULTS_FIELD: &str = "faults";
/// A seventh field, which only a target with branch points is given (experimental). See [`Inputs::look`].
pub const LOOK: (&str, usize) = ("look", 20);
/// The request of a command (experimental), which only the one machine that runs it is given. It comes last, so that the others keep
/// their places. See `ask`.
pub const ASK: &str = "ask";
/// The value of the `job` input every session gives: the guest image's fixture needs it to run.
pub const GUEST_JOB: u64 = 1;
/// The value of `runner` that says the guest runs under this kind of VM.
const RUNNER: u64 = 2;
/// The override record that overrides nothing.
const NO_OVERRIDE: &str = "k=0000000000v=00000000000000000000";

/// Why the files could not be made or did not read back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FwcfgError {
    Io(String),
    /// A file read back different from what was written.
    Mismatch(&'static str),
}

impl std::fmt::Display for FwcfgError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FwcfgError::Io(m) => write!(f, "the input files could not be written: {m}"),
            FwcfgError::Mismatch(field) => {
                write!(f, "the input file `{field}` does not read back as written")
            }
        }
    }
}

impl std::error::Error for FwcfgError {}

/// The text of a schedule of faults, filled up to its width.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FaultField([u8; FIELD_BYTES]);

impl FaultField {
    pub fn of(schedule: &Schedule) -> FaultField {
        let mut bytes = [b' '; FIELD_BYTES];
        // A field is never longer: `to_field` gives exactly its width.
        for (to, from) in bytes.iter_mut().zip(schedule.to_field()) {
            *to = from;
        }
        FaultField(bytes)
    }

    pub const fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl std::fmt::Debug for FaultField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "FaultField({:?})",
            String::from_utf8_lossy(&self.0).trim_end()
        )
    }
}

/// The values one VM run is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Inputs {
    pub seed: u64,
    pub job: u64,
    /// The crash point a run of a crash-point session is given (0 for the prepare and for every other kind of session).
    pub trigger: u64,
    /// Only for a target with faults.
    pub faults: Option<FaultField>,
    /// For a target with branch points: 0 for a machine that goes on as it was saved, and another number than the save's own for
    /// one that is to go another way from there. The guest compares this and not the seed. `None`: there is no such file.
    pub look: Option<u64>,
}

/// The files of one run, with the SHA-256 of each as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files {
    pub entries: Vec<(&'static str, PathBuf, String)>,
}

impl Inputs {
    fn value(&self, field: &str) -> String {
        match field {
            "seed" => format!("{:020}", self.seed),
            "job" => format!("{:020}", self.job),
            "plan" => "0".repeat(64),
            "override" => NO_OVERRIDE.to_string(),
            "trigger" => format!("{:020}", self.trigger),
            "look" => format!("{:020}", self.look.unwrap_or(0)),
            _ => format!("{RUNNER:020}"),
        }
    }

    /// The inputs of a run with trigger 0: the value every session but a crash-point one gives every run.
    pub const fn new(seed: u64, job: u64) -> Inputs {
        Inputs {
            seed,
            job,
            trigger: 0,
            faults: None,
            look: None,
        }
    }

    /// The same inputs with another trigger.
    pub fn with_trigger(self, trigger: u64) -> Inputs {
        Inputs { trigger, ..self }
    }

    /// The same inputs with another seed.
    pub fn with_seed(self, seed: u64) -> Inputs {
        Inputs { seed, ..self }
    }

    /// The same inputs for a target with branch points, with this number to look at.
    pub fn with_look(self, look: u64) -> Inputs {
        Inputs {
            look: Some(look),
            ..self
        }
    }

    /// The same inputs with another schedule of faults, or with none for a target that has none.
    pub fn with_faults(self, faults: Option<FaultField>) -> Inputs {
        Inputs { faults, ..self }
    }

    fn bytes(&self, field: &str) -> Vec<u8> {
        match (field, &self.faults) {
            (FAULTS_FIELD, Some(faults)) => faults.bytes().to_vec(),
            _ => self.value(field).into_bytes(),
        }
    }

    /// Writes the files under `dir` and reads them back.
    pub fn write(&self, dir: &Path) -> Result<Files, FwcfgError> {
        let io = |e: std::io::Error| FwcfgError::Io(e.kind().to_string());
        std::fs::create_dir_all(dir).map_err(io)?;
        let mut entries = Vec::new();
        let faults = self.faults.map(|_| (FAULTS_FIELD, FIELD_BYTES));
        let more = faults.into_iter().chain(self.look.map(|_| LOOK));
        for (field, width) in FIELDS.into_iter().chain(more) {
            let value = self.bytes(field);
            debug_assert_eq!(value.len(), width);
            let path = dir.join(field);
            std::fs::write(&path, &value).map_err(io)?;
            entries.push((field, path, sha256_hex(&value)));
        }
        let files = Files { entries };
        self.gate(&files)?;
        Ok(files)
    }

    /// Reads every file back and compares it with what these inputs say it must hold.
    pub fn gate(&self, files: &Files) -> Result<(), FwcfgError> {
        for (field, path, sha) in &files.entries {
            let expected = self.bytes(field);
            let read = std::fs::read(path).map_err(|e| FwcfgError::Io(e.kind().to_string()))?;
            if read != expected || sha256_hex(&read) != *sha {
                return Err(FwcfgError::Mismatch(field));
            }
        }
        Ok(())
    }
}

impl Files {
    /// The list a run's argument list would name, with every file under `dir` and no contents: for the shape of the
    /// arguments, which is the same for every run.
    pub(crate) fn placeholder(dir: &Path) -> Files {
        Files {
            entries: FIELDS
                .iter()
                .map(|(field, _)| (*field, dir.join(field), String::new()))
                .collect(),
        }
    }

    /// These files and the request `text`, last.
    pub(crate) fn with_ask(mut self, text: &str, dir: &Path) -> Result<Files, FwcfgError> {
        let io = |e: std::io::Error| FwcfgError::Io(e.kind().to_string());
        let path = dir.join(ASK);
        std::fs::write(&path, text).map_err(io)?;
        if std::fs::read(&path).map_err(io)? != text.as_bytes() {
            return Err(FwcfgError::Mismatch(ASK));
        }
        self.entries.push((ASK, path, sha256_hex(text.as_bytes())));
        Ok(self)
    }

    /// `-f` items for the VM's argument list, in field order.
    pub fn items(&self) -> Vec<String> {
        self.entries
            .iter()
            .map(|(field, path, _)| format!("name=opt/hs/{field},file={}", path.display()))
            .collect()
    }

    /// `field=sha256` pairs, for the record.
    pub fn hashes(&self) -> Vec<(String, String)> {
        self.entries
            .iter()
            .map(|(f, _, h)| (f.to_string(), h.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hs-dhyve-fw-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn each_file_holds_exactly_its_width_with_no_newline() {
        let dir = scratch("widths");
        let files = Inputs::new(1007, 3).write(&dir).unwrap();
        for ((field, width), (name, path, _)) in FIELDS.iter().zip(&files.entries) {
            assert_eq!(field, name);
            let bytes = std::fs::read(path).unwrap();
            assert_eq!(bytes.len(), *width, "{field}");
            assert!(bytes.is_ascii() && !bytes.contains(&b'\n') && !bytes.contains(&0));
        }
        assert_eq!(
            std::fs::read_to_string(dir.join("seed")).unwrap(),
            "00000000000000001007"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("override")).unwrap(),
            "k=0000000000v=00000000000000000000"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("runner")).unwrap(),
            "00000000000000000002"
        );
    }

    #[test]
    fn faults_are_a_seventh_file_after_the_others_and_only_when_there_are_some() {
        let text =
            b"hs-faults 1\nrun 5000000000 test\nfault 1 pause 0 - 5000000 6000000 0 0\nend 1\n";
        let field = FaultField::of(&Schedule::parse(text).unwrap());
        let plain = Inputs::new(7, 1);
        let with = plain.with_faults(Some(field)).with_seed(7);
        let files = with.write(&scratch("faults")).unwrap();
        let before = plain.write(&scratch("no-faults")).unwrap();
        assert_eq!(before.entries.len(), 6);
        assert_eq!(files.hashes()[..6], before.hashes()[..]);
        let (name, path, _) = &files.entries[6];
        let bytes = std::fs::read(path).unwrap();
        assert_eq!((*name, bytes.len()), ("faults", 4096));
        assert!(bytes.starts_with(text) && bytes[text.len()..].iter().all(|b| *b == b' '));
        let none = Schedule::parse(text).unwrap().without_faults();
        let other = with.with_faults(Some(FaultField::of(&none)));
        assert_eq!(other.gate(&files), Err(FwcfgError::Mismatch("faults")));
    }

    #[test]
    fn only_inputs_with_a_look_have_its_file() {
        let plain = Inputs::new(1, 0).write(&scratch("look-none")).unwrap();
        assert_eq!(plain.entries.len(), FIELDS.len());
        let looks = Inputs::new(1, 0)
            .with_look(2)
            .write(&scratch("look"))
            .unwrap();
        assert_eq!(looks.hashes()[..FIELDS.len()], plain.hashes()[..]);
        let (field, path, _) = looks.entries.last().unwrap();
        assert_eq!(*field, "look");
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            "00000000000000000002"
        );
    }

    #[test]
    fn a_request_comes_last_and_leaves_the_other_files_alone() {
        let dir = scratch("ask");
        let plain = Inputs::new(1, 0).with_look(2).write(&dir).unwrap();
        let asked = plain.clone().with_ask("hs-ask 1", &dir).unwrap();
        assert_eq!(asked.entries[..7], plain.entries[..]);
        assert_eq!(asked.items().len(), 8);
        assert!(asked.items()[7].starts_with("name=opt/hs/ask,file="));
        assert_eq!(std::fs::read(dir.join("ask")).unwrap(), b"hs-ask 1");
    }

    #[test]
    fn another_seed_changes_only_the_seed_file() {
        let a = Inputs::new(1, 0).write(&scratch("seed-a")).unwrap();
        let b = Inputs::new(1, 0)
            .with_seed(2)
            .write(&scratch("seed-b"))
            .unwrap();
        let differing: Vec<_> = a
            .hashes()
            .into_iter()
            .zip(b.hashes())
            .filter(|(x, y)| x != y)
            .map(|(x, _)| x.0)
            .collect();
        assert_eq!(differing, vec!["seed".to_string()]);
    }

    #[test]
    fn the_inputs_of_a_session_hash_to_the_constants_of_the_run_table() {
        let c = Inputs::new(1007, GUEST_JOB)
            .write(&scratch("consts-c"))
            .unwrap();
        let s = Inputs::new(1008, GUEST_JOB)
            .write(&scratch("consts-s"))
            .unwrap();
        let want = |files: &Files, field: &str| {
            files
                .hashes()
                .into_iter()
                .find(|(f, _)| f == field)
                .unwrap()
                .1
        };
        assert_eq!(
            want(&c, "seed"),
            "292b1fcd6c00d6ff28d8ca5cb6d02f9470e36712a39fb0135b9af7114df4ed7a"
        );
        assert_eq!(
            want(&s, "seed"),
            "0c7bbc4cb64b328d64391be1eeddf10c1af36887a32d2c47d44b10b897026e3b"
        );
        assert_eq!(
            want(&c, "job"),
            "ad8324689b78cd6e2177b4f02dec255566ae4a430a820312ee7ca567e32db079"
        );
        assert_eq!(
            want(&c, "plan"),
            "60e05bd1b195af2f94112fa7197a5c88289058840ce7c6df9693756bc6250f55"
        );
        assert_eq!(
            want(&c, "override"),
            "7875ad0b8d0084cfc3cfffc0df542140bc6bc31ad0db5b618e063040eb5cf654"
        );
        assert_eq!(
            want(&c, "trigger"),
            "a7d351f3de399c746064a53c69959ab10312a003ec63985bcd86fb6dc1c402d5"
        );
        assert_eq!(
            want(&c, "runner"),
            "720c1731450d7d8c443026e27685a7ea775e9c679783d9868bc135d393ef9e81"
        );
    }

    fn trigger_sha(trigger: u64) -> String {
        let files = Inputs::new(1007, 2)
            .with_trigger(trigger)
            .write(&scratch(&format!("trig-sha-{trigger}")))
            .unwrap();
        files
            .hashes()
            .into_iter()
            .find(|(f, _)| f == "trigger")
            .unwrap()
            .1
    }

    #[test]
    fn the_trigger_file_holds_the_run_value_and_nothing_else_changes() {
        let dir = scratch("trig-1");
        let base = Inputs::new(1007, 2).write(&scratch("trig-0")).unwrap();
        let files = Inputs::new(1007, 2).with_trigger(1).write(&dir).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("trigger")).unwrap(),
            "00000000000000000001"
        );
        let differing: Vec<String> = base
            .hashes()
            .into_iter()
            .zip(files.hashes())
            .filter(|(a, b)| a != b)
            .map(|(a, _)| a.0)
            .collect();
        assert_eq!(differing, vec!["trigger".to_string()]);
    }

    #[test]
    fn the_gate_refuses_a_run_whose_trigger_file_is_not_the_arms() {
        let files = Inputs::new(1007, 2)
            .with_trigger(1)
            .write(&scratch("trig-2"))
            .unwrap();
        assert_eq!(Inputs::new(1007, 2).with_trigger(1).gate(&files), Ok(()));
        assert_eq!(
            Inputs::new(1007, 2).with_trigger(2).gate(&files),
            Err(FwcfgError::Mismatch("trigger"))
        );
        assert_eq!(
            Inputs::new(1007, 2).gate(&files),
            Err(FwcfgError::Mismatch("trigger"))
        );
    }

    #[test]
    fn the_trigger_shas_are_the_existing_constants_and_the_three_new_values() {
        // Trigger 0 is the file every other kind of run is given; 2 and 3 are the same twenty bytes as the job values 2 and 3.
        for (trigger, want) in [
            (0, "a7d351f3"),
            (1, "ad832468"),
            (2, "720c1731"),
            (3, "fd3c88d4"),
        ] {
            assert!(trigger_sha(trigger).starts_with(want), "{trigger}");
        }
        assert_eq!(
            trigger_sha(0),
            "a7d351f3de399c746064a53c69959ab10312a003ec63985bcd86fb6dc1c402d5"
        );
    }

    #[test]
    fn a_constructor_input_has_trigger_zero_and_keeps_its_trigger_through_a_new_seed() {
        assert_eq!(Inputs::new(1, 2).trigger, 0);
        let inputs = Inputs::new(1, 2).with_trigger(3).with_seed(9);
        assert_eq!((inputs.seed, inputs.job, inputs.trigger), (9, 2, 3));
    }

    #[test]
    fn the_gate_refuses_a_file_changed_after_it_was_written() {
        let dir = scratch("gate");
        let inputs = Inputs::new(5, 0);
        let files = inputs.write(&dir).unwrap();
        assert_eq!(inputs.gate(&files), Ok(()));
        std::fs::write(dir.join("seed"), b"00000000000000000006").unwrap();
        assert_eq!(inputs.gate(&files), Err(FwcfgError::Mismatch("seed")));
        std::fs::remove_file(dir.join("job")).unwrap();
        std::fs::write(dir.join("seed"), b"00000000000000000005").unwrap();
        assert!(matches!(inputs.gate(&files), Err(FwcfgError::Io(_))));
    }

    #[test]
    fn items_name_the_fields_in_order() {
        let files = Inputs::new(1, 0).write(&scratch("items")).unwrap();
        let items = files.items();
        assert_eq!(items.len(), 6);
        assert!(items[0].starts_with("name=opt/hs/seed,file="));
        assert!(items[5].starts_with("name=opt/hs/runner,file="));
    }

    #[test]
    fn an_unwritable_directory_is_an_error() {
        let dir = scratch("unwritable");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("f"), b"x").unwrap();
        let err = Inputs::new(1, 0)
            .write(&dir.join("f").join("inside"))
            .unwrap_err();
        assert!(err.to_string().contains("could not be written"));
        assert!(FwcfgError::Mismatch("seed").to_string().contains("seed"));
    }
}
