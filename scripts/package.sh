#!/usr/bin/env bash
# Build distributable packages of the game.
#
#   scripts/package.sh linux                 Linux x86_64   -> build/dist/*.tar.gz
#   scripts/package.sh windows               Windows x86_64 -> build/dist/*.zip
#   scripts/package.sh macos                 macOS universal (.app in a .zip)
#   scripts/package.sh web                   Web (HTML5)    -> build/dist/*-web.zip
#   scripts/package.sh linux windows         several targets in one run
#   scripts/package.sh all                   linux windows macos web
#
# Options:
#   --install-godot   download Godot and its export templates if missing
#   --debug           debug build of the Rust library and a debug export
#   --no-test         skip `cargo test --workspace`
#
# Godot is taken from $GODOT, then `godot` on PATH, then ~/.local/bin/godot.
# Export presets live in game/export_presets.cfg. Details: docs/packaging.md.
set -euo pipefail

GODOT_VERSION="4.8-stable"   # keep in sync with dev-build.sh and .github/workflows/*.yml
CRATE="repr_godot"           # Rust library name (crates/repr-godot)
APP="repr-comdr"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

step() { printf '\n\033[1;36m==> %s\033[0m\n' "$*"; }
die() { printf '\033[1;31mERROR: %s\033[0m\n' "$*" >&2; exit 1; }
need() { command -v "$1" >/dev/null || die "$1 not found. $2"; }

INSTALL=0 PROFILE=release TEST=1 TARGETS=()
for arg in "$@"; do
  case "$arg" in
    --install-godot) INSTALL=1 ;;
    --debug) PROFILE=debug ;;
    --no-test) TEST=0 ;;
    all) TARGETS+=(linux windows macos web) ;;
    linux|windows|macos|web) TARGETS+=("$arg") ;;
    -h|--help) sed -n '2,17p' "$0"; exit 0 ;;
    *) die "unknown argument: $arg (see --help)" ;;
  esac
done
(( ${#TARGETS[@]} )) || { sed -n '2,17p' "$0"; exit 2; }

case "$(uname -s)" in
  Linux) HOST=linux ;;
  Darwin) HOST=macos ;;
  MINGW*|MSYS*|CYGWIN*) HOST=windows ;;
  *) die "unsupported host $(uname -s)" ;;
esac

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
REV="$(git rev-parse --short HEAD 2>/dev/null || echo nogit)"
OUT="$ROOT/build"
DIST="$OUT/dist"
CARGO_FLAGS=(); [[ $PROFILE == release ]] && CARGO_FLAGS=(--release)

# ---------------------------------------------------------------- Godot ----

templates_dir() {
  local base
  case "$HOST" in
    linux) base="${XDG_DATA_HOME:-$HOME/.local/share}/godot" ;;
    macos) base="$HOME/Library/Application Support/Godot" ;;
    windows) base="$(cygpath -u "$APPDATA")/Godot" ;;
  esac
  echo "$base/export_templates/${GODOT_VERSION/-/.}"
}

download() {  # download <file> <dir>: fetch a release file and verify SHA-512
  local base="https://github.com/godotengine/godot/releases/download/${GODOT_VERSION}"
  curl -fSL --progress-bar -o "$2/$1" "$base/$1"
  curl -fsSL -o "$2/SHA512-SUMS.txt" "$base/SHA512-SUMS.txt"
  local sum="sha512sum"; command -v sha512sum >/dev/null || sum="shasum -a 512"
  (cd "$2" && grep " $1\$" SHA512-SUMS.txt | $sum -c -) || die "checksum mismatch for $1"
}

install_godot() {
  local tmp file dest="$HOME/.local/opt/godot"
  tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' RETURN
  case "$HOST" in
    linux) file="Godot_v${GODOT_VERSION}_linux.x86_64" ;;
    macos)  # since 4.8 there is one editor per architecture
      file="Godot_v${GODOT_VERSION}_macos.$(uname -m)" ;;
    *) die "install Godot ${GODOT_VERSION} manually and set GODOT=/path/to/godot" ;;
  esac
  step "Downloading Godot ${GODOT_VERSION} into $dest"
  download "$file.zip" "$tmp"
  mkdir -p "$dest" "$HOME/.local/bin"
  unzip -qo "$tmp/$file.zip" -d "$dest"
  if [[ $HOST == macos ]]; then
    printf '#!/bin/sh\nexec "%s" "$@"\n' "$dest/Godot.app/Contents/MacOS/Godot" >"$HOME/.local/bin/godot"
    chmod +x "$HOME/.local/bin/godot"
  else
    ln -sf "$dest/$file" "$HOME/.local/bin/godot"
  fi
}

install_templates() {
  local tmp dir
  dir="$(templates_dir)"
  tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' RETURN
  step "Downloading export templates (~1 GB) into $dir"
  download "Godot_v${GODOT_VERSION}_export_templates.tpz" "$tmp"
  unzip -q "$tmp/Godot_v${GODOT_VERSION}_export_templates.tpz" -d "$tmp"
  mkdir -p "$dir"
  cp -R "$tmp/templates/." "$dir/"
}

find_godot() {
  if [[ -n "${GODOT:-}" ]]; then echo "$GODOT"; return; fi
  if command -v godot >/dev/null; then command -v godot; return; fi
  if [[ -x "$HOME/.local/bin/godot" ]]; then echo "$HOME/.local/bin/godot"; return; fi
  return 1
}

GODOT_BIN="$(find_godot)" || {
  (( INSTALL )) || die "Godot not found. Run with --install-godot or set GODOT=/path/to/godot"
  install_godot; GODOT_BIN="$HOME/.local/bin/godot"
}
GODOT_HAVE="$("$GODOT_BIN" --version | head -1)"
[[ $GODOT_HAVE == "${GODOT_VERSION/-/.}"* ]] ||
  echo "WARNING: Godot $GODOT_HAVE, packaging is tested with ${GODOT_VERSION}." >&2
TPL="$(templates_dir)"
# Templates must match the running Godot exactly (e.g. 4.8.stable).
TPL="${TPL%/*}/$(sed -E 's/^([0-9]+(\.[0-9]+)+\.[a-z]+[0-9]*).*/\1/' <<<"$GODOT_HAVE")"
if [[ ! -f "$TPL/version.txt" ]]; then
  (( INSTALL )) || die "export templates missing in $TPL. Run with --install-godot."
  install_templates
fi
echo "Godot: $GODOT_BIN ($GODOT_HAVE), templates: $TPL"

# ------------------------------------------------------- Rust libraries ----
# Each build leaves the library where game/repr_comdr.gdextension expects it,
# so the Godot export picks it up and copies it into the package.

lib_dir() { echo "$ROOT/target/$PROFILE"; }

build_linux() {
  [[ $HOST == linux ]] || die "linux packages are built on Linux"
  cargo build -p repr-godot "${CARGO_FLAGS[@]}"
}

build_windows() {
  if [[ $HOST == windows ]]; then
    cargo build -p repr-godot "${CARGO_FLAGS[@]}"
    return
  fi
  # Cross build with MinGW (Debian/Ubuntu: apt install gcc-mingw-w64-x86-64).
  local t=x86_64-pc-windows-gnu
  need x86_64-w64-mingw32-gcc "Install MinGW-w64 (apt install gcc-mingw-w64-x86-64)."
  rustup target add "$t" >/dev/null
  CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
    cargo build -p repr-godot "${CARGO_FLAGS[@]}" --target "$t"
  mkdir -p "$(lib_dir)"
  cp "target/$t/$PROFILE/$CRATE.dll" "$(lib_dir)/$CRATE.dll"
}

build_macos() {
  local dylib="lib$CRATE.dylib" a b
  mkdir -p "$(lib_dir)"
  if [[ -n "${MACOS_DYLIB:-}" ]]; then          # prebuilt, e.g. from CI
    cp "$MACOS_DYLIB" "$(lib_dir)/$dylib"
  elif [[ $HOST == macos ]]; then              # universal: Apple Silicon + Intel
    rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
    for a in aarch64-apple-darwin x86_64-apple-darwin; do
      cargo build -p repr-godot "${CARGO_FLAGS[@]}" --target "$a"
    done
    lipo -create -output "$(lib_dir)/$dylib" \
      "target/aarch64-apple-darwin/$PROFILE/$dylib" "target/x86_64-apple-darwin/$PROFILE/$dylib"
  elif command -v cargo-zigbuild >/dev/null; then  # experimental cross build
    b=universal2-apple-darwin
    rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
    cargo zigbuild -p repr-godot "${CARGO_FLAGS[@]}" --target "$b"
    cp "target/$b/$PROFILE/$dylib" "$(lib_dir)/$dylib"
  else
    die "the macOS library needs a Mac, MACOS_DYLIB=/path/to/$dylib, or cargo-zigbuild.
       Easiest: run the 'Package' workflow on GitHub (docs/packaging.md)."
  fi
}

# godot-core 0.5.6 does not compile for 32 bit: it lays its view of a Variant
# out with 8 byte alignment, while godot-ffi gives Opaque types 4 there. The
# size and the offsets are the same, so only the alignment is relaxed, in a
# copy used for this build alone. Drop this once a fixed release is out.
patch_godot_core() {
  local src dst="$ROOT/target/web-patch/godot-core" file
  src="$(cargo metadata --format-version 1 --locked |
    sed -n 's/.*"manifest_path":"\([^"]*godot-core-[0-9.]*\)\/Cargo.toml".*/\1/p')"
  [[ -d "$src" ]] || die "godot-core sources not found"
  rm -rf "$dst"; mkdir -p "${dst%/*}"; cp -R "$src" "$dst"; chmod -R u+w "$dst"
  file="$dst/src/builtin/variant/rust_variant.rs"
  sed -i -e 's/^#\[repr(C, align(8))\]$/#[repr(C, align(4))]/' \
    -e 's/align_of::<RustVariant>() == 8/align_of::<RustVariant>() == 4/' "$file"
  [[ $(grep -c 'align(4)\|RustVariant>() == 4)' "$file") == 2 ]] ||
    die "godot-core changed: check patch_godot_core in scripts/package.sh"
}

build_web() {
  # Experimental in godot-rust: nightly Rust, Emscripten, single-threaded build
  # (the Web preset has thread support off, so no special server headers needed).
  need emcc "Install emsdk 3.1.74 and source emsdk_env.sh (docs/packaging.md)."
  rustup toolchain install nightly --profile minimal -c rust-src -t wasm32-unknown-emscripten >/dev/null
  patch_godot_core
  cp Cargo.lock target/web-patch/Cargo.lock    # the patch changes it: put it back
  local ok=0
  # Panics abort: unwinding would need Wasm exceptions, which Godot's web
  # template does not provide, and godot-rust cannot catch them there anyway.
  CARGO_PROFILE_RELEASE_PANIC=abort CARGO_PROFILE_DEV_PANIC=abort \
  GODOT4_BIN="$GODOT_BIN" RUSTFLAGS="-C link-args=-sSIDE_MODULE=2 -C llvm-args=-enable-emscripten-cxx-exceptions=0 \
-Z default-visibility=hidden -Z link-native-libraries=no" \
    cargo +nightly build -p repr-godot "${CARGO_FLAGS[@]}" --no-default-features --features web \
      --config "patch.crates-io.godot-core.path='$ROOT/target/web-patch/godot-core'" \
      -Zbuild-std=std,panic_abort --target wasm32-unknown-emscripten && ok=1
  cp target/web-patch/Cargo.lock Cargo.lock
  (( ok )) || die "the web library does not build"
}

# --------------------------------------------------------------- Export ----

PRESET_linux="Linux" PRESET_windows="Windows" PRESET_macos="macOS" PRESET_web="Web"
FILE_linux="$APP.x86_64" FILE_windows="$APP.exe" FILE_macos="$APP.zip" FILE_web="index.html"

godot_export() {  # godot_export <target>
  local preset="PRESET_$1" file="FILE_$1" dir="$OUT/$1" log
  rm -rf "$dir"; mkdir -p "$dir"
  log="$dir/../export-$1.log"
  # Like dev-build.sh: the headless editor may segfault on shutdown after
  # finishing its work (docs/architecture.md), so judge by the output file.
  "$GODOT_BIN" --headless --path game "--export-$PROFILE" "${!preset}" "$dir/${!file}" >"$log" 2>&1 ||
    echo "godot exited with $? (see $log)"
  [[ -s "$dir/${!file}" ]] || { tail -30 "$log" >&2; die "export $1 failed, log: $log"; }
  if grep -E 'ERROR|SCRIPT ERROR' "$log" | grep -v -i 'segfault\|signal 11' >&2; then
    echo "WARNING: errors in the export log above ($log)" >&2
  fi
}

# The page (game/web/shell.html) downloads packed files and shows the progress,
# so it needs their sizes. The plain files stay for browsers that cannot unpack.
pack_web() {
  local dir="$OUT/web" f sizes=""
  for f in index.wasm index.side.wasm "$CRATE.wasm" index.pck; do
    gzip -9nc "$dir/$f" >"$dir/$f.gz"
    sizes+="\"$f\": [$(wc -c <"$dir/$f" | tr -d ' '), $(wc -c <"$dir/$f.gz" | tr -d ' ')], "
  done
  sed "s|/\*DOWNLOADS\*/|${sizes%, }|" "$dir/index.html" >"$dir/index.html.new"
  mv "$dir/index.html.new" "$dir/index.html"
  grep -q 'DOWNLOADS = {"index.wasm": \[' "$dir/index.html" || die "sizes missing in index.html"
}

package() {  # package <target>: add docs, archive into build/dist
  local dir="$OUT/$1" name="$APP-$VERSION-$1"
  [[ $PROFILE == debug ]] && name+="-debug"
  mkdir -p "$DIST"
  cp LICENSE THIRD_PARTY.md "$dir/"
  printf '%s %s (%s), built %s\n' "$APP" "$VERSION" "$REV" "$(date -u +%F)" >"$dir/VERSION.txt"
  if [[ $1 != web ]]; then  # where the game looks for .crt files
    mkdir -p "$dir/cartridges"
    cp game/cartridges/README.txt "$dir/cartridges/"
  fi
  rm -f "$DIST/$name".*
  case "$1" in
    linux)
      chmod +x "$dir/$APP.x86_64"
      tar -C "$OUT" -czf "$DIST/$name.tar.gz" --transform "s|^linux|$name|" linux ;;
    macos)  # Godot already produced a .zip with the .app; add the docs to it
      mv "$dir/$APP.zip" "$DIST/$name.zip"
      (cd "$dir" && zip -qr "$DIST/$name.zip" LICENSE THIRD_PARTY.md VERSION.txt cartridges) ;;
    *)
      (cd "$OUT" && rm -rf "$name" && cp -R "$1" "$name" && zip -qr "$DIST/$name.zip" "$name" && rm -rf "$name") ;;
  esac
  echo "-> $(ls "$DIST/$name".*)"
}

# ----------------------------------------------------------------- Main ----

if (( TEST )); then
  step "cargo test --workspace"
  cargo test --workspace
fi

# The editor (used for the export) is a debug build and loads the debug library.
step "cargo build -p repr-godot (for the editor)"
cargo build -p repr-godot

step "Godot import (registers the extension)"
"$GODOT_BIN" --headless --path game --import >/dev/null 2>&1 || echo "import exited with $? (known shutdown crash)"
grep -q "repr_comdr.gdextension" game/.godot/extension_list.cfg || die "extension not registered"

for t in "${TARGETS[@]}"; do
  step "[$t] Rust library ($PROFILE)"
  "build_$t"
  step "[$t] Godot export"
  godot_export "$t"
  [[ $t != web ]] || pack_web
  package "$t"
done

step "Done"
ls -lh "$DIST"
