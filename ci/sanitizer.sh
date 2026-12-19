#!/bin/bash
# Sanitizer legs. Nightly only (`-Z sanitizer`, and `-Zbuild-std` for memory/thread).
#
# Usage:
#   ci/sanitizer.sh                                  # address, on x86_64-unknown-linux-gnu
#   ci/sanitizer.sh x86_64-unknown-linux-gnu thread  # one target, one or more sanitizers
set -eu

TARGET="${1:-x86_64-unknown-linux-gnu}"
SANITIZERS="${2:-address}"

export ASAN_OPTIONS="detect_odr_violation=0 detect_leaks=0"

for san in $SANITIZERS; do
  echo "=== sanitizer: ${san} on ${TARGET} ==="
  case "$san" in
    memory | thread)
      RUSTFLAGS="-Z sanitizer=${san}" \
        cargo -Zbuild-std test -p tidecurl-utils --lib --tests --target "$TARGET" --all-features
      RUSTFLAGS="-Z sanitizer=${san}" \
        cargo -Zbuild-std test -p tidecurl-transport --lib --tests --target "$TARGET" --all-features
      RUSTFLAGS="-Z sanitizer=${san}" \
        cargo -Zbuild-std test -p tidecurl --lib --tests --target "$TARGET" --all-features
      ;;
    *)
      RUSTFLAGS="-Z sanitizer=${san}" \
        cargo test -p tidecurl-utils --lib --tests --target "$TARGET" --all-features
      RUSTFLAGS="-Z sanitizer=${san}" \
        cargo test -p tidecurl-transport --lib --tests --target "$TARGET" --all-features
      RUSTFLAGS="-Z sanitizer=${san}" \
        cargo test -p tidecurl --lib --tests --target "$TARGET" --all-features
      ;;
  esac
done
