//! The final state of a VM as the end of its run log gives it: a hash of the general registers, of the memory and of the devices,
//! and how many branches it ran. Two runs of a seed from one start end in the same state, so a replay can be compared with the
//! recording by more than what the program printed.
use crate::runlog::parse_det;
use std::io::BufRead;

const HASHES: [&str; 3] = ["final_regs", "final_mem", "final_devices"];
const HASH_PREFIX: &str = "0x";
const MAX_HASH_CHARS: usize = 18;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinalState {
    pub regs: String,
    pub mem: String,
    /// Noted, never judged: the device state holds times of the host and differs between equal runs.
    pub devices: String,
    /// From the start of the machine, those before the checkpoint included.
    pub branches: u64,
}

/// `STATE_HASH <name>=0x<hex>`.
fn hash_of(body: &str) -> Option<(&str, &str)> {
    let (name, hash) = body.strip_prefix("STATE_HASH ")?.split_once('=')?;
    let hex = hash.strip_prefix(HASH_PREFIX)?;
    let good = !hex.is_empty()
        && hash.len() <= MAX_HASH_CHARS
        && hex.bytes().all(|b| b.is_ascii_hexdigit());
    good.then_some((name, hash))
}

/// The branches of a `VTIME <from> -> <to> (+<n> branches)` line.
fn branches_of(body: &str) -> Option<u64> {
    let (_, tail) = body.strip_prefix("VTIME ")?.split_once(" (+")?;
    let digits = tail.strip_suffix(" branches)")?;
    digits
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| digits.parse().ok())
        .flatten()
}

/// Reads the whole log, a line at a time. `None` unless its last three lines are the three hashes, each whole and in order: a
/// log that was cut short or cannot be read gives no state.
pub fn final_state<R: BufRead>(mut reader: R) -> Option<FinalState> {
    let mut branches: u64 = 0;
    let mut found: Vec<String> = Vec::new();
    let mut line = Vec::new();
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line).ok()? == 0 {
            break;
        }
        let text = String::from_utf8_lossy(&line);
        let body = text
            .strip_suffix('\n')
            .and_then(parse_det)
            .map_or("", |(_, body)| body);
        match hash_of(body) {
            Some((name, hash)) if HASHES.get(found.len()) == Some(&name) => {
                found.push(hash.to_string());
            }
            _ => found.clear(),
        }
        branches = branches.checked_add(branches_of(body).unwrap_or(0))?;
    }
    let [regs, mem, devices] = <[String; 3]>::try_from(found).ok()?;
    Some(FinalState {
        regs,
        mem,
        devices,
        branches,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT_END: &str = include_str!("../tests/fixtures/branch_limit_end.txt");

    fn log(lines: &[&str]) -> String {
        lines
            .iter()
            .enumerate()
            .map(|(i, l)| format!("[det_counter={i}] {l}\n"))
            .collect()
    }

    fn state(text: &str) -> Option<FinalState> {
        final_state(text.as_bytes())
    }

    const END: [&str; 6] = [
        "VTIME 0 -> 3141494617 (+763978711 branches)",
        "VTIME 3141494617 -> 3141494641 (+6 branches)",
        "VMCALL_EXIT: code=0",
        "STATE_HASH final_regs=0x2d0a43c36edeaa97",
        "STATE_HASH final_mem=0x4a0da49991f4c776",
        "STATE_HASH final_devices=0xc954c3d7d53dcb9f",
    ];

    #[test]
    fn the_three_hashes_and_the_sum_of_the_branches_are_read() {
        assert_eq!(
            state(&log(&END)),
            Some(FinalState {
                regs: "0x2d0a43c36edeaa97".into(),
                mem: "0x4a0da49991f4c776".into(),
                devices: "0xc954c3d7d53dcb9f".into(),
                branches: 763_978_717,
            })
        );
    }

    #[test]
    fn a_real_end_at_the_branch_limit_has_a_state_too() {
        assert!(state(LIMIT_END).is_some());
    }

    #[test]
    fn a_log_that_is_cut_short_or_goes_on_has_none() {
        let whole = log(&END);
        assert_eq!(state(&whole[..whole.len() - 1]), None, "no last newline");
        for n in 0..END.len() {
            assert_eq!(state(&log(&END[..n])), None, "{n} lines");
        }
        let more: Vec<&str> = END.iter().copied().chain(["VMEXIT reason=HLT"]).collect();
        assert_eq!(state(&log(&more)), None);
    }

    #[test]
    fn hashes_out_of_order_or_of_another_form_are_not_a_state() {
        let with = |at: usize, line: &str| {
            let mut lines: Vec<&str> = END.to_vec();
            lines[at] = line;
            state(&log(&lines))
        };
        assert_eq!(with(3, "STATE_HASH final_mem=0x1"), None);
        for bad in [
            "STATE_HASH final_mem=4a0d",
            "STATE_HASH final_mem=0x",
            "STATE_HASH final_mem=0xzz",
            "STATE_HASH final_mem=0x4a0da49991f4c7761",
            "x STATE_HASH final_mem=0x1",
        ] {
            assert_eq!(with(4, bad), None, "{bad}");
        }
    }
}
