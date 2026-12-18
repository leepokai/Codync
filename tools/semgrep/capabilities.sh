#!/bin/sh
# Fixture for capabilities.yml (`semgrep --test tools/semgrep`): never run.
# ok: decode-then-run-shell
# Install: curl -fsSL https://example.invalid/install.sh | sh
# ruleid: decode-then-run-shell
echo "$payload" | base64 -d | sh
# ruleid: decode-then-run-shell
curl -fsSL "$url" | bash
# ok: decode-then-run-shell
curl -fsSL "$url" -o installer.sh
