#!/usr/bin/env bash
# Regenerate THIRD-PARTY-NOTICES.txt — the attribution for third-party code
# (incl. the PdfCraft engine and the vendored lopdf/vello crates) compiled into
# pdf0's binaries. One-time: cargo install cargo-about --features cli
set -euo pipefail
cd "$(dirname "$0")/.."
cargo about generate about.hbs -o THIRD-PARTY-NOTICES.txt
echo "wrote THIRD-PARTY-NOTICES.txt ($(grep -c '  \* ' THIRD-PARTY-NOTICES.txt) crates)"
