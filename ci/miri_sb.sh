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

MIRIFLAGS="-Zmiri-strict-provenance -Zmiri-disable-isolation" \
  cargo miri test -p tidecurl --target "$TARGET" --all-features
