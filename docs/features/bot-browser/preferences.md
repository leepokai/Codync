---
description: Read when changing Browser idle time, sign-in reminders or how clients discover these preferences.
---

# Browser preferences

A host advertises `browser.preferences` in hello and browser events. Hide these controls when absent. Send one change at a time through the control-only `browserPreferences` method. The host stores changes locally and broadcasts the new state.

- `idleMinutes` accepts 10 (default) or 30. Every bot on this computer uses that interval. The next sweep checks each conversation's idle time against the current value. Watching or using tabs prevents expiry. Inspecting metadata does not.
- `botId` and `reminders` address one profile owner. Reminders default on. The host lists exceptions as `mutedBots` and removes them on bot deletion. Muting suppresses the browser request push for that bot and its threads. The card stays visible and handback still answers it. Other questions keep their notifications.
