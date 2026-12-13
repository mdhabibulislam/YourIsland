# Changelog

## YourIsland (Advanced Dynamic Island edition), unreleased

Based on PixelPerch 1.2.8 by Rover1218 (MIT), renamed YourIsland. Everything from PixelPerch stays.
The details are in [docs/advanced-dynamic-island.md](docs/advanced-dynamic-island.md).

### Added

- **Notification delivery modes**: Windows only, Mirror (default) and Island
  only, with guided setup in Windows' own settings, an amber warning while the
  island can't read notifications, and *Restore Windows notifications*.
- **Notification centre**: an All/Unread filter with dots, mark all read,
  search, a priority star per app, expandable messages, clearing one app, and
  dedupe. History of what Windows drops is kept in memory only.
- **Calls**: incoming, active and missed call cards. Windows phone lines can
  be answered, declined, muted and ended where Windows grants it; calls that
  Phone Link and chat apps announce open their app. A ripple shows around a
  ringing caller.
- **Charger and battery**: connected or disconnected, full, 80 %, low (your
  level), critical, battery saver. No polling and no repeats.
- **Connections**: Bluetooth devices with their kind and battery, USB devices,
  Wi-Fi and the internet, screens, sound output, saved screenshots.
- **Priority queue**: calls first, then critical battery, important and
  ordinary notifications, connections, charging and music.
- **Appearance**: a colour editor (island, text, accent, icons, border,
  gradient, see-through, opacity, border width), export, import, rename, delete
  and restore of themes; presets Original Black, Midnight, Graphite, Ocean
  Blue, Emerald, Lavender, Crimson, Frosted Glass and Liquid Glass; island
  position left, centre or right with a gap; animation speed; no animation
  when Windows' animation effects are off.
- **Settings**: new pages Connections, Calls, Privacy and Diagnostics. Test
  popups are labelled *Simulation*.
- Windows Security and emergency alerts pop up even when their app is muted.

### Changed

- **Renamed to YourIsland**, with its own window classes, single-instance
  lock, install folder, Start menu entry and uninstall entry, so it doesn't
  touch an installed PixelPerch. The exe stays `pixelperch.exe` and Windows'
  notification settings still say "PixelPerch": the signed package that gives
  notification access names them, and renaming it needs a new certificate.
- This edition doesn't install the original project's releases. It updates only
  from a feed of its own, set while building; without one, Settings links to the
  releases page.
- The old *Pop up when Windows' banners are off* switch became the *Island only*
  delivery mode. Existing settings carry over.
- New text is in English in every language; older text keeps its translations.

### Not verified on real hardware yet

Reading notifications with the package identity, Windows phone-line calls,
Bluetooth and USB popups with real devices, network changes, and the island's
border, gradient and opacity on screen.
