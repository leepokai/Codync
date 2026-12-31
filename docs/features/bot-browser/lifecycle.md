---
description: Read when changing the browser session list or closing tabs and conversations.
---

# Browser session management

The Browser page (an entry of the desktop's rail; on the phones a card of [Extensions](../../design/ui-conventions/phone-navigation.md#extensions)) groups open conversations by computer. The terminal lists the connected computer with `Z`. The manager requests `browserSession` for the selected chat or thread. It reports hostnames in tab order with the current one first, idle seconds and an instance ID. Inspection does not start a frame subscription. Watch starts without requesting control. Take over is explicit. Leaving the manager does not answer a request. Host inspection outcomes use `browser_inspected`, and the manager screen is `browser_sessions` in analytics.

On the phones that page is the list, with a card for each computer: its open browsers, a failed download with **Try again**, and under the card whether its browser is ready. Tapping an open browser shows it on a page of its own, with the system's Back: its tabs, **Close tab**, **Close the browser**, **Refresh** and **Watch**. That page stays open while another tab shows, and goes back to the list by itself once its browser is closed or its computer can't be reached. Without a computer the list says **No computer yet**. The desktop shows the browser beside its list instead. Code: `CodyncUI/Browser/BrowserManager.swift` (`BrowserManager`, `BrowserSessionView`) in `ExtensionsTab`'s stack, Android `BrowserManager.kt` (`BrowserManager`, `BrowserPage`), desktop `views/browser/BrowserManager.tsx`.

The manager shows setup and retry once per connected computer. The owner ID groups sibling conversations. Confirming **Close all tabs** sends `browserStop {botId, instances}` with the visible conversation IDs mapped to their instance strings. The host compares the whole map while holding the bot browser lock. The user can still close the browser after restricting the bot’s network. Older clients omit the map. With an older host, the client can name only the selected conversation and cannot check for changes. `browserCloseTab {botId, instance, tab}` closes only a tab in the named conversation while no user holds control. Closing the last tab removes the conversation from the list. Both actions retain the profile.

Offline computers remain listed without cached site names. Reconnect requires fresh host state. The terminal lists one connected computer, offers retry with `t`, and closes the inspected first tab with `x`. In the list, `c` reviews stopping the bot’s browser. The terminal cannot display frames. A person must hand control back on the device that took it.

## What the checks leave out

- **Unverified on Android**: **Close tab** and **Close the browser** on a browser's own page, and that page going back by itself. `bot-browser.yaml` opens and watches it from the list, but [CI has no real browser for it](../bot-browser.md#walking-it); `ComputerRosterTest` opens it on made-up data. On the iPhone all of these were walked on 2026-12-31. A thread's browser [pill](../work.md#a-threads-header) isn't walked on Android either: `WorkScreensTest` opens the browser from it on made-up data.
- **No picture of a browser's own page** on either phone, and none of the list on the iPhone (Android's is `browsers`): the [screenshots' story](../../guides/ui-screenshots.md#adding-a-screen) has no answer to `browserSession`. An iPhone debug build opened on the story stops when a browser is tapped (`UIStory.report`).
