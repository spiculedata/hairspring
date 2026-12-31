//! Which backends may back a claim about a run.
//!
//! A backend whose results have not been shown to hold is kept out of every generated claim, whatever its runs found and
//! whoever reported them. The answer lives here, inside the engine: it is a yes or no, not a label, and it is not part of
//! what any listing, API or tool says about a backend. Every backend that ships today may back claims, which is what the
//! claim gate allowed before this existed.

/// Backends whose runs may not back a claim.
const NOT_YET: [&str; 1] = ["dhyve"];

/// Backends whose trials are stored, and counted in the run's own result, but are in no property's rate.
///
/// `dhyve` is here because its trials carried no properties until now, so nobody has decided what a rate over them says: every
/// seed of a run starts from one saved state, and only what happens after it differs. Taking the name out turns the rates on.
const IN_NO_RATE: [&str; 1] = ["dhyve"];

/// Whether the trials of the backend with this id count in the rates of the properties they report.
pub fn trials_count_in_rates(backend_id: &str) -> bool {
    !IN_NO_RATE.contains(&backend_id)
}

/// Whether the runs of the backend with this id may back a claim. An id nothing here names may, as before.
pub fn backend_may_back_claims(backend_id: &str) -> bool {
    !NOT_YET.contains(&backend_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hairspring_core::point::BackendKind;

    #[test]
    fn every_shipped_backend_may_back_claims() {
        for kind in BackendKind::ALL {
            assert!(backend_may_back_claims(kind.as_str()), "{}", kind.as_str());
        }
    }

    #[test]
    fn only_the_experimental_backends_trials_are_in_no_rate() {
        assert!(!trials_count_in_rates("dhyve"));
        for kind in BackendKind::ALL {
            assert!(trials_count_in_rates(kind.as_str()));
        }
    }

    #[test]
    fn the_experimental_backend_may_not() {
        assert!(!backend_may_back_claims("dhyve"));
    }

    #[test]
    fn an_id_that_is_not_named_keeps_todays_answer_and_is_matched_exactly() {
        for id in ["", "other", "dhyve2", "DHYVE", " dhyve"] {
            assert!(backend_may_back_claims(id), "{id:?}");
        }
    }
}
