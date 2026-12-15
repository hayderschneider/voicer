#!/usr/bin/env bash
# Regression tests for setup.sh using mocks only: no network, packages, sudo, services or the
# real home directory. setup.sh runs from a temp copy with a PATH that holds only mocks and a
# short list of coreutils, so it cannot reach the host's dnf, gsettings, systemctl or curl.
# Usage: bash tests/setup-installer.sh
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
BASH_BIN=$(command -v bash)
if (( EUID == 0 )); then echo "run as a normal user (setup.sh refuses root)"; exit 1; fi
TMP=$(mktemp -d); trap 'rm -rf "$TMP"' EXIT
pass=0; fail=0
ok()  { pass=$((pass+1)); printf 'ok   %s\n' "$1"; }
bad() { fail=$((fail+1)); printf 'FAIL %s\n' "$1"; [ -z "${2:-}" ] || printf '%s\n' "$2" | sed 's/^/       /'; }
check() { # name, command...
  local n=$1; shift; if "$@"; then ok "$n"; else bad "$n"; fi
}

# ---- fixtures: small stand-ins with their own pins, written over the pins in the sandbox copy
GOOD_W="whisper-good"; GOOD_V="vad-good"
sha() { printf '%s' "$1" | sha256sum | cut -d' ' -f1; }
W_SHA=$(sha "$GOOD_W"); W_LEN=${#GOOD_W}; V_SHA=$(sha "$GOOD_V")

mksandbox() { # -> sets SB; fresh repo copy, home and mock bin
  SB=$(mktemp -d -p "$TMP"); mkdir -p "$SB/repo" "$SB/home" "$SB/bin" "$SB/log"
  sed -e "s/^WHISPER_BYTES=.*/WHISPER_BYTES=$W_LEN/" -e "s/^WHISPER_SHA=.*/WHISPER_SHA=$W_SHA/" \
      -e "s/^VAD_SHA=.*/VAD_SHA=$V_SHA/" "$ROOT/setup.sh" > "$SB/repo/setup.sh"
  for t in dirname mkdir rm cat install wc sha256sum cut mv cp seq grep tr head env; do
    ln -s "$(command -v $t)" "$SB/bin/$t"
  done
  logger() { printf '#!%s\necho "%s $*" >> "$LOG/calls"\n%s\n' "$BASH_BIN" "$1" "$2"; }
  for t in sudo dnf apt-get pacman udevadm; do logger "$t" 'exit 0' | sed 's/\$\*/$*/' > "$SB/bin/$t"; done
  logger systemctl 'case "$*" in *restart*) [ -z "${MOCK_RESTART_FAIL:-}" ] || exit 1;; esac; exit 0' > "$SB/bin/systemctl"
  logger curl 'out=; while [ $# -gt 0 ]; do [ "$1" = -o ] && out=$2; shift; done
[ -z "${MOCK_CURL_FAIL:-}" ] || exit 22
case "$out" in *silero*) printf %s "${MOCK_VAD_BODY:-vad-good}" > "$out";; *) printf %s "${MOCK_W_BODY:-whisper-good}" > "$out";; esac' > "$SB/bin/curl"
  printf '#!%s\necho "$MOCK_RPM" | tr " " "\\n" | grep -qx -- "${@: -1}"\n' "$BASH_BIN" > "$SB/bin/rpm"
  printf '#!%s\n[ "$1" = --version ] && echo "cargo 1.90.0" && exit 0\nmkdir -p target/release && echo bin > target/release/voicer\n' "$BASH_BIN" > "$SB/bin/cargo"
  printf '#!%s\necho "rustc 1.90.0"\n' "$BASH_BIN" > "$SB/bin/rustc"
  for t in sudo dnf apt-get pacman udevadm systemctl curl rpm cargo rustc; do chmod +x "$SB/bin/$t"; done
  : > "$SB/log/calls"
}
runsetup() { # args... ; env: MOCK_*; sets OUT, RC
  OUT=$(cd "$SB/repo" && env -i PATH="$SB/bin" HOME="$SB/home" LOG="$SB/log" \
        MOCK_RPM="${MOCK_RPM:-}" MOCK_RESTART_FAIL="${MOCK_RESTART_FAIL:-}" MOCK_CURL_FAIL="${MOCK_CURL_FAIL:-}" \
        MOCK_W_BODY="${MOCK_W_BODY:-whisper-good}" MOCK_VAD_BODY="${MOCK_VAD_BODY:-vad-good}" \
        "$BASH_BIN" setup.sh --skip-parakeet "$@" 2>&1); RC=$?
}
MODELS() { echo "$SB/home/.local/share/voicer/models"; }
calls() { cat "$SB/log/calls"; }
seed() { mkdir -p "$(MODELS)"; printf %s "$GOOD_W" > "$(MODELS)/ggml-large-v3-turbo-q5_0.bin"; printf %s "$GOOD_V" > "$(MODELS)/ggml-silero-v5.1.2.bin"; }

# ---- 1. PipeWire detection (Fedora)
mksandbox; seed; MOCK_RPM="pipewire" runsetup
check "dnf: pipewire installed, no pulseaudio -> pipewire-alsa included" grep -q 'dnf install -y .*pipewire-alsa' "$SB/log/calls"
mksandbox; seed; MOCK_RPM="pipewire pulseaudio" runsetup
check "dnf: pulseaudio present -> no pipewire-alsa" bash -c "! grep -q pipewire '$SB/log/calls'"
mksandbox; seed; MOCK_RPM="pulseaudio" runsetup
check "dnf: PulseAudio-only -> no pipewire-alsa" bash -c "! grep -q pipewire '$SB/log/calls'"
mksandbox; seed; MOCK_RPM="" runsetup
check "dnf: no audio server packages -> no pipewire-alsa" bash -c "grep -q 'dnf install' '$SB/log/calls' && ! grep -q pipewire '$SB/log/calls'"
mksandbox; seed; MOCK_RPM="pipewire" runsetup --skip-packages
check "--skip-packages: no sudo, no package manager calls" bash -c "! grep -Eq '^(sudo|dnf|apt-get|pacman|udevadm)' '$SB/log/calls'"

# ---- 2. Model verification
mksandbox; seed; runsetup --skip-packages
check "existing verified models: kept, curl not called" bash -c "[ $RC = 0 ] && ! grep -q '^curl' '$SB/log/calls'"

mksandbox; seed; printf corrupt > "$(MODELS)/ggml-large-v3-turbo-q5_0.bin"; runsetup --skip-packages
check "existing corrupt whisper: fails, file untouched, no download, no service step" \
  bash -c "[ $RC != 0 ] && [ \"\$(cat '$(MODELS)/ggml-large-v3-turbo-q5_0.bin')\" = corrupt ] && ! grep -Eq '^(curl|systemctl)' '$SB/log/calls'"
check "existing corrupt whisper: message names the file and says it was not deleted" \
  bash -c "grep -q 'ggml-large-v3-turbo-q5_0.bin' <<<\"\$1\" && grep -q 'Not deleting' <<<\"\$1\"" _ "$OUT"

mksandbox; seed; printf '%s' "$(printf 'x%.0s' $(seq 1 "$W_LEN"))" > "$(MODELS)/ggml-large-v3-turbo-q5_0.bin"; runsetup --skip-packages
check "existing whisper with right size, wrong hash: fails" bash -c "[ $RC != 0 ] && grep -q 'checksum mismatch' <<<\"\$1\"" _ "$OUT"

mksandbox; seed; printf corrupt > "$(MODELS)/ggml-silero-v5.1.2.bin"; runsetup --skip-packages
check "existing corrupt VAD: fails, file untouched" \
  bash -c "[ $RC != 0 ] && [ \"\$(cat '$(MODELS)/ggml-silero-v5.1.2.bin')\" = corrupt ] && ! grep -q '^curl' '$SB/log/calls'"

mksandbox; runsetup --skip-packages
check "missing models: downloaded, verified, renamed, no .part left" \
  bash -c "[ $RC = 0 ] && [ -f '$(MODELS)/ggml-large-v3-turbo-q5_0.bin' ] && [ -f '$(MODELS)/ggml-silero-v5.1.2.bin' ] && ! ls '$(MODELS)'/*.part >/dev/null 2>&1"

mksandbox; MOCK_W_BODY="truncated" runsetup --skip-packages
check "bad download (whisper): fails, no final file, .part removed, no service step" \
  bash -c "[ $RC != 0 ] && [ ! -e '$(MODELS)/ggml-large-v3-turbo-q5_0.bin' ] && ! ls '$(MODELS)'/*.part >/dev/null 2>&1 && ! grep -q '^systemctl' '$SB/log/calls'"

mksandbox; seed; rm "$(MODELS)/ggml-silero-v5.1.2.bin"; MOCK_VAD_BODY="html error page" runsetup --skip-packages
check "bad download (VAD): fails, nothing kept" \
  bash -c "[ $RC != 0 ] && [ ! -e '$(MODELS)/ggml-silero-v5.1.2.bin' ] && ! ls '$(MODELS)'/*.part >/dev/null 2>&1"

mksandbox; MOCK_CURL_FAIL=1 runsetup --skip-packages
check "curl failure: fails, no final file or .part" \
  bash -c "[ $RC != 0 ] && ! ls '$(MODELS)'/ggml-* >/dev/null 2>&1"

mksandbox; seed; mkdir -p "$(MODELS)"; printf stale > "$(MODELS)/ggml-silero-v5.1.2.bin.part"; rm "$(MODELS)/ggml-silero-v5.1.2.bin"; runsetup --skip-packages
check "stale .part from an interrupted run is replaced, not accepted" \
  bash -c "[ $RC = 0 ] && [ \"\$(cat '$(MODELS)/ggml-silero-v5.1.2.bin')\" = vad-good ] && [ ! -e '$(MODELS)/ggml-silero-v5.1.2.bin.part' ]"

# ---- 3. Service restart reporting
mksandbox; seed; MOCK_RESTART_FAIL=1 runsetup --skip-packages
check "restart failure: journal guidance printed" bash -c "grep -q 'journalctl --user -u voicer.service' <<<\"\$1\"" _ "$OUT"
check "restart failure: no unconditional 'Done.'" bash -c "! grep -q '^==> Done' <<<\"\$1\"" _ "$OUT"
mksandbox; seed; runsetup --skip-packages
check "restart success: Done, no warning" bash -c "grep -q '^==> Done' <<<\"\$1\" && ! grep -q 'did not start' <<<\"\$1\"" _ "$OUT"

# ---- 4. model_ok directly, with the real sha256sum/wc
mo() { VOICER_SETUP_SOURCE_ONLY=1 bash -c 'f=$1; shift; a=("$@"); set --; source "$f"; model_ok "${a[@]}"' _ "$ROOT/setup.sh" "$@" 2>&1; }
f="$TMP/m"; printf %s "$GOOD_W" > "$f"
mo "$f" "$W_SHA" "$W_LEN" >/dev/null; check "model_ok: matching size and hash" test $? = 0
out=$(mo "$f" "$W_SHA" 999); check "model_ok: wrong size rejected" bash -c "grep -q 'wrong size' <<<\"\$1\"" _ "$out"
out=$(mo "$f" "$V_SHA" "$W_LEN"); check "model_ok: wrong hash rejected" bash -c "grep -q 'checksum mismatch' <<<\"\$1\"" _ "$out"
mo "$f" "$W_SHA" >/dev/null; check "model_ok: size optional (VAD pins hash only)" test $? = 0

# ---- 5. Pins match src/models.rs
rs=$ROOT/src/models.rs
pin_in() { grep -q "$1" "$ROOT/setup.sh" && grep -q "$2" "$rs"; }
check "whisper size pin matches src/models.rs" pin_in 574041195 574_041_195
check "whisper sha pin matches src/models.rs" pin_in 394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2 394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2
check "VAD sha pin matches src/models.rs" pin_in 29940d98d42b91fbd05ce489f3ecf7c72f0a42f027e4875919a28fb4c04ea2cf 29940d98d42b91fbd05ce489f3ecf7c72f0a42f027e4875919a28fb4c04ea2cf

printf '\n%d passed, %d failed\n' "$pass" "$fail"; [ "$fail" = 0 ]
