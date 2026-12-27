---
description: Read when setting or clearing a connector tool timeout, checking permissions or tracing which deadline applies.
---

# Connector tool timeouts

A saved connector can carry `toolTimeoutSec`, a whole number of seconds from 1 to 86,400. Set it when
creating a custom command or URL with `installConnector`, or in a server entry in the JSON passed to
`importConnectors`. Omission or `null` uses the default. An invalid timeout is refused before probing
that server for OAuth, and an invalid entry prevents the whole import from being saved. The installed
list returns the saved integer or `null`. A Registry install starts with the default, and rebuilding it
keeps its existing timeout. Use [`setConnectorTimeout`](#editing-a-tool-timeout)
to set or clear the timeout for any installed custom or Registry connector.

The [native Codex adapter](../../architecture/native-adapters.md#what-each-acp-method-does) applies the
setting to each call to a tool on that connector. Unconfigured connectors and Codync's built-in tools
use the Codex version's default. On a remote connector, the shared proxy also gives each Streamable
HTTP `tools/call` POST attempt the larger of 600 seconds and the saved timeout, including time to
read the response. Other Streamable HTTP messages have 600 seconds, and the older HTTP+SSE POST
keeps its 60 seconds. Other agents keep their own tool deadlines and use the same remote proxy budget.
Connection, authorization, approval, readiness checks and keeper grant lifetimes have their own limits.

## Editing a tool timeout

`setConnectorTimeout {id, toolTimeoutSec}` edits that single setting on an installed custom or Registry
connector. It accepts an integer as described in [Connector tool timeouts](#connector-tool-timeouts)
or an explicit `null` to clear it. Both fields are required. A successful response gives the updated
public row in `connector`. The local API and already authorized Control devices can make this call.
Command, URL and credential fields in the request are ignored. The connector ID, credentials, sign-in,
connection revision, keeper grants and bot assignments stay as they were.

A changed value asks the roster bots that have the connector enabled and their group-chat actors to
refresh their tools. A resumable agent takes the setting when it reopens before its next turn. A bot
whose agent can't resume starts a new session after its current turn. An already open task thread can
keep its old agent setting until the session opens again. Later remote POSTs look up the saved timeout,
which can take effect in the same turn. Already issued calls keep their budgets.
