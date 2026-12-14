#!/usr/bin/env bash
# voicer uninstall: removes what setup.sh installed.
# Usage: ./uninstall.sh [--purge] [--yes]
#   (default)  the service, the program and the GNOME extension. Your models, dictionary,
#              statistics and settings stay, so a reinstall picks up where you left off.
#   --purge    also delete those (asks first, unless --yes).
# System packages, the Rust toolchain and this folder are left alone.
set -euo pipefail

PURGE=0; YES=0
for a in "$@"; do
  case "$a" in
    --purge) PURGE=1 ;;
    --yes|-y) YES=1 ;;
    *) echo "unknown option: $a"; exit 1 ;;
  esac
done
step() { printf '\n==> %s\n' "$*"; }

DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
CONFIG="${XDG_CONFIG_HOME:-$HOME/.config}"
STATE="${XDG_STATE_HOME:-$HOME/.local/state}"
EXT="$DATA/gnome-shell/extensions/voicer@local"
UNIT="$CONFIG/systemd/user/voicer.service"

# ---------------------------------------------------------------- service and program
step "Stopping and removing the voicer service"
if command -v systemctl >/dev/null; then
  systemctl --user disable --now voicer.service 2>/dev/null || true
fi
rm -f "$UNIT"
command -v systemctl >/dev/null && systemctl --user daemon-reload || true
rm -f "$HOME/.local/bin/voicer"
rm -f "$HOME/.local/bin/voicer-parakeet"

# ---------------------------------------------------------------- GNOME extension
if command -v gsettings >/dev/null; then
  step "Turning off and removing the GNOME extension"
  cur=$(gsettings get org.gnome.shell enabled-extensions 2>/dev/null || echo "@as []")
  if [[ "$cur" == *voicer@local* ]]; then
    gsettings set org.gnome.shell enabled-extensions "$(python3 -I -c 'import ast,sys; l=ast.literal_eval(sys.argv[1].replace("@as ","")); print([e for e in l if e != "voicer@local"])' "$cur")"
  fi
fi
rm -rf "$EXT"

# ---------------------------------------------------------------- your data
if [ "$PURGE" = 1 ]; then
  echo
  echo "This also deletes:"
  echo "  $DATA/voicer      (downloaded models)"
  echo "  $CONFIG/voicer    (your dictionary)"
  echo "  $STATE/voicer     (statistics and the settings cache)"
  echo "  voicer's GNOME settings (hotkeys and preferences)"
  if [ "$YES" = 0 ]; then
    read -rp "Delete them? [y/N] " answer
    [[ "$answer" =~ ^[Yy] ]] || { echo "Kept your data."; PURGE=0; }
  fi
fi
if [ "$PURGE" = 1 ]; then
  step "Deleting models, dictionary, statistics and settings"
  rm -rf "$DATA/voicer" "$CONFIG/voicer" "$STATE/voicer"
  command -v dconf >/dev/null && dconf reset -f /org/gnome/shell/extensions/voicer/ || true
else
  echo
  echo "Kept: models ($DATA/voicer), dictionary ($CONFIG/voicer), statistics ($STATE/voicer)"
  echo "and your voicer settings. Run ./uninstall.sh --purge to delete them too."
fi

step "Done. Log out and back in to remove the microphone from the top bar."
