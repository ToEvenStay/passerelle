# Passerelle

A small native macOS app, written in Rust, that tidies the menu bar and adds what it lacks:
a calendar, a volume for each app and a scroll direction for each device.

![Unfolded icons and the app volume panel](docs/passerelle.png)

**[passerelle.toevenstay.com](https://passerelle.toevenstay.com/en/)** · [Français](README.fr.md)

## Install

macOS 14.4 or later, Apple Silicon. Folding icons and removing the macOS clock
require macOS 27.0 to 27.3. Passerelle has been tried on macOS 27.0.1.

```sh
curl -fsSL https://passerelle.toevenstay.com/install.sh | sh
```

Or download [Passerelle.dmg](https://github.com/ToEvenStay/passerelle/releases/latest/download/Passerelle.dmg)
and drag Passerelle to Applications. The app has no paid Apple certificate, so macOS blocks
the first launch of a copy downloaded with a browser. Allow it in System Settings, Privacy &
Security, "Open Anyway".

## What it does

- **Icons**: your favorites stay visible, the others fold behind an arrow, always leftmost,
  and unfold when you point at it. You can make groups, each with its own symbol, and fold or
  hide Passerelle's own buttons too.
- **Menus**: File, Edit, View… are hidden. Point at the app's name, or just to its right, and
  they come back.
- **Volume**: one slider for each app that plays sound. An app left at 100% is not touched.
  And the wheel, over the macOS sound icon, sets the Mac's volume.
- **Calendar**: the date in the bar, the month one click away. Optionally, events from the
  Calendar app and week numbers, or the date and time in the center of the bar, in place of
  the macOS clock.
- **Scrolling**: the mouse and the trackpad each have their own direction, vertical and
  horizontal. A slow wheel notch moves as many lines as you want.

Every feature can be turned off in the settings. No account, no analytics, no Internet
connection.

## Permissions

| Permission | Used to |
| --- | --- |
| Accessibility | Find the menus and icons, reverse scrolling |
| Screen Recording | Copy your wallpaper over the menus |
| System Audio Recording | Replay an app at a lower volume when you move its slider |
| Calendars | Show your events, if you ask for them |

Neither your screen nor your sound is recorded. After an update, macOS may ask again: without
a paid certificate, it sees each version as a new app.

## Limits

- **macOS 27.4**: there is no official way to fold other apps' icons. Passerelle uses a private
  function, which Apple blocks in the first beta of macOS 27.4
  ([report](https://github.com/consolelabs/hidden/issues/646)). All icons then stay visible,
  the macOS clock stays on the right, and the other features keep working.
- While icons are folded or the clock is centered, macOS also hides the Focus icon, Now Playing and the microphone
  indicator.
- Only apps in the Applications folder can stay visible during that time.
- The Magic Mouse shares the trackpad's setting: macOS does not tell them apart.
- If Scroll Reverser is running, Passerelle leaves scrolling to it.
- Because it uses private functions, Passerelle cannot be on the App Store, and a macOS update
  may break part of it.

## Build

    cargo test
    ./paquet/creer-app.sh            # dist/Passerelle.dmg
    ./paquet/creer-app.sh --local    # dist/Passerelle.app, signed with your certificate

You need [Rust](https://rustup.rs) and the Xcode command line tools. With `--local`, macOS
keeps the permissions from one build to the next.

| File | Role |
| --- | --- |
| `src/app.rs` | Menu bar buttons, panels, main loop |
| `src/icons.rs` | Folds and unfolds icons and groups |
| `src/menus.rs` | Covers the menus with the wallpaper |
| `src/sound.rs`, `src/mixer.rs` | Per-app volume engine and its panel |
| `src/calendar.rs`, `src/date.rs` | Month panel, events, date arithmetic |
| `src/center.rs` | Date and time in the center of the bar |
| `src/scroll.rs`, `src/wheel.rs` | Scroll direction, wheel step, Mac volume with the wheel |
| `src/window.rs`, `src/settings.rs` | Settings window and storage |
| `src/sky.rs`, `src/ax.rs`, `src/permissions.rs` | Private system functions, accessibility, permissions |
| `site/` | The website, built by `construire.py` |

## Thanks

[Hidden Bar](https://github.com/consolelabs/hidden) (MIT) showed how to fold icons on macOS 27,
and [Scroll Reverser](https://github.com/pilotmoon/Scroll-Reverser) (Apache 2.0) how to handle
a wheel notch. No code was taken from them.

## License

[MIT](LICENSE)
