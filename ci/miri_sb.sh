#!/bin/bash
set -euo pipefail

# Miri under Stacked Borrows, on one target.
#
# Usage: ci/miri_sb.sh <TARGET>

if [ -z "${1:-}" ]; then
  echo "Error: TARGET is not provided" >&2
  exit 1
fi

TARGET="$1"

rustup toolchain install nightly --profile minimal --component miri --component rust-src
rustup override set nightly
cargo miri setup

MIRIFLAGS="-Zmiri-strict-provenance -Zmiri-disable-isolation" \
  cargo miri test -p tidecurl-utils --target "$TARGET" --all-features
MIRIFLAGS="-Zmiri-strict-provenance -Zmiri-disable-isolation -Zmiri-symbolic-alignment-check" \
  cargo miri test -p tidecurl-utils --target "$TARGET" --no-default-features

# `tidecurl-transport` uses `#![forbid(unsafe_code)]`, and its optional HTTP/TLS drivers
# (`reqwest`, `ureq`, `rustls`/`aws-lc-sys`, OS sockets) pull C/assembly FFI that cannot run under
# Miri. Run Miri on `tidecurl-utils` and the pure-Rust utility features of `tidecurl`.
MIRIFLAGS="-Zmiri-strict-provenance -Zmiri-disable-isolation" \
  cargo miri test -p tidecurl --target "$TARGET" --no-default-features --features std,serde,strict-serde,jiff,uri,hex,base64
