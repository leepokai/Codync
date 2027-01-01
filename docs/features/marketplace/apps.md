---
description: Read when changing how a bot gets an app such as Gmail or Slack through Composio (`request_app`, Composio's connector, the older Platform API key), or when an app's card can't be completed.
---

# Apps through Composio

Composio Connect is featured in Connectors through the official MCP Registry (`io.github.ComposioHQ/composio`,
`https://connect.composio.dev/mcp`). It is installed and signed in to like any other connector (the shared MCP OAuth
flow), and the agent finds, connects and runs apps with its hosted tools. For manual header authentication, add the
endpoint as a custom connector with `x-consumer-api-key: ck_…`.

## When a bot asks for an app

`request_app` (`host/src/market/requests/app.rs`) answers by what the computer has:

| On the computer | What the bot gets |
| --- | --- |
| Composio's connector, working and on for the bot | No card: it is told to connect the app with that connector's tools |
| The same, but the running session opened without its tools (Composio was connected since) | No card: the tools come with the chat's next turn, which starts by itself (`status: readyNextTurn`) |
| The connector, but signed out, or off for the bot | A card for the connector. Connect signs in where needed and turns it on for the bot |
| The connector, its key refused | A card with a field for a new key (a `secret` request for the header that holds it) |
| No Composio | A card to install the connector from the registry |
| A saved [Platform key](#the-platform-key) | A card for the app itself, whose sign-in the host starts (`composioConnect`) |

- The connector counts however it was added: from the registry, or by its URL (`composio::installed`).
- The card for the connector is an ordinary connection or secret request, so every client can complete it. Its text is
  the bot's own reason, and the bot is told to connect the app once it is resumed.
- Whether the session has the tools is what it opened with (`market::told::has_tools`). One without them restarts with
  them as after a completed card ([changes in a session](../context-and-memory/changes-in-a-session.md)), once per
  session: one that still has none gets the card, so a chat never goes round by itself.
- A thread uses its bot's connectors, so the bot's list decides, and a completed card turns the connector on for the bot.
  Its task ends with the turn that asked, and a completed card takes it up again (`work::resume`, for every
  [request card](../connector-credentials.md#conversation-requests)). Through 2.67.0 Connect failed there with "unknown
  bot" (`connection_request_failed` with `actor_gone`). When the tools come with the next turn, the task isn't over before
  that turn: the message that starts it counts as one that waits (`Store::queued_messages`).
- **Through 2.67.0 every computer posted the last kind of card.** Without a key nothing could complete it, whatever the
  user did in Extensions, so it kept *Needs you* on until its 24 hours were over (#1907). A sign-in that can't start for
  that reason is `app_connect_failed` with `no_key` ([analytics events](../../reference/analytics-events.md)).

## The Platform key

Before 2.22.1 the user pasted a Composio Platform API key in Extensions, and the host itself connected apps and ran
their tools for the bots. The Apps shelf and the field for the key are gone. A computer that saved one keeps its
connected apps (connectors named `composio-<app>`, the built-in `composio` MCP server) and the cards for more of them.
Platform keys (`ak_…`, sent as `x-api-key`) and consumer keys (`ck_…`) are not interchangeable.

An installed connector's id can start with `composio-` too: one named "Composio MCP" is `composio-mcp`. Ask
`composio::toolkit_of` which of the two an id is, never the prefix alone. Through 2.67.0 the host took such a connector
for a connected app, so its card could not be completed, its page didn't open and Remove failed.
