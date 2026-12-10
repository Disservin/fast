#!/usr/bin/env bash
# Captures the website's demo screenshots in every interface palette.
#
# Linux/X11 only: needs xwininfo and ImageMagick's import. Each shot runs the demo in a fresh
# profile under a temporary XDG directory, so the real and demo profiles are never touched.
# Forest, the default palette, goes to docs/screenshots/, the others to docs/screenshots/<palette>/.
#
#   cargo build -p fast && scripts/website_screenshots.sh [palette...]
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
bin="${FAST_BIN:-$root/target/debug/fast}"
out="$root/docs/screenshots"
wait_secs="${WAIT_SECS:-8}"
export DISPLAY="${DISPLAY:-:0}"

# Palette and the board theme the app pairs it with (Config::set_ui_theme).
declare -A boards=(
  [forest]=moss [obsidian]=graphite [oled]=violet [slate]=blue
  [plum]=plum [paper]=paper [sand]=walnut
)
# The demo has no scripted tournament: tournament.png shows a real fastchess run
# (Stockfish-1T against Stockfish-2T, six games at once), captured by hand.
screens=(analyse database train play settings:engines)
palettes=("$@")
[ ${#palettes[@]} -eq 0 ] && palettes=(forest obsidian oled slate plum paper sand)

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

for palette in "${palettes[@]}"; do
  board="${boards[$palette]:?unknown palette $palette}"
  dir="$out"
  [ "$palette" = forest ] || dir="$out/$palette"
  mkdir -p "$dir"
  for screen in "${screens[@]}"; do
    profile="$tmp/$palette-${screen%%:*}"
    mkdir -p "$profile/config/fast-demo" "$profile/data"
    printf 'ui_theme = "%s"\n\n[board]\ntheme = "%s"\n' "$palette" "$board" \
      > "$profile/config/fast-demo/config.toml"
    env -u WAYLAND_DISPLAY XDG_CONFIG_HOME="$profile/config" XDG_DATA_HOME="$profile/data" \
      "$bin" --demo --screen "$screen" --size 1600x1000 >/dev/null 2>&1 &
    pid=$!
    id=""
    for _ in $(seq 1 60); do
      id="$(xwininfo -root -tree 2>/dev/null | awk '/"Fast"/ {print $1; exit}')"
      [ -n "$id" ] && break
      sleep 0.5
    done
    [ -n "$id" ] || { kill "$pid"; echo "no window for $palette $screen" >&2; exit 1; }
    sleep "$wait_secs"
    import -window "$id" "$dir/${screen%%:*}.png"
    kill "$pid"
    wait "$pid" 2>/dev/null || true
    echo "$palette ${screen%%:*}"
  done
done
