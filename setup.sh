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

# Default models, pinned to the sizes and SHA-256 in src/models.rs (keep the two in step).
# The app pins no size for the tiny Silero VAD, so only its hash is checked here too.
WHISPER_FILE=ggml-large-v3-turbo-q5_0.bin
WHISPER_BYTES=574041195
WHISPER_SHA=394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2
VAD_FILE=ggml-silero-v5.1.2.bin
VAD_SHA=29940d98d42b91fbd05ce489f3ecf7c72f0a42f027e4875919a28fb4c04ea2cf

# model_ok FILE SHA [BYTES]: 0 if FILE matches the pinned hash (and size, when given).
# Prints why not on stderr.
model_ok() {
  local f=$1 sha=$2 bytes=${3:-} len got
  if [ -n "$bytes" ]; then
    len=$(wc -c < "$f") || return 1
    if [ "$len" != "$bytes" ]; then
      echo "wrong size ($len bytes, expected $bytes)" >&2; return 1
    fi
  fi
  got=$(sha256sum "$f" | cut -d' ' -f1) || return 1
  if [ "$got" != "$sha" ]; then
    echo "checksum mismatch: the file is damaged or was replaced" >&2; return 1
  fi
}

# fetch_model URL DIR FILE SHA [BYTES]: keep a verified existing file, else download to
# FILE.part, verify it, and only then give it its real name. An existing file that fails its
# check is left untouched and the install stops: it may be the user's own data.
fetch_model() {
  local url=$1 dir=$2 file=$3 sha=$4 bytes=${5:-} dest part
  dest="$dir/$file"; part="$dest.part"
  if [ -e "$dest" ]; then
    if model_ok "$dest" "$sha" "$bytes"; then echo "have $file (verified)"; return 0; fi
    echo "error: existing $dest does not match the pinned model." >&2
    echo "       Not deleting it. Move or remove it, then run setup.sh again to download a verified copy." >&2
    return 1
  fi
  rm -f "$part"
  if ! curl -q --proto =https -fsSL --retry 3 --connect-timeout 20 \
       --speed-limit 1024 --speed-time 30 -o "$part" "$url/$file"; then
    rm -f "$part"
    echo "error: download of $file failed ($url/$file). Check the network and run setup.sh again." >&2
    return 1
  fi
  if ! model_ok "$part" "$sha" "$bytes"; then
    rm -f "$part"
    echo "error: downloaded $file failed verification; it was discarded. Run setup.sh again." >&2
    return 1
  fi
  mv "$part" "$dest"
  echo "downloaded $file (verified)"
}

# Fedora only: the ALSA "default" device voicer records through exists on a PipeWire system
# only with pipewire-alsa. Detect PipeWire conservatively (installed, and PulseAudio is not)
# so PulseAudio-only systems are not switched to PipeWire.
pipewire_needs_alsa() {
  rpm -q --quiet pipewire 2>/dev/null && ! rpm -q --quiet pulseaudio 2>/dev/null
}

# Test hook: load the functions above without running the installer.
[ "${VOICER_SETUP_SOURCE_ONLY:-}" = 1 ] && return 0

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
    pipewire_needs_alsa && pkgs+=(pipewire-alsa)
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
step "Checking models (downloading any that are missing)"
MODELS="${XDG_DATA_HOME:-$HOME/.local/share}/voicer/models"
mkdir -p "$MODELS"
# The default model; another one chosen in the preferences is downloaded when selected.
fetch_model https://huggingface.co/ggerganov/whisper.cpp/resolve/main "$MODELS" "$WHISPER_FILE" "$WHISPER_SHA" "$WHISPER_BYTES"
fetch_model https://huggingface.co/ggml-org/whisper-vad/resolve/main "$MODELS" "$VAD_FILE" "$VAD_SHA"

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
SERVICE_OK=1
if ! systemctl --user restart voicer.service; then
  SERVICE_OK=0
  echo "warning: voicer.service did not start." >&2
  echo "         See why: journalctl --user -u voicer.service -n 50 --no-pager" >&2
  echo "         Status:  systemctl --user status voicer.service" >&2
  echo "         It is enabled; after fixing the cause: systemctl --user restart voicer.service" >&2
fi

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

if [ "$SERVICE_OK" = 1 ]; then
  step "Done. Settings and hotkeys: top-bar menu > Preferences…"
else
  step "Installed, but voicer.service is not running (see the warning above). Settings: top-bar menu > Preferences…"
fi
