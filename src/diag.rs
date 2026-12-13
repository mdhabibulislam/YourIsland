//! What Settings › Diagnostics shows: how the parts that depend on Windows
//! stand right now (notification access, call providers, watchers). Kept in
//! memory only, never written to disk or sent anywhere, and it holds no
//! content: no notification text, names or numbers, only states and short
//! reasons.

use std::sync::Mutex;

use crate::calls::{Provider, ProviderStatus};

/// Where reading notifications stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Access {
    /// The Notifications tab is off, so nothing reads them.
    #[default]
    Off,
    /// The exe has no package identity, which Windows asks for.
    NoIdentity,
    Waiting,
    Denied,
    Allowed,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Diag {
    pub access: Access,
    pub providers: Vec<(Provider, ProviderStatus)>,
    /// The Bluetooth watcher runs.
    pub bluetooth: bool,
    /// Windows tells the island about the charger and battery.
    pub power: bool,
    /// The last few problems, newest last, as short sentences.
    pub notes: Vec<String>,
}

const NOTES: usize = 8;

static DIAG: Mutex<Diag> = Mutex::new(Diag { access: Access::Off, providers: Vec::new(), bluetooth: false, power: false, notes: Vec::new() });

fn with(f: impl FnOnce(&mut Diag)) {
    if let Ok(mut d) = DIAG.lock() {
        f(&mut d);
    }
}

pub fn get() -> Diag {
    DIAG.lock().map(|d| d.clone()).unwrap_or_default()
}

pub fn set_access(a: Access) {
    with(|d| d.access = a);
}

pub fn set_provider(p: Provider, s: ProviderStatus) {
    with(|d| match d.providers.iter_mut().find(|(q, _)| *q == p) {
        Some(slot) => slot.1 = s,
        None => d.providers.push((p, s)),
    });
}

pub fn set_bluetooth(on: bool) {
    with(|d| d.bluetooth = on);
}

pub fn set_power(on: bool) {
    with(|d| d.power = on);
}

/// Remembers a problem (one short sentence, without personal data).
pub fn note(what: &str) {
    with(|d| {
        if d.notes.last().is_some_and(|n| n == what) {
            return;
        }
        d.notes.push(what.to_string());
        let extra = d.notes.len().saturating_sub(NOTES);
        d.notes.drain(..extra);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_few_problems_are_kept_and_repeats_once() {
        for i in 0..20 {
            note(&format!("problem {i}"));
            note(&format!("problem {i}"));
        }
        let d = get();
        assert_eq!(d.notes.len(), NOTES);
        assert_eq!(d.notes.last().map(String::as_str), Some("problem 19"));
    }

    #[test]
    fn a_provider_keeps_one_line_with_its_latest_status() {
        set_provider(Provider::Simulation, ProviderStatus::Starting);
        set_provider(Provider::Simulation, ProviderStatus::Off);
        let d = get();
        assert_eq!(d.providers.iter().filter(|(p, _)| *p == Provider::Simulation).count(), 1);
        assert!(d.providers.contains(&(Provider::Simulation, ProviderStatus::Off)));
    }
}
