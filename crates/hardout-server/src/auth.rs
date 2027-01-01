//! HTTP/WebSocket PIN policy for the LAN control server.
//!
//! The PIN is a shared secret on a closed venue network, not encryption:
//! HTTP and WebSocket traffic is plaintext. OSC over UDP has no field that
//! can carry a PIN, so OSC is a separate opt-in and stays unauthenticated.

use constant_time_eq::constant_time_eq;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

/// Shortest PIN the operator may set. Four-digit PINs are too easy to walk.
pub const PIN_MIN_DIGITS: usize = 6;
/// Longest PIN accepted so a typed code stays practical on a phone.
pub const PIN_MAX_DIGITS: usize = 16;

/// Per-IP failed-attempt policy. Production defaults are conservative for a
/// show LAN; tests inject a tighter window.
#[derive(Debug, Clone)]
pub struct AuthPolicy {
    pub max_failures: u32,
    pub base_backoff: Duration,
    pub max_backoff: Duration,
}

impl Default for AuthPolicy {
    fn default() -> Self {
        Self {
            max_failures: 5,
            base_backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(60),
        }
    }
}

/// Result of parsing `HARDOUT_*` auto-start variables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutostartSpec {
    pub http_port: u16,
    pub osc_bind: Option<SocketAddr>,
    pub pin: Option<String>,
    pub allow_open: bool,
}

/// Cap on tracked source addresses so a scan cannot grow `by_ip` without bound.
const MAX_TRACKED_IPS: usize = 1024;

/// Failed PIN attempts from one source address, with lockout after the limit.
#[derive(Debug)]
pub struct AuthLimiter {
    by_ip: HashMap<IpAddr, AttemptRecord>,
    max_failures: u32,
    base_backoff: Duration,
    max_backoff: Duration,
}

#[derive(Debug, Default)]
struct AttemptRecord {
    failures: u32,
    locked_until: Option<Instant>,
}

impl AuthLimiter {
    pub fn from_policy(policy: &AuthPolicy) -> Self {
        Self {
            by_ip: HashMap::new(),
            max_failures: policy.max_failures.max(1),
            base_backoff: policy.base_backoff,
            max_backoff: policy.max_backoff,
        }
    }

    pub fn lockout_remaining(&self, ip: IpAddr, now: Instant) -> Option<Duration> {
        let until = self.by_ip.get(&ip)?.locked_until?;
        until.checked_duration_since(now)
    }

    fn evict_if_needed(&mut self, keep: IpAddr, now: Instant) {
        if self.by_ip.len() < MAX_TRACKED_IPS || self.by_ip.contains_key(&keep) {
            return;
        }
        let unlocked = self
            .by_ip
            .iter()
            .find(|(k, rec)| {
                **k != keep && rec.locked_until.map(|until| until <= now).unwrap_or(true)
            })
            .map(|(k, _)| *k);
        if let Some(victim) = unlocked {
            self.by_ip.remove(&victim);
            return;
        }
        if let Some(victim) = self.by_ip.keys().copied().find(|k| *k != keep) {
            self.by_ip.remove(&victim);
        }
    }

    pub fn record_failure(&mut self, ip: IpAddr, now: Instant) {
        self.evict_if_needed(ip, now);
        let rec = self.by_ip.entry(ip).or_default();
        rec.failures = rec.failures.saturating_add(1);
        if rec.failures >= self.max_failures {
            let extra = rec.failures - self.max_failures;
            let shift = extra.min(8);
            let lock = self
                .base_backoff
                .saturating_mul(1u32 << shift)
                .min(self.max_backoff);
            rec.locked_until = Some(now + lock);
        }
    }

    pub fn record_success(&mut self, ip: IpAddr) {
        self.by_ip.remove(&ip);
    }
}

/// Compare PINs in constant time. Length mismatches still return false.
pub fn pin_matches(expected: &str, provided: &str) -> bool {
    constant_time_eq(expected.as_bytes(), provided.as_bytes())
}

pub fn validate_pin(pin: &str) -> Result<(), String> {
    if pin.len() < PIN_MIN_DIGITS || pin.len() > PIN_MAX_DIGITS {
        return Err(format!(
            "PIN must be {PIN_MIN_DIGITS}–{PIN_MAX_DIGITS} digits"
        ));
    }
    if !pin.chars().all(|c| c.is_ascii_digit()) {
        return Err("PIN must be digits only".into());
    }
    Ok(())
}

/// Resolve the HTTP/WS PIN. Open access is allowed only when the operator
/// (or env) labels that choice; a PIN always wins if both are set.
pub fn resolve_http_pin(pin: Option<String>, allow_open: bool) -> Result<Option<String>, String> {
    let pin = pin.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
    match (pin, allow_open) {
        (Some(pin), _) => {
            validate_pin(&pin)?;
            Ok(Some(pin))
        }
        (None, true) => Ok(None),
        (None, false) => Err(
            "LAN HTTP/WS requires a PIN of at least 6 digits, or an explicit allow-open-access choice"
                .into(),
        ),
    }
}

/// OSC is off unless the caller opts in. UDP has no PIN field, so a bind
/// address must be chosen when it is on. An empty bind is an error, including
/// on env auto-start: `HARDOUT_OSC_PORT` without `HARDOUT_OSC_BIND` fails.
pub fn resolve_osc_addr(
    osc_enabled: bool,
    bind: Option<&str>,
    port: u16,
) -> Result<Option<SocketAddr>, String> {
    if !osc_enabled {
        return Ok(None);
    }
    let Some(bind) = bind.map(str::trim).filter(|s| !s.is_empty()) else {
        return Err("OSC is enabled but no bind address was chosen".into());
    };
    let ip: IpAddr = bind
        .parse()
        .map_err(|_| format!("OSC bind is not a valid IP address: {bind}"))?;
    Ok(Some(SocketAddr::new(ip, port)))
}

pub fn env_flag(value: Option<&str>) -> bool {
    matches!(
        value.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "yes" | "on")
    )
}

/// Headless auto-start. `HARDOUT_LAN_PORT` alone is not consent: the operator
/// must set `HARDOUT_LAN_AUTOSTART` or have approved auto-start in the console.
pub fn parse_autostart_env(
    get: impl Fn(&str) -> Option<String>,
    persisted_approved: bool,
) -> Result<Option<AutostartSpec>, String> {
    let Some(port_raw) = get("HARDOUT_LAN_PORT") else {
        return Ok(None);
    };
    let http_port: u16 = port_raw
        .trim()
        .parse()
        .map_err(|_| "HARDOUT_LAN_PORT is not a valid port".to_string())?;

    let env_consent = env_flag(get("HARDOUT_LAN_AUTOSTART").as_deref());
    if !env_consent && !persisted_approved {
        return Err(
            "HARDOUT_LAN_PORT is set but auto-start is not approved (set HARDOUT_LAN_AUTOSTART=1 or approve it in the operator console)"
                .into(),
        );
    }

    let allow_open = env_flag(get("HARDOUT_LAN_ALLOW_OPEN").as_deref());
    let pin = resolve_http_pin(get("HARDOUT_LAN_PIN"), allow_open)?;

    let osc_bind = match get("HARDOUT_OSC_PORT") {
        Some(p) => {
            let port: u16 = p
                .trim()
                .parse()
                .map_err(|_| "HARDOUT_OSC_PORT is not a valid port".to_string())?;
            let bind = get("HARDOUT_OSC_BIND");
            resolve_osc_addr(true, bind.as_deref(), port)?
        }
        None => None,
    };

    Ok(Some(AutostartSpec {
        http_port,
        osc_bind,
        pin,
        allow_open,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    fn get<'a>(map: &'a HashMap<String, String>) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| map.get(k).cloned()
    }

    #[test]
    fn pin_must_be_at_least_six_digits() {
        assert!(validate_pin("12345").is_err());
        assert!(validate_pin("123456").is_ok());
        assert!(validate_pin("1234567890123456").is_ok());
        assert!(validate_pin("12345678901234567").is_err());
        assert!(validate_pin("12345a").is_err());
        assert!(validate_pin("123 456").is_err());
    }

    #[test]
    fn http_pin_is_required_unless_allow_open() {
        assert!(resolve_http_pin(None, false).is_err());
        assert_eq!(resolve_http_pin(None, true).unwrap(), None);
        assert_eq!(
            resolve_http_pin(Some("123456".into()), false).unwrap(),
            Some("123456".into())
        );
        assert_eq!(
            resolve_http_pin(Some("123456".into()), true).unwrap(),
            Some("123456".into())
        );
        assert!(resolve_http_pin(Some("1234".into()), false).is_err());
        assert_eq!(resolve_http_pin(Some("   ".into()), true).unwrap(), None);
        assert!(resolve_http_pin(Some("   ".into()), false).is_err());
    }

    #[test]
    fn pin_compare_is_constant_time_eq() {
        assert!(pin_matches("123456", "123456"));
        assert!(!pin_matches("123456", "123457"));
        assert!(!pin_matches("123456", "12345"));
        assert!(!pin_matches("123456", "1234567"));
        assert!(!pin_matches("123456", ""));
        // Sanity: the helper is the crate's constant-time primitive, not `==`.
        assert_eq!(
            pin_matches("abcdef", "abcdeg"),
            constant_time_eq(b"abcdef", b"abcdeg")
        );
    }

    #[test]
    fn limiter_locks_per_ip_and_backs_off() {
        let mut lim = AuthLimiter::from_policy(&AuthPolicy {
            max_failures: 2,
            base_backoff: Duration::from_millis(50),
            max_backoff: Duration::from_secs(1),
        });
        let a: IpAddr = "192.0.2.10".parse().unwrap();
        let b: IpAddr = "192.0.2.11".parse().unwrap();
        let t0 = Instant::now();

        lim.record_failure(a, t0);
        assert!(lim.lockout_remaining(a, t0).is_none());
        assert!(lim.lockout_remaining(b, t0).is_none());

        lim.record_failure(a, t0);
        assert!(lim.lockout_remaining(a, t0).is_some());
        assert!(lim.lockout_remaining(b, t0).is_none());

        let after_first = t0 + Duration::from_millis(60);
        assert!(lim.lockout_remaining(a, after_first).is_none());

        lim.record_failure(a, after_first);
        assert!(lim
            .lockout_remaining(a, after_first + Duration::from_millis(60))
            .is_some());
        assert!(lim
            .lockout_remaining(a, after_first + Duration::from_millis(120))
            .is_none());

        lim.record_success(a);
        assert!(lim.lockout_remaining(a, after_first).is_none());
    }

    #[test]
    fn osc_stays_off_unless_opted_in() {
        assert_eq!(
            resolve_osc_addr(false, Some("0.0.0.0"), 4591).unwrap(),
            None
        );
        assert_eq!(
            resolve_osc_addr(false, Some("127.0.0.1"), 4591).unwrap(),
            None
        );
        assert!(resolve_osc_addr(true, None, 4591).is_err());
        assert!(resolve_osc_addr(true, Some(""), 4591).is_err());
        assert_eq!(
            resolve_osc_addr(true, Some("127.0.0.1"), 4591).unwrap(),
            Some("127.0.0.1:4591".parse().unwrap())
        );
        assert_eq!(
            resolve_osc_addr(true, Some("0.0.0.0"), 4591).unwrap(),
            Some("0.0.0.0:4591".parse().unwrap())
        );
    }

    #[test]
    fn autostart_requires_consent_and_a_pin_or_allow_open() {
        assert_eq!(parse_autostart_env(get(&env(&[])), false).unwrap(), None);

        let err =
            parse_autostart_env(get(&env(&[("HARDOUT_LAN_PORT", "4590")])), false).unwrap_err();
        assert!(err.contains("auto-start is not approved"), "{err}");

        let map = env(&[("HARDOUT_LAN_PORT", "4590"), ("HARDOUT_LAN_AUTOSTART", "1")]);
        let err = parse_autostart_env(get(&map), false).unwrap_err();
        assert!(err.contains("PIN"), "{err}");

        let map = env(&[
            ("HARDOUT_LAN_PORT", "4590"),
            ("HARDOUT_LAN_AUTOSTART", "1"),
            ("HARDOUT_LAN_PIN", "123456"),
        ]);
        let spec = parse_autostart_env(get(&map), false).unwrap().unwrap();
        assert_eq!(spec.http_port, 4590);
        assert_eq!(spec.pin.as_deref(), Some("123456"));
        assert!(spec.osc_bind.is_none());

        let map = env(&[
            ("HARDOUT_LAN_PORT", "4590"),
            ("HARDOUT_LAN_ALLOW_OPEN", "yes"),
        ]);
        let spec = parse_autostart_env(get(&map), true).unwrap().unwrap();
        assert_eq!(spec.pin, None);
        assert!(spec.allow_open);
        assert!(spec.osc_bind.is_none());
    }

    #[test]
    fn autostart_osc_is_off_unless_osc_port_is_set() {
        let map = env(&[
            ("HARDOUT_LAN_PORT", "4590"),
            ("HARDOUT_LAN_AUTOSTART", "1"),
            ("HARDOUT_LAN_PIN", "123456"),
            ("HARDOUT_OSC_BIND", "0.0.0.0"),
        ]);
        let spec = parse_autostart_env(get(&map), false).unwrap().unwrap();
        assert!(
            spec.osc_bind.is_none(),
            "OSC bind without OSC_PORT must stay off"
        );

        let map = env(&[
            ("HARDOUT_LAN_PORT", "4590"),
            ("HARDOUT_LAN_AUTOSTART", "1"),
            ("HARDOUT_LAN_PIN", "123456"),
            ("HARDOUT_OSC_PORT", "4591"),
            ("HARDOUT_OSC_BIND", "127.0.0.1"),
        ]);
        let spec = parse_autostart_env(get(&map), false).unwrap().unwrap();
        assert_eq!(spec.osc_bind, Some("127.0.0.1:4591".parse().unwrap()));
    }

    #[test]
    fn autostart_osc_port_without_bind_is_an_error() {
        let map = env(&[
            ("HARDOUT_LAN_PORT", "4590"),
            ("HARDOUT_LAN_AUTOSTART", "1"),
            ("HARDOUT_LAN_PIN", "123456"),
            ("HARDOUT_OSC_PORT", "4591"),
        ]);
        let err = parse_autostart_env(get(&map), false).unwrap_err();
        assert!(
            err.contains("bind"),
            "port without bind must fail like the console, got {err}"
        );
    }

    #[test]
    fn limiter_caps_tracked_addresses() {
        let mut lim = AuthLimiter::from_policy(&AuthPolicy {
            max_failures: 5,
            base_backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(1),
        });
        let t0 = Instant::now();
        for i in 0..(MAX_TRACKED_IPS as u32 + 50) {
            let ip = IpAddr::from([
                10,
                ((i >> 16) & 0xff) as u8,
                ((i >> 8) & 0xff) as u8,
                (i & 0xff) as u8,
            ]);
            lim.record_failure(ip, t0);
        }
        assert!(
            lim.by_ip.len() <= MAX_TRACKED_IPS,
            "tracked {} addresses",
            lim.by_ip.len()
        );
    }
}
