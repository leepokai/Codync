---
description: Read when a transcription, a spoken reply or a key check with OpenAI, Gemini or the user's own speech server times out or fails, or before changing how long the host waits or how it asks again.
---
# Requests to a voice provider

The host makes these for the clients (`host/src/voice.rs`; the methods: [where the key lives](../voice-call.md#where-the-key-lives)).

- **Time limits.** The host gives the provider 15 s to answer; transcription gets 55 s, just under the 60 s every app
  waits for it, and text to speech 60 s (the apps wait 90 s). They are the same for OpenAI, Gemini and a server of the
  user's own.
- **The 55 s are for one request, not for a whole dictation**: a recording goes in 20 s pieces, each a request of its own
  ([dictation](../voice-call.md#dictation)).
- **A busy provider**, one that answers 503 or 429, is asked up to twice more, after 1 s and 2 s or its `Retry-After`,
  all within that time; one that asks for more than 5 s, or leaves less than a third of the time, fails at once. So a
  used-up quota (429) shows its error about 3 s late.
- **A request that fails** reports `voice_request_failed` ([analytics events](../../reference/analytics-events.md)).
- **Limit:** a provider that is too slow and one that can't be reached give the user the same error, "Can't reach OpenAI."
  (or "Gemini", or "your server"). Only the event tells them apart, as `timeout` and `unreachable`.
