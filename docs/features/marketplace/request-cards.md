---
description: Read when you change how a bot's request for a connector, key, app or login completes or goes by itself, how Connect opens and waits for a connector's sign-in page, or when such a card stays with nobody waiting for it.
---

# Request cards

Part of [Extensions and agent setup](../marketplace.md).

A bot asks for what it lacks with a card in its chat ([the tools, and what a card holds](../connector-credentials.md#conversation-requests)): a connector, a connector's key, an app, or a login for a website. Its turn ends there, the card [needs the user](../../design/notification-dots.md#cards-that-wait-on-you), and the answer sends the bot on. An agent's own sign-in has [a card with rules of its own](sign-in-cards.md).

No app has a button that dismisses a card ([#1114](https://github.com/leepokai/Codync/issues/1114)). So the host lets one go once it has nothing left to ask (`host/src/market/requests/over.rs`), and a card that stays after that is a bug.

## Completed without its card

A request to connect a connector completes once that connector works, wherever the user set it up: in Extensions, on another device, on another bot's card, in the bot's settings, or in a browser whose app was closed meanwhile (`over::connected`, after each of these). One to install a registry entry completes with what was installed from that entry, and one for Composio also with Composio [added by its URL](apps.md). Every bot that asked for it goes on.

Whoever installs a connector from the registry checks it next (`connectorVerify`), in the terminal UI too, and that check completes the cards. `installConnector` completes none by itself: the host's own check beside the app's would start the connector twice at once.

It answers nothing the user didn't:

- **Only a bot that has the connector on.** One that is off for the bot is turned on by its card's own Connect.
- **Only a request to connect.** Whether a saved key or login is the one a bot asked for can't be told.
- **Not as a connector's page opens**, though that starts it to list its tools (`connectorDetails`): the user may have come to remove it.
- **Only after something the user did**, never from a timer or as the host starts: a bot that keeps asking for a connector it has would be sent on again and again.

## When a card goes

`connection_request_expired` counts them, with the cause as its `reason`:

| `reason` | What happened |
|---|---|
| `asked_again` | The bot asked for the same thing once more. The newer card waits |
| `taken_back` | The bot took it back with `cancel_request`: the user said no in the chat, or it went on without |
| `connector_removed` | The user removed the connector or app it was for |
| `asker_gone` | The bot was deleted, or left the group it asked in. Looked at as the host starts and every ten minutes |
| `age` | Nobody answered it for 24 hours. This one reads **Expired**, the others **Cancelled** |

A thread's request stays after its task ended: the answer takes the thread up again.

An answer whose check still runs as its card goes no longer counts: the card stays cancelled and the bot isn't resumed (`market::requests::finish`).

Limits of removing a connector:

- A request to install the connector, or to connect its app, is cancelled although it could still be answered; a bot that still needs it has to ask again.
- One registry entry can be installed twice, run in different ways (hosted and as a package, say). Removing either copy cancels the open requests to install that entry, though the other copy stays.

## The sign-in page

Connect on a connector that signs in opens the server's page in the browser, then waits. No browser tells an app that its user left the page without signing in, so:

- **Connect can be pressed again while the app waits** (iPhone, Android, desktop). That opens the page again, with a new code for GitHub, and the earlier wait ends without an error. The terminal UI always offers the sign-in.
- **A sign-in the connector's server refused starts anew** (`connectSignsIn`, in every client). Such a connector still counts as signed in, so through 2.67.0 a card's Connect only checked it again, which failed each time: nobody could complete the card. **Reconnect** in Extensions always signed in again.
- **In the terminal UI's Extensions, Connect opens the page too**, and checks a connector that has none (`connector_installed` in `host/src/tui/manage/replies.rs`). Through 2.67.0 it only installed and said Connected, so no card completed.
- **On Android a new sign-in ends the one that still waits** (`endConnectorSignIn`), whichever page started it. Through 2.67.0 that one kept every other from starting for up to ten minutes, so Connect did nothing ([#1900](https://github.com/leepokai/Codync/issues/1900)).
- **On Android the page opens in the browser itself** (`Browser.kt`), an agent's sign-in from its setup terminal too. As any link it could open in an app that takes the site's links, and GitHub's own app is [registered for all of github.com](https://github.com/.well-known/assetlinks.json). Whether that happened to #1900's reporter isn't known: it is tested with a stand-in for that app (`BrowserTest`), not with GitHub's.

`connector_sign_in_unopened` counts a sign-in on Android that opened no page.

## Limits

- **A connector's refused key has no page to open.** Connect on a card for that connector checks the saved key again, which fails again. The new one goes in with **Reconnect** in Extensions, and the card then completes by itself.
- **In the terminal UI, a card for a registry entry only checks a refused sign-in** of the connector already installed from that entry, since `installConnector` answers without the connector's health. **Reconnect** on that connector's page signs in again, and the card completes. This is read in the code, not walked.
- **In the terminal UI, what follows a completed card in a bot's chat or a group stands above the older messages**: the line that says the setup is complete, and the bot's answer. The host stores that line with turn 0 (`go_on` in `host/src/market/requests.rs`), and the terminal UI sorts by turn first (`App::lane`). The iPhone and desktop apps show both last, and a thread has them in order.
