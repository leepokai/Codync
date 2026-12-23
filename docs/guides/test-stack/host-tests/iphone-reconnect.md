---
description: Read before you run or change iphone_reconnect_e2e.rs, the iPhone's catch-up after a host restart.
---
# The iPhone reconnect test

`tests/iphone_reconnect_e2e.rs` drives the iPhone's own store and channel (`HostRestartCatchUpTests.swift` in `apps/ios/Kit`, run with `tools/xcodebuild.sh` on a simulator) through `private-relay/` against a host it restarts, with 30 chats and five days of history, and checks the phone stays on the relay, its catch-up after each restart holds only what is new, and no relayed device link overflows. It needs macOS, Xcode and Node, so it runs in CI on the release pull request into `main` and every night ([phones in CI](../phones-in-ci.md)), or when asked, after `npm ci` in `private-relay`: `CODYNC_IOS_SIMULATOR=<udid> cargo test --test iphone_reconnect_e2e -- --ignored`. The phone's test is built before the host makes its pairing link, which lasts ten minutes: on CI's Mac the build alone can take longer, and while it was part of the wait for the phone, the wait timed out (runs 51076625888 and 51155249074, December 2026).
