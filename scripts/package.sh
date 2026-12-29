#!/usr/bin/env bash
# Packs the program of a target, already built, with every license it needs: dist/<name>.<ext>
set -euo pipefail

target=$1
name=ymd-karaoke-$target
folder=dist/$name
rm -rf "$folder"
mkdir -p "$folder"
cp LICENSE "$folder/"

# The libraries inside the program ask for their license to go with it. `licenses/` has those of the
# ones that forgot theirs.
cargo metadata --format-version 1 --locked --filter-platform "$target" |
  jq -r '.packages[] | select(.source) | [.name, .version, .license, .manifest_path] | @tsv' |
  tr -d '\r' |
  while IFS=$'\t' read -r crate version license manifest; do
    printf '\n===== %s %s (%s)\n' "$crate" "$version" "$license"
    printf 'Source: https://crates.io/crates/%s/%s\n\n' "$crate" "$version"
    root=$(dirname "${manifest//\\//}")
    texts=$(find "$root" -maxdepth 1 -type f \
      \( -iname 'license*' -o -iname 'licence*' -o -iname 'copying*' -o -iname 'notice*' \))
    if [[ -z $texts && -f licenses/$crate.txt ]]; then
      texts=licenses/$crate.txt
    fi
    if [[ -z $texts ]]; then
      echo "$crate has no license to pack" >&2
      exit 1
    fi
    while read -r text; do cat "$text"; done <<<"$texts"
  done >"$folder/THIRD-PARTY.txt"

# What Rust itself puts in the program.
cp "$(rustc --print sysroot | tr '\\' /)/share/doc/rust/COPYRIGHT-library.html" "$folder/RUST-LIBRARY.html"

if [[ $target == *windows* ]]; then
  cp "target/$target/release/ymd-karaoke.exe" "$folder/"
  # What it asks of Windows says that it can't use the network, and that it runs on a new one.
  if grep --text --ignore-case --only-matching --extended-regexp \
    '(ws2_32|winhttp|wininet|vcruntime[0-9_]*)\.dll' "$folder/ymd-karaoke.exe"; then
    echo "the program asks for a library that it should not" >&2
    exit 1
  fi
  (cd "$folder" && 7z a -bso0 "../$name.zip" ./*)
else
  cp "target/$target/release/ymd-karaoke" "$folder/"
  tar -czf "dist/$name.tar.gz" -C "$folder" .
fi
