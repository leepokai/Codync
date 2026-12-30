---
description: Read when changing the browser session list or closing tabs and conversations.
---

# Browser session management

The desktop's Browser page and the phones' (a card of [Extensions](../../design/ui-conventions/phone-navigation.md#extensions)) group open conversations by computer; on the phones each computer has a card, and a conversation opens on a page of its own, which goes back to the list once its browser is closed or its computer can't be reached. The terminal lists the connected computer with `Z`. The manager requests `browserSession` for the selected chat or thread. It reports hostnames in tab order with the current one first, idle seconds and an instance ID. Inspection does not start a frame subscription. Watch starts without requesting control. Take over is explicit. Leaving the manager does not answer a request. Host inspection outcomes use `browser_inspected`, and the manager screen is `browser_sessions` in analytics.

The manager shows setup and retry once per connected computer. The owner ID groups sibling conversations. Confirming **Close all tabs** sends `browserStop {botId, instances}` with the visible conversation IDs mapped to their instance strings. The host compares the whole map while holding the bot browser lock. The user can still close the browser after restricting the bot’s network. Older clients omit the map. With an older host, the client can name only the selected conversation and cannot check for changes. `browserCloseTab {botId, instance, tab}` closes only a tab in the named conversation while no user holds control. Closing the last tab removes the conversation from the list. Both actions retain the profile.

Offline computers remain listed without cached site names. Reconnect requires fresh host state. The terminal lists one connected computer, offers retry with `t`, and closes the inspected first tab with `x`. In the list, `c` reviews stopping the bot’s browser. The terminal cannot display frames. A person must hand control back on the device that took it.
