---
description: Read before you change when a usage limit's rest ends, or how a usage reading moves it.
---
# A limit reset early

Part of [agent fallbacks](../agent-fallback.md): a provider may give usage back before the time it named, and the rest
then ends with it. New turns skip a resting agent, so nothing else would find out until that time.

After each usage poll (every five minutes) `rest::retime` compares each login's usage-limit rest with the windows just
read:

- **One of the login's own windows is used up:** the rest ends at that window's reset, the latest when there are
  several, and keeps the window's id (`Rest.window`, in `kv`, so a host restart remembers it).
- **That window has room again, and none of the login's own is used up:** the provider reset the limit early. The rest
  ends now, and the next turn tries the agent. It ends rather than being deleted, so going back is noted as after any
  other rest: failing again within 10 minutes rests it longer.
- **Anything else keeps the time it has:** no reading, one without that window, or a limit no window ever showed used
  up. The agent refused while its windows had room, so room in them says nothing about that limit.

## Limits

- A limit that is reset before a poll reads its window as used up keeps its time, as does a rest an older version saved
  if no poll reads the window used up after the update. **Switch back** ends either.
- One model's own rest (`rest_model.<login>.<model>`) isn't moved by a reading.
