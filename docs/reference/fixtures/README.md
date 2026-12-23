# Shared fixtures

[ui-story.json](ui-story.json) is the desktop demo's made-up story (`apps/desktop/src/renderer/demo/`) as its two hosts say and answer it: each one's `hello`, its events, and the answer to every read a phone makes. The phones' [UI screenshots](../../guides/ui-screenshots.md) are drawn from it, so every app is pictured on the same data. `node tools/ui-story.mjs` in `apps/desktop` writes it; `npm test` there fails while it is behind the story.

## Cryptographic vectors

[remote-relay-vectors.json](remote-relay-vectors.json) contains deterministic vectors for host/device keys, the X-Wing handshake (v2), frame encryption, chunking, SAS, pairing offers, mailbox, request signatures, claims, signed ACL and sealed push. X-Wing private keys are 32-byte seeds and each encapsulation's randomness is given (64 bytes: ML-KEM's 32, then the X25519 ephemeral's 32), so implementations that can encapsulate deterministically (host, Android, desktop, cloud) match byte for byte and CryptoKit, which can't, checks decapsulation and everything derived from it.

The private values are fixed **test seeds**, not live credentials. Changing these bytes changes the common contract checked by Rust, Swift and TypeScript.

[remote-relay-vectors.py](remote-relay-vectors.py) prints the JSON to stdout and requires Python 3 plus `cryptography` and `kyber-py` (an ML-KEM-768 written apart from every app's library, so the vectors check them rather than echo one of them). It builds X-Wing from those and asserts the X-Wing draft's first test vector before printing. To compare without overwriting the checked-in fixture, from the repository root:

```sh
python3 -m venv /tmp/codync-vectors && /tmp/codync-vectors/bin/pip install cryptography kyber-py
/tmp/codync-vectors/bin/python docs/reference/fixtures/remote-relay-vectors.py > /tmp/codync-relay-vectors.json
cmp docs/reference/fixtures/remote-relay-vectors.json /tmp/codync-relay-vectors.json
```

Consumers:

- `host/src/remote/crypto.rs` (`include_str!`)
- `apps/ios/Kit/Tests/CodyncKitTests/RelayVectorsTests.swift`
- `apps/android/core/src/test/kotlin/com/codync/android/core/RelayVectorsTest.kt` (path from `core/build.gradle.kts`), and the instrumented `PushTest`, `LocalStoreTest` (asset)
- `apps/desktop/src/main/channel/crypto.test.ts`
- `cloud/test/vectors.test.ts` and `cloud/test/relay.test.ts`
- `private-relay/test/` (`harness.ts`, `vectors.test.ts`, `relay.test.ts`)

When moving or changing a fixture, update those paths and the cloud, Android (`android.yml`) and host CI path filters (iOS Kit's `kit.yml` has none: it runs on every release pull request). Run the affected vector tests; a Markdown link check alone cannot validate executable imports. [Protocol reference](../remote-relay.md).

## Bare web addresses

[bare-links.json](bare-links.json) lists replies' inline Markdown with the links each client's renderer must make of
their bare `http(s)` addresses, as `[label, url]` ([chat messages](../../features/chat-messages.md#bare-web-addresses)).
Consumers: `apps/desktop/src/renderer/views/chat/markdown-inline.test.ts`, `apps/android/app/src/test/kotlin/com/codync/android/MarkdownLinkTest.kt`
(path from `app/build.gradle.kts`), `apps/ios/Kit/Tests/CodyncUITests/MarkdownBareLinksTests.swift` (through the link
`bare-links.json` beside it) and `host/src/tui/md.rs` (labels only).

## Artifact pages

[artifact-pages.json](artifact-pages.json) lists the ways a page can be built, each with a button `#last` at its end,
which must stay clear of what an artifact's viewer lays over that end ([artifacts](../../features/artifacts.md), Viewer):
`style` goes into every page before the page's own, `gap` is how far above the message box the button ends (0 when left
out), a `long` page reaches below its window, so its button only shows once it is scrolled there, and a page with
`quirks` has no doctype. The script that sees to it is one file for every app
(`apps/ios/Kit/Sources/CodyncUI/Resources/ArtifactPage/artifact-page.js`), so the list is run once in each engine:
`apps/desktop/e2e/artifact-layouts.spec.ts` in Chromium and `apps/ios/Kit/Tests/CodyncUITests/ArtifactPageTests.swift`
in WebKit (through the link `artifact-pages.json` beside it).
