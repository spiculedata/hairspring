//! Who is signed in to the web UI. A session is made from a token and holds two random values: the browser keeps one in a
//! cookie that scripts cannot read, and the page keeps the other (the page key) and sends it in a header. Cookies are
//! shared by all ports of a host, so the cookie alone must be worth nothing; the page key alone is worth nothing either.
//!
//! Only digests are kept, in memory: a restart ends every session. A session holds no role. It names its token, and the
//! caller of this module looks that token up again for every request.
use crate::auth::ct_eq;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{self, Read};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

/// Time from sign-in to the end of a session, whatever it is used for, unless configured.
pub const DEFAULT_SIGN_IN: Duration = Duration::from_secs(12 * 3600);
/// Time without use that ends a session, unless configured.
pub const DEFAULT_SIGN_IN_IDLE: Duration = Duration::from_secs(4 * 3600);
/// Longest time either of the two may be set to.
pub const MAX_SIGN_IN: Duration = Duration::from_secs(168 * 3600);
/// Sessions kept for one token. Ended ones go first, then the one unused longest.
const MAX_PER_TOKEN: usize = 1_000;
const SECRET_BYTES: usize = 32;

pub(crate) type Sha = [u8; 32];

/// What a session is known by inside the server: the digest of its page key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SessionId(Sha);

/// A point in time on both clocks. The monotonic one stands still while a machine sleeps, and the wall clock can be
/// set back, so the time that has passed is the longer of the two.
#[derive(Clone, Copy)]
pub(crate) struct Moment {
    steady: Instant,
    wall: SystemTime,
}

impl Moment {
    pub(crate) fn now() -> Moment {
        Moment {
            steady: Instant::now(),
            wall: SystemTime::now(),
        }
    }

    fn since(self, earlier: Moment) -> Duration {
        let steady = self.steady.saturating_duration_since(earlier.steady);
        let wall = self.wall.duration_since(earlier.wall).unwrap_or_default();
        steady.max(wall)
    }
}

struct Session {
    cookie: Sha,
    token: Sha,
    cookie_name: String,
    created: Moment,
    used: Moment,
}

/// The two values of a new session. They leave the server once and are not kept.
pub(crate) struct NewSession {
    pub page_key: String,
    pub cookie_value: String,
}

/// A session whose two halves were both presented.
#[derive(Clone, Copy)]
pub(crate) struct Live {
    pub id: SessionId,
    /// Digest of the token it was made from.
    pub token: Sha,
    pub ends_in: Duration,
}

pub(crate) struct Sessions {
    ends_after: Duration,
    idle_after: Duration,
    map: Mutex<HashMap<SessionId, Session>>,
}

fn digest(value: &str) -> Sha {
    Sha256::digest(value.as_bytes()).into()
}

/// A value of the one form this server makes: 64 lower-case hex digits.
pub(crate) fn is_secret(value: &[u8]) -> bool {
    value.len() == 2 * SECRET_BYTES
        && value
            .iter()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
}

/// A new value from the system's random source. There is no weaker source to fall back to.
fn secret() -> io::Result<String> {
    let mut bytes = [0u8; SECRET_BYTES];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Drops the session of `token` that was unused longest when it has as many as one token may have.
fn make_room(map: &mut HashMap<SessionId, Session>, token: Sha) {
    let own = || map.iter().filter(|(_, s)| s.token == token);
    if own().count() < MAX_PER_TOKEN {
        return;
    }
    let oldest = own().min_by_key(|(_, s)| s.used.steady).map(|(id, _)| *id);
    if let Some(id) = oldest {
        map.remove(&id);
    }
}

impl Sessions {
    /// `ends_after` of zero keeps no sessions at all.
    pub(crate) fn new(ends_after: Duration, idle_after: Duration) -> Sessions {
        Sessions {
            ends_after,
            idle_after,
            map: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn enabled(&self) -> bool {
        !self.ends_after.is_zero()
    }

    pub(crate) fn ends_after(&self) -> Duration {
        self.ends_after
    }

    pub(crate) fn idle_after(&self) -> Duration {
        self.idle_after
    }

    /// Time until the fixed end of a session, or `None` when it has ended, by that or for want of use.
    fn left(&self, s: &Session, now: Moment) -> Option<Duration> {
        let left = self.ends_after.checked_sub(now.since(s.created))?;
        (!left.is_zero() && now.since(s.used) < self.idle_after).then_some(left)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<SessionId, Session>> {
        self.map.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Makes a session for the token with this digest, its cookie to be called `cookie_name`.
    pub(crate) fn create(
        &self,
        token: Sha,
        cookie_name: String,
        now: Moment,
    ) -> io::Result<NewSession> {
        let new = NewSession {
            page_key: secret()?,
            cookie_value: secret()?,
        };
        let session = Session {
            cookie: digest(&new.cookie_value),
            token,
            cookie_name,
            created: now,
            used: now,
        };
        let mut map = self.lock();
        map.retain(|_, s| self.left(s, now).is_some());
        make_room(&mut map, token);
        map.insert(SessionId(digest(&new.page_key)), session);
        Ok(new)
    }

    /// The live session of this page key, when `cookies` gives its cookie's value among those under its name.
    pub(crate) fn find<'a>(
        &self,
        page_key: &str,
        cookies: impl FnOnce(&str) -> Vec<&'a str>,
        now: Moment,
    ) -> Option<Live> {
        let id = SessionId(digest(page_key));
        let map = self.lock();
        let session = map.get(&id)?;
        let ends_in = self.left(session, now)?;
        // No early exit, as for tokens.
        let proved = cookies(&session.cookie_name)
            .into_iter()
            .fold(false, |found, v| ct_eq(&digest(v), &session.cookie) | found);
        proved.then_some(Live {
            id,
            token: session.token,
            ends_in,
        })
    }

    /// The token of a session that has not ended. Looking is not use.
    pub(crate) fn token_of(&self, id: SessionId, now: Moment) -> Option<Sha> {
        let map = self.lock();
        let session = map.get(&id)?;
        self.left(session, now).map(|_| session.token)
    }

    /// Notes that a session was used.
    pub(crate) fn used(&self, id: SessionId, now: Moment) {
        if let Some(session) = self.lock().get_mut(&id) {
            session.used = now;
        }
    }

    /// Makes every session older, as if time had passed.
    #[cfg(test)]
    pub(crate) fn age(&self, by: Duration) {
        for s in self.lock().values_mut() {
            for m in [&mut s.created, &mut s.used] {
                m.wall -= by;
            }
        }
    }

    /// Ends a session, and says whether there was one.
    pub(crate) fn end(&self, id: SessionId) -> bool {
        self.lock().remove(&id).is_some()
    }

    /// Ends every session made from a token, and says how many there were.
    pub(crate) fn end_all_of(&self, token: Sha) -> usize {
        let mut map = self.lock();
        let before = map.len();
        map.retain(|_, s| s.token != token);
        before - map.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: Duration = Duration::from_secs(3600);
    const A: Sha = [1; 32];
    const B: Sha = [2; 32];

    fn sessions() -> Sessions {
        Sessions::new(12 * HOUR, 4 * HOUR)
    }

    fn make(s: &Sessions, token: Sha, now: Moment) -> NewSession {
        s.create(token, "hairspring-80".into(), now).unwrap()
    }

    fn find(s: &Sessions, n: &NewSession, now: Moment) -> Option<Live> {
        s.find(&n.page_key, |_| vec![n.cookie_value.as_str()], now)
    }

    fn later(m: Moment, by: Duration) -> Moment {
        Moment {
            steady: m.steady + by,
            wall: m.wall + by,
        }
    }

    #[test]
    fn a_session_is_found_by_both_of_its_halves_and_by_nothing_less() {
        let (s, t) = (sessions(), Moment::now());
        let (one, two) = (make(&s, A, t), make(&s, B, t));
        assert!(is_secret(one.page_key.as_bytes()) && is_secret(one.cookie_value.as_bytes()));
        assert_ne!(one.page_key, one.cookie_value);
        assert_ne!(one.page_key, two.page_key);
        assert_eq!(find(&s, &one, t).unwrap().token, A);
        assert!(s.find(&one.page_key, |_| vec![], t).is_none());
        let crossed = |_: &str| vec![two.cookie_value.as_str()];
        assert!(s.find(&one.page_key, crossed, t).is_none());
        let swapped = |_: &str| vec![one.page_key.as_str()];
        assert!(s.find(&one.cookie_value, swapped, t).is_none());
    }

    #[test]
    fn the_cookie_is_looked_for_under_the_name_it_was_given_and_one_match_is_enough() {
        let (s, t) = (sessions(), Moment::now());
        let n = s.create(A, "hairspring-7878".into(), t).unwrap();
        let planted = "0".repeat(64);
        let found = s.find(
            &n.page_key,
            |name| {
                assert_eq!(name, "hairspring-7878");
                vec![planted.as_str(), n.cookie_value.as_str()]
            },
            t,
        );
        assert!(found.is_some());
    }

    #[test]
    fn use_does_not_move_the_fixed_end() {
        let (s, t) = (sessions(), Moment::now());
        let n = make(&s, A, t);
        for h in 1..12 {
            let now = later(t, h * HOUR);
            let live = find(&s, &n, now).expect("still signed in");
            assert_eq!(live.ends_in, (12 - h) * HOUR);
            s.used(live.id, now);
        }
        assert!(find(&s, &n, later(t, 12 * HOUR)).is_none());
    }

    #[test]
    fn a_session_ends_when_unused_and_looking_is_not_use() {
        let (s, t) = (sessions(), Moment::now());
        let n = make(&s, A, t);
        let id = find(&s, &n, later(t, 3 * HOUR)).unwrap().id;
        assert_eq!(s.token_of(id, later(t, 3 * HOUR)), Some(A));
        assert_eq!(s.token_of(id, later(t, 4 * HOUR)), None);
        assert!(find(&s, &n, later(t, 4 * HOUR)).is_none());
    }

    #[test]
    fn neither_a_sleeping_machine_nor_a_clock_set_back_lengthens_a_session() {
        let (s, t) = (sessions(), Moment::now());
        let n = make(&s, A, t);
        let slept = Moment {
            steady: t.steady,
            wall: t.wall + 5 * HOUR,
        };
        let set_back = Moment {
            steady: t.steady + 5 * HOUR,
            wall: t.wall - 100 * HOUR,
        };
        assert!(find(&s, &n, set_back).is_none());
        let n = make(&s, A, t);
        assert!(find(&s, &n, slept).is_none());
    }

    #[test]
    fn a_full_token_loses_ended_sessions_first_then_the_one_unused_longest_and_never_another_tokens(
    ) {
        let (s, t) = (sessions(), Moment::now());
        let other = make(&s, B, t);
        let ended = make(&s, A, t);
        let now = later(t, 3 * HOUR);
        let oldest = make(&s, A, now);
        for _ in 2..MAX_PER_TOKEN {
            make(&s, A, later(now, Duration::from_secs(1)));
        }
        let now = later(t, 4 * HOUR + Duration::from_secs(1));
        s.used(find(&s, &other, later(t, HOUR)).unwrap().id, now);
        make(&s, A, now);
        assert!(find(&s, &oldest, now).is_some(), "the ended one made room");
        assert!(find(&s, &ended, now).is_none());
        make(&s, A, now);
        assert!(find(&s, &oldest, now).is_none());
        assert!(find(&s, &other, now).is_some());
        assert_eq!(s.lock().len(), MAX_PER_TOKEN + 1);
    }

    #[test]
    fn ending_all_of_a_token_leaves_the_others() {
        let (s, t) = (sessions(), Moment::now());
        let (one, two, other) = (make(&s, A, t), make(&s, A, t), make(&s, B, t));
        assert_eq!(s.end_all_of(A), 2);
        assert!(find(&s, &one, t).is_none() && find(&s, &two, t).is_none());
        let id = find(&s, &other, t).unwrap().id;
        assert!(s.end(id) && !s.end(id));
    }

    #[test]
    fn what_is_kept_holds_neither_half() {
        let (s, t) = (sessions(), Moment::now());
        let n = make(&s, A, t);
        let map = s.lock();
        let (id, kept) = map.iter().next().unwrap();
        assert_eq!(id.0, digest(&n.page_key));
        assert_eq!(kept.cookie, digest(&n.cookie_value));
    }
}
