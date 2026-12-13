# YourIsland: the Advanced Dynamic Island features

YourIsland builds on [PixelPerch](https://github.com/Rover1218/PixelPerch) by
Rover1218 (MIT). Everything PixelPerch does still works in YourIsland. This page covers what
YourIsland adds, how to use it, and where Windows sets the limits.

*Every picture here was drawn by the app itself, with made-up content.*

## At a glance

| Area | What it adds |
|---|---|
| Notifications | Three delivery modes, guided setup, an Unread filter, search, priority apps, expandable messages, and history kept in memory |
| Calls | Incoming, active and missed call cards, whose buttons depend on what each provider really supports |
| Charger and battery | Plugged in or out, full, 80 %, low, critical and battery saver, each said once |
| Connections | Bluetooth devices, USB devices, Wi-Fi and the internet, screens, sound output, saved screenshots |
| Appearance | A colour editor, 10 new presets, gradient, border, opacity, island position, animation speed |
| Priority | One queue decides what the island shows when several things happen at once |
| Settings | New pages: Connections, Calls, Privacy and Diagnostics, with labelled test popups |

## Notifications

YourIsland reads notifications through Windows' `UserNotificationListener`.
For that, Windows needs the app to have a package identity: the setup installs
a small signed package for it and asks once. **Settings › Notifications** shows
whether access is working.

### Delivery modes

| Mode | What happens |
|---|---|
| **Windows only** | Windows shows its banners as usual. The island shows no popups, but the Notifications tab still lists everything. |
| **Mirror** (default) | The island pops up for every app whose banners Windows shows, and Windows shows them too. |
| **Island only** | The island also pops up for apps whose banners you turned off in Windows. Windows then shows nothing for them, and the island does. |

**Island only is set up by you, not by YourIsland.** Windows has no API that
lets one app hide another app's banners before they appear. So YourIsland
never changes Windows' settings and never deletes notifications to hide them.
Instead, Settings opens Windows' notification page, where you turn banners off
per app (System › Notifications › the app › *Show notification banners*).

The fail-safe: while YourIsland can't read notifications (no access, or the
listener stopped), Settings shows an amber warning, because apps whose banners
you turned off would then be silent. **Restore Windows notifications** sets the
mode back to Mirror and opens Windows' page, so you can turn banners on again.

Apps you switched off completely in Windows stay off on the island too.
Windows Security alerts, emergency alerts and calls are never held back by
muting, and security and emergency alerts have no mute button.

### The Notifications tab

![The notification centre](pictures/notifications-centre.png)

- **All / Unread**: unread notifications have a dot. Looking at them in the tab,
  opening one, or ✓ (mark all read) clears it.
- **Search**: looks at the app, title and text.
- **★ Priority**: puts an app first in the list and marks its popups as
  important. It can also be set in Settings › Notifications.
- **Mute** (bell): stops popups from that app; it still shows in the list.
- **Expand** (chevron): shows up to six lines of a long message.
- **✕ beside an app's name** clears all of that app's notifications; ✕ on one
  clears just that one; **Clear all** asks once more.
- **History**: what Windows drops by itself is kept in memory, up to the number
  set in Settings › Privacy. It is gone when YourIsland quits; nothing is
  written to disk.
- The same message twice from the same app is listed once.

## Calls

A call card offers only what its provider can really do. A button sends the
command to the provider, and the card changes only when the provider confirms
the new state. If it doesn't confirm in time, the card says so. Nothing is
pretended.

| Provider | What it can do |
|---|---|
| **Windows phone lines** (`Windows.ApplicationModel.Calls`) | Answer, decline, end and mute for real, but only where Windows gives this app access to a phone line. Since Windows 11 22H2, the Bluetooth hands-free link that makes a phone a line is reserved for Phone Link, so on most PCs this reports *Not available* in Diagnostics. |
| **Phone Link and chat apps** (from their notifications) | Shows who is calling, with an **Open** button for the app. Windows lets an app read another app's notification but never press its buttons, and Phone Link has no public answer API, so Accept and Decline stay on that app's own notification. |
| **Simulation** | A test call from Settings › Diagnostics, labelled *Simulation*. Nothing real happens. |

A call that is going on shrinks to a pill with its time; a click shows its
buttons again. A missed call offers to open the app. A ringing call has a soft
ripple around the caller's picture (Settings › Calls › *Ringing pulse*). It
appears only while Windows plays animations, and redraws only while the call
rings.

## Charger and battery

Windows tells the island's window when the power source, battery level or
battery saver changes (`WM_POWERBROADCAST`, `RegisterPowerSettingNotification`).
The numbers are then read with `GetSystemPowerStatus`. Nothing is polled.

Popups: charger connected or disconnected, full, 80 %, low (you set the level),
critical, battery saver on or off. Each one is said once until the level
changes back. The time left shows only when Windows knows it, and there is no
made-up wattage or temperature. A PC without a battery gets none of these.

## Connections and system popups

| Popup | Source | Setting |
|---|---|---|
| Bluetooth device connected or disconnected (name, kind, battery when Windows reports it) | `DeviceWatcher`, debounced, so a device that flickers is announced once | Connections |
| USB device connected or removed | `DeviceWatcher` on USB device interfaces, after the first list is complete | Connections |
| Wi-Fi joined or left, internet lost or back | `NetworkInformation.NetworkStatusChanged`, settled for 3 s | Connections |
| Screen connected or disconnected | `WM_DISPLAYCHANGE` | Connections |
| Sound output changed (headphones, speakers) | the default audio device | Connections |
| Screenshot saved | the Screenshots folder (`ReadDirectoryChangesW`), not YourIsland's own shots | Popups |
| Volume, brightness, microphone, Caps Lock | as before | Popups |

Network names are shown on the island and never logged.

## Priority

When several things happen at once, the island shows the most important one
and lets the rest wait:

| Priority | What |
|---|---|
| 100 | incoming call |
| 95 | critical battery |
| 90 | active call |
| 80 | important notification (a priority app) |
| 60 | ordinary notification |
| 50 | connections (Bluetooth, USB, network, screens) |
| 40 | charging |
| 30 | music |

A newer popup of the same kind replaces the older one instead of queueing.
Pointing at a popup holds it.

## Appearance

**Settings › Appearance › Colours** edits the current theme. A built-in theme is
copied to *custom* first, so the built-in stays as it is.

- Colours for the island, text, accent, icons, border and an optional
  gradient: pick from the palette or paste `#RRGGBB`, `#RRGGBBAA` or
  `rgb(…)`/`rgba(…)` from the clipboard.
- See-through, opacity, border width, gradient angle, and the backdrop (glass
  or solid). With Windows' *Transparency effects* off, glass gets a denser tint.
- **Export** copies the theme as text. **Import** reads one from the
  clipboard and never overwrites a theme you already have. **Rename**,
  **Delete** and **Restore** (a built-in theme you changed) are there too.
- Presets: Original Black, Midnight `#101014`, Graphite `#242428`, Ocean Blue
  `#007AFF`, Emerald `#10B981`, Lavender `#8B5CF6`, Crimson `#E11D48`, Frosted
  Glass, Liquid Glass, Wallpaper (adapts to your desktop picture), plus the
  original glass themes.
- **Position**: left, centre or right, with a gap from the side.
- **Animation speed**: calm, normal or quick. When Windows' *Animation
  effects* are off, the island moves without animating.

![Appearance colours](pictures/settings-colours.png)

## Settings

| Page | What is there |
|---|---|
| Notifications | delivery mode, popup time, setup and fail-safe, priority apps, muted apps |
| Connections | charger and battery alerts, Bluetooth, USB, screens, network, sound output |
| Calls | providers on and off, ringing pulse, and what each provider can do on this PC |
| Privacy | how much text a popup shows (full, title, hidden), history size, and what stays where |
| Diagnostics | package identity, notification access, delivery, providers, watchers, recent problems; and test popups |

**Test popups** in Diagnostics are labelled *Simulation* on the island. They
show how a popup looks; they never stand in for a working integration.

Diagnostics holds states only, never content: no notification text, names or
numbers. It lives in memory and is not written to disk or sent anywhere.

## Privacy

- Nothing new goes online. Notifications, callers, numbers and device names
  never leave the PC.
- Notification history is in memory only.
- Windows' lock screen covers the island, so nothing of it shows there.
- No administrator rights are needed in ordinary use.

## Updates in this edition

This edition never installs the original project's releases: they are signed
with the same key and would replace it. It updates itself only from a feed of
its own, set while building (`PIXELPERCH_FEED`, with that feed's own key in
`res\update-key.txt`). Without one, Settings › Data & about shows *This edition
doesn't update itself* and a **See releases** button.

## Footprint

Measured on 13 December 2026 on a PC with 8 logical CPUs, with the release
build running from its own folder (dock off, notifications not set up), the
same way as `scripts\measure.ps1`:

| When | Private memory (Task Manager), average | Peak | CPU, share of all CPUs |
|---|---|---|---|
| First minute after start | 41.9 MB | 53.4 MB | 0.443 % (start-up work) |
| Third minute, closed island, idle | 27.1 MB | 45.7 MB | 0.003 % |

The exe is 5.3 MB (the Microsoft Store copy of PixelPerch 1.2.7 is 4.7 MB).
More rows, older ones from the original project's PC, are in
[footprint.md](footprint.md).

## What isn't verified yet

These need a real PC with the hardware or access, and haven't been tried on
one yet:

- Reading notifications live (needs the signed package identity installed).
- Windows phone-line calls (needs a phone line Windows grants to this app).
- Bluetooth and USB popups with real devices, and network changes.
- The composition border, gradient and opacity on screen. They compile and are
  drawn in Settings' preview, but the live island hasn't been looked at.

Not built: a drop shadow under the island. Its window is cut tightly around
the island, so a shadow would be clipped.

## Licence

MIT, like PixelPerch. Its copyright notice is kept in [LICENSE](../LICENSE).
