//! Charger and battery news: plugged in or out, full, 80 %, low, critical,
//! energy saver. Windows tells the island's window when the power source,
//! the battery level or energy saver changes (`WM_POWERBROADCAST`); the
//! numbers are then read with `GetSystemPowerStatus`, which is quick and
//! local. Nothing is polled, and nothing is said that Windows didn't give:
//! no wattage, no temperature, and the time left only when Windows knows it.

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Power::{
    GetSystemPowerStatus, HPOWERNOTIFY, POWERBROADCAST_SETTING, RegisterPowerSettingNotification, SYSTEM_POWER_STATUS,
    UnregisterPowerSettingNotification,
};
use windows::Win32::System::SystemServices::{GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING};
use windows::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_WINDOW_HANDLE, PBT_APMPOWERSTATUSCHANGE, PBT_POWERSETTINGCHANGE};
use windows::core::GUID;

use super::{PopupKind, PowerEvent};
use crate::config::BatteryCfg;

/// GUID_ENERGY_SAVER_STATUS: 0 off, 1 standard, 2 high savings.
const GUID_ENERGY_SAVER_STATUS: GUID = GUID::from_u128(0x550e8400_e29b_41d4_a716_446655440000);
/// A threshold is announced again only after the level has been this many
/// points away from it.
const AGAIN_AFTER: u8 = 3;

/// The power as Windows reports it; `None` where it doesn't know.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Reading {
    pub ac: Option<bool>,
    /// None also without a battery.
    pub percent: Option<u8>,
    pub saver: Option<bool>,
    /// On battery: Windows' estimate of the time left.
    pub minutes_left: Option<u32>,
}

/// From `GetSystemPowerStatus`'s fields.
pub fn reading_from(ac_line: u8, flag: u8, percent: u8, saver_flag: u8, life_secs: u32) -> Reading {
    const NO_BATTERY: u8 = 128;
    const UNKNOWN: u8 = 255;
    let battery = flag & NO_BATTERY == 0 && flag != UNKNOWN;
    Reading {
        ac: match ac_line {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        },
        percent: (battery && percent != UNKNOWN).then_some(percent.min(100)),
        saver: (battery && saver_flag <= 1).then_some(saver_flag == 1),
        minutes_left: (battery && ac_line == 0 && life_secs != u32::MAX && life_secs > 0).then_some(life_secs / 60),
    }
}

pub fn read() -> Reading {
    let mut s = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut s) }.is_err() {
        return Reading::default();
    }
    reading_from(s.ACLineStatus, s.BatteryFlag, s.BatteryLifePercent, s.SystemStatusFlag, s.BatteryLifeTime)
}

/// What the island has said already, so nothing is said twice.
#[derive(Default)]
pub struct PowerState {
    last: Option<Reading>,
    told_low: bool,
    told_critical: bool,
    told_80: bool,
    told_full: bool,
}

impl PowerState {
    /// The popups for a new reading. The first reading only sets the
    /// starting point: starting the app isn't news.
    pub fn next(&mut self, r: Reading, cfg: &BatteryCfg) -> Vec<PopupKind> {
        let Some(prev) = self.last.replace(r) else {
            self.remember(r, cfg, true);
            return Vec::new();
        };
        let mut out = Vec::new();
        let pct = r.percent;
        let power = |event: PowerEvent, minutes: Option<u32>| PopupKind::Power { event, percent: pct, minutes };
        // Without a battery a desktop PC has nothing to say.
        if pct.is_none() {
            return out;
        }
        if let (Some(ac), Some(was)) = (r.ac, prev.ac)
            && ac != was
            && cfg.charger
        {
            out.push(if ac { power(PowerEvent::Plugged, None) } else { power(PowerEvent::Unplugged, r.minutes_left) });
        }
        let p = pct.unwrap_or(0);
        let rose = |to: u8| prev.percent.is_some_and(|q| q < to) && p >= to;
        match r.ac {
            Some(false) => {
                if cfg.critical > 0 && p <= cfg.critical && !self.told_critical {
                    out.push(power(PowerEvent::Critical, r.minutes_left));
                    self.told_critical = true;
                    self.told_low = true;
                } else if cfg.low > 0 && p <= cfg.low && !self.told_low {
                    out.push(power(PowerEvent::Low, r.minutes_left));
                    self.told_low = true;
                }
            }
            Some(true) => {
                if cfg.full && rose(100) && !self.told_full {
                    out.push(power(PowerEvent::Full, None));
                    self.told_full = true;
                }
                if cfg.at_80 && rose(80) && !self.told_80 {
                    out.push(power(PowerEvent::Eighty, None));
                    self.told_80 = true;
                }
            }
            None => {}
        }
        if let (Some(on), Some(was)) = (r.saver, prev.saver)
            && on != was
            && cfg.saver
        {
            out.push(power(if on { PowerEvent::SaverOn } else { PowerEvent::SaverOff }, None));
        }
        self.remember(r, cfg, false);
        out
    }

    /// Thresholds become news again once the level has moved well away; at
    /// the start, those already passed count as said.
    fn remember(&mut self, r: Reading, cfg: &BatteryCfg, start: bool) {
        let Some(p) = r.percent else { return };
        if start {
            self.told_low = cfg.low > 0 && p <= cfg.low;
            self.told_critical = cfg.critical > 0 && p <= cfg.critical;
            self.told_full = p >= 100;
            self.told_80 = p >= 80;
            return;
        }
        if p > cfg.low.saturating_add(AGAIN_AFTER) {
            self.told_low = false;
        }
        if p > cfg.critical.saturating_add(AGAIN_AFTER) {
            self.told_critical = false;
        }
        if p + AGAIN_AFTER < 100 {
            self.told_full = false;
        }
        if p + AGAIN_AFTER < 80 {
            self.told_80 = false;
        }
    }
}

/// Asks Windows to tell the window about the power source, the battery
/// level and energy saver. Those it refuses are left out.
pub fn register(hwnd: HWND) -> Vec<HPOWERNOTIFY> {
    [GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING, GUID_ENERGY_SAVER_STATUS]
        .iter()
        .filter_map(|g| unsafe { RegisterPowerSettingNotification(HANDLE(hwnd.0), g, DEVICE_NOTIFY_WINDOW_HANDLE).ok() })
        .collect()
}

pub fn unregister(handles: Vec<HPOWERNOTIFY>) {
    for h in handles {
        unsafe {
            let _ = UnregisterPowerSettingNotification(h);
        }
    }
}

/// Whether a `WM_POWERBROADCAST` is about the power this file follows.
pub fn is_power_news(wparam: WPARAM, lparam: LPARAM) -> bool {
    match wparam.0 as u32 {
        PBT_APMPOWERSTATUSCHANGE => true,
        PBT_POWERSETTINGCHANGE => {
            // SAFETY: for PBT_POWERSETTINGCHANGE, lparam points at a POWERBROADCAST_SETTING.
            let Some(s) = (unsafe { (lparam.0 as *const POWERBROADCAST_SETTING).as_ref() }) else { return false };
            [GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING, GUID_ENERGY_SAVER_STATUS].contains(&s.PowerSetting)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> BatteryCfg {
        BatteryCfg { at_80: true, ..BatteryCfg::default() }
    }

    fn on(ac: bool, pct: u8) -> Reading {
        Reading { ac: Some(ac), percent: Some(pct), saver: Some(false), minutes_left: None }
    }

    fn events(v: &[PopupKind]) -> Vec<PowerEvent> {
        v.iter().filter_map(|k| if let PopupKind::Power { event, .. } = k { Some(*event) } else { None }).collect()
    }

    #[test]
    fn starting_the_app_is_not_news() {
        let mut s = PowerState::default();
        assert!(s.next(on(false, 9), &cfg()).is_empty(), "no alert for a level that was already low");
        assert!(s.next(on(false, 8), &cfg()).is_empty(), "nor when it drops further");
    }

    #[test]
    fn plugging_in_and_out_is_announced_with_the_level() {
        let mut s = PowerState::default();
        s.next(on(false, 64), &cfg());
        let plug = s.next(on(true, 64), &cfg());
        assert_eq!(plug, [PopupKind::Power { event: PowerEvent::Plugged, percent: Some(64), minutes: None }]);
        let out = s.next(Reading { minutes_left: Some(190), ..on(false, 64) }, &cfg());
        assert_eq!(out, [PopupKind::Power { event: PowerEvent::Unplugged, percent: Some(64), minutes: Some(190) }]);
    }

    #[test]
    fn low_and_critical_are_said_once_each_and_again_only_after_charging() {
        let mut s = PowerState::default();
        s.next(on(false, 30), &cfg());
        assert_eq!(events(&s.next(on(false, 20), &cfg())), [PowerEvent::Low]);
        assert!(s.next(on(false, 19), &cfg()).is_empty());
        assert!(s.next(on(false, 21), &cfg()).is_empty(), "a wobble isn't news");
        assert!(s.next(on(false, 20), &cfg()).is_empty());
        assert_eq!(events(&s.next(on(false, 10), &cfg())), [PowerEvent::Critical]);
        assert!(s.next(on(false, 9), &cfg()).is_empty());
        s.next(on(true, 9), &cfg());
        s.next(on(true, 40), &cfg());
        s.next(on(false, 40), &cfg());
        assert_eq!(events(&s.next(on(false, 20), &cfg())), [PowerEvent::Low]);
    }

    #[test]
    fn dropping_past_both_thresholds_at_once_says_only_critical() {
        let mut s = PowerState::default();
        s.next(on(false, 25), &cfg());
        assert_eq!(events(&s.next(on(false, 8), &cfg())), [PowerEvent::Critical]);
        assert!(s.next(on(false, 7), &cfg()).is_empty(), "low isn't said after critical");
    }

    #[test]
    fn full_and_80_are_said_while_charging_once() {
        let mut s = PowerState::default();
        s.next(on(true, 79), &cfg());
        assert_eq!(events(&s.next(on(true, 80), &cfg())), [PowerEvent::Eighty]);
        assert!(s.next(on(true, 81), &cfg()).is_empty());
        assert_eq!(events(&s.next(on(true, 100), &cfg())), [PowerEvent::Full]);
        assert!(s.next(on(true, 100), &cfg()).is_empty());
        assert!(s.next(on(true, 99), &cfg()).is_empty(), "topping up near full isn't news again");
    }

    #[test]
    fn plugging_in_when_already_full_says_power_connected_not_fully_charged() {
        let mut s = PowerState::default();
        s.next(on(false, 100), &cfg());
        assert_eq!(events(&s.next(on(true, 100), &cfg())), [PowerEvent::Plugged]);
    }

    #[test]
    fn energy_saver_switching_is_announced() {
        let mut s = PowerState::default();
        s.next(on(false, 50), &cfg());
        let r = Reading { saver: Some(true), ..on(false, 50) };
        assert_eq!(events(&s.next(r, &cfg())), [PowerEvent::SaverOn]);
        assert_eq!(events(&s.next(on(false, 50), &cfg())), [PowerEvent::SaverOff]);
    }

    #[test]
    fn switched_off_news_stays_quiet() {
        let quiet = BatteryCfg { charger: false, full: false, at_80: false, low: 0, critical: 0, saver: false };
        let mut s = PowerState::default();
        s.next(on(false, 50), &quiet);
        assert!(s.next(on(true, 5), &quiet).is_empty());
        assert!(s.next(Reading { saver: Some(true), ..on(false, 4) }, &quiet).is_empty());
    }

    #[test]
    fn a_pc_without_a_battery_says_nothing() {
        let mut s = PowerState::default();
        let desk = reading_from(1, 128, 255, 0, u32::MAX);
        assert_eq!(desk, Reading { ac: Some(true), percent: None, saver: None, minutes_left: None });
        s.next(desk, &cfg());
        assert!(s.next(Reading { ac: Some(false), ..desk }, &cfg()).is_empty());
    }

    #[test]
    fn the_time_left_is_given_only_on_battery_and_when_known() {
        assert_eq!(reading_from(0, 1, 64, 0, 3 * 3600).minutes_left, Some(180));
        assert_eq!(reading_from(0, 1, 64, 0, u32::MAX).minutes_left, None, "Windows is still estimating");
        assert_eq!(reading_from(1, 8, 64, 0, 3 * 3600).minutes_left, None, "charging");
    }
}
