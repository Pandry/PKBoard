#!/bin/bash
# Install PKBoard, for the current user (the default) or system-wide.
# If KWin's virtual keyboard slot (System Settings > Virtual Keyboard) is empty,
# a distro default, or already PKBoard, it takes the slot. If another keyboard or input method
# (Fcitx5, Maliit, ...) is there, it leaves it alone and starts at login instead.
# An install of NebulaKeys, as PKBoard was called before, is replaced: its place
# in that slot, the settings, themes and learned words go to PKBoard.
#   ./install/install.sh                        install for this user only, without root
#   ./install/install.sh --user                 the same
#   ./install/install.sh --system               install system-wide (asks sudo where needed): also
#                                               takes the login screen
#   ./install/install.sh --no-input-method      never take the slot; start at login instead
#   ./install/install.sh --no-kcm               skip the System Settings page
#   ./install/install.sh --uninstall            remove the install (add --system for system-wide)
#   ./install/install.sh --udev                 just the uinput rule (add --uninstall to remove it)
#   ./install/install.sh --login-screen         use PKBoard on the login screen (Plasma Login Manager)
#   ./install/install.sh --login-screen --uninstall   put the greeter's keyboard back
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"

user=false
system=false
uninstall=false
udev_only=false
use_slot=auto
build_kcm=true
login_screen=false
for arg in "$@"; do
    case "$arg" in
        --user) user=true ;;
        --system) system=true ;;
        --uninstall) uninstall=true ;;
        --udev) udev_only=true ;;
        --login-screen) login_screen=true ;;
        --no-input-method) use_slot=false ;;
        --no-kcm) build_kcm=false ;;
        *) echo "usage: $0 [--user | --system | --udev | --login-screen] [--uninstall] [--no-input-method] [--no-kcm]" >&2; exit 2 ;;
    esac
done
# The greeter helper: the installed copy when there is one, else ours.
login_helper() {
    for path in /usr/libexec/pkboard-login-screen /usr/local/libexec/pkboard-login-screen "$here/install/pkboard-login-screen"; do
        [ -x "$path" ] && { echo "$path"; return; }
    done
    return 1
}
# --login-screen is its own action (with --uninstall to revert): enable
# or restore the greeter's keyboard, then stop — no install runs too.
if $login_screen; then
    helper="$(login_helper)" || { echo "install: the login-screen helper is missing" >&2; exit 1; }
    root=()
    [ "$(id -u)" != 0 ] && root=(sudo)
    if $uninstall; then "${root[@]}" "$helper" off; else "${root[@]}" "$helper" on; fi
    exit $?
fi
# --udev only combines with --uninstall; everything else is an install scope.
if ($user && $system) || ($udev_only && ($user || $system || ! $build_kcm || [[ $use_slot == false ]])); then
    echo "usage: $0 [--user | --system | --udev] [--uninstall] [--no-input-method] [--no-kcm]" >&2
    exit 2
fi

# The session user KWin is configured for: ourselves, or whoever ran sudo
# when the script itself runs as root. Their kwinrc, autostart folder,
# running PKBoard and D-Bus session are what slot handling touches.
sess_uid="$(id -u)"
sess_home="$HOME"
as_user=()
if [ "$sess_uid" = 0 ] && [ -n "${SUDO_USER-}" ] && [ "$SUDO_USER" != root ]; then
    sess_uid="$SUDO_UID"
    sess_home="$(getent passwd "$SUDO_USER" | cut -d: -f6)"
    rt="/run/user/$sess_uid"
    as_user=(sudo -u "$SUDO_USER" "XDG_RUNTIME_DIR=$rt" "DBUS_SESSION_BUS_ADDRESS=unix:path=$rt/bus")
fi
run_as_user() { "${as_user[@]}" "$@"; }

# PKBOARD_SYSROOT is a test hook: it moves the system paths somewhere
# writable. It is not meant for real installs.
sys_root="${PKBOARD_SYSROOT-}"
rules="$sys_root/etc/udev/rules.d/70-pkboard-uinput.rules"
modules="$sys_root/etc/modules-load.d/pkboard-uinput.conf"
old_rules="$sys_root/etc/udev/rules.d/70-nebulakeys-uinput.rules"
old_modules="$sys_root/etc/modules-load.d/nebulakeys-uinput.conf"

# Writes under $sys_root go through sudo unless we already are root; writes
# under the user's folders go through run_as_user (a no-op normally). as_root
# is set again after the scope decision, which can still pick --system.
as_root=()
$udev_only && [ "$(id -u)" != 0 ] && as_root=(sudo)
as_target() { if $system; then "${as_root[@]}" "$@"; else run_as_user "$@"; fi; }

# The uinput permission rule, needed only when KWin doesn't offer fake input.
# Only installed when asked for: it lets every program the user runs fake
# key presses.
install_udev() {
    "${as_root[@]}" install -Dm 0644 "$here/install/70-pkboard-uinput.rules" "$rules"
    local src
    src="$(mktemp)"
    echo uinput > "$src"
    chmod 0644 "$src"
    "${as_root[@]}" install -Dm 0644 "$src" "$modules"
    rm -f "$src"
    "${as_root[@]}" rm -f "$old_rules" "$old_modules"
    "${as_root[@]}" modprobe uinput || echo "install: could not modprobe uinput; it loads at boot" >&2
    "${as_root[@]}" udevadm control --reload-rules
    "${as_root[@]}" udevadm trigger --subsystem-match=misc --sysname-match=uinput --settle || true
}
remove_udev() {
    "${as_root[@]}" rm -f "$rules" "$modules" "$old_rules" "$old_modules"
    "${as_root[@]}" udevadm control --reload-rules
    "${as_root[@]}" udevadm trigger --subsystem-match=misc --sysname-match=uinput --settle || true
}

if $udev_only; then
    if $uninstall; then
        remove_udev
        echo "uinput rule removed."
    else
        install_udev
        echo "uinput rule installed."
    fi
    exit 0
fi

# Whether $1 is NebulaKeys' program, and not the link to PKBoard that
# replaced it (see replace_old).
old_program() { [[ -e "$1" || -L "$1" ]] && [[ "$(readlink "$1")" != */pkboard ]]; }
old_user_bin="$sess_home/.local/bin/nebulakeys"
old_system_bin="$sys_root/usr/local/bin/nebulakeys"

# Decide the scope. No flag installs for this user only: --system also
# changes the login screen, so it has to be asked for. For --uninstall, a
# flagless call removes the system-wide copy if there is one, else the
# per-user copy, else the same of NebulaKeys.
if ! $system && ! $user; then
    if ! $uninstall; then
        user=true
    elif [ -e "$sys_root/usr/local/bin/pkboard" ]; then
        system=true
    elif [ -e "$sess_home/.local/bin/pkboard" ]; then
        user=true
    elif ! old_program "$old_system_bin" && old_program "$old_user_bin"; then
        user=true
    else
        system=true
    fi
fi
$system && [ "$(id -u)" != 0 ] && as_root=(sudo)

# An XDG base directory: $1 if it is an absolute path, else the default $2.
# The spec says to ignore an empty or relative value, and PKBoard does too.
xdg_dir() { if [[ "$1" == /* ]]; then printf '%s\n' "$1"; else printf '%s\n' "$2"; fi; }

data_home="$(xdg_dir "${XDG_DATA_HOME-}" "$sess_home/.local/share")"
config_dir="$(xdg_dir "${XDG_CONFIG_HOME-}" "$sess_home/.config")"
autostart="$config_dir/autostart/pkboard.desktop"
# The settings page for a per-user install needs a QT_PLUGIN_PATH hint.
env_script="$config_dir/plasma-workspace/env/pkboard.sh"
if $system; then
    bin_dest="$sys_root/usr/local/bin/pkboard"
    data_dir="$sys_root/usr/local/share/pkboard"
    desktop="$sys_root/usr/local/share/applications/pkboard.desktop"
    kcm_prefix="$sys_root/usr/local"
    earlier_desktop=/nonexistent # an old per-user file is not ours to remove
else
    bin_dest="$sess_home/.local/bin/pkboard"
    data_dir="$data_home/pkboard"
    desktop="$data_home/applications/pkboard.desktop"
    # Before 0.5.1 the desktop file always went here, even with XDG_DATA_HOME set.
    earlier_desktop="$sess_home/.local/share/applications/pkboard.desktop"
    kcm_prefix="$sess_home/.local"
fi

# NebulaKeys' own places for this user.
old_data="$data_home/nebulakeys"
old_config="$config_dir/nebulakeys"
old_autostart="$config_dir/autostart/nebulakeys.desktop"
old_env_script="$config_dir/plasma-workspace/env/nebulakeys.sh"

# Give KWin's virtual keyboard slot back to the distribution's default
# (Plasma Keyboard on Fedora and Bazzite, which the lock screen needs on a
# system without a physical keyboard). An empty value, or kwriteconfig6
# --delete (which writes a "deleted" marker), in the user's kwinrc would hide
# that default. So: tell KWin to switch to the default now (it doesn't reload
# a key that was removed), then remove our lines from the file.
release_slot() {
    local file="$config_dir/kwinrc"
    local im enabled empty
    # Read the defaults with an empty user config folder. It has to exist and
    # be writable: otherwise kreadconfig6 shows an error dialog and waits.
    empty="$(run_as_user mktemp -d)"
    im="$(run_as_user env XDG_CONFIG_HOME="$empty" kreadconfig6 --file kwinrc --group Wayland --key InputMethod)"
    enabled="$(run_as_user env XDG_CONFIG_HOME="$empty" kreadconfig6 --file kwinrc --group Wayland --key VirtualKeyboardEnabled --default false)"
    rm -rf "$empty"
    run_as_user kwriteconfig6 --notify --file kwinrc --group Wayland --key InputMethod ""
    # Give KWin a moment to see the change (see take_slot).
    sleep 1
    run_as_user kwriteconfig6 --notify --file kwinrc --group Wayland --key InputMethod "$im"
    run_as_user kwriteconfig6 --notify --file kwinrc --group Wayland --key VirtualKeyboardEnabled "$enabled"
    if [[ -f "$file" ]]; then
        run_as_user sed -i '/^\[Wayland\]/,/^\[/{/^InputMethod[=[]/d;/^VirtualKeyboardEnabled[=[]/d}' "$file"
    fi
}

# Whether desktop file $1 runs a program whose path ends in $2, also after an
# edit (an environment variable before it, say).
runs() {
    local line
    while IFS= read -r line || [[ -n "$line" ]]; do
        [[ "$line" == Exec=* ]] || continue
        line=" ${line#Exec=} "
        [[ "${line//\"/ }" == *"$2 "* ]] && return 0
    done < "$1"
    return 1
}

# Whether desktop file $1 (such as KWin's input method setting) is PKBoard
# from this install or an earlier one, which may have used another
# XDG_DATA_HOME, in the home folder or not: one of ours runs $bin_dest. A
# package's (/usr/bin/pkboard) or another program's is left alone.
ours() {
    [[ "${1##*/}" == pkboard.desktop ]] || return 1
    if [[ ! -f "$1" ]]; then
        # Gone, so there is nothing to protect: ours if one of ours went there.
        [[ "$1" == "$desktop" || "$1" == "$earlier_desktop" || "$1" == "$sess_home"/*/applications/pkboard.desktop ]]
        return
    fi
    runs "$1" " $bin_dest"
}

# Whether $1 is the desktop file of any NebulaKeys, from a package too. In
# KWin's slot it stands for the choice of this program, so PKBoard follows it.
starts_old() {
    [[ "${1##*/}" == nebulakeys.desktop ]] || return 1
    [[ ! -f "$1" ]] || runs "$1" /nebulakeys
}

# This user's running copies of NebulaKeys, one whose file was replaced too.
old_pids() {
    local pid exe
    for pid in $(pgrep -u "$sess_uid" -x nebulakeys); do
        exe="$(readlink "/proc/$pid/exe")" || continue
        if [[ "${exe% (deleted)}" == */nebulakeys ]]; then echo "$pid"; fi
    done
}

# End a running NebulaKeys, whichever install it is from. One that goes on
# would keep PKBoard from taking over its settings and words.
quit_old() {
    local bin signal pids
    for bin in "$old_user_bin" "$old_system_bin" /usr/bin/nebulakeys; do
        if [[ -x "$bin" ]] && old_program "$bin"; then run_as_user timeout 3 "$bin" --quit 2>/dev/null || true; fi
    done
    for signal in "" TERM KILL; do
        pids="$(old_pids)" || true
        # shellcheck disable=SC2086 # one word for each
        if [[ -n "$signal" && -n "$pids" ]]; then kill "-$signal" $pids 2>/dev/null || true; fi
        for _ in {1..20}; do
            if [[ -z "$(old_pids)" ]]; then return 0; fi
            sleep 0.1
        done
    done
}

run_as_root() { "${as_root[@]}" "$@"; }

# The settings page's files named $2 below $1 (such as ~/.local): only where
# cmake puts them, not in a checkout or the trash. What can't be read there
# is not ours, and no reason to stop.
page_files() { find "$1"/lib* "$1/share/applications" -name "$2" ! -type d 2>/dev/null || true; }

# Remove what NebulaKeys' installer put there except the program, run by $1
# (run_as_user or run_as_root), below $2 (such as ~/.local) and in the data
# folder $3. What the user put there stays.
had_page=false
remove_old_files() {
    local run="$1" bin="$2/bin/nebulakeys" data="$3/nebulakeys" path
    local files=(words.txt words.it.txt next.txt next.it.txt next.bin next.it.bin LICENSES emoji/NOTICE.txt)
    # The same folder as the new one, by a link: those are PKBoard's files.
    if [[ ! "$data" -ef "$data_dir" ]]; then
        for path in "$here"/layouts/*.txt; do files+=("layouts/${path##*/}"); done
        for path in "$here"/assets/emoji/*.svg; do files+=("emoji/${path##*/}"); done
        "$run" rm -f "${files[@]/#/$data/}"
        for path in "$data/layouts" "$data/emoji" "$data"; do
            if [[ ! -L "$path" ]]; then "$run" rmdir --ignore-fail-on-non-empty "$path" 2>/dev/null || true; fi
        done
    fi
    while IFS= read -r path; do
        had_page=true
        "$run" rm -f "$path"
    done < <(page_files "$2" 'kcm_nebulakeys*')
    for path in "$3/applications/nebulakeys.desktop" "$2/share/applications/nebulakeys.desktop" "$current_im" "$old_autostart"; do
        if [[ -f "$path" && "${path##*/}" == nebulakeys.desktop ]] && runs "$path" " $bin"; then "$run" rm -f "$path"; fi
    done
    if [[ "$run" == run_as_root ]]; then
        "$run" rm -f "$2/libexec/nebulakeys-login-screen" "$2/share/polkit-1/actions/com.graphichealer.NebulaKeys.policy"
    else
        "$run" rm -f "$old_env_script"
    fi
}

# The program goes last: while it is there, another run does the rest.
remove_old() {
    old_program "$2/bin/nebulakeys" || return 0
    remove_old_files "$@"
    "$1" rm -f "$2/bin/nebulakeys"
}

# The same after an install. A link takes the program's place, so that a
# shortcut that calls "nebulakeys --toggle" goes on working: a dead one says
# nothing, and may be the only way to open the keyboard. In one step, so
# there is always one of the two.
replace_old() {
    local link="$2/bin/nebulakeys"
    old_program "$link" || return 0
    remove_old_files "$@"
    "$1" ln -sfn "$bin_dest" "$link.new"
    "$1" mv -fT "$link.new" "$link"
    echo "Replaced NebulaKeys. Shortcuts that call \"nebulakeys\" still work: $link is a link to PKBoard now."
}
remove_link() { if [[ "$(readlink "$2")" == "$bin_dest" ]]; then "$1" rm -f "$2"; fi; }

# Have PKBoard move the user's settings, themes and words. It does so when it
# starts; this catches a start that didn't happen, and tells what is left.
move_old_data() {
    local left
    if ! left="$(run_as_user env HOME="$sess_home" XDG_CONFIG_HOME="$config_dir" XDG_DATA_HOME="$data_home" "$bin_dest" --move-old-data 2>&1)"; then
        echo "install: not everything of NebulaKeys could be moved. Nothing is lost:" >&2
    fi
    if [[ -n "$left" ]]; then printf '%s\n' "$left" >&2; fi
}

# Before restarting, wait for the old process with this command line.
matching_pids() {
    local pattern
    pattern="$(printf '%s --show' "$bin_dest" | sed 's/[][\\.*^$+?(){}|]/\\&/g')"
    pgrep -u "$sess_uid" -x -f "$pattern"
}

# The process id of the new build, if it runs. The old and new commands look
# identical. After install replaces the file, a surviving old process still
# refers to the previous device/inode pair.
current_build_running() {
    local pid actual expected
    expected="$(stat -Lc '%d:%i' -- "$bin_dest")" || return 1
    while IFS= read -r pid; do
        [[ "$pid" =~ ^[0-9]+$ ]] || continue
        actual="$(stat -Lc '%d:%i' -- "/proc/$pid/exe" 2>/dev/null)" || continue
        if [[ "$actual" == "$expected" ]]; then echo "$pid"; return 0; fi
    done < <(matching_pids)
    return 1
}

# Whether it starts, and is still the same process a moment later: one that
# can't work here ends soon, and KWin starts it again a few times.
new_build_stays() {
    local pid
    for _ in {1..30}; do
        if pid="$(current_build_running)"; then
            sleep 1
            [[ "$(current_build_running)" == "$pid" ]]
            return
        fi
        sleep 0.1
    done
    return 1
}

quit_new() {
    run_as_user "$bin_dest" --quit 2>/dev/null || true
    for _ in {1..20}; do matching_pids >/dev/null || break; sleep 0.1; done
}

# take_slot runs inside an if, so errexit cannot catch write failures.
set_slot() {
    run_as_user kwriteconfig6 --notify --file kwinrc --group Wayland --key InputMethod "$1" || return 1
    run_as_user kwriteconfig6 --notify --file kwinrc --group Wayland --key VirtualKeyboardEnabled "$2" || return 1
}

slot_matches() {
    local im enabled
    im="$(run_as_user kreadconfig6 --file kwinrc --group Wayland --key InputMethod)" || return 1
    enabled="$(run_as_user kreadconfig6 --file kwinrc --group Wayland --key VirtualKeyboardEnabled --default false)" || return 1
    [[ "$im" == "$1" && "$enabled" == "$2" ]]
}

# Point KWin's virtual keyboard at PKBoard, and have KWin start the new
# binary. KWin reads its config when told it changed, so of several writes
# made with no pause it may see only the last: the setting it already runs,
# and it keeps the old copy running. So turn the setting off, quit the running
# copy, give KWin a moment, turn it back on, and check that PKBoard runs. The
# setting comes first: if it can't be written, the user keeps the keyboard
# that runs. Return 1 when startup is unverified, 2 on a settings failure.
take_slot() {
    local try
    for try in 1 2; do
        set_slot "" false || continue
        slot_matches "" false || continue
        quit_old
        quit_new
        sleep 1
        set_slot "$desktop" true || continue
        slot_matches "$desktop" true || continue
        new_build_stays && return 0
    done
    slot_matches "$desktop" true || return 2
    return 1
}

# A missing entry and a user who explicitly chose "None" can both read
# as empty. Keep the distinction for each key, even with no distro default.
user_setting() {
    run_as_user env XDG_CONFIG_DIRS=/nonexistent kreadconfig6 --file kwinrc --group Wayland --key "$1" --default @inherited@
}

slot_restored() {
    local im enabled
    im="$(user_setting InputMethod)" || return 1
    enabled="$(user_setting VirtualKeyboardEnabled)" || return 1
    [[ "$im" == "$old_user_im" && "$enabled" == "$old_user_enabled" ]] || return 1
    slot_matches "$current_im" "$old_enabled"
}

# Notify KWin of the old values, then remove only the entries that had
# been inherited. As in release_slot, --delete would mask the defaults.
restore_slot() {
    local file="$config_dir/kwinrc"
    if slot_restored; then return 0; fi
    run_as_user kwriteconfig6 --notify --file kwinrc --group Wayland --key InputMethod "$current_im" || true
    run_as_user kwriteconfig6 --notify --file kwinrc --group Wayland --key VirtualKeyboardEnabled "$old_enabled" || true
    if [[ -f "$file" ]]; then
        if [[ "$old_user_im" == @inherited@ ]]; then
            run_as_user sed -i '/^\[Wayland\]/,/^\[/{/^InputMethod[=[]/d;}' "$file" || return 1
        fi
        if [[ "$old_user_enabled" == @inherited@ ]]; then
            run_as_user sed -i '/^\[Wayland\]/,/^\[/{/^VirtualKeyboardEnabled[=[]/d;}' "$file" || return 1
        fi
    fi
    slot_restored
}

# The lists of next words from before they were .bin files.
remove_old_lists() { as_target rm -f "$data_dir/next.txt" "$data_dir/next.it.txt"; }
# The settings page's plugin files, wherever the last build put them.
kcm_files() { page_files "$kcm_prefix" 'kcm_pkboard*'; }
kcm_plugin() { page_files "$kcm_prefix" kcm_pkboard.so | head -n 1; }

restore_slot_or_say() {
    restore_slot || echo "Couldn't restore the previous settings. Check System Settings > Keyboard > Virtual Keyboard." >&2
}

# Move $1 back to $2, where NebulaKeys has it: what is there already stays.
give_back() {
    local path
    [[ -e "$1" || -L "$1" ]] || return 0
    if [[ ! -e "$2" && ! -L "$2" ]]; then
        run_as_user mv -T "$1" "$2" || true
    elif [[ -d "$1" && -d "$2" && ! "$1" -ef "$2" ]]; then
        for path in "$1"/*; do give_back "$path" "$2/${path##*/}"; done
    fi
}

# PKBoard doesn't stay running here. So NebulaKeys, which does, stays the
# keyboard, now and after the next login, with the settings and words that
# PKBoard may have taken over before it ended. Another run starts afresh.
keep_old() {
    local bin
    if $use_slot; then set_slot "" false || true; else run_as_user rm -f "$autostart"; fi
    quit_new
    give_back "$config_dir/pkboard" "$old_config"
    give_back "$data_home/pkboard" "$old_data"
    if $current_old; then
        restore_slot_or_say
    elif [[ -f "$old_autostart" ]]; then
        for bin in "$old_user_bin" "$old_system_bin" /usr/bin/nebulakeys; do
            [[ -x "$bin" ]] || continue
            run_as_user setsid -f "$bin" --show >/dev/null 2>&1 < /dev/null || true
            break
        done
    fi
    echo "install: couldn't confirm that PKBoard runs here, so NebulaKeys stays your keyboard, with your settings and words." >&2
    echo "To switch, run this again from a terminal in your Plasma session. If that fails too, start $bin_dest there to see why." >&2
    exit 1
}

# Find or build the binary, and make sure it runs here, before changing
# anything: a binary that can't start (built against a newer glibc than this
# system has) must not take KWin's keyboard slot or replace a working install.
if ! $uninstall; then
    for path in "$desktop" "$autostart"; do
        if [[ -e "$path" ]] && ! ours "$path"; then
            echo "install: $path starts another program, not $bin_dest." >&2
            echo "Rename or remove it, then run this again. Nothing was changed." >&2
            exit 1
        fi
    done
    # A release tarball ships a prebuilt binary next to install/; a checkout builds one.
    if [[ -x "$here/pkboard" ]]; then
        bin="$here/pkboard"
    else
        (cd "$here" && run_as_user cargo build --release)
        bin="$here/target/release/pkboard"
    fi
    if ! err="$(run_as_user "$bin" --help 2>&1 >/dev/null)"; then
        echo "install: $bin does not run on this system:" >&2
        echo "${err:-(no error message)}" >&2
        echo "Nothing was changed." >&2
        if [[ "$err" == *"cannot open shared object file"* ]]; then
            # A library it needs isn't installed (libxkbcommon, normally there with Plasma).
            lib="$(sed -n 's/.*: \([^:]*\): cannot open shared object file.*/\1/p' <<< "$err" | head -1)"
            echo "Install ${lib:-the missing library} with your package manager, then run this again." >&2
        else
            echo "Build PKBoard from source instead:" >&2
            echo "  https://github.com/Pandry/PKBoard#from-source" >&2
        fi
        exit 1
    fi
fi

current_im="$(run_as_user kreadconfig6 --file kwinrc --group Wayland --key InputMethod)"
# What the user chose themselves: a distro default (Fedora sets Plasma's own
# keyboard in /usr/share/kde-settings) is not a choice, so it may be replaced.
user_im="$(run_as_user env XDG_CONFIG_DIRS=/nonexistent kreadconfig6 --file kwinrc --group Wayland --key InputMethod)"
# Decided now, while their desktop files are still there to check.
current_ours=false user_ours=false current_old=false user_old=false
if ours "$current_im"; then current_ours=true; fi
if ours "$user_im"; then user_ours=true; fi
if starts_old "$current_im"; then current_old=true; fi
if starts_old "$user_im"; then user_old=true; fi

if $uninstall; then
    # Hand the input method back first, so KWin doesn't restart PKBoard.
    # Only if the slot is ours: another input method stays as it is.
    old_bin="$old_user_bin"
    if $system; then old_bin="$old_system_bin"; fi
    if $current_ours; then
        release_slot
        as_target rm -f "$current_im"
    elif $current_old && old_program "$old_bin" && { [[ ! -f "$current_im" ]] || runs "$current_im" " $old_bin"; }; then
        release_slot
    fi
    if old_program "$old_bin"; then quit_old; fi
    if [[ -x "$bin_dest" ]]; then
        run_as_user "$bin_dest" --quit 2>/dev/null || true
    fi
    for path in "$desktop" "$earlier_desktop"; do
        if ours "$path"; then as_target rm -f "$path"; fi
    done
    if ours "$autostart"; then run_as_user rm -f "$autostart"; fi
    as_target rm -f "$bin_dest"
    for file in "$here"/data/*; do as_target rm -f "$data_dir/$(basename "$file")"; done
    remove_old_lists
    for layout in "$here"/layouts/*.txt; do as_target rm -f "$data_dir/layouts/$(basename "$layout")"; done
    as_target rmdir --ignore-fail-on-non-empty "$data_dir/layouts" 2>/dev/null || true
    for icon in "$here"/assets/emoji/*.svg; do as_target rm -f "$data_dir/emoji/$(basename "$icon")"; done
    as_target rm -f "$data_dir/emoji/NOTICE.txt"
    as_target rmdir --ignore-fail-on-non-empty "$data_dir/emoji" 2>/dev/null || true
    as_target rmdir --ignore-fail-on-non-empty "$data_dir" 2>/dev/null || true
    kcm_files | while read -r f; do as_target rm -f "$f"; done
    remove_link run_as_user "$old_user_bin"
    if $system; then
        remove_link run_as_root "$old_system_bin"
        remove_old run_as_root "$kcm_prefix" "$kcm_prefix/share"
        remove_udev
        if helper="$(login_helper)"; then
            "${as_root[@]}" "$helper" off 2>/dev/null || true
        else
            "${as_root[@]}" rm -f /etc/systemd/user/plasma-login-kwin_wayland.service.d/{pkboard,nebulakeys}.conf \
                /var/lib/{pkboard,nebulakeys}/login-screen
        fi
        as_target rm -f "$sys_root/usr/local/libexec/pkboard-login-screen" \
            "$sys_root/usr/local/share/polkit-1/actions/io.github.pandry.PKBoard.policy"
    else
        run_as_user rm -f "$env_script"
        remove_old run_as_user "$kcm_prefix" "$data_home"
        if [[ -e "$rules" || -e "$old_rules" ]]; then
            echo "The uinput rule stays; to remove it: $0 --system --uninstall"
        fi
    fi
    echo "Uninstalled."
    echo "Kept your settings, themes and learned words; to delete them too:"
    printf '  rm -r %q %q\n' "$config_dir/pkboard" "$data_home/pkboard"
    for path in "$old_config" "$old_data"; do
        if [[ -e "$path" ]]; then printf '  rm -r %q\n' "$path"; fi
    done
    exit 0
fi

# NebulaKeys' data folder is a link, into someone's dotfiles say: ours becomes
# the same one, before the word lists make it a folder.
if ! $system && [[ -L "$old_data" && -d "$old_data" && ! -e "$data_dir" && ! -L "$data_dir" ]]; then
    run_as_user cp -P "$old_data" "$data_dir"
fi
as_target install -Dm 0755 "$bin" "$bin_dest"
for file in "$here"/data/*; do as_target install -Dm 0644 "$file" "$data_dir/$(basename "$file")"; done
remove_old_lists
for layout in "$here"/layouts/*.txt; do
    [ -e "$layout" ] || continue
    as_target install -Dm 0644 "$layout" "$data_dir/layouts/$(basename "$layout")"
done
as_target rm -f "$data_dir/layouts/emoji.txt" # superseded by the scrollable emoji pane
as_target rm -f "$data_dir"/layouts/emoji-*-*.txt # old paged layout files
for icon in "$here"/assets/emoji/*.svg "$here"/assets/emoji/NOTICE.txt; do
    [ -e "$icon" ] || continue
    as_target install -Dm 0644 "$icon" "$data_dir/emoji/$(basename "$icon")"
done
desktop_src="$(mktemp)"
chmod 0644 "$desktop_src"
cat > "$desktop_src" <<DESKTOP
[Desktop Entry]
Type=Application
Name=PKBoard
Comment=On-screen keyboard for mouse and touch
Exec=$bin_dest --show
Icon=input-keyboard-virtual
Categories=Utility;Accessibility;
X-KDE-Wayland-VirtualKeyboard=true
X-KDE-Wayland-Interfaces=org_kde_kwin_fake_input
DESKTOP
as_target install -Dm 0644 "$desktop_src" "$desktop"
rm -f "$desktop_src"
if $system; then
    # The login-screen toggle's privileged helper + its polkit action.
    # The action pins the helper path pkexec may run, so rewrite it for
    # the /usr/local prefix.
    as_target install -Dm 0755 "$here/install/pkboard-login-screen" "$sys_root/usr/local/libexec/pkboard-login-screen"
    sed 's|/usr/libexec/pkboard-login-screen|/usr/local/libexec/pkboard-login-screen|' \
        "$here/install/io.github.pandry.PKBoard.policy" |
        as_target install -Dm 0644 /dev/stdin "$sys_root/usr/local/share/polkit-1/actions/io.github.pandry.PKBoard.policy"
    # On a real system install the greeter gets PKBoard out of the
    # box — we have root here, so no pkexec round-trip. The helper
    # records the old --inputmethod so 'off' (or uninstall) restores
    # the packaged default. Skipped under a staged sysroot; non-fatal
    # where Plasma Login Manager isn't installed (SDDM systems).
    if [ -z "$sys_root" ]; then
        if "${as_root[@]}" /usr/local/libexec/pkboard-login-screen on 2>/dev/null; then
            echo "Login screen: enabled (off in Settings → Advanced, or '$0 --login-screen --uninstall')."
        else
            echo "Login screen: no Plasma Login Manager greeter found — skipped."
        fi
    fi
    # Someone needed the uinput rule: they still do, under the new name.
    if [[ -e "$old_rules" ]]; then install_udev; fi
fi

if [[ "$use_slot" == auto ]]; then
    if [[ -z "$user_im" ]] || $user_ours || $user_old; then
        use_slot=true
    else
        use_slot=false
    fi
fi

old_enabled="$(run_as_user kreadconfig6 --file kwinrc --group Wayland --key VirtualKeyboardEnabled --default false)"
old_user_im="$(user_setting InputMethod)"
old_user_enabled="$(user_setting VirtualKeyboardEnabled)"
confirmed=true
if $use_slot; then
    if take_slot; then
        echo "Installed. PKBoard is running and selected as KWin's virtual keyboard."
    elif [[ $? == 1 ]]; then
        if $current_old && [[ -f "$current_im" ]]; then keep_old; fi
        confirmed=false
        echo "Installed and configured, but couldn't confirm the new PKBoard is running."
        echo "Log out and back in, then check About in the PKBoard tray menu."
    else
        echo "install: couldn't set PKBoard as KWin's virtual keyboard." >&2
        # Retain the old desktop file and autostart entry on failure.
        restore_slot_or_say
        exit 1
    fi
    run_as_user rm -f "$autostart"
    echo "To switch back, use System Settings > Keyboard > Virtual Keyboard."
else
    if $current_ours || $current_old; then
        # --no-input-method on a system where the slot was ours: free it.
        if ! { set_slot "" false && slot_matches "" false; }; then
            echo "install: couldn't change KWin's virtual keyboard setting, so your keyboard stays as it was." >&2
            exit 1
        fi
        release_slot
    fi
    quit_old
    run_as_user install -Dm 0644 "$desktop" "$autostart"
    # Restart a running copy so the new binary is used.
    run_as_user "$bin_dest" --quit 2>/dev/null || true
    for _ in {1..20}; do pgrep -u "$sess_uid" -x pkboard >/dev/null || break; sleep 0.1; done
    run_as_user setsid -f "$bin_dest" --show >/dev/null 2>&1 < /dev/null
    old_at_login=false
    if [[ -f "$old_autostart" ]] && starts_old "$old_autostart"; then old_at_login=true; fi
    if { $old_at_login || $current_old; } && ! new_build_stays; then keep_old; fi
    if $old_at_login; then run_as_user rm -f "$old_autostart"; fi
    echo "Installed. PKBoard now starts when you log in."
    if [[ -n "$user_im" ]] && ! $user_ours && ! $user_old; then
        echo "KWin's virtual keyboard is set to $(basename "$user_im" .desktop), so PKBoard left it alone."
    fi
    echo "Without the virtual keyboard slot, PKBoard types everything as key presses,"
    echo "and it can't tell password fields from others, so it doesn't learn from your typing."
    echo "To use the slot, choose PKBoard in System Settings > Keyboard > Virtual Keyboard."
fi

# A desktop file from an earlier install somewhere else: this one replaces it.
for other in "$earlier_desktop" "$current_im"; do
    # Different spellings (a trailing slash in XDG_DATA_HOME or a
    # symlinked directory) can name the file we just installed.
    if [[ "$other" != "$desktop" && ! "$other" -ef "$desktop" ]] && ours "$other"; then
        run_as_user rm -f "$other"
    fi
done

# Only now, with PKBoard running in NebulaKeys' place: until then a failure
# leaves NebulaKeys as it was. A system-wide install replaces this user's own
# too.
if $confirmed; then
    if $system; then replace_old run_as_root "$kcm_prefix" "$kcm_prefix/share"; fi
    replace_old run_as_user "$sess_home/.local" "$data_home"
    move_old_data
elif old_program "$old_user_bin"; then
    echo "NebulaKeys stays installed until then. Run this again after that to replace it."
fi
if ! $system && old_program "$old_system_bin"; then
    echo "NebulaKeys is still installed for all users. To remove it: $0 --system --uninstall"
fi
if [[ -z "$sys_root" ]] && old_program /usr/bin/nebulakeys; then
    echo "The nebulakeys package is still installed: remove it with your package manager."
fi

# The System Settings page is C++/QML. Build and install it when cmake and
# the KDE development packages are here; skip it quietly when they aren't.
if $build_kcm && [[ -f "$here/kcm/CMakeLists.txt" ]] && command -v cmake > /dev/null 2>&1; then
    kcm_build="$(mktemp -d)"
    if cmake -S "$here/kcm" -B "$kcm_build" -DCMAKE_BUILD_TYPE=Release "-DCMAKE_INSTALL_PREFIX=$kcm_prefix" > "$kcm_build/out" 2>&1 \
        && cmake --build "$kcm_build" >> "$kcm_build/out" 2>&1 \
        && as_target cmake --install "$kcm_build" >> "$kcm_build/out" 2>&1; then
        echo "Installed the System Settings page (Settings > Keyboard > PKBoard)."
        if ! $system; then
            # Plasma looks for KCM plugins on QT_PLUGIN_PATH: point it at the
            # per-user prefix with an env script, picked up at the next login.
            plugin="$(kcm_plugin)"
            if [[ -n "$plugin" ]]; then
                plugins_root="${plugin%/plasma/kcms/systemsettings/*}"
                script="$(mktemp)"
                chmod 0644 "$script"
                printf 'export QT_PLUGIN_PATH="%s${QT_PLUGIN_PATH:+:$QT_PLUGIN_PATH}"\n' "$plugins_root" > "$script"
                run_as_user install -Dm 0644 "$script" "$env_script"
                rm -f "$script"
                echo "Log out and back in for the page to appear."
            fi
        fi
    else
        echo "The System Settings page was skipped:" >&2
        tail -5 "$kcm_build/out" >&2 || true
        echo "It needs cmake, a C++ compiler, extra-cmake-modules and the KF6/Qt6 development packages." >&2
    fi
    rm -rf "$kcm_build"
fi
if $had_page && [[ -z "$(kcm_plugin)" ]]; then
    echo "NebulaKeys' page in System Settings is gone. To get PKBoard's, install cmake, a C++ compiler,"
    echo "extra-cmake-modules and the KF6/Qt6 development packages, then run this again."
fi
