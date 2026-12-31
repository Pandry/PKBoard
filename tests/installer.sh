#!/bin/bash
# Tests for install/install.sh, run from a release-style folder in a
# temporary home. Stand-ins for kreadconfig6 and kwriteconfig6 keep a real
# kwinrc there, plus a "distribution default" kwinrc, so nothing touches
# the desktop this runs on. Usage: bash tests/installer.sh [pkboard program]
# With a program (built with cargo), replacing NebulaKeys is tested with that
# one, which moves the files, in place of a stand-in.
set -uo pipefail
repo="$(cd "$(dirname "$0")/.." && pwd)"
program="${1:+$(realpath "$1")}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0

pass() { echo "  ok: $1"; }
fail() { echo "  FAIL: $1"; failures=$((failures + 1)); }
check() { if eval "$2"; then pass "$1"; else fail "$1"; fi; }

# ---------- stand-ins on PATH ----------
fake="$work/bin"
mkdir -p "$fake"
cat > "$fake/kreadconfig6" <<'EOF'
#!/bin/bash
# kreadconfig6 --file F --group G --key K [--default D]: the user's file,
# then the distribution's (not with XDG_CONFIG_DIRS=/nonexistent), then D.
file= group= key= default=
while [ $# -gt 0 ]; do
    case $1 in --file) file=$2; shift ;; --group) group=$2; shift ;; --key) key=$2; shift ;; --default) default=$2; shift ;; esac
    shift
done
get() {
    [ -f "$1" ] && awk -v g="[$group]" -v k="$key" '
        $0 == g { s = 1; next } /^\[/ { s = 0 }
        s && index($0, k "=") == 1 { print substr($0, length(k) + 2); f = 1 }
        END { exit !f }' "$1"
}
get "${XDG_CONFIG_HOME:-$HOME/.config}/$file" && exit 0
if [ "${XDG_CONFIG_DIRS:-}" != /nonexistent ] && get "$FAKE_SYSTEM_CONFIG/$file"; then exit 0; fi
printf '%s\n' "$default"
EOF
cat > "$fake/kwriteconfig6" <<'EOF'
#!/bin/bash
# kwriteconfig6 [--notify] --file F --group G --key K VALUE
file= group= key= value=
while [ $# -gt 0 ]; do
    case $1 in --notify) ;; --file) file=$2; shift ;; --group) group=$2; shift ;; --key) key=$2; shift ;; *) value=$1 ;; esac
    shift
done
[ -n "${FAKE_READ_ONLY:-}" ] && exit 0 # KConfig says nothing
if [[ "$key" == InputMethod && "$value" == *"${FAKE_REJECT_IM:-no such path}"* ]]; then
    exit 1
fi
path="${XDG_CONFIG_HOME:-$HOME/.config}/$file"
mkdir -p "$(dirname "$path")"
touch "$path"
awk -v g="[$group]" -v k="$key" -v v="$value" '
    $0 == g { print; s = 1; seen = 1; next }
    /^\[/ { if (s && !done) { print k "=" v; done = 1 } s = 0 }
    s && index($0, k "=") == 1 { if (!done) print k "=" v; done = 1; next }
    { print }
    END { if (!seen) print g; if (!done) print k "=" v }' "$path" > "$path.new" && mv "$path.new" "$path"
EOF
# KWin, as far as the installer can tell. It reads its config only when it
# gets a turn: at each sleep, and after the installer has finished. So of
# several writes made with no pause it sees only the last. When the virtual
# keyboard setting changed since its last turn, it stops PKBoard, then
# starts the binary the desktop file names if the setting is on. It doesn't
# restart a program that quit.
cat > "$fake/sleep" <<'EOF2'
#!/bin/bash
[ -n "${FAKE_KWIN_OFF:-}" ] && exit 0
f="${XDG_CONFIG_HOME:-$HOME/.config}/kwinrc"
val() { [ -f "$f" ] && awk -v k="$1" '/^\[/ { s = ($0 == "[Wayland]") } s && index($0, k "=") == 1 { print substr($0, length(k) + 2) }' "$f"; }
now="$(val InputMethod)|$(val VirtualKeyboardEnabled)"
[ "$now" = "$(cat "$FAKE_KWIN/seen" 2>/dev/null)" ] && exit 0
echo "$now" > "$FAKE_KWIN/seen"
[ -f "$FAKE_KWIN/at-login" ] || rm -f "$FAKE_KWIN/running" "$FAKE_KWIN/exe" "$FAKE_KWIN/name"
im="${now%|*}"
if [ "${now#*|}" = true ] && [ -f "$im" ]; then
    exe="$(sed -n 's/^Exec=\(.*\) --show$/\1/p' "$im")"
    if [ "${exe##*/}" = "${FAKE_DIES:-}" ]; then
        # It takes over the user's files, and only then finds that it can't run.
        XDG_CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}" XDG_DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}" "$exe" --move-old-data
    elif [ -x "$exe" ]; then
        sha256sum < "$exe" > "$FAKE_KWIN/running"
        basename "$exe" > "$FAKE_KWIN/name"
        # Keep the old inode alive across install, just like a running process.
        ln -f "$exe" "$FAKE_KWIN/exe"
        rm -f "$FAKE_KWIN/at-login"
    fi
fi
exit 0
EOF2
# Nothing else is running here, whatever runs on the machine itself: only
# the PKBoard that KWin started, if any, and a NebulaKeys that hangs.
cat > "$fake/pgrep" <<'EOF2'
#!/bin/bash
if [ "${*: -1}" = nebulakeys ] && [ -n "${FAKE_HANGS:-}" ]; then echo "$FAKE_HANGS"; exit 0; fi
[ -f "$FAKE_KWIN/running" ] || exit 1
[[ "${*: -1}" == *"$(cat "$FAKE_KWIN/name")"* ]] && echo 90000001
EOF2
REAL_STAT="$(command -v stat)"
export REAL_STAT
cat > "$fake/stat" <<'EOF2'
#!/bin/bash
if [[ "${!#}" == /proc/90000001/exe ]]; then
    exec "$REAL_STAT" "${@:1:$#-1}" "$FAKE_KWIN/exe"
fi
exec "$REAL_STAT" "$@"
EOF2
# A program that starts at login instead runs too, whatever the setting says.
cat > "$fake/setsid" <<'EOF2'
#!/bin/bash
[ "$2" = "$HOME/.local/bin/${FAKE_DIES:-}" ] && exit 0
sha256sum < "$2" > "$FAKE_KWIN/running"
basename "$2" > "$FAKE_KWIN/name"
ln -f "$2" "$FAKE_KWIN/exe"
touch "$FAKE_KWIN/at-login"
EOF2
REAL_FIND="$(command -v find)"
export REAL_FIND
# With FAKE_UNREADABLE, one folder can't be read: root, who may run these
# tests, can read them all.
cat > "$fake/find" <<'EOF2'
#!/bin/bash
"$REAL_FIND" "$@"
[ -z "${FAKE_UNREADABLE:-}" ]
EOF2
# A checkout with no binary builds one; here that build fails.
printf '#!/bin/sh\necho "error: could not compile" >&2\nexit 101\n' > "$fake/cargo"
# What the program does for --move-old-data, near enough: files that are not
# there yet are moved, others stay.
cat > "$fake/move-old-data" <<'EOF2'
#!/bin/bash
for dir in "$XDG_CONFIG_HOME" "$XDG_DATA_HOME"; do
    old="$dir/nebulakeys" new="$dir/pkboard"
    [ -d "$old" ] || continue
    if [ "$old" -ef "$new" ]; then rm "$old"; continue; fi
    if [ ! -e "$new" ]; then mv "$old" "$new"; continue; fi
    (cd "$old" && find . -type f) | while read -r file; do
        mkdir -p "$(dirname "$new/$file")"
        [ -e "$new/$file" ] || mv "$old/$file" "$new/$file"
    done
    find "$old" -depth -type d -empty -delete
    if [ -e "$old" ]; then echo "some stay in $old"; fi
done
EOF2
# --system installs need no real root here: sudo runs its command as-is, and
# udev/modprobe are silent successes. cmake is absent, so the settings page
# build is skipped.
printf '#!/bin/sh\nexec "$@"\n' > "$fake/sudo"
printf '#!/bin/sh\nexit 0\n' > "$fake/modprobe"
printf '#!/bin/sh\nexit 0\n' > "$fake/udevadm"
printf '#!/bin/sh\nexit 1\n' > "$fake/cmake"
chmod +x "$fake"/*
export PATH="$fake:$PATH"
if [ "$(command -v kwriteconfig6)" != "$fake/kwriteconfig6" ]; then
    echo "the kwriteconfig6 stand-in isn't first on PATH; not running" >&2
    exit 2
fi

# A binary that runs ($2 makes one build differ from another), and one built
# for a newer glibc. --quit stops the copy KWin runs. The real program moves
# NebulaKeys' files with more care: src/upgrade.rs has tests of its own.
good_bin() {
    printf '#!/bin/sh\n# %s\ncase "$1" in --move-old-data) move-old-data ;; --help) echo usage ;; --quit) [ -z "${FAKE_STUCK:-}" ] && [ -f "$FAKE_KWIN/running" ] && rm "$FAKE_KWIN/running" && exit 0; exit 1 ;; esac\nexit 0\n' "${2:-}" > "$1"
    chmod +x "$1"
}
bad_bin() {
    printf '#!/bin/sh\necho "%s: /lib/libc.so.6: version GLIBC_2.43 not found" >&2\nexit 1\n' "$1" > "$1"
    chmod +x "$1"
}

# A fresh release folder, home and distribution config for each case.
# $1: good, bad or none (no binary in the folder).
setup() {
    pkg="$work/pkg"
    rm -rf "$pkg" "$work/home" "$work/system"
    mkdir -p "$pkg/data" "$pkg/install" "$pkg/layouts" "$pkg/assets/emoji" "$work/home" "$work/system"
    cp "$repo/install/install.sh" "$repo/install/70-pkboard-uinput.rules" "$repo/install/pkboard-login-screen" \
        "$repo/install/io.github.pandry.PKBoard.policy" "$repo/install/plasma-login-pkboard.conf" "$pkg/install/"
    echo "hello 100" > "$pkg/data/words.txt"
    echo "lists" > "$pkg/data/next.bin"
    echo "credits" > "$pkg/data/LICENSES"
    echo "ciao 100" > "$pkg/data/words.it.txt"
    # install.sh globs these — empty folders make `install` fail.
    echo "test" > "$pkg/layouts/symbols.txt"
    echo "test" > "$pkg/assets/emoji/1f600.svg"
    echo "test" > "$pkg/assets/emoji/NOTICE.txt"
    case $1 in good) good_bin "$pkg/pkboard" ;; bad) bad_bin "$pkg/pkboard" ;; esac
    export HOME="$work/home" FAKE_SYSTEM_CONFIG="$work/system" FAKE_KWIN="$work/kwin"
    # Not the real one: the program looks there for a running keyboard.
    export XDG_RUNTIME_DIR="$work/run"
    mkdir -p "$XDG_RUNTIME_DIR"
    unset FAKE_KWIN_OFF FAKE_STUCK FAKE_REJECT_IM FAKE_READ_ONLY FAKE_DIES FAKE_HANGS FAKE_UNREADABLE PKBOARD_SYSROOT
    rm -rf "$work/sysroot" && mkdir -p "$work/sysroot"
    rm -rf "$FAKE_KWIN" && mkdir -p "$FAKE_KWIN"
    unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_CONFIG_DIRS
    kwinrc="$HOME/.config/kwinrc"
    desktop="$HOME/.local/share/applications/pkboard.desktop"
}
# Run the installer (stdin closed, so no install-scope prompt), then give
# KWin its turn. These checks are all user installs, the default;
# pass --user anyway on plain installs. Uninstalls auto-detect the
# scope, and --udev/--login-screen take none.
install_sh() {
    case " $* " in
        *" --system "*|*" --user "*|*" --uninstall "*|*" --udev "*|*" --login-screen "*) ;;
        *) set -- "$@" --user ;;
    esac
    "$pkg/install/install.sh" "$@" < /dev/null > "$work/out" 2>&1; local status=$?; sleep 0; return $status;
}
# Whether KWin runs the installed binary.
kwin_runs_installed() { [ -f "$FAKE_KWIN/running" ] && [ "$(cat "$FAKE_KWIN/running")" = "$(sha256sum < "$HOME/.local/bin/pkboard")" ]; }
im() { kreadconfig6 --file kwinrc --group Wayland --key InputMethod; }
user_im() { XDG_CONFIG_DIRS=/nonexistent kreadconfig6 --file kwinrc --group Wayland --key InputMethod; }
# Every path in the home folder, and every file's contents.
snapshot() { (cd "$HOME" && find . | sort && find . -type f -exec sha256sum {} + | sort); }

echo "Empty slot: install takes it"
setup good
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "binary installed" '[ -x "$HOME/.local/bin/pkboard" ]'
check "word lists installed" '[ -f "$HOME/.local/share/pkboard/words.txt" ] && [ -f "$HOME/.local/share/pkboard/next.bin" ] && [ -f "$HOME/.local/share/pkboard/LICENSES" ]'
check "desktop file installed" '[ -f "$desktop" ]'
check "KWin slot is PKBoard" '[ "$(im)" = "$desktop" ]'
check "virtual keyboard enabled" '[ "$(kreadconfig6 --file kwinrc --group Wayland --key VirtualKeyboardEnabled)" = true ]'
check "no autostart entry" '[ ! -e "$HOME/.config/autostart/pkboard.desktop" ]'
check "KWin runs it" 'kwin_runs_installed'
check "says KWin runs it" 'grep -q "PKBoard is running and selected" "$work/out"'

echo "Upgrade in the slot: KWin runs the new binary, not the old copy"
good_bin "$pkg/pkboard" "a newer build"
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "KWin runs the new binary" 'kwin_runs_installed'

echo "Upgrade when the old process ignores quit and KWin misses the change"
export FAKE_STUCK=1 FAKE_KWIN_OFF=1
good_bin "$pkg/pkboard" "the third build"
install_sh; status=$?
check "files installed but old process still running" '[ $status = 0 ] && [ -f "$FAKE_KWIN/running" ] && ! kwin_runs_installed'
check "does not confirm an old process" '! grep -q "PKBoard is running and selected" "$work/out"'
check "reports unverified startup" 'grep -q "confirm the new PKBoard" "$work/out"'

echo "KWin setting cannot be written"
setup good
export FAKE_REJECT_IM=pkboard.desktop
install_sh; status=$?
check "fails when configuration fails" '[ $status != 0 ]'
check "no startup claim for failed configuration" '! grep -q "Installed" "$work/out"'
check "reports a configuration problem" 'grep -q "set PKBoard as KWin" "$work/out"'

echo "KWin setting cannot be written: what was there before comes back"
setup good
printf '[Wayland]\nInputMethod=/usr/share/applications/default.desktop\nVirtualKeyboardEnabled=true\n' > "$work/system/kwinrc"
export FAKE_REJECT_IM=pkboard.desktop
install_sh
check "the distribution's default is still not a choice of the user's" '[ "$(im)" = /usr/share/applications/default.desktop ] && [ -z "$(user_im)" ]'
unset FAKE_REJECT_IM
install_sh
check "so the next install takes the slot" '[ "$(im)" = "$desktop" ]'
setup good
printf '[Wayland]\nInputMethod=/usr/share/applications/default.desktop\nVirtualKeyboardEnabled=true\n' > "$work/system/kwinrc"
kwriteconfig6 --file kwinrc --group Wayland --key InputMethod ""
kwriteconfig6 --file kwinrc --group Wayland --key VirtualKeyboardEnabled false
export FAKE_REJECT_IM=pkboard.desktop
install_sh
check "None, chosen by the user, stays None" '[ -z "$(im)" ] && [ "$(kreadconfig6 --file kwinrc --group Wayland --key VirtualKeyboardEnabled)" = false ]'

echo "A failed setup restores each setting independently"
setup good
printf '[Wayland]\nInputMethod=/usr/share/applications/default.desktop\nVirtualKeyboardEnabled=true\n' > "$work/system/kwinrc"
kwriteconfig6 --file kwinrc --group Wayland --key VirtualKeyboardEnabled false
export FAKE_REJECT_IM=pkboard.desktop
install_sh; status=$?
check "mixed settings: the installer reported failure" '[ "$status" != 0 ]'
check "the default launcher is still inherited" '[ "$(im)" = /usr/share/applications/default.desktop ] && [ -z "$(user_im)" ]'
check "the user still has the keyboard disabled" 'grep -qx "VirtualKeyboardEnabled=false" "$kwinrc"'
check "the settings were successfully restored" '! grep -q "restore the previous settings" "$work/out"'

setup good
export FAKE_REJECT_IM=pkboard.desktop
install_sh
printf '[Wayland]\nInputMethod=/usr/share/applications/new.desktop\nVirtualKeyboardEnabled=true\n' > "$work/system/kwinrc"
check "a later distro default still takes effect" '[ "$(im)" = /usr/share/applications/new.desktop ]'
check "a later enable setting still takes effect" '[ "$(kreadconfig6 --file kwinrc --group Wayland --key VirtualKeyboardEnabled)" = true ]'

echo "PKBoard's own desktop file, edited: still ours"
for exec in "env QT_SCALE_FACTOR=1 BIN --show" '"BIN" --show' "BIN"; do
    setup good
    install_sh
    sed -i "s|^Exec=.*|Exec=${exec/BIN/$HOME/.local/bin/pkboard}|" "$desktop"
    good_bin "$pkg/pkboard" "a newer build"
    install_sh; status=$?
    check "upgrade works ($exec)" '[ $status = 0 ] && [ "$(im)" = "$desktop" ] && kwin_runs_installed'
    sed -i "s|^Exec=.*|Exec=${exec/BIN/$HOME/.local/bin/pkboard}|" "$desktop"
    install_sh --uninstall
    check "uninstall frees the slot and removes it ($exec)" '[ -z "$(im)" ] && [ ! -e "$desktop" ]'
done

echo "Another program's launcher where ours goes: nothing changes"
setup good
mkdir -p "${desktop%/*}"
printf '[Desktop Entry]\nExec=%s-old --show\n' "$HOME/.local/bin/pkboard" > "$desktop"
before="$(snapshot)"
install_sh; status=$?
check "exits non-zero" '[ $status != 0 ]'
check "nothing changed" '[ "$(snapshot)" = "$before" ]'
check "says what to do" 'grep -q "Rename or remove it" "$work/out"'

echo "Slot set to a desktop file of ours that is gone: still freed"
setup good
kwriteconfig6 --file kwinrc --group Wayland --key InputMethod "$HOME/data/applications/pkboard.desktop"
install_sh; status=$?
check "install takes the slot" '[ $status = 0 ] && [ "$(im)" = "$desktop" ]'

echo "Custom launcher in a different directory under HOME"
setup good
other="$HOME/other/share/applications/pkboard.desktop"
mkdir -p "${other%/*}"
printf '[Desktop Entry]\nExec=/usr/bin/pkboard --show\n' > "$other"
kwriteconfig6 --file kwinrc --group Wayland --key InputMethod "$other"
install_sh; status=$?
check "other launcher preserved" '[ $status = 0 ] && [ "$(im)" = "$other" ] && [ -f "$other" ]'
install_sh --uninstall
check "uninstall keeps that launcher" '[ "$(im)" = "$other" ] && [ -f "$other" ]'

echo "KWin doesn't start it: the installer says so"
setup good
export FAKE_KWIN_OFF=1
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "says startup could not be verified" 'grep -q "confirm the new PKBoard" "$work/out"'
unset FAKE_KWIN_OFF

echo "Upgrade: learned words and settings stay"
echo "hello 3" > "$HOME/.local/share/pkboard/learned.txt"
mkdir -p "$HOME/.config/pkboard" && echo "theme = light" > "$HOME/.config/pkboard/config"
echo "old words" > "$HOME/.local/share/pkboard/words.txt"
for old in next.txt next.it.txt; do echo "how are:1" > "$HOME/.local/share/pkboard/$old"; done
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "learned words kept" '[ "$(cat "$HOME/.local/share/pkboard/learned.txt")" = "hello 3" ]'
check "settings kept" '[ "$(cat "$HOME/.config/pkboard/config")" = "theme = light" ]'
check "lists of the old format removed" '[ ! -e "$HOME/.local/share/pkboard/next.txt" ] && [ ! -e "$HOME/.local/share/pkboard/next.it.txt" ]'
check "Italian word list installed" '[ -f "$HOME/.local/share/pkboard/words.it.txt" ]'
check "word list replaced" '[ "$(cat "$HOME/.local/share/pkboard/words.txt")" = "hello 100" ]'

echo "Uninstall: files go, learned words and settings stay, slot freed"
install_sh --uninstall; status=$?
check "exits 0" '[ $status = 0 ]'
check "binary removed" '[ ! -e "$HOME/.local/bin/pkboard" ]'
check "desktop file removed" '[ ! -e "$desktop" ]'
check "word lists removed" '[ ! -e "$HOME/.local/share/pkboard/words.txt" ] && [ ! -e "$HOME/.local/share/pkboard/next.bin" ] && [ ! -e "$HOME/.local/share/pkboard/LICENSES" ] && [ ! -e "$HOME/.local/share/pkboard/words.it.txt" ]'
check "learned words kept" '[ -f "$HOME/.local/share/pkboard/learned.txt" ]'
check "settings kept" '[ -f "$HOME/.config/pkboard/config" ]'
check "slot no longer PKBoard" '[ "$(im)" != "$desktop" ]'
check "no InputMethod line left in kwinrc" '! grep -q "^InputMethod" "$kwinrc"'

echo "Distribution default in the slot: install takes it, uninstall gives it back"
setup good
printf '[Wayland]\nInputMethod=/usr/share/applications/org.kde.plasma.keyboard.desktop\n' > "$work/system/kwinrc"
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "KWin slot is PKBoard" '[ "$(im)" = "$desktop" ]'
install_sh --uninstall
check "default is back" '[ "$(im)" = /usr/share/applications/org.kde.plasma.keyboard.desktop ]'
check "nothing in the user kwinrc hides it" '[ -z "$(user_im)" ]'

echo "Another input method chosen: install leaves it, starts at login"
setup good
mkdir -p "$HOME/.config"
printf '[Wayland]\nInputMethod=/usr/share/applications/fcitx5-wayland-launcher.desktop\n' > "$kwinrc"
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "slot unchanged" '[ "$(im)" = /usr/share/applications/fcitx5-wayland-launcher.desktop ]'
check "autostart entry" '[ -f "$HOME/.config/autostart/pkboard.desktop" ]'
check "says it left the slot alone" 'grep -q "left it alone" "$work/out"'
install_sh --uninstall
check "uninstall leaves the slot alone" '[ "$(im)" = /usr/share/applications/fcitx5-wayland-launcher.desktop ]'
check "autostart entry removed" '[ ! -e "$HOME/.config/autostart/pkboard.desktop" ]'

echo "--no-input-method: slot untouched"
setup good
install_sh --no-input-method; status=$?
check "exits 0" '[ $status = 0 ]'
check "slot still empty" '[ -z "$(im)" ]'
check "autostart entry" '[ -f "$HOME/.config/autostart/pkboard.desktop" ]'

echo "Custom XDG_DATA_HOME: word lists go there and come back out"
setup good
export XDG_DATA_HOME="$work/home/data"
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "word lists in XDG_DATA_HOME" '[ -f "$XDG_DATA_HOME/pkboard/words.txt" ]'
check "desktop file in XDG_DATA_HOME" '[ -f "$XDG_DATA_HOME/applications/pkboard.desktop" ]'
check "KWin slot points there" '[ "$(im)" = "$XDG_DATA_HOME/applications/pkboard.desktop" ]'
check "nothing in ~/.local/share" '[ ! -e "$HOME/.local/share" ]'
echo "hello 3" > "$XDG_DATA_HOME/pkboard/learned.txt"
install_sh --uninstall
check "word lists removed there" '[ ! -e "$XDG_DATA_HOME/pkboard/words.txt" ]'
check "desktop file removed there" '[ ! -e "$XDG_DATA_HOME/applications/pkboard.desktop" ]'
check "learned words kept there" '[ -f "$XDG_DATA_HOME/pkboard/learned.txt" ]'
check "slot released" '[ -z "$(im)" ]'
check "names the folders to delete" 'grep -qF "rm -r $HOME/.config/pkboard $XDG_DATA_HOME/pkboard" "$work/out"'
unset XDG_DATA_HOME

echo "XDG_DATA_HOME set after an install: the desktop file and slot move"
setup good
install_sh
export XDG_DATA_HOME="$work/home/data"
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "earlier desktop file removed" '[ ! -e "$desktop" ]'
check "KWin slot points to the new one" '[ "$(im)" = "$XDG_DATA_HOME/applications/pkboard.desktop" ]'
check "no autostart entry" '[ ! -e "$HOME/.config/autostart/pkboard.desktop" ]'
unset XDG_DATA_HOME
install_sh
export XDG_DATA_HOME="$work/home/data"
install_sh --uninstall
check "uninstall with XDG_DATA_HOME set frees a slot from before" '[ -z "$(im)" ] && [ ! -e "$desktop" ]'
unset XDG_DATA_HOME

echo "XDG_DATA_HOME unset after an install with it: still ours"
setup good
export XDG_DATA_HOME="$work/home/data"
install_sh
unset XDG_DATA_HOME
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "KWin slot points to the default desktop file" '[ "$(im)" = "$desktop" ]'
check "no autostart entry (no second copy at login)" '[ ! -e "$HOME/.config/autostart/pkboard.desktop" ]'
check "the other desktop file removed" '[ ! -e "$work/home/data/applications/pkboard.desktop" ]'
export XDG_DATA_HOME="$work/home/data"
install_sh
unset XDG_DATA_HOME
install_sh --uninstall
check "uninstall frees that slot too" '[ -z "$(im)" ] && [ ! -e "$work/home/data/applications/pkboard.desktop" ]'

echo "XDG_DATA_HOME outside the home folder, then unset: still ours"
setup good
outside="$work/outside/data"
rm -rf "$work/outside"
export XDG_DATA_HOME="$outside"
install_sh
unset XDG_DATA_HOME
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "KWin slot points to the default desktop file" '[ "$(im)" = "$desktop" ]'
check "no autostart entry" '[ ! -e "$HOME/.config/autostart/pkboard.desktop" ]'
check "the outside desktop file removed" '[ ! -e "$outside/applications/pkboard.desktop" ]'
export XDG_DATA_HOME="$outside"
install_sh
unset XDG_DATA_HOME
install_sh --uninstall
check "uninstall frees that slot too" '[ -z "$(im)" ] && [ ! -e "$outside/applications/pkboard.desktop" ]'

echo "Aliases for the default data directory"
setup good
export XDG_DATA_HOME="$HOME/.local/share/"
install_sh; status=$?
check "trailing slash: the selected launcher survives cleanup" '[ "$status" = 0 ] && [ -f "$(im)" ] && [ "$(im)" -ef "$desktop" ]'
ln -s "$HOME/.local/share" "$HOME/data"
export XDG_DATA_HOME="$HOME/data"
install_sh; status=$?
check "symlinked upgrade: old and new paths still open the launcher" '[ "$status" = 0 ] && [ -f "$(im)" ] && [ "$(im)" -ef "$desktop" ]'
unset XDG_DATA_HOME
install_sh; status=$?
check "switching back to the default keeps the new launcher" '[ "$status" = 0 ] && [ "$(im)" = "$desktop" ] && [ -f "$desktop" ]'

echo "Empty or relative XDG_DATA_HOME: the default, as PKBoard reads it"
for value in "" "data"; do
    setup good
    # From the scratch folder: a relative path must not land anywhere real.
    (cd "$work" && XDG_DATA_HOME="$value" install_sh); status=$?
    check "exits 0 ('$value')" '[ $status = 0 ]'
    check "desktop file and word lists in ~/.local/share ('$value')" '[ -f "$desktop" ] && [ -f "$HOME/.local/share/pkboard/words.txt" ]'
    check "KWin slot points there ('$value')" '[ "$(im)" = "$desktop" ]'
done

echo "A packaged pkboard.desktop in the slot is not ours"
setup good
packaged="$work/system/applications/pkboard.desktop"
mkdir -p "${packaged%/*}"
printf '[Desktop Entry]\nExec=/usr/bin/pkboard --show\n' > "$packaged"
kwriteconfig6 --file kwinrc --group Wayland --key InputMethod "$packaged"
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "slot left to the package" '[ "$(im)" = "$packaged" ]'
check "packaged desktop file kept" '[ -f "$packaged" ]'
check "starts at login instead" '[ -f "$HOME/.config/autostart/pkboard.desktop" ]'
install_sh --uninstall
check "uninstall leaves it alone too" '[ "$(im)" = "$packaged" ] && [ -f "$packaged" ]'

echo "Binary that can't run here: nothing changes"
setup good
install_sh
before="$(snapshot)"
bad_bin "$pkg/pkboard"
install_sh; status=$?
check "exits non-zero" '[ $status != 0 ]'
check "says why" 'grep -q "does not run on this system" "$work/out" && grep -q GLIBC "$work/out"'
check "points to the source build" 'grep -q "#from-source" "$work/out"'
check "home and kwinrc unchanged" '[ "$(snapshot)" = "$before" ]'

echo "No binary, and the build fails: nothing changes"
setup none
before="$(snapshot)"
install_sh; status=$?
check "exits non-zero" '[ $status != 0 ]'
check "home and kwinrc unchanged" '[ "$(snapshot)" = "$before" ]'

echo "--system: system paths, no udev rule, slot points at the system file"
setup good
export PKBOARD_SYSROOT="$work/sysroot"
install_sh --system; status=$?
check "exits 0" '[ $status = 0 ]'
check "system binary installed" '[ -x "$work/sysroot/usr/local/bin/pkboard" ]'
check "system word lists installed" '[ -f "$work/sysroot/usr/local/share/pkboard/words.txt" ]'
sys_desktop="$work/sysroot/usr/local/share/applications/pkboard.desktop"
check "system desktop file installed" '[ -f "$sys_desktop" ]'
check "udev rule not installed unasked" '[ ! -e "$work/sysroot/etc/udev/rules.d/70-pkboard-uinput.rules" ] && [ ! -e "$work/sysroot/etc/modules-load.d/pkboard-uinput.conf" ]'
check "nothing in ~/.local/bin" '[ ! -e "$HOME/.local/bin/pkboard" ]'
check "KWin slot is the system file" '[ "$(im)" = "$sys_desktop" ]'
check "KWin runs it" '[ -f "$FAKE_KWIN/running" ]'

echo "--system --uninstall: files, rule and slot all go"
install_sh --udev
install_sh --system --uninstall; status=$?
check "exits 0" '[ $status = 0 ]'
check "system binary removed" '[ ! -e "$work/sysroot/usr/local/bin/pkboard" ]'
check "system desktop file removed" '[ ! -e "$sys_desktop" ]'
check "udev rule removed" '[ ! -e "$work/sysroot/etc/udev/rules.d/70-pkboard-uinput.rules" ] && [ ! -e "$work/sysroot/etc/modules-load.d/pkboard-uinput.conf" ]'
check "slot freed" '[ -z "$(im)" ]'

echo "Uninstall without a flag finds the system install"
setup good
export PKBOARD_SYSROOT="$work/sysroot"
install_sh --system
install_sh --uninstall; status=$?
check "auto-detected system scope" '[ $status = 0 ] && [ ! -e "$work/sysroot/usr/local/bin/pkboard" ]'
check "slot freed" '[ -z "$(im)" ]'

echo "--system when a per-user install owns the slot: both can leave"
setup good
install_sh; status=$?
check "user install took the slot" '[ $status = 0 ] && [ "$(im)" = "$desktop" ]'
export PKBOARD_SYSROOT="$work/sysroot"
install_sh --system --uninstall
check "system uninstall leaves the user's slot" '[ "$(im)" = "$desktop" ]'
install_sh --uninstall
check "user uninstall frees the slot" '[ -z "$(im)" ]'

echo "--user and --system together: usage error"
setup good
install_sh --user --system; status=$?
check "exits non-zero" '[ $status != 0 ]'

echo "--udev: just the rule, nothing else"
setup good
export PKBOARD_SYSROOT="$work/sysroot"
install_sh --udev; status=$?
check "exits 0" '[ $status = 0 ]'
check "udev rule installed" '[ -f "$work/sysroot/etc/udev/rules.d/70-pkboard-uinput.rules" ] && grep -qx uinput "$work/sysroot/etc/modules-load.d/pkboard-uinput.conf"'
check "nothing else installed" '[ ! -e "$HOME/.local/bin/pkboard" ] && [ ! -e "$work/sysroot/usr/local/bin/pkboard" ]'
check "says rule installed" 'grep -q "uinput rule installed" "$work/out"'
install_sh --udev --uninstall; status=$?
check "udev uninstall exits 0" '[ $status = 0 ]'
check "udev rule removed" '[ ! -e "$work/sysroot/etc/udev/rules.d/70-pkboard-uinput.rules" ] && [ ! -e "$work/sysroot/etc/modules-load.d/pkboard-uinput.conf" ]'

# ---------- NebulaKeys, this program's earlier name, is installed ----------
# A release folder of it, with its own installer.
old_setup() {
    setup good
    [ -n "$program" ] && cp "$program" "$pkg/pkboard"
    old_pkg="$work/old"
    rm -rf "$old_pkg"
    mkdir -p "$old_pkg/install"
    cp -r "$pkg/data" "$pkg/layouts" "$pkg/assets" "$old_pkg/"
    cp "$repo/tests/nebulakeys-install.sh" "$old_pkg/install/install.sh"
    for file in 70-nebulakeys-uinput.rules nebulakeys-login-screen com.graphichealer.NebulaKeys.policy; do
        echo nebulakeys > "$old_pkg/install/$file"
    done
    good_bin "$old_pkg/nebulakeys" "the old name"
    old_desktop="$HOME/.local/share/applications/nebulakeys.desktop"
}
old_install() {
    NEBULAKEYS_SYSROOT="${PKBOARD_SYSROOT-}" "$old_pkg/install/install.sh" "$@" < /dev/null > "$work/out" 2>&1
    sleep 0
}
# What using it leaves, and its settings page, which isn't built here.
users_files="learned.txt learned.it.txt learned_next.txt learned_swipes.txt learned_writing.txt personal.txt emoji-recent.txt layouts/my-own.txt"
use_old() {
    mkdir -p "$HOME/.config/nebulakeys/themes" "$HOME/.local/share/nebulakeys/layouts" "$HOME/.config/plasma-workspace/env"
    printf 'theme = mine\nlanguages = en it\nhandwriting = true\npen_typing = true\n' > "$HOME/.config/nebulakeys/config"
    echo "panel = #112233" > "$HOME/.config/nebulakeys/themes/mine.theme"
    for name in $users_files; do echo "my $name" > "$HOME/.local/share/nebulakeys/$name"; done
    echo "hello 1" > "$HOME/.local/share/nebulakeys/words.txt" # an older list
    echo "export QT_PLUGIN_PATH=x" > "$HOME/.config/plasma-workspace/env/nebulakeys.sh"
    mkdir -p "$HOME/.local/lib/plugins/plasma/kcms/systemsettings" "$HOME/.local/share/applications"
    echo so > "$HOME/.local/lib/plugins/plasma/kcms/systemsettings/kcm_nebulakeys.so"
    echo entry > "$HOME/.local/share/applications/kcm_nebulakeys.desktop"
}
kept_all() {
    grep -q "handwriting = true" "$HOME/.config/pkboard/config" && [ -f "$HOME/.config/pkboard/themes/mine.theme" ] || return 1
    for name in $users_files; do [ "$(cat "$HOME/.local/share/pkboard/$name")" = "my $name" ] || return 1; done
}
# Everything of the old name below the home folder, but for the link.
old_left() { find "$HOME" -iname '*nebulakeys*' ! -path "$HOME/.local/bin/nebulakeys"; }
old_link="$work/home/.local/bin/nebulakeys"
# It runs, has the slot, and has the user's files.
old_goes_on() {
    [ -f "$FAKE_KWIN/running" ] && [ "$(cat "$FAKE_KWIN/name")" = nebulakeys ] && [ "$(im)" = "$old_desktop" ] && [ -f "$old_desktop" ] || return 1
    [ -x "$old_link" ] && [ ! -L "$old_link" ] && grep -q "handwriting = true" "$HOME/.config/nebulakeys/config" || return 1
    for name in $users_files words.txt; do [ -f "$HOME/.local/share/nebulakeys/$name" ] || return 1; done
}

echo "NebulaKeys in the slot: PKBoard takes its place with everything of the user's"
old_setup
old_install
use_old
check "the old one runs in the slot" '[ "$(im)" = "$old_desktop" ] && [ "$(cat "$FAKE_KWIN/name")" = nebulakeys ]'
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "KWin slot is PKBoard, and it runs" '[ "$(im)" = "$desktop" ] && kwin_runs_installed'
check "settings, themes and words are PKBoard's" 'kept_all'
check "with the new word list" '[ "$(cat "$HOME/.local/share/pkboard/words.txt")" = "hello 100" ]'
check "nothing of the old one is left" '[ -z "$(old_left)" ]'
check "no autostart entry" '[ ! -e "$HOME/.config/autostart/pkboard.desktop" ]'
check "its command is a link to PKBoard" '[ "$(readlink "$old_link")" = "$HOME/.local/bin/pkboard" ]'
check "says so" 'grep -q "Replaced NebulaKeys" "$work/out"'
before="$(snapshot)"
install_sh; status=$?
check "a second run changes nothing" '[ $status = 0 ] && [ "$(snapshot)" = "$before" ] && [ -L "$old_link" ] && ! grep -qi nebulakeys "$work/out"'
install_sh --uninstall
check "uninstall takes the link too, keeps the words" '[ ! -L "$old_link" ] && [ -z "$(im)" ] && kept_all'

echo "KWin's setting cannot be written: NebulaKeys stays as it was, the next run finishes"
old_setup
old_install
use_old
export FAKE_REJECT_IM=pkboard.desktop
install_sh; status=$?
check "fails" '[ $status != 0 ]'
check "the slot is the old one's, and it can run" '[ "$(im)" = "$old_desktop" ] && [ -x "$old_link" ] && [ ! -L "$old_link" ]'
check "with its settings and words" '[ -f "$HOME/.config/nebulakeys/config" ] && [ -f "$HOME/.local/share/nebulakeys/learned.txt" ]'
unset FAKE_REJECT_IM
install_sh; status=$?
check "the next run finishes" '[ $status = 0 ] && [ "$(im)" = "$desktop" ] && kept_all && [ -z "$(old_left)" ]'

echo "KWin's setting is read-only: found out while NebulaKeys still runs"
old_setup
old_install
use_old
export FAKE_READ_ONLY=1
install_sh; status=$?
check "fails, and NebulaKeys goes on" '[ $status != 0 ] && old_goes_on'
check "says why, and nothing else is wrong" 'grep -q "set PKBoard as KWin" "$work/out" && ! grep -q "restore" "$work/out"'
install_sh --no-input-method; status=$?
check "the same without the slot" '[ $status != 0 ] && old_goes_on'

echo "PKBoard starts, takes over the files and ends: NebulaKeys stays the keyboard, the next run finishes"
old_setup
old_install
use_old
export FAKE_DIES=pkboard
install_sh; status=$?
check "fails, and NebulaKeys goes on" '[ $status != 0 ] && old_goes_on'
check "says so" 'grep -q "NebulaKeys stays your keyboard" "$work/out" && ! grep -q "Replaced" "$work/out"'
install_sh --no-input-method; status=$?
check "the same without the slot" '[ $status != 0 ] && old_goes_on && [ ! -e "$HOME/.config/autostart/pkboard.desktop" ]'
unset FAKE_DIES
install_sh; status=$?
check "the next run finishes" '[ $status = 0 ] && [ "$(im)" = "$desktop" ] && kept_all && [ -z "$(old_left)" ] && [ -L "$old_link" ]'

echo "The same with an empty slot: NebulaKeys isn't removed yet"
old_setup
old_install --no-input-method
export FAKE_DIES=pkboard
install_sh; status=$?
check "it stays, and starts at login" '[ -x "$old_link" ] && [ ! -L "$old_link" ] && [ -f "$HOME/.config/autostart/nebulakeys.desktop" ] && grep -q "stays installed" "$work/out"'
unset FAKE_DIES
install_sh; status=$?
check "the next run finishes" '[ $status = 0 ] && [ "$(im)" = "$desktop" ] && [ -z "$(old_left)" ] && [ -L "$old_link" ]'

echo "NebulaKeys hangs: it is ended, and nothing else"
old_setup
old_install
use_old
mkfifo "$work/never" "$work/ready"
cp "$BASH" "$work/nebulakeys"
# Install with arguments $2... while program $1 hangs. Sets `ended`.
install_while_hanging() {
    "$1" -c 'trap "" TERM; echo > "$2"; read -rt 60 <> "$1"' hangs "$work/never" "$work/ready" &
    local pid=$!
    read -r < "$work/ready"
    FAKE_HANGS=$pid install_sh "${@:2}"
    ended=true
    if kill -0 $pid 2>/dev/null; then ended=false; kill -KILL $pid; fi
    wait $pid
} 2>/dev/null
install_while_hanging "$work/nebulakeys"
check "NebulaKeys has ended" '$ended'
install_while_hanging "$BASH"
check "another program goes on" '! $ended'
install_while_hanging "$work/nebulakeys" --no-input-method
check "without the slot too" '$ended'
rm "$work/nebulakeys" "$work/never" "$work/ready"
check "PKBoard took over" '[ -f "$HOME/.config/autostart/pkboard.desktop" ] && kept_all && [ -z "$(old_left)" ]'

echo "A folder that can't be read, and files of ours in a checkout"
old_setup
old_install
use_old
mkdir -p "$HOME/.local/lib/containers" "$HOME/.local/share/Trash"
chmod 000 "$HOME/.local/lib/containers"
touch "$HOME/.local/share/Trash/kcm_nebulakeys.cpp" "$HOME/.local/share/Trash/kcm_pkboard.cpp"
export FAKE_UNREADABLE=1
install_sh; status=$?
check "the install goes to its end" '[ $status = 0 ] && [ "$(im)" = "$desktop" ] && kept_all && [ -L "$old_link" ]'
check "the settings page is gone, and it says how to get the new one" '[ ! -e "$HOME/.local/lib/plugins/plasma/kcms/systemsettings/kcm_nebulakeys.so" ] && grep -q "PKBoard.s, install cmake" "$work/out"'
install_sh --uninstall; status=$?
chmod 755 "$HOME/.local/lib/containers"
check "uninstall too" '[ $status = 0 ] && [ ! -e "$HOME/.local/bin/pkboard" ] && [ ! -L "$old_link" ]'
check "the checkout stays as it was" '[ -f "$HOME/.local/share/Trash/kcm_nebulakeys.cpp" ] && [ -f "$HOME/.local/share/Trash/kcm_pkboard.cpp" ]'

echo "Interrupted in the middle of the move: the next run finishes"
old_setup
old_install
use_old
mkdir -p "$HOME/.local/share/pkboard" "$HOME/.config/pkboard"
mv "$HOME/.local/share/nebulakeys/learned.txt" "$HOME/.local/share/pkboard/"
mv "$HOME/.config/nebulakeys/config" "$HOME/.config/pkboard/"
rm "$old_desktop"
install_sh; status=$?
check "all there, nothing left" '[ $status = 0 ] && [ "$(im)" = "$desktop" ] && kept_all && [ -z "$(old_left)" ]'

echo "PKBoard has settings already: they stay, and the old ones do too"
old_setup
old_install
use_old
mkdir -p "$HOME/.config/pkboard"
echo "theme = light" > "$HOME/.config/pkboard/config"
install_sh; status=$?
check "exits 0" '[ $status = 0 ]'
check "the newer settings stay" '[ "$(cat "$HOME/.config/pkboard/config")" = "theme = light" ]'
check "the older ones aren't lost" 'grep -q "theme = mine" "$HOME/.config/nebulakeys/config"'
check "and the installer says where they are" 'grep -q "stay.*nebulakeys" "$work/out"'

echo "Folders that are links into dotfiles"
old_setup
mkdir -p "$HOME/dotfiles/config" "$HOME/dotfiles/data" "$HOME/.config" "$HOME/.local/share"
ln -s ../dotfiles/config "$HOME/.config/nebulakeys"
ln -s ../../dotfiles/data "$HOME/.local/share/nebulakeys"
old_install
use_old
install_sh; status=$?
check "the links have the new name, the files stay" '[ $status = 0 ] && kept_all && [ -L "$HOME/.config/pkboard" ] && [ -L "$HOME/.local/share/pkboard" ] && [ -f "$HOME/dotfiles/data/learned.txt" ]'
check "the word lists are there" '[ -f "$HOME/.local/share/pkboard/words.txt" ] && [ -f "$HOME/.local/share/pkboard/emoji/1f600.svg" ]'
check "nothing of the old one is left" '[ -z "$(old_left)" ]'

echo "Another keyboard in the slot: it stays, PKBoard starts at login instead of NebulaKeys"
old_setup
mkdir -p "$HOME/.config"
printf '[Wayland]\nInputMethod=/usr/share/applications/fcitx5-wayland-launcher.desktop\n' > "$kwinrc"
old_install
use_old
check "NebulaKeys started at login" '[ -f "$HOME/.config/autostart/nebulakeys.desktop" ]'
install_sh; status=$?
check "slot unchanged" '[ $status = 0 ] && [ "$(im)" = /usr/share/applications/fcitx5-wayland-launcher.desktop ]'
check "PKBoard starts at login, NebulaKeys doesn't" '[ -f "$HOME/.config/autostart/pkboard.desktop" ] && [ -z "$(old_left)" ]'
check "settings, themes and words are PKBoard's" 'kept_all'

echo "--no-input-method frees a slot that NebulaKeys had"
old_setup
old_install
install_sh --no-input-method; status=$?
check "slot free, starts at login" '[ $status = 0 ] && [ -z "$(im)" ] && [ -f "$HOME/.config/autostart/pkboard.desktop" ] && [ -z "$(old_left)" ]'

echo "NebulaKeys from a package in the slot: the choice goes to PKBoard, its files stay"
old_setup
packaged="$work/system/applications/nebulakeys.desktop"
mkdir -p "${packaged%/*}"
printf '[Desktop Entry]\nExec=/usr/bin/nebulakeys --show\n' > "$packaged"
kwriteconfig6 --file kwinrc --group Wayland --key InputMethod "$packaged"
use_old
install_sh; status=$?
check "takes the slot" '[ $status = 0 ] && [ "$(im)" = "$desktop" ] && [ -f "$packaged" ]'
check "settings, themes and words are PKBoard's" 'kept_all'

echo "Another program's nebulakeys.desktop is none of ours"
old_setup
mkdir -p "$HOME/.local/share/applications"
printf '[Desktop Entry]\nExec=/opt/stars/viewer\n' > "$old_desktop"
kwriteconfig6 --file kwinrc --group Wayland --key InputMethod "$old_desktop"
install_sh; status=$?
check "it stays, in the slot too" '[ $status = 0 ] && [ "$(im)" = "$old_desktop" ] && [ -f "$old_desktop" ]'

echo "NebulaKeys installed system-wide: --system replaces it"
old_setup
export PKBOARD_SYSROOT="$work/sysroot"
old_install --system
old_install --udev
use_old
sys_old() { find "$work/sysroot" -iname '*nebulakeys*' ! -path "$work/sysroot/usr/local/bin/nebulakeys"; }
check "the old one was there" '[ -x "$work/sysroot/usr/local/bin/nebulakeys" ] && [ -n "$(sys_old)" ]'
install_sh; status=$?
check "a per-user install takes the slot and tells of the other" '[ $status = 0 ] && [ "$(im)" = "$desktop" ] && [ -n "$(sys_old)" ] && grep -q "still installed for all users" "$work/out"'
install_sh --system; status=$?
check "exits 0" '[ $status = 0 ]'
check "nothing of the old one is left" '[ -z "$(sys_old)" ]'
check "the uinput rule has the new name" '[ -f "$work/sysroot/etc/udev/rules.d/70-pkboard-uinput.rules" ] && [ -f "$work/sysroot/etc/modules-load.d/pkboard-uinput.conf" ]'
check "settings, themes and words are PKBoard's" 'kept_all'
check "its command is a link to PKBoard" '[ "$(readlink "$work/sysroot/usr/local/bin/nebulakeys")" = "$work/sysroot/usr/local/bin/pkboard" ]'
install_sh --system --uninstall
check "uninstall takes the link and the rule" '[ ! -L "$work/sysroot/usr/local/bin/nebulakeys" ] && [ -z "$(find "$work/sysroot" -type f)" ]'

echo "--system when a system-wide NebulaKeys has the slot"
old_setup
export PKBOARD_SYSROOT="$work/sysroot"
old_install --system
install_sh --system; status=$?
check "takes the slot" '[ $status = 0 ] && [ "$(im)" = "$work/sysroot/usr/local/share/applications/pkboard.desktop" ] && [ -z "$(sys_old)" ]'

echo "Uninstall when only NebulaKeys is there"
old_setup
old_install
use_old
install_sh --uninstall; status=$?
check "the program goes, the slot is free" '[ $status = 0 ] && [ ! -e "$old_link" ] && [ ! -e "$old_desktop" ] && [ -z "$(im)" ]'
check "settings and words stay, and it says where" '[ -f "$HOME/.config/nebulakeys/config" ] && [ -f "$HOME/.local/share/nebulakeys/learned.txt" ] && grep -q "rm -r $HOME/.local/share/nebulakeys" "$work/out"'
check "the settings page is gone" '[ -z "$(find "$HOME" -name "kcm_nebulakeys*")" ] && [ ! -e "$HOME/.config/plasma-workspace/env/nebulakeys.sh" ]'
old_setup
export PKBOARD_SYSROOT="$work/sysroot"
old_install --system
old_install --udev
install_sh --uninstall; status=$?
check "a system-wide one too" '[ $status = 0 ] && [ -z "$(find "$work/sysroot" -type f)" ] && [ -z "$(im)" ]'

echo
if [ "$failures" = 0 ]; then
    echo "All installer tests passed."
else
    echo "$failures installer test(s) failed."
    exit 1
fi
