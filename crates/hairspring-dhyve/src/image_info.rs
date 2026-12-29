//! What a user-program guest image says about itself on the console, before it reports ready: which of the seeded
//! mechanisms it was built with, and which of those a test build switched off. The notice a run prints is the one that
//! matches, so a run never claims what its image cannot do, and a test image cannot be mistaken for a normal one.
//!
//! The line is `HS_IMAGE features=<1a|1b|both> off=<list|->`, written by the launcher's `check`. The guest's own wording of
//! the features: `1a` is the random stream and the start phase, `1b` is seeded preemption of threads.

const IMAGE_LINE: &str = "HS_IMAGE ";
const FEATURES_KEY: &str = "features=";
const OFF_KEY: &str = "off=";
const NO_OFF: &str = "-";
const KNOWN_OFF: [&str; 4] = ["rng", "phase", "preempt", "all"];

/// What seeds change on this image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Features {
    /// The random numbers and the start phase.
    OneA,
    /// Seeded preemption of threads.
    OneB,
    /// Both.
    Both,
}

impl Features {
    pub fn as_str(self) -> &'static str {
        match self {
            Features::OneA => "1a",
            Features::OneB => "1b",
            Features::Both => "both",
        }
    }
}

/// An image's own account of itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestImage {
    pub features: Features,
    /// The mechanisms a test build switched off, in the order given; empty for a normal image.
    pub launch_off: Vec<String>,
}

impl GuestImage {
    /// The text recorded for the switched-off mechanisms: the list, or `-`.
    pub fn off_text(&self) -> String {
        if self.launch_off.is_empty() {
            NO_OFF.to_string()
        } else {
            self.launch_off.join(",")
        }
    }
}

/// What a run says at the start, once the prepare has shown the image: nothing in it is stronger than the image.
pub const NOTICE_1A: &str = "Experimental. Seeds do not directly choose thread switches on this backend. Trials differ only in HAIRSPRING_SEED, the guest's random numbers and start timing.";
pub const NOTICE_PREEMPT: &str = "Experimental. This guest image also preempts threads at seeded points, which has not been shown to work on the target machine. Trials differ in HAIRSPRING_SEED, the guest's random numbers, start timing and where threads are preempted.";
/// The default image (random numbers, start timing and seeded preemption).
pub const NOTICE_BOTH: &str = "Experimental. In this guest image the seed chooses the program's random numbers, its start timing and where its threads are preempted, on one guest core. Trying many seeds can expose a bug but does not promise to, and a run that finds nothing does not show that there is none.";
pub const RDRAND_NOTICE: &str =
    "Direct use of the RDRAND instruction returns the same values in every trial.";

/// Reads one console line as an image line. `None` when it is not exactly one.
pub fn parse_image_line(line: &str) -> Option<GuestImage> {
    let rest = line.strip_prefix(IMAGE_LINE)?;
    let (features, off) = rest.split_once(' ')?;
    let features = match features.strip_prefix(FEATURES_KEY)? {
        "1a" => Features::OneA,
        "1b" => Features::OneB,
        "both" => Features::Both,
        _ => return None,
    };
    let off = off.strip_prefix(OFF_KEY)?;
    let launch_off = if off == NO_OFF {
        Vec::new()
    } else {
        let names: Vec<String> = off.split(',').map(String::from).collect();
        if names.iter().any(|n| !KNOWN_OFF.contains(&n.as_str())) {
            return None;
        }
        names
    };
    Some(GuestImage {
        features,
        launch_off,
    })
}

/// The first image line of a console log's lines.
pub fn image_of(lines: &[Vec<u8>]) -> Option<GuestImage> {
    lines
        .iter()
        .filter_map(|l| std::str::from_utf8(l).ok())
        .find(|l| l.starts_with(IMAGE_LINE))
        .and_then(parse_image_line)
}

/// The lines a run prints about `image`, which is `None` for a guest whose program is built into it.
pub fn notice_lines(image: Option<&GuestImage>) -> Vec<String> {
    let Some(image) = image else {
        return vec![NOTICE_1A.to_string()];
    };
    let mut lines = Vec::new();
    if !image.launch_off.is_empty() {
        lines.push(format!(
            "TEST IMAGE: seeded behaviour is switched off in this guest image ({}). Results from it say nothing about seeds and must not be used as a normal run.",
            image.off_text()
        ));
    }
    // A test image gets its own line instead of the notice of its features: what it does is what its build switched off.
    if image.launch_off.is_empty() {
        lines.push(
            match image.features {
                Features::Both => NOTICE_BOTH,
                Features::OneB => NOTICE_PREEMPT,
                Features::OneA => NOTICE_1A,
            }
            .to_string(),
        );
    }
    lines.push(RDRAND_NOTICE.to_string());
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_image_line_is_read_exactly() {
        assert_eq!(
            parse_image_line("HS_IMAGE features=1a off=-"),
            Some(GuestImage {
                features: Features::OneA,
                launch_off: vec![]
            })
        );
        let both = parse_image_line("HS_IMAGE features=both off=rng,phase").unwrap();
        assert_eq!(both.features, Features::Both);
        assert_eq!(both.off_text(), "rng,phase");
        for bad in [
            "HS_IMAGE",
            "HS_IMAGE features=1c off=-",
            "HS_IMAGE features=1a",
            "HS_IMAGE features=1a off=",
            "HS_IMAGE features=1a off=rng,",
            "HS_IMAGE features=1a off=bogus",
            "HS_IMAGE features=1a off=- x",
            "HS_IMAGE off=- features=1a",
            "O HS_IMAGE features=1a off=-",
        ] {
            assert_eq!(parse_image_line(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_image_line_is_taken_from_the_unframed_lines_only() {
        let lines: Vec<Vec<u8>> = ["O HS_IMAGE features=1a off=-", "HS_IMAGE features=1b off=-"]
            .iter()
            .map(|s| s.as_bytes().to_vec())
            .collect();
        assert_eq!(image_of(&lines).unwrap().features, Features::OneB);
        assert_eq!(image_of(&lines[..1]), None);
    }

    #[test]
    fn the_notice_matches_the_image_and_never_claims_what_it_cannot_do() {
        let img = |f, off: &[&str]| GuestImage {
            features: f,
            launch_off: off.iter().map(|s| s.to_string()).collect(),
        };
        assert_eq!(
            notice_lines(Some(&img(Features::OneA, &[]))),
            vec![NOTICE_1A.to_string(), RDRAND_NOTICE.to_string()]
        );
        let one_b = notice_lines(Some(&img(Features::OneB, &[])));
        assert_eq!(one_b[0], NOTICE_PREEMPT);
        let both = notice_lines(Some(&img(Features::Both, &[])));
        assert_eq!(both[0], NOTICE_BOTH);
        for lines in [&one_b, &both] {
            assert!(!lines[0].contains("do not directly choose"));
        }
        assert!(NOTICE_BOTH.contains("one guest core") && NOTICE_BOTH.contains("the seed chooses"));
        assert!(NOTICE_1A.contains("do not directly choose thread switches"));
        for text in [NOTICE_1A, NOTICE_PREEMPT, NOTICE_BOTH] {
            // A threaded program cannot ignore its start timing or preemption: no such promise is made.
            assert!(!text.contains("ignores") && !text.contains("same way every time"));
        }
        let test = notice_lines(Some(&img(Features::OneA, &["rng", "phase"])));
        assert!(test[0].starts_with("TEST IMAGE:") && test[0].contains("rng,phase"));
        // Instead of the notice of its features, never beside it, and a preempting test image gets no preemption notice.
        assert_eq!(test.len(), 2);
        let both_off = notice_lines(Some(&img(Features::Both, &["preempt"])));
        assert!(both_off
            .iter()
            .all(|l| l != NOTICE_PREEMPT && l != NOTICE_BOTH));
        assert_eq!(notice_lines(None), vec![NOTICE_1A.to_string()]);
    }
}
