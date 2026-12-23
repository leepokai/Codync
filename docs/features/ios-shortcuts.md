---
description: Read before you change what Codync offers in Apple's Shortcuts app or on the Action button.
---

# iOS Shortcuts

Codync exposes two actions in Apple's Shortcuts app:

- **Open Live Mode**: choose a **Bot**, open its conversation, and start the existing voice chat with the configured voice provider. The Bot is optional (the Action button usually runs it without one): without one it calls a [lead bot](lead-bot.md), which speaks first: the lead of the computer picked in Settings > Shortcuts > *Lead to call* (shown once more than one computer has a lead), else of the first computer (in the user's order) that has one. It follows the lead the user picks (Make lead agent); with no lead cached (the user deleted it, or it isn't synced yet) it asks which bot. The picker lists lead bots first.
- **Send Text to Bot**: choose a **Bot** and supply **Text**. **Open Chat** defaults to off: the message is sent in the background without opening Codync or selecting/reading a conversation. Turn it on to open the chosen chat. The action waits for the computer to accept the message. When the computer is offline and its relay mailbox is available, it confirms that the message was queued instead.

Open Codync and connect a computer first so its bots are available in the picker. In Shortcuts, add an action, search for Codync, and select either action. The Bot parameter can be a saved selection, a compatible shortcut variable, or **Ask Each Time**. Text can be literal text, another action's output, **Shortcut Input**, or **Ask Each Time**. These are two separate actions; no manual URL construction or Bot ID is needed.

Live brings Codync to the foreground. The text action only brings it forward when **Open Chat** is on. Live uses the normal microphone/speech permission flow; first use may require permission and unlocking the iPhone. Siri phrases are “Open Live Mode in Codync” or “Talk to Codync” (both call the lead bot) and “Send text with Codync” (use the installed app name, including Dev). Send Text to Bot always asks to unlock the iPhone first, also from Siri, so a locked iPhone never sends; a simulator run does not verify lock-screen use.

Only visible bots on computers the currently selected account can reach are offered. Stored selections carry the account scope and computer identity; switching accounts, removing the computer, or deleting/hiding the bot requires choosing a current bot again. Bots with the same name show their computer name. An empty list means Codync has no cached eligible bots yet: open Codync and let the computer sync.

The text action uses the existing message path, including nonce-based retry and the relay mailbox. It preserves the conversation's unsent draft. Empty input and delivery failures throw an error rather than report success. Canceling the action stops pending delivery retries; it cannot retract a message already accepted by the computer or mailbox. Live waits for the connection and bot catch-up; an offline computer produces an error rather than starting a disconnected call. Leaving the selected conversation invalidates its pending Live request, including a request still waiting for the connection. Returning to that bot later does not start an abandoned call.

## Ownership and platforms

The adapter lives in the iOS app (`BotShortcuts` and `AppStore+Shortcuts`); the account-scoped entity query lives in CodyncKit. CodyncUI reuses BotStore's sending and connection logic and delivers a one-shot voice request to ChatView. A pending shortcut send retains its target connection across background transitions, then releases it after acceptance, failure or cancellation; active calls retain their own connection. Both actions wait for account restoration before resolving the target, since an intent can run before the scene restores the account. The host continues to own message handling and agent work; the lead comes from the cached bots (`lead` in their JSON), and there is no new host method or compatibility-floor change for the shortcuts.

This is an iOS system integration. Desktop already offers bot selection, text sending and voice calls in ChatView/CallView. Android has its own counterparts: **Talk to Codync** (`LiveShortcut.kt`) in the app icon's shortcuts calls the lead like Open Live Mode without a bot (Settings → Shortcuts → Lead to call picks it, as on the iPhone), and anything shared from another app goes to a bot through the same share sheet as the iPhone's ([share to a bot](share-to-bot.md)). Neither client runs iOS App Intents. The terminal UI retains its existing bot selection and message sending and has no microphone voice UI. Their shared behavior and layouts are unchanged.
