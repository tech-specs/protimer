//! Who may open what: up to three PINs, and a limit on guessing them.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// What a PIN opens. Each role may do everything the ones before it may.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Role {
    /// The view-only pages: crew page and browser output.
    Crew,
    /// Also see and ask for ways to get back on time.
    Lead,
    /// Run the show.
    Control,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    WrongPin,
    TooManyGuesses,
}

impl Refusal {
    pub fn answer(self) -> (StatusCode, &'static str) {
        match self {
            Refusal::WrongPin => (StatusCode::UNAUTHORIZED, "PIN required"),
            Refusal::TooManyGuesses => (
                StatusCode::TOO_MANY_REQUESTS,
                "Too many wrong PINs. Try again in a minute.",
            ),
        }
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        self.answer().into_response()
    }
}

/// Wrong PINs one address may try within `WINDOW`. After that its requests
/// are refused unread, the right PIN included: answering that one would tell
/// a guesser which it was.
const GUESSES: usize = 10;
const WINDOW: Duration = Duration::from_secs(60);

pub(crate) struct Access {
    pins: [(Role, Option<String>); 3],
    /// Only different PINs count, so a device stuck on an old one does not
    /// shut out its address.
    guesses: Mutex<HashMap<IpAddr, Vec<(Instant, String)>>>,
}

impl Access {
    pub fn new(control: Option<String>, lead: Option<String>, crew: Option<String>) -> Self {
        Self {
            pins: [
                (Role::Control, control),
                (Role::Lead, lead),
                (Role::Crew, crew),
            ],
            guesses: Mutex::default(),
        }
    }

    fn role(&self, sent: &str) -> Option<Role> {
        self.pins
            .iter()
            .find(|(_, pin)| pin.as_deref() == Some(sent))
            .map(|(role, _)| *role)
    }

    pub fn admit(&self, from: IpAddr, sent: Option<&str>, needed: Role) -> Result<(), Refusal> {
        self.admit_at(Instant::now(), from, sent, needed)
    }

    fn admit_at(
        &self,
        now: Instant,
        from: IpAddr,
        sent: Option<&str>,
        needed: Role,
    ) -> Result<(), Refusal> {
        // No control PIN set means open to all.
        if self.pins[0].1.is_none() {
            return Ok(());
        }
        let mut guesses = self.guesses.lock().unwrap_or_else(PoisonError::into_inner);
        guesses.retain(|_, tried| {
            tried.retain(|(at, _)| now.duration_since(*at) < WINDOW);
            !tried.is_empty()
        });
        if guesses.get(&from).is_some_and(|t| t.len() >= GUESSES) {
            return Err(Refusal::TooManyGuesses);
        }
        let Some(sent) = sent else {
            return Err(Refusal::WrongPin);
        };
        match self.role(sent) {
            Some(role) if role >= needed => Ok(()),
            Some(_) => Err(Refusal::WrongPin),
            None => {
                let tried = guesses.entry(from).or_default();
                if tried.iter().all(|(_, pin)| pin != sent) {
                    tried.push((now, sent.to_string()));
                }
                Err(Refusal::WrongPin)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHONE: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 7));
    const OTHER: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 8));

    fn access() -> Access {
        let pin = |p: &str| Some(p.to_string());
        Access::new(pin("1111"), pin("2222"), pin("3333"))
    }

    #[test]
    fn each_pin_opens_its_own_role_and_those_below() {
        use Role::*;
        let access = access();
        for (pin, opens) in [
            ("1111", [true, true, true]),
            ("2222", [true, true, false]),
            ("3333", [true, false, false]),
            ("9999", [false, false, false]),
            ("", [false, false, false]),
        ] {
            let got = [Crew, Lead, Control].map(|r| access.admit(PHONE, Some(pin), r).is_ok());
            assert_eq!(got, opens, "{pin:?}");
        }
        assert!(access.admit(PHONE, None, Crew).is_err());
    }

    #[test]
    fn without_a_control_pin_everything_is_open() {
        let access = Access::new(None, None, None);
        for _ in 0..50 {
            assert!(access.admit(PHONE, Some("x"), Role::Control).is_ok());
        }
        assert!(access.admit(PHONE, None, Role::Control).is_ok());
    }

    #[test]
    fn guessing_is_cut_off_for_that_address_until_a_minute_later() {
        let access = access();
        let start = Instant::now();
        let guess = |n: usize| format!("90{n:02}");
        for n in 0..GUESSES {
            let refused = access.admit_at(start, PHONE, Some(&guess(n)), Role::Crew);
            assert_eq!(refused, Err(Refusal::WrongPin), "guess {n}");
        }
        // The right one is no longer told apart.
        for pin in [Some("1111"), Some("9050"), None] {
            assert_eq!(
                access.admit_at(start, PHONE, pin, Role::Crew),
                Err(Refusal::TooManyGuesses)
            );
        }
        assert_eq!(
            access.admit_at(start, OTHER, Some("1111"), Role::Crew),
            Ok(())
        );
        let later = start + WINDOW;
        assert_eq!(
            access.admit_at(later, PHONE, Some("1111"), Role::Crew),
            Ok(())
        );
    }

    #[test]
    fn a_device_stuck_on_an_old_pin_shuts_nobody_out() {
        let access = access();
        for _ in 0..1000 {
            assert!(access.admit(PHONE, Some("0000"), Role::Crew).is_err());
            // Neither does the crew PIN where it is not enough.
            assert!(access.admit(PHONE, Some("3333"), Role::Control).is_err());
        }
        assert!(access.admit(PHONE, Some("1111"), Role::Control).is_ok());
    }
}
