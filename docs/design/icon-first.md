---
description: Read when choosing between an icon and words for a status or an action on any Codync client.
---
# Icons for actions and states

Use an existing, recognizable symbol first. Keep the information a person came to read, such as a step name, a duration, an approval request or a failure reason. Drop a repeated label when the symbol alone conveys its meaning.

- Use one quiet check for success. Give the current action, a failure and a pending decision distinct shapes. Color can reinforce a state but must never carry it alone.
- Use an agent's existing mark when it identifies that agent. Keep the name when the mark is unknown and the ordered names when a handoff matters.
- Give every icon control a localized accessible name and a tooltip where supported. Announce state, expansion and disabled controls. Preserve keyboard access, adequate hit areas and visible focus.
- Keep words for ambiguous or consequential choices when icons would leave the outcome unclear. Keep the question next to any decision. Activating a disclosure must never also act on a request.
- Adapt to the terminal's available glyphs and keyboard hints. Keep labels for states without a distinct, legible symbol.

For example, the [workflow](../features/workflows.md) canvas uses a check for each completed call and a chevron for the activity log. A retry or an approval has its own button outside that disclosure. In the run panel, place × (Reject) and ✓ (Approve) directly below the full question. Give both controls those accessible names. Keep words for decisions whose options cannot be expressed as yes or no.
