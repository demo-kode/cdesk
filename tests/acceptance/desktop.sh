#!/usr/bin/env bash
set -euo pipefail
[[ $EUID != 0 ]]
keys=org.gnome.Terminal.Legacy.Keybindings:/org/gnome/terminal/legacy/keybindings/
profiles=org.gnome.Terminal.ProfilesList
original=$(gsettings get "$profiles" default)
gsettings set "$keys" paste "'<Control>v'"
gsettings set "$keys" full-screen "'<Alt>Return'"
gsettings set "$keys" copy "'<Control><Shift>c'"
cdesk-setup
cdesk-setup --check
test "$(gsettings get "$profiles" default)" = "$original"
test "$(gsettings get "$keys" copy)" = "'<Control><Shift>c'"
test "$(gsettings get "$keys" paste)" = "'<Control><Shift>v'"
test "$(gsettings get "$keys" full-screen)" = "'F11'"
cdesk-setup
files=("$HOME"/.local/state/cdesk-rust/terminal-keys.*)
test "${#files[@]}" = 1
test -s "${files[0]}"
cdesk-setup --restore-keys "${files[0]}"
test "$(gsettings get "$keys" paste)" = "'<Control>v'"
test "$(gsettings get "$keys" full-screen)" = "'<Alt>Return'"
printf 'cdesk test' | xclip -selection clipboard
test "$(xclip -selection clipboard -o)" = 'cdesk test'
echo 'PASS actual GNOME settings, idempotence, preservation, backup, shortcut restore and clipboard'
