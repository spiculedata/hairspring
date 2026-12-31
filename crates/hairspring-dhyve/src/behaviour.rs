//! What a trial of a target with branch points stores of how it went, so that a later repeat can be held against it: its
//! branch count at the end, and hashes of its whole console output, its registers and its memory at the end. Each has sixteen
//! hexadecimal digits of its own, so a repeat that differs can say in what.
use crate::timeline::Timeline;
use hairspring_core::point::encoding::sha256_hex;

const DIGITS: usize = 16;
/// The parts in their order, as a message names them.
const PARTS: [&str; 4] = [
    "its branch count at the end",
    "its output",
    "the machine's registers at the end",
    "the machine's memory at the end",
];

fn short(bytes: &[u8]) -> String {
    sha256_hex(bytes)[..DIGITS].to_string()
}

/// The record of a run that printed `console` and whose log says `timeline`. `None` when the VM did not write its state at the
/// end, as when its time ran out: there is nothing to hold a repeat against.
pub(crate) fn record(console: &[u8], timeline: &Timeline) -> Option<String> {
    let state = |name: &str| timeline.hashes.get(name).map(|h| short(h.as_bytes()));
    Some(format!(
        "{:016x}{}{}{}",
        timeline.end,
        short(console),
        state("final_regs")?,
        state("final_mem")?
    ))
}

/// The parts in which two records differ, in words; `None` when they are the same.
pub(crate) fn difference(stored: &str, now: &str) -> Option<String> {
    if stored == now {
        return None;
    }
    let part = |text: &str, i: usize| text.get(i * DIGITS..(i + 1) * DIGITS).map(String::from);
    let differ: Vec<&str> = PARTS
        .into_iter()
        .enumerate()
        .filter(|(i, _)| part(stored, *i) != part(now, *i))
        .map(|(_, name)| name)
        .collect();
    Some(match differ.as_slice() {
        [] => "its record is not one of this version".to_string(),
        parts => parts.join(", "),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timeline(end: u64, regs: &str, mem: &str) -> Timeline {
        let hashes = [("final_regs", regs), ("final_mem", mem)];
        Timeline {
            end,
            hashes: hashes
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            ..Timeline::default()
        }
    }

    #[test]
    fn a_record_says_which_part_of_a_trial_differs() {
        let of = |out: &str, end, regs, mem| record(out.as_bytes(), &timeline(end, regs, mem));
        let stored = of("O a\n", 900, "0x1", "0x2").unwrap();
        assert_eq!(stored.len(), 64);
        assert!(stored.starts_with("0000000000000384"));
        let against = |now: Option<String>| difference(&stored, &now.unwrap());
        assert_eq!(against(of("O a\n", 900, "0x1", "0x2")), None);
        for (now, says) in [
            (of("O b\n", 900, "0x1", "0x2"), PARTS[1]),
            (of("O a\n", 901, "0x1", "0x2"), PARTS[0]),
            (of("O a\n", 900, "0x3", "0x2"), PARTS[2]),
            (of("O a\n", 900, "0x1", "0x3"), PARTS[3]),
        ] {
            assert_eq!(against(now).as_deref(), Some(says));
        }
        let two = against(of("O b\n", 900, "0x1", "0x3")).unwrap();
        assert!(two.contains("output, the machine's memory"), "{two}");
        assert!(difference("ab", &stored).is_some());
        assert!(difference(&format!("{stored}0"), &stored)
            .unwrap()
            .contains("not one of this version"));
    }

    #[test]
    fn a_trial_without_its_state_at_the_end_has_no_record() {
        let mut t = timeline(900, "0x1", "0x2");
        t.hashes.remove("final_mem");
        assert_eq!(record(b"O a\n", &t), None);
    }
}
