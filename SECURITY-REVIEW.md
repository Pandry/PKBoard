# Security and bug review

- **Reviewed:** NebulaKeys 0.7.10, December 2026
- **Covered:** the Rust program, the settings page (`kcm/`), the installer, packaging and the GitHub workflows
- **Status:** all 12 findings and the 6 smaller issues are fixed in the source after 0.7.10, except for parts of 5 and 7 (see [Still open](#still-open)). Version 0.7.10 itself has all of them.

"Reproduced" means the problem was triggered on an unmodified 0.7.10 build in the simulated display of `tests/smoke.py`. "Read" means it was found in the code and not triggered.

## Summary

| # | Finding | Severity | Evidence | Status |
|---|---|---|---|---|
| 1 | The settings gear starts a program on the login screen | High | Reproduced | Fixed |
| 2 | Holding `.` on the number pad crashes the keyboard | High | Reproduced | Fixed |
| 3 | "Forget learned words" can silently do nothing | Medium | Reproduced in part | Fixed |
| 4 | Learned words are readable by other users | Medium | Reproduced | Fixed |
| 5 | `zbus` 5.19.0 has a known denial-of-service flaw | Medium | Advisory | Fixed; notices remain |
| 6 | Releases can ship untested code | Medium | Read | Fixed, not yet run |
| 7 | `--system` always opens `/dev/uinput` | Medium | Read | Installer fixed; packages open |
| 8 | Emoji typed in password fields are saved | Medium | Reproduced | Fixed |
| 9 | Every key sound leaves a zombie process | Low | Reproduced | Fixed |
| 10 | `backspace_swipe_distance = 0` hangs the keyboard | Low | Reproduced | Fixed |
| 11 | A comma cuts a custom command short | Low | Reproduced | Fixed |
| 12 | One idle connection blocks all commands | Low | Reproduced | Fixed |

## Findings

### 1. The settings gear starts a program on the login screen

With `NK_GREETER=1`, tapping the gear ran `systemsettings kcm_nebulakeys` before anyone had logged in. The gear was blocked on the lock screen but not on the login screen. Whether a real login screen would show the window was not tested.

**Fix:** the gear and clipboard keys are gone on the login screen, `open_settings` refuses to run there, and the tray icon, whose menu opens programs, isn't created. (`src/app.rs`, `src/kde.rs`)

### 2. Holding `.` on the number pad crashes the keyboard

The popup of alternatives was wider than the pad, so its position was clamped to an impossible range. That panics, and a panic ends the program.

**Fix:** popups and the layout switcher shrink to fit the keyboard. (`src/app.rs`)

### 3. "Forget learned words" can silently do nothing

Quitting left the socket file behind. The settings page took the file as proof that the keyboard was running and sent it `--forget`, which failed, so the words stayed on disk. The failing command was reproduced; the settings page's part was read.

**Fix:** `--forget` deletes the files itself when no keyboard answers, the settings page always uses it if the program is installed, and quitting removes the socket. (`src/main.rs`, `src/predict.rs`, `src/ipc.rs`, `kcm/kcm_nebulakeys.cpp`)

### 4. Learned words are readable by other users

`learned.txt` had mode 0644. Other users on the computer could read it unless the home folder was private.

**Fix:** files the keyboard writes get mode 0600. Existing learned words and recent emoji are corrected at startup; an existing settings file is corrected the next time the keyboard saves it. (`src/config.rs`, `src/app.rs`)

### 5. `zbus` 5.19.0 has a known denial-of-service flaw

RUSTSEC-2026-0724: a D-Bus message with an unknown header field disconnects the program from D-Bus.

**Fix:** updated to `zbus` 5.19.1. (`Cargo.lock`)

### 6. Releases can ship untested code

The tests ran on the tag, but the packages were built from the newest `main` plus emoji files downloaded during the release. A failed emoji update could also delete artwork and still ship.

**Fix:** a release stops unless the tag is the newest commit on `main`, and it no longer downloads emoji. The weekly emoji update checks the new set before it replaces anything. (`.github/workflows/release.yml`, `install/update-emoji.py`)

### 7. `--system` always opens `/dev/uinput`

The udev rule lets every program the logged-in user runs create a virtual keyboard and fake key presses. It is only needed when KWin doesn't offer its fake-input protocol, but `--system` always installed it.

**Fix:** only `./install/install.sh --udev` installs the rule. (`install/install.sh`)

### 8. Emoji typed in password fields are saved

An emoji typed in a password field or on the lock screen was added to `emoji-recent.txt` and shown in the recents. The password field was reproduced; the lock screen was read.

**Fix:** neither is recorded any more. (`src/app.rs`)

### 9. Every key sound leaves a zombie process

The sound player was started and never waited for: 8 taps left 8 zombies. Opening the settings had the same fault (read).

**Fix:** both are waited for on their own thread, so typing isn't delayed. (`src/feedback.rs`, `src/kde.rs`)

### 10. `backspace_swipe_distance = 0` hangs the keyboard

Swiping on Backspace looped forever, and memory reached about 4 GB within seconds. The settings page doesn't allow 0, so it takes a hand-edited config.

**Fix:** the distance is at least 1. (`src/app.rs`)

### 11. A comma cuts a custom command short

`cmd:notify-send one,two three` ran `notify-send one`, because commas separate the entries of `function_row_keys`.

**Fix:** `\,` stands for a comma inside an entry. The settings page writes it automatically; in a hand-edited config, type it. (`src/layout.rs`, `kcm/ui/KeysTab.qml`)

### 12. One idle connection blocks all commands

A program that connected to the socket and sent nothing held up every other command, including `--quit`. Only the same user can normally connect.

**Fix:** a silent client is dropped after 200 ms, and a command can't be longer than 32 bytes. (`src/ipc.rs`)

### Also fixed

After a change of keyboard layout, a press that came before the next redraw could refer to a key that no longer existed and crash the keyboard (read). The key positions are now updated with the layout. (`src/app.rs`)

## Smaller issues

All are fixed. The first was reproduced; the others were read.

- **Open panes:** a settings change replaced the open emoji pane with the symbols pane, and left an open symbols pane without the new function row. Both now stay open and up to date. (`src/app.rs`)
- **Release images and actions:** the workflows and packaging scripts used actions and container images by tags that can change, and three of the containers get the package signing key. Everything that ends up in a release is now pinned to a hash. (`.github/workflows/`, `install/`)
- **Socket location:** without `XDG_RUNTIME_DIR` the socket was `/tmp/nebulakeys.sock`, a name another user could take first. It now goes in `/run/user/<id>`, or else the keyboard's own data folder. (`src/ipc.rs`)
- **Lost setting:** ending a drag could clear the "settings need saving" mark set by an earlier change. (`src/app.rs`)
- **Clipboard key:** its long-press timer kept running after a cancelled press and could fire early into the next one. (`src/app.rs`)
- **Settings page:** Apply wrote back the keyboard position from when the page was opened. It now keeps what the keyboard saved last. (`kcm/`)

The pinned hashes don't update themselves. Renew them now and then, or pinned images and actions miss their security fixes.

## Still open

- **Packages (7):** the deb, rpm and Arch packages still install the `/dev/uinput` rule. Without it, Enter, Backspace and shortcuts stop working where KWin doesn't offer fake input, until the rule is added by hand.
- **Existing `--system` installs (7):** they keep the rule until `./install/install.sh --udev --uninstall` is run.
- **Unmaintained crates (5):** `ttf-parser`, `zbus_names`, `zvariant` and `zvariant_derive` have maintenance notices. No vulnerability is known in them.

## What already works well

- Custom commands, links and apps can't be started from the lock or login screen.
- The clipboard paste button never shows the copied text.
- Words are only learned from fields known not to be passwords, and only if they are in the dictionary or the user added them with a tap. The strip offers that, and so shows what is typed, only in the same fields. Terminals built on xterm.js (VS Code's and others) type into a hidden text field that can't be told from an ordinary one: a password typed there may show in the strip, and dictionary words in it may be learned. The README says so.
- The handwriting practice keeps what is written in it, as strokes, and a network made from that: both with mode 0600, and never sent anywhere. Handwriting outside the practice isn't stored. The practice doesn't open in password fields, while the screen is locked or on the login screen, and closes when one of them comes up. Voice typing stops when it opens, and can't start in it. Both files are read with a limit on their size, and a damaged one counts as missing. (`src/handwriting/samples.rs`, `src/handwriting/learned.rs`)
- The debug log hides what was typed.

## Checks

On the fixed source:

| Check | Result |
|---|---|
| `tests/smoke.py` | 155 of 155 passed |
| `tests/installer.sh` | Passed |
| `cargo test --locked` | 193 of 194 passed; `a_clipboard_icon_resolves` needs an icon theme the test computer lacks |
| `cargo clippy`, `cargo fmt --check` | Passed |
| Settings page, C++ part | Compiles against the Debian 13 headers (syntax check only) |

The smoke tests now cover findings 1–4 and 8–12, and those tests fail on 0.7.10. The installer tests cover 7. The open panes and the socket location have tests too; the other smaller issues don't.

**Not checked**

- The settings page wasn't linked or opened. Only its comma handling was run, outside the page.
- The release workflow and the container builds haven't run since the change.
- Nothing was tested on a real Plasma desktop, login screen or touch screen.
