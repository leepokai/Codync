---
description: Read when changing the desktop private preview’s confirmed URL handoff to a conversation.
---

# Share a private preview address

The desktop details panel owns a sandboxed iframe. Neither phone nor the terminal has this private preview. Share the address bar’s last committed URL, even when embedding failed. The client strips query and fragment before displaying the confirmation. Never read the page, cookies, chat, clipboard or referrer to populate this request.

Offer online computers advertising `browser.shareAddress` with setup ready, enabled bots and active threads. Identify a selection by store and conversation ID. A lost connection requires a new selection. Cancel makes no call. Confirm calls `browserShare` once with `botId` and `address`. Never retry on a reconnect. The host accepts only canonical HTTP(S) links up to 8192 bytes without credentials, query or fragment. It checks owner, conversation and network access again and opens a new tab through the same guarded browser command as the agent. A path can grant access. Localhost belongs to the destination computer. Browser error text stays private.

Test with `browser_e2e` and desktop `bot-browser-view.spec.ts` on a provisioned sandbox. Use a blocked frame with fake query, fragment and cookies. Confirm that cancel creates no browser and the receiving request contains only the approved path.
