#!/usr/bin/env bash
# voicer setup: system packages, build, install, model, extension, hotkeys, autostart.
# Usage: ./setup.sh [--cpu] [--skip-packages] [--skip-parakeet]
#   (default)        build with whisper.cpp Vulkan backend (GPU) and set gpu = true
#   --cpu            CPU-only build, for machines without a usable Vulkan GPU (much slower)
#   --skip-packages  don't touch system packages / udev (no sudo)
#   --skip-parakeet  build only the Whisper backend
# Hotkeys: override with VOICER_HOTKEY='<Super>d' VOICER_HOTKEY_REPASTE='<Super><Shift>d' ./setup.sh
#   VOICER_HOTKEY takes a space-separated list; Shift + each key is "stop and send".
#   They are stored in the extension's settings (change them later in its preferences).
set -euo pipefail
cd "$(dirname "$0")"

VULKAN=1; SKIP_PKGS=0; PARAKEET=1
for a in "$@"; do
  case "$a" in
    --cpu) VULKAN=0 ;;
    --vulkan) VULKAN=1 ;; # default; kept for compatibility
    --skip-packages) SKIP_PKGS=1 ;;
    --skip-parakeet) PARAKEET=0 ;;
    *) echo "unknown option: $a"; exit 1 ;;
  esac
done
step() { printf '\n==> %s\n' "$*"; }

# Super+R toggles recording; Shift+Super+R stops and sends.
HOTKEY="${VOICER_HOTKEY:-<Super>r}"
HOTKEY_REPASTE="${VOICER_HOTKEY_REPASTE:-<Control><Super>v}"

# Check prerequisites before changing system packages. Do not run downloaded shell code.
if (( EUID == 0 )); then
  echo "Run setup.sh as your desktop user, not as root." >&2
  exit 1
fi
if ! command -v cargo >/dev/null && [ -x "$HOME/.cargo/bin/cargo" ]; then
  export PATH="$HOME/.cargo/bin:$PATH"
fi
if ! cargo --version >/dev/null 2>&1 || ! rustc --version >/dev/null 2>&1; then
  echo "Install stable Rust and Cargo first: https://www.rust-lang.org/tools/install" >&2
  exit 1
fi

# ---------------------------------------------------------------- packages (sudo)
if [ "$SKIP_PKGS" = 0 ]; then
  step "Installing system packages (sudo)"
  if command -v dnf >/dev/null; then
    pkgs=(git gcc-c++ cmake clang clang-devel pkgconf-pkg-config alsa-lib-devel libxkbcommon-x11
          wl-clipboard xclip libnotify curl)
    [ "$VULKAN" = 1 ] && pkgs+=(vulkan-headers vulkan-loader-devel glslc)
    sudo dnf install -y "${pkgs[@]}"
  elif command -v apt-get >/dev/null; then
    pkgs=(git build-essential cmake clang libclang-dev pkg-config libasound2-dev libxkbcommon-x11-0
          wl-clipboard xclip libnotify-bin curl)
    [ "$VULKAN" = 1 ] && pkgs+=(libvulkan-dev glslc)
    sudo apt-get update && sudo apt-get install -y "${pkgs[@]}"
  elif command -v pacman >/dev/null; then
    pkgs=(git base-devel cmake clang pkgconf alsa-lib libxkbcommon-x11
          wl-clipboard xclip libnotify curl)
    [ "$VULKAN" = 1 ] && pkgs+=(vulkan-headers vulkan-icd-loader shaderc)
    sudo pacman -S --needed --noconfirm "${pkgs[@]}"
  else
    echo "Unsupported package manager; install the equivalents manually." >&2
  fi

  # Pasting now happens inside GNOME Shell; drop the uinput rule older versions added for ydotool.
  if [ -f /etc/udev/rules.d/60-voicer-uinput.rules ]; then
    step "Removing the old /dev/uinput rule (ydotool is no longer used)"
    sudo rm -f /etc/udev/rules.d/60-voicer-uinput.rules
    sudo udevadm control --reload-rules
  fi
fi

# ---------------------------------------------------------------- build + install
step "Building release binary (target-cpu=native)"
features=(); [ "$VULKAN" = 1 ] || features=(--no-default-features) # GPU is the default
cargo build --locked --release "${features[@]}" # target-cpu=native: .cargo/config.toml
if [ "$PARAKEET" = 1 ]; then
  step "Building the optional Parakeet backend"
  helper_features=(); [ "$VULKAN" = 1 ] || helper_features=(--cpu)
  bash scripts/build-parakeet.sh "${helper_features[@]}"
  install -Dm755 target/release/voicer-parakeet "$HOME/.local/bin/voicer-parakeet"
fi
install -Dm755 target/release/voicer "$HOME/.local/bin/voicer"
echo "installed ~/.local/bin/voicer"

# ---------------------------------------------------------------- models
step "Downloading models (skipped if present)"
MODELS="${XDG_DATA_HOME:-$HOME/.local/share}/voicer/models"
mkdir -p "$MODELS"
fetch() { [ -f "$MODELS/$2" ] || { curl -q --proto =https -fL --retry 3 -o "$MODELS/$2.part" "$1/$2" && mv "$MODELS/$2.part" "$MODELS/$2"; }; }
# The default model; another one chosen in the preferences is downloaded when selected.
fetch https://huggingface.co/ggerganov/whisper.cpp/resolve/main ggml-large-v3-turbo-q5_0.bin
fetch https://huggingface.co/ggml-org/whisper-vad/resolve/main ggml-silero-v5.1.2.bin

# ---------------------------------------------------------------- systemd user services
step "Installing the systemd user service (voicer autostart)"
UNITS="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
mkdir -p "$UNITS"
# Older versions pasted through ydotool and installed its daemon; no longer needed.
if [ -f "$UNITS/ydotoold.service" ] && grep -q "virtual input for voicer" "$UNITS/ydotoold.service"; then
  systemctl --user disable --now ydotoold.service || true
  rm -f "$UNITS/ydotoold.service"
fi
cat > "$UNITS/voicer.service" <<EOF
[Unit]
Description=voicer dictation
PartOf=graphical-session.target
After=graphical-session.target

[Service]
UMask=0077
ExecStart=%h/.local/bin/voicer
Restart=on-failure
RestartSec=2

[Install]
WantedBy=graphical-session.target
EOF
systemctl --user daemon-reload
systemctl --user enable voicer.service
systemctl --user restart voicer.service || true

# ---------------------------------------------------------------- GNOME extension (top-bar indicator)
if command -v gnome-shell >/dev/null; then
  step "Installing GNOME Shell extension voicer@local"
  EXT="${XDG_DATA_HOME:-$HOME/.local/share}/gnome-shell/extensions/voicer@local"
  rm -rf "$EXT" && mkdir -p "$EXT"
  cp -r gnome-extension/voicer@local/. "$EXT/"
  install -m644 LICENSE "$EXT/LICENSE"
  glib-compile-schemas "$EXT/schemas"
  cur=$(gsettings get org.gnome.shell enabled-extensions)
  if [[ "$cur" != *voicer@local* ]]; then
    gsettings set org.gnome.shell enabled-extensions "$(python3 -I -c 'import ast,sys; l=ast.literal_eval(sys.argv[1].replace("@as ","")); l.append("voicer@local"); print(l)' "$cur")"
  fi
  echo "Log out and back in so GNOME Shell loads the updated extension (Wayland can't reload it)."
  echo "Until then the hotkeys don't work and dictations are only copied."
fi

# ---------------------------------------------------------------- GNOME hotkeys
if command -v gsettings >/dev/null && [[ "${XDG_CURRENT_DESKTOP:-}" == *GNOME* ]]; then
  EXT="${XDG_DATA_HOME:-$HOME/.local/share}/gnome-shell/extensions/voicer@local"
  ext() { gsettings --schemadir "$EXT/schemas" "$1" org.gnome.shell.extensions.voicer "${@:2}"; }
  aslist() { python3 -I -c 'import sys; print(repr(sys.argv[1:]))' "$@"; }
  # Hotkeys are set on the first install, or when given explicitly; a rerun to update voicer
  # keeps the ones chosen in Preferences.
  unset_keys=1
  for k in hotkey-toggle hotkey-send hotkey-repaste hotkey-hold hotkey-fix; do
    [ "$(ext get $k)" = "@as []" ] || unset_keys=0
  done
  if [ "$unset_keys" = 1 ] || [ -n "${VOICER_HOTKEY:-}" ]; then
    step "Setting hotkeys: $HOTKEY toggle, Shift+same key stop and send"
    read -ra keys <<< "$HOTKEY"
    send=(); for k in "${keys[@]}"; do send+=("<Shift>$k"); done
    ext set hotkey-toggle "$(aslist "${keys[@]}")"
    ext set hotkey-send "$(aslist "${send[@]}")"
  fi
  if [ "$unset_keys" = 1 ] || [ -n "${VOICER_HOTKEY_REPASTE:-}" ]; then
    step "Setting hotkey: $HOTKEY_REPASTE re-paste last"
    ext set hotkey-repaste "$(aslist "$HOTKEY_REPASTE")"
  fi

  # Older versions registered custom shortcuts running pkill; the extension owns the keys now.
  base=org.gnome.settings-daemon.plugins.media-keys
  unbind() {  # id
    local path=/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/$1/
    local list; list=$(gsettings get $base custom-keybindings)
    [[ "$list" == *"$path"* ]] || return 0
    gsettings set $base custom-keybindings "$(python3 -I -c 'import ast,sys; l=ast.literal_eval(sys.argv[1].replace("@as ","")); l.remove(sys.argv[2]); print(l)' "$list" "$path")"
    gsettings reset-recursively "$base.custom-keybinding:$path"
  }
  unbind voicer; unbind voicer-repaste
  for n in $(seq 1 9); do unbind "voicer-$n"; unbind "voicer-send-$n"; done
fi

step "Done. Settings and hotkeys: top-bar menu > Preferences…"
