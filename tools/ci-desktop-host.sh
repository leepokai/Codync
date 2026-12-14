#!/bin/sh
# The host a CI desktop sandbox runs (desktop-e2e.yml; rust-cache.yml warms its cache), left in
# apps/desktop/build/native/codync-host.
set -eu
cd "$(dirname "$0")/.."
if [ "$(uname)" = Darwin ]; then
    node apps/desktop/tools/native-host.mjs dev
else
    # The Linux app uses an installed host, so native-host.mjs builds nothing there; this is `npm run dev`'s build.
    (cd host && CODYNC_ENV=dev cargo build)
    mkdir -p apps/desktop/build/native
    cp host/target/debug/codync-host apps/desktop/build/native/
fi
