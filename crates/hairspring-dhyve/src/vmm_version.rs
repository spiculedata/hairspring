//! Which of the two known versions of the `vmm` module is running. The running kernel is asked for the names of the module's settings:
//! the newer version has settings that the other has not. Both answers need names that are there, so an answer that is cut short, a
//! question that was not answered or a module that is neither is not taken for one of them. What a prepare saved must then be a save of
//! the version told (see `CheckpointRecord::check_version`).
use crate::ckptmeta::SaveForm;

/// The settings are below this name.
pub const SETTINGS: &str = "hw.vmm.vmx";
/// The settings of both versions that are looked for, and those of the newer one.
const OF_BOTH: [&str; 2] = ["initialized", "dhyve_p2_perfcap"];
const OF_THE_NEWER: [&str; 2] = ["det_timer_margin", "det_wrong_stop_ends"];

/// The loaded module as it was seen: its line of the module list, and the version told by the saves it writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedModule {
    pub line: String,
    pub saves: SaveForm,
}

/// The version whose settings `names` lists, one full name a line; `None` when it is not plainly one of the two.
pub fn version_of(names: &str) -> Option<SaveForm> {
    let has = |wanted: &str| {
        names.lines().any(|line| {
            let below = line.trim().strip_prefix(SETTINGS);
            below.and_then(|b| b.strip_prefix('.')) == Some(wanted)
        })
    };
    if !OF_BOTH.iter().all(|n| has(n)) {
        return None;
    }
    match OF_THE_NEWER.iter().filter(|n| has(n)).count() {
        0 => Some(SaveForm::Bytes1155),
        n if n == OF_THE_NEWER.len() => Some(SaveForm::Bytes1171),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLDER: &str =
        "hw.vmm.vmx.dhyve_p2_perfcap\nhw.vmm.vmx.cap.halt_exit\nhw.vmm.vmx.initialized\n";

    #[test]
    fn each_version_is_told_by_its_settings() {
        assert_eq!(version_of(OLDER), Some(SaveForm::Bytes1155));
        let newer = format!("{OLDER}hw.vmm.vmx.det_timer_margin\nhw.vmm.vmx.det_wrong_stop_ends\n");
        assert_eq!(version_of(&newer), Some(SaveForm::Bytes1171));
    }

    #[test]
    fn an_answer_that_fits_neither_tells_nothing() {
        for names in [
            "".to_string(),
            "hw.vmm.vmx.initialized\n".to_string(),
            "hw.vmm.vmx.dhyve_p2_perfcap\n".to_string(),
            format!("{OLDER}hw.vmm.vmx.det_timer_margin\n"),
            format!("{OLDER}hw.vmm.vmx.det_wrong_stop_ends\n"),
            "hw.vmm.vmx.det_timer_margin\nhw.vmm.vmx.det_wrong_stop_ends\n".to_string(),
            // Whole names only.
            "hw.vmm.vmx.cap.initialized\nhw.vmm.vmx.dhyve_p2_perfcap\n".to_string(),
            "hw.vmm.vmx.initialized2\nhw.vmm.vmx.dhyve_p2_perfcap\n".to_string(),
        ] {
            assert_eq!(version_of(&names), None, "{names:?}");
        }
    }
}
