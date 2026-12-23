#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
case "$(uname -s)" in
  Linux) platform=linux ;;
  Darwin) platform=macos ;;
  *) echo "Use Winc plugin pack on Windows" >&2; exit 1 ;;
esac
cargo build --release --locked
stage="$(mktemp -d)"
trap 'rm -rf -- "$stage"' EXIT
cp plugins/ling/{README.md,LICENSE,php.json} "$stage/"
install -m 755 target/release/winc-link "$stage/winc-link"
jq --arg os "$platform" '
  .platforms = [$os] |
  .contributes.commands |= map(select(.id != "tree")) |
  .contributes.keybindings |= map(
    if .command == "luoyou.ling.tree" then
      .command = "copyRelativePath" | del(.platforms)
    else . end
  ) |
  walk(if type == "string" and . == "${plugin:dir}/winc-link.exe"
       then "${plugin:dir}/winc-link" else . end)
' plugins/ling/plugin.json > "$stage/plugin.json"
version="$(jq -r .version "$stage/plugin.json")"
test "$("$stage/winc-link" --version)" = "$version"
mkdir -p dist
archive="$PWD/dist/luoyou.ling-$version-$platform-$(uname -m).zip"
(cd "$stage" && zip -X -q "$archive" LICENSE README.md php.json plugin.json winc-link)
echo "$archive"
