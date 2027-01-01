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
| The connector, its key refused | A card with a field for a new key (a `secret` request for `x-consumer-api-key`, else for the connector's only header) |
| No Composio | A card to install the connector from the registry |
| A saved [Platform key](#the-platform-key) | A card for the app itself, whose sign-in the host starts (`composioConnect`) |

- The connector counts however it was added: from the registry, or by its URL (`composio::installed`). Working means that
  no sign-in is missing and that its server didn't refuse it last (`health::needs_reconnect`): one saved with neither a
  sign-in nor a key counts too, until the server refuses it.
- The card for the connector is an ordinary connection or secret request, so every client can complete it. Its text is
  the bot's own reason, and the bot is told to connect the app once it is resumed.
- Whether the session has the tools is what it opened with (`market::told::has_tools`). One without them restarts with
  them as after a completed card ([changes in a session](../context-and-memory/changes-in-a-session.md)), once until the
  tools come: a turn that came for them and has none either gets the card, so a chat never goes round by itself. That
  goes by the chat (`market::told::ask`), never by its session: an agent that can't reopen one is in a new one by then.
- A thread uses its bot's connectors, so the bot's list decides, and a completed card turns the connector on for the bot.
  Its task ends with the turn that asked, and a completed card takes it up again (`work::resume`, for every
  [request card](../connector-credentials.md#conversation-requests)), at once and past
  [`maxThreads`](../work.md#the-dispatcher) too. Where the task reports stays as it was, unlike after a message the user
  writes there. Through 2.67.0 Connect failed with "unknown bot" (now `connection_request_failed` with `actor_gone`).
  When the tools come with the next turn, the task isn't over before that turn: the message that starts it counts as one
  that waits (`Store::queued_messages`).
- **Through 2.67.0 every computer posted the last kind of card.** Without a key nothing could complete it, whatever the
  user did in Extensions, so it kept *Needs you* on until its 24 hours were over (#1907). A sign-in that can't start for
  that reason is `app_connect_failed` with `no_key` ([analytics events](../../reference/analytics-events.md)).

## The Platform key

Through 2.22.1 the user pasted a Composio Platform API key in Extensions, and the host itself connected apps and ran
their tools for the bots. The Apps shelf and the field for the key are gone. A computer that saved one keeps its
connected apps (connectors named `composio-<app>`, the built-in `composio` MCP server) and the cards for more of them.
Platform keys (`ak_…`, sent as `x-api-key`) and consumer keys (`ck_…`) are not interchangeable.

Ids that start with `composio-` are those apps': a new connector never gets one (`market::new_id`: "Composio MCP" is
`mcp-composio-mcp`). One added through 2.67.0 can have such an id (`composio-mcp`), so ask `composio::toolkit_of` which of
the two an id is, never the prefix alone. Through 2.67.0 the host took such a connector for a connected app, so its card
could not be completed, its page didn't open and Remove failed.

## Limits

- **No app can replace or clear a Platform key Composio no longer accepts.** The app's card can't be completed and a
  connected app can't be removed: both answer "Composio did not accept the API key. Reconnect in Extensions."
  (`composio/api.rs`), where no app has a field for the key. The local API's `setComposioKey` does both. With an empty key
  it forgets the key and its apps, on a Codync Cloud computer the keeper's copy too, and nothing else; the
  [manual](../../../web/content/docs/connectors-and-skills.mdx) has the command (its PowerShell form is unverified, for
  want of a Windows computer). From then on a bot's request asks for the connector. Never send a user to *Reset saved
  credentials* for this: that deletes everything in the [vault](../connector-credentials.md#storage).
- **A refused key gets no field when the connector has several headers** and none of them is `x-consumer-api-key`
  (`refused_key`): the card is the ordinary one, whose Connect only checks the old key again. **Reconnect** in
  Extensions takes the new one.
- **A card that installs Composio takes only the registry's.** Adding Composio by its URL while the card waits doesn't
  complete it (`requests::finish`: "this connector does not match the request"), and its Connect would add the registry's
  beside it. A bot that asks again is answered by what the computer has by then; the first card expires after its 24 hours.
- **The prefix still decides in one place**, `tools_change::Change::of`: a connector that has such an id, turned on in a
  bot's settings, reaches its session at once, as an app does, where another connector may
  [wait](../context-and-memory/changes-in-a-session.md#a-tool-given).
- **A connector added through 2.67.0 can have a connected app's id** ("Composio Slack", with Slack connected by the key):
  the app's page and Remove reach the connector until that is removed. Added again, it gets an id of its own. The app's
  card is completed by the app alone.
- **Unverified: what follows Composio's sign-in page**, for want of a test account; a local MCP server stood in for
  Composio. By [its docs](https://docs.composio.dev/docs/composio-connect) (read 2027-01-01) the agent gives the user a
  link to approve the first time it needs an app.
