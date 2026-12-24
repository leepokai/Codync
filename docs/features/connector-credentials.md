# Connector setup and credentials

Codync uses one host-owned connection workflow on iOS and the desktop app (macOS, Linux). A
Installing from Extensions and a bot's connection request use the same installation,
OAuth and verification endpoints. The clients never implement a separate password
store. A phone submits credentials through its authenticated encrypted channel to
its selected host.

## Storage

`market/vault.rs` encrypts sensitive records with XChaCha20-Poly1305, a random
24-byte nonce and the record key as authenticated associated data. A random
256-bit key belongs to this host database's random vault ID. It is held by the OS:

- macOS: Keychain, via the native keyring backend.
- Linux: freedesktop Secret Service over the user's session D-Bus, with encrypted
  transport and a vendored D-Bus client. GNOME Keyring or another compatible
  unlocked Secret Service is required. Run the host in that user's session.
- Headless Linux: provide a session D-Bus and unlocked Secret Service for the
  service user. An unavailable keyring gives an actionable error. There is no
  plaintext, kernel-keyring-only or automatic ephemeral fallback.
- A [Codync Cloud](../plans/codync-cloud.md) computer has no keyring and no vault of its own: its secrets live in
  its keeper (`host/src/keeper/`), a separate process under its own system user, sealed with a key Codync's Cloudflare Worker
  hands only to that keeper and that never touches the disk. The host and its agents (another user, without sudo) use
  most of them through the keeper's local proxy without reading them; the ones a process has to receive (website
  logins, the 1Password token, stdio connectors' environment, unproxied agent variables, and a remote connector's URL,
  a token in its query or user part included) stay readable by the agents:
  [Agents and the host's secrets](../plans/codync-cloud.md#agents-and-the-hosts-secrets).
- Disposable hosts only (tests and [worktree sandboxes](../guides/dev-app/worktree-sandboxes.md)): a Dev build
  with `CODYNC_VAULT=folder` keeps the key in `<data dir>/vault.key`, protected by file permissions alone.
  A production build ignores the switch.

`resetCredentials` (loopback only: the desktop's Computers page, Reset, Saved credentials, asked twice, the terminal palette's *Reset saved
credentials…*) is the way out when the key is gone but sealed records remain (data moved to a new computer without its
keychain, which otherwise fails every unlock with *the key … is missing*): it deletes every `vault:v1:` row,
`vault.id` and `vault.initialized` and drops the cached key and a folder key; the next unlock makes a new key under a
new id. The old keyring item stays, since a copy of this database elsewhere (a sandbox) may still use it. API key
login profiles lose their variable names and sign-in with their values (`login_profiles::keys::forget_all`). It answers
with the agents checked again. A Codync Cloud computer refuses it (its keeper holds the records); `hello`'s
`credentialsReset` says whether a computer offers it.

A host makes its key the first time something needs the vault, such as a connector, voice, credential or agent
sign-in request, or a new bot once connectors are saved. A new computer's first start makes none.

A restarted host keeps the vault closed until something needs it again: one of those requests, the turn of a bot with
connectors on, or starting an agent on saved environment variables or an API key login (`auth::launch_reads_vault`).
Besides a turn, that is reading its model list, checking its sign-in, listing its MCP servers, a usage refresh a person
asks for, and a one-shot job such as `/side` (`auth::open_vault`).

Background reads leave a closed vault shut, so they bring up no keychain prompt: connector updates wait until it is
open and the model lists read at start skip a login with saved keys (`vault::is_open`), and the usage poll never opens
it, so it [goes without those agents' limits](usage-limits.md#a-check-that-fails).

Known limit: the vault can still open, and a keychain prompt come up, with nobody at the computer. A scheduled turn (a
routine's, the lead's check-in) opens it like any other turn, and dreaming is a one-shot job on a timer of its own
(`chat/memory/dream.rs`), so it opens it when the agent it runs on has saved environment variables or an API key login.

Unlocking runs on a blocking worker, one read at a time; callers that arrive
meanwhile share its outcome. A locked Linux keyring gets one unlock prompt that
is dismissed after a minute (nobody sees it on a headless host), and the calls
waiting on it fail with the keyring error (`vault::Locked`) instead of hanging the host. The key is
cached in zeroizing memory until host exit. Locking the desktop keyring after unlock does not evict that cache;
stop the host to remove it. The implementation does not claim to isolate secrets
from arbitrary code running as the same OS user.

Encrypted records include connector environment, headers, command arguments and
OAuth tokens, the Composio config, agent API-key environment, and the optional
1Password service-account token. Existing records migrate on their first read
with an available key. Missing keys and corrupt ciphertext are errors, never an
empty replacement configuration. SQLite secure deletion is enabled; historical
backups and preexisting WAL/filesystem snapshots can still contain older data.
Back up the OS credential store together with the database. A database copied to
another machine without its key cannot decrypt credentials. There is no automatic
cross-host or cloud-account credential sharing.

## Execution boundary

ACP receives local connector proxy commands with the host's data directory in
their environment. The proxy gets credential values through authenticated,
loopback-only `connectorRuntime` and injects values into the connector process.
Remote connectors use the existing host OAuth proxy. General listings omit secret
values and command arguments. The local API token and same-user host access are
trusted capabilities; this is not a sandbox against the agent's own shell tools.

A readiness check starts the connector, performs MCP initialize and tools/list,
and stops the check process. It never invokes a business tool. Failures and a
90-second timeout remain visible and retryable. Package acquisition is performed
by the configured runtime (npx, uvx, Docker, etc.), so that runtime must be present.
A local connector is found and started the way a bot runs it (`shell::program`, so
npm's `.cmd` shims on Windows too), in the folder of the first bot that has it on, or
the host's folder when none does, so a relative path means the same thing in both.

Installing a registry connector that is already installed (Connect again after a failed
check, or Connect on a request card) keeps it as it is when nothing new is typed and
it would run the same way, so its sign-in survives. New values or another way to run
it (package runtime or hosted) rebuild it in place, under the same id, so each bot
keeps it on or off as before (`install_server` in `host/src/market/install.rs`).

Editing a custom local connector (`updateConnector`, loopback only, no form in the
apps) keeps its id and each bot's choice. Omitted fields stay; `command` is an
executable path, never split into arguments; `args` replaces the list and `args: []`
clears it; `env` merges, with `null` removing a key. A change to how it runs (`command`,
`args`, `env`) is checked on the edited copy and exactly that copy is saved if it passes,
so a typo can't break a working connector and an error means the edit changed nothing. A
save by anything else during the check refuses the edit, so overlapping edits never combine
into settings nobody checked. A rename cannot take another installed connector's name; rejection leaves the saved
connector and bot choices unchanged. The name is checked again after verification,
under the save lock, so a concurrent install cannot introduce a collision. An unchanged
name remains valid, including duplicates imported from a config. A new `name` or `description` alone starts nothing: it saves
even while the server can't start, `verify` is null in the answer and no bot restarts.
Otherwise the bots that have the connector on are told to rebuild their tools (`Cmd::RefreshTools`,
`Actor::restart_stale`). An agent that can resume restarts whole before its next turn (not only this
connector's process) and goes on in its session; one that can't starts again once its turn ends, in a
new session told the conversation so far (the recap a move to another agent gets), so its next turn
has the new definition without the user starting over. A bot
that can't be told is logged and doesn't fail the saved edit (`host/src/market/connector_update.rs`).

Custom URL connectors use the same loopback-only method with `url` and `headers`.
Remote connection changes are saved before verification, allowing sign-in against
the new endpoint; failed verification leaves the edit saved. Old running proxies are
already invalidated, so affected bots refresh their tools whenever the revision moved,
whether or not the check passed (`credentialUpdateConnector` on a remote connector too);
the new proxies use the saved settings once the server or sign-in is fixed.
Metadata-only edits need no check. Explicit URL/header retries verify even when
unchanged, so repeating the current URL after sign-in refreshes affected bots.
The saved connection is checked before and after verification; token refreshes may
advance the same grant, but intervening edits cannot supply its readiness result.
URL changes require explicit replacement headers,
and clear the old OAuth grant. URL or header changes advance the revision and
invalidate pending sign-ins; a running proxy moves to the edited connection without
the old server's session (one on the older SSE transport stops instead, and so does one
whose new server needs a session: both answer that the tools reconnect from the next turn,
when the bot's agent has started again on the new revision, as above).
On managed computers, the keeper record also carries this revision. A path-only or query-only URL edit retires old grants even when the origin and header values stay the same; metadata-only edits and unchanged URL retries keep them. A keeper from before the field refuses it. It still gets the revision already saved, without the field, as it always did (another connector saved, a 1Password reference resolved), but an edit to a new revision fails with "this computer's keeper is out of date: update Codync on this computer first": saved without the revision, that keeper's live grants could carry the new secret to the old URL.

See [remote edit details](../guides/connector-verification.md#editing-a-custom-remote-connector).
`updateConnector` still refuses Registry connectors.

### Editing a tool timeout

`setConnectorTimeout {id, toolTimeoutSec}` edits that single setting on an installed custom or Registry
connector. It accepts an integer as described in [Connector tool timeouts](marketplace.md#connector-tool-timeouts)
or an explicit `null` to clear it. Both fields are required. A successful response gives the updated
public row in `connector`. The local API and already authorized Control devices can make this call.
Command, URL and credential fields in the request are ignored. The connector ID, credentials, sign-in,
connection revision, keeper grants and bot assignments stay as they were.

A changed value asks the roster bots that have the connector enabled and their group-chat actors to
refresh their tools. A resumable agent takes the setting when it reopens before its next turn. A bot
whose agent can't resume starts a new session after its current turn. An already open task thread can
keep its old agent setting until the session opens again. Later remote POSTs look up the saved timeout,
which can take effect in the same turn. Already issued calls keep their budgets.

## Remote sign-in lifetime

A remote connector's OAuth sign-in (`host/src/market/oauth.rs`) asks for the scopes the MCP server's resource
metadata lists, plus `offline_access` (with `prompt=consent`, OpenID Connect §11) when the authorization server
offers it and the list lacks it (MCP SEP-2207). Some servers give a refresh token only for that scope (Ory Hydra,
behind Composio); without it the sign-in ended with its first access token, about an hour later. The bridge
(`codync-host mcp remote`) asks the host for the URL and a fresh token before every message; a token a minute from
expiring, or one the server just answered 401 to, is renewed with the refresh token, one renewal at a time per host.
A token with no refresh token is used until it expires. The sign-in ends, and the connector shows as signed out until
the user signs in again, when there is no refresh token left to use, the server refuses the refresh token
(`invalid_grant`…), or it no longer knows Codync's client (its registration is then dropped too). Each end is logged
(`connector sign-in ended`) and reported as `connector_sign_in_ended` with its `reason`; a server that can't be reached
or answers 5xx keeps the sign-in. The agent reads "Sign in to … in Extensions first." and can ask with
`request_connection`. On a Codync Cloud computer the keeper holds the tokens and renews them itself
(`host/src/keeper/proxy.rs`), as early, and a token with no refresh token there too only once it has expired; once
the keeper drops a sign-in it can't renew, the host's next `connectorTarget` after a 401 signs it out with reason
`keeper`.

PostHog (`oauth.posthog.com`) rotates refresh tokens: each refresh returns a new one, and the old one used more than
two minutes later revokes every token of that sign-in (`REFRESH_TOKEN_REUSE_PROTECTION`); its access tokens last an
hour and an unused refresh token 30 days. A `revoked` end on PostHog is that, or a sign-in ended on PostHog's side.

## Connection health

A remote connector whose server refuses its credential would otherwise look healthy: a custom URL connector with its
own `Authorization` header lists `auth: "none"` whatever its server answers. So the host records each remote
connector's last connection outcome (`host/src/market/health.rs`): `ok`, `rejected` or `failed`, with the HTTP status,
an error the host writes from that status (never the server's text or a URL), the time, and the connection's
`authRevision`. It lives in the plain key-value table (`connector_health`), not the vault: it holds no secret.

- **The bridge reports it.** `connectorTarget` also returns `health`, the recorded state. After a message, the
  `codync-host mcp remote` bridge works out what the server said: a 401 or 403 still answered after the stale-token
  retry is `rejected`, any other error status or an unreachable server `failed`, a success `ok`. Only when that differs
  from what the host recorded does it call `connectorHealth {id, authRevision, state, status}` (loopback only; awaited
  before the agent's reply is written, with a 10 s limit, and only when the state changed). A report carries the health epoch (how many times the host cleared the connector's outcome) that `connectorTarget` returned when its request started, so a request begun before a sign-in or new key can't mark the new one refused when it ends later; the host ignores a report whose epoch moved. Errors that say nothing about the server (the host unreachable, an
  edited connection) are not reported, and a report for an older revision is ignored.
- **An ended sign-in records it too**: `oauth::end` records `rejected`.
- **It clears** when the user signs in again (`connectorSignInFinish`, a device sign-in), saves new values
  (`credentialUpdateConnector`, which then verifies), installs the connector again, or removes it; a URL or header
  edit moves the revision, so the old outcome isn't shown.

The `connectors` listing carries `health` (`{state, status, error, at}` or null) and `needsReconnect`: true when the
OAuth sign-in ended or the health is `rejected`. Every client shows **Reconnect** for it on the library row and the
connector's page: an OAuth connector signs in again, a key connector opens the key editor (`credentialUpdateConnector`,
over the E2E channel from a phone), and one with nothing to re-enter is checked again. `auth` keeps its old meaning.
A change is reported as `connector_health_changed` (`from` `rejected` to `ok` is a server taking the same credential back; after a Reconnect the recorded state is cleared first, so its first success is not reported).

## Conversation requests

The built-in `connectors` MCP offers search_connectors, list_connectors,
request_connection, request_app (Composio), and request_secret. Requests become
notice entries with structured connectionRequest data. They identify the requesting
bot, service, destination field, purpose and status; they contain no credentials.

Clients submit values through connectorRequestFinish. The host validates the
request, destination, requesting bot and 24-hour expiry, stores credentials,
verifies availability, enables the connector for that bot, and queues a non-secret
acknowledgement in the original conversation. Repeated completed submissions
return the completed entry. Verification failures remain pending so the user can
correct credentials and retry. Current clients offer no way to cancel a request
(it stays until it's done); `cancel: true` remains for older clients, and a
cancelled request rejects submissions. A password, login, connector or app request nobody
answers in 24 hours is marked `expired` (`market::requests::watch_age`, checked at host start
and every ten minutes; `connection_request_expired`), so it stops counting as a card that waits
on the user and clients show it as Expired.

The host posts one more kind itself, `agent` (`market/agent_sign_in.rs`): when a bot's
own agent (Claude Code…) refuses a turn because it needs signing in, the chat gets a
card naming the agent (`backend`) and the user messages it couldn't answer
(`entryIds`) instead of an error. Only agents Codync knows by name get the card;
others show the agent's error. A new bot gets the card before its first message
when the agent's sign-in check, run in the background as the bot is created, finds
it signed out. That check skips a missing registry build, including an npm or uv install whose launcher
is gone. The bot's first start installs or repairs it and asks if the agent is signed out. A bot with a command of
its own gets no check: the check would start the agent's CLI or build, which that bot doesn't run
(`sign_in_check_skipped`). When a [fallback agent](agent-fallback.md) takes the turn over, or a bot skips
an agent another bot found signed out, the card comes anyway, holding no message (the fallback
answers it). A bot keeps one such card per login in each chat; messages that fail later join it. A
[thread](work.md#fallbacks-and-sign-in)'s card goes to its bot's chat, one per login for each
thread, marked as its task's. Each held message goes out again to the chat it was written in. The
card's Sign in opens the agent's sign-in sheet from Extensions. As soon as a sign-in
check (`agentAuth`, `agentAuthenticate`, `setAgentEnv`, `setLoginProfileKeys` for a card on an API key
[login profile](login-profiles.md), connectorRequestFinish on the
card, a new bot's check, or the re-check at host start and `refreshBackends`) finds
the agent signed in, or a turn of the agent finishes (signed in outside Codync),
every pending card for it completes, its messages go out again and bots that moved on to a
fallback while it was signed out come back on their next message;
a chat's message older than 24 hours isn't sent again (a thread's goes as long as its task still works). The card
itself doesn't expire.

MCP connection requests and runtime secret retrieval are loopback-only. Authorized
Control devices may submit or cancel requests. No endpoint exposes a generic
credential getter to a device. Existing local-process trust boundaries still apply.

## Website and app logins

`market/logins.rs` keeps sign-ins (`site` = domain or app name, username, password
or `op://` reference) as one vault record. Bots use `list_logins` (site and
username only) and `request_login {site, reason}`, which becomes a login card; the
user saves username and password there (or in Credentials → Sign-ins), and the bot
is resumed with the login's id. The `computer` tool `type_login {login, field}`
types it into the focused field and returns only the outcome (or, with Linux's
portal tools, a screenshot). Before typing, the focused field is read: the app, the
page URL (macOS AX `AXWebArea`/`AXURL`, through the screen helper's `focusedField`;
Linux AT-SPI `DocURL` and Windows the browser's UI Automation controls around the field, both
read by the host: [computer use](computer-use.md#tools)) and whether the field is a password
field. Anything that can't be read refuses. The host refuses unless the page host is the site or a
subdomain, on the site's port when it names one (`10.0.0.1:8006`), or, for an app's login (one
whose `site` has no dot and no port), the app's name is the site: a website's login goes only into
that website's page. It types a password only into a password field. Clients manage logins with
`credentialLogins`, `credentialSaveLogin` and `credentialRemoveLogin`; no endpoint returns a password.

Terminal password prompts (sudo, ssh) are not covered: they aren't password fields
to the accessibility API. The same-user boundary above applies.

## Optional 1Password

Credentials settings accepts a service-account token and checks it using the
installed `op` CLI. Use a dedicated vault and grant the service account access only
to that vault. Codync does not create a 1Password account or vault automatically.

Use an `op://vault/item/field` reference as an environment value or complete header
value. The host resolves it when verifying/launching a local connector or preparing
a remote request. The token goes in the child environment, not command arguments;
output is consumed by the host and errors do not echo provider secret values.
Disconnecting removes the active token; connectors using references then require
reconnection. OAuth remains the preferred flow for services that support it.

## Validation

Host tests cover authenticated encryption, record substitution, plaintext migration,
locked storage, secure request completion, retry idempotency, cancellation and
failed verification. The ignored platform_keyring_roundtrip test is for an actual
unlocked OS credential store. Run it explicitly in a disposable Secret Service
session on Linux or the macOS login keychain. Of what goes through `auth::open_vault`
after a restart, only the model list has a host test (`host/tests/agent_models_e2e.rs`):
walk the others by hand when they change.

For isolated real-process installation, credential recovery, OAuth protocol,
remote tool calls and live provider checks, see
[Connector live verification](../guides/connector-verification.md).
