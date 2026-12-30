# Login profiles

An agent can have more than one login on a computer, and each bot picks which one it runs on, so two bots on the
same agent can work at once on different logins ([#167](https://github.com/leepokai/Codync/issues/167)), and a
fallback step can be another login of the same agent ([#285](https://github.com/leepokai/Codync/issues/285)). A bot
that picks none uses the **default login profile**: the login the computer already has, which stays where it is.

A login profile is one of two kinds:

- **Account**: the agent's own sign-in, in a folder of the profile's. Claude Code, Codex, OpenCode, Pi, Google
  Antigravity, Devin and Gemini CLI have it.
- **API key**: environment variables the user types, or imports from their login shell, which Codync keeps in its
  vault and sets for the agent's process. Every agent can have one.

The name is always "login profile", never "profile": a bot has a profile of its own. It also isn't a Codync account
(`AccountStore`, Clerk): keep the two apart in code and copy.

Code: `host/src/agent/login_profiles.rs` is Codync's side: the records, both kinds, the sign-in check, names,
removal and the processes that run on a profile; `login_profiles/account.rs` holds an account profile's folder and
sign-in, `login_profiles/keys.rs` an API key profile's variables and the import from the login shell. The `codync-agent` crate's `accounts` module (`host/crates/agent/src/accounts.rs`) holds what is true of the
agents and no app, for the account kind: `agents.rs` (how each agent keeps a login in a folder), `slot.rs` (what a
slot shares), `identity.rs` (who a login is) and the `Account` record. Clients: on the desktop, a **Login profiles** tab of
Marketplace (one card per agent that takes them: the default one first, then the others; each can be named;
`LoginProfilesPanel.tsx`), which the agent's setup sheet links to and a bot's **Add login profile** (the
model panel's `+`) opens at that agent. The phones have the same tab (`AgentLogins` on iOS and Android); their agent
sheet links to that agent's login profiles as a page of its own, where a bot's **Add login profile** opens it. Every place
that picks an agent picks its login with it: the desktop's model panel (`views/bots/ModelPicker.tsx`, its rail's seats from
`loginSeats` in `views/bots/seats.ts`: a bot's settings, a fallback, Thread settings' threads' agent, a chat's message
box, a new thread) and the phones' (`ModelPanel`, its title's menu; a bot's settings open it from an `AgentRow`) list each agent once per login, and only the logins there are to run on: the default one while
the agent's `defaultLogin` says so (signed in, or the CLI installed and not known to be signed out;
`login_profiles::annotate`), then the signed-in login profiles, and always the one in use. An agent without a login (a
registry agent nobody signed in to) isn't listed until it gets one: Marketplace lists every agent, to install and sign in
to. A registry agent Codync doesn't know by name is never `installed`, so its default login is listed only once a check
found it signed in (**Set up** or **Check again** on its Marketplace sheet opens a session) or a prompt got through. That
is kept in memory (`backends::sign_in`), and `refresh_sign_in` checks only the agents Codync knows, so after a host
restart it is off the lists until it is checked again; an API key login profile keeps the agent listed. The terminal
UI's bot form steps through the same agents and logins, but has no Custom command entry: a bot on one starts there, and
once stepped away from it can't be stepped back to (closing the form without saving keeps it). An older host sends
no `defaultLogin`: any default login not known to be signed out counts. A new thread sends its pick as
`startThread`'s `setup.loginProfile` (`""` the default login) where `hello.threadLogins` says the host takes it. A chat's sign-in
card for one login profile still opens that agent's sheet on it. The section shows for every agent, installed
or not: any agent takes an API key, while **Add account** needs the agent's own CLI on the computer.

## An account is one folder

Each account profile has a folder (its slot) at `<data dir>/login-profiles/<agent>/<id>`, and the agent's own variable points
a process at it. Two processes with different variables are two logins at once. This is the way Claude Code's own
documentation gives for several accounts.

| Agent | Points at the slot | Signs in | Where the login lives | Checked |
|---|---|---|---|---|
| Claude Code | `CLAUDE_CONFIG_DIR` | its CLI, in a terminal | macOS: a Keychain entry named after the folder's path, so each slot has its own. Linux, Windows: `.credentials.json` in the slot | A second account signed in and ran beside the computer's own (macOS, 2.1.323) |
| Codex | `CODEX_HOME` | its CLI, [in the browser or with a device code](#where-a-sign-in-ends) | `auth.json` in the slot | A new slot reads as signed out beside a signed-in computer login (macOS, 0.167.0) |
| OpenCode | `XDG_DATA_HOME`, `XDG_STATE_HOME`; `OPENCODE_AUTH_CONTENT` cleared | its CLI, on [a server of its own](login-profiles/opencode.md) | `opencode/auth.json` in the data folder (its database in 2.x) | Three signed in, with made-up keys, beside the user's own open one (Linux, 2.7.0) |
| Pi | `PI_CODING_AGENT_DIR` | its CLI (`/login`) | `auth.json` in the slot | The slot lists only what its own logins offer (macOS) |
| Google Antigravity | `GEMINI_HOME`, `AGY_CLI_FORCE_FILE_TOKEN_STORAGE=1`, `AGY_ACP_FORCE_FILE_STORAGE=1` | its ACP server (`authenticate`: a browser on the computer) | `antigravity-acp/antigravity-oauth-token` or `jetski-cli-oauth-token` for `agy`, and `antigravity-acp/acp_token.json` or `acp_business_token.json` for the legacy `.par`; without the storage variables, the Keychain | The server answers "Authentication required" on a new slot beside a signed-in own login (macOS, server 1.5.0); with a stand-in Google sign-in, the slot's token was written to its own folder and used for its requests, the default login's left as it was (Linux, `agy` 1.6.1); no second real Google account signed in yet |
| Devin | `XDG_DATA_HOME`, `XDG_STATE_HOME` | its CLI | `devin/credentials.toml` in the data folder | Not run: the CLI isn't installed here |
| Gemini CLI | `GEMINI_CLI_HOME`; `GEMINI_FORCE_ENCRYPTED_FILE_STORAGE=false` | its CLI | `.gemini/oauth_creds.json` under the slot | Read from its source (0.66.0), not run |

Agents left out, and why: Cursor keeps its login in one Keychain entry with no variable to move it; Grok has no
variable for its home; GitHub Copilot CLI has `COPILOT_HOME`, but where its login goes couldn't be seen on a computer
that isn't signed in to it; oh-my-pi keeps its logins in a database; Hermes builds a whole runtime per home.

Rules that hold for every agent:

- **The agent signs in and out itself**, through its CLI or its ACP server. For an account, Codync never stores a
  token, never uses one, and never asks the provider who it is: the name shown comes from the login's own files
  (`.claude.json`, the ID token in `auth.json`, the claims of a saved ChatGPT token, `google_accounts.json`), or is
  "Login profile 2" where they don't say. The user can name any login profile, the default one too
  (`renameLoginProfile`).
- **One account is one slot.** Bots on the same account share it. A second copy of a login would sign the first one
  out when its token is renewed.
- **`HOME` stays.** Replacing it would hide the Keychain and the logins of `git`, `ssh` and `gh`.
- **The host builds every path** from an id it generated and looks up in its store. A client's string never becomes
  a path, and an id that isn't one folder name is refused.

## An API key is variables in the vault

An API key profile holds named environment variables (a key, and often the address that goes with it), for an
agent that has no accounts or for a key the user would otherwise export in their shell: a custom provider in
OpenCode's config that reads `"apiKey": "{env:MY_KEY}"`, a gateway's `ANTHROPIC_API_KEY` and `ANTHROPIC_BASE_URL`.

- **Kept in the vault** (`market::vault`, slot `login-profile:<id>`), the same encrypted store as an agent's saved
  keys, through the same code (`auth::save_env`, `env_without`). Values never reach a client, a log, analytics or a
  setup terminal (`agentSetup` and `agentAuthenticate` refuse an API key profile); clients see the names (`vars`).
- **On a Codync Cloud computer, provider keys go to the keeper**, as an agent's saved keys do
  ([`auth::proxied`](../../host/src/agent/auth/proxied.rs), slots `login-profile:<id>:<VAR>`): the agent starts with
  a placeholder and a grant, and can call the provider but never read the key. A key saved with its own base-URL
  variable, and every other variable, stays readable by the agent.
- **Typed or imported.** The key form prefills the names an agent's key usually goes in (`loginKeys`). **Import
  from login shell** lists the names the user's login shell sets (`loginShellVariables`: `$SHELL -ilc`, read into a
  file only the user can open; on Windows the host's own environment), without the shell's and the computer's own
  (`PATH`, `HOME`, `CODYNC_*`…); the user ticks some, and the host reads those values itself and stores them, along
  with what the form holds (one `setLoginProfileKeys` with `vars` and `import`). It is a copy taken then: nothing reads the login shell when an agent starts, and no variable reaches an agent the user
  didn't put in a profile.
- **Set for the process**, over a same-named saved key; the agent's saved login keys are dropped as for an account.
  A bot running there when they change starts it again before its next turn (`Cmd::KeysChanged`, 2.67.1).
- **Counted as signed in once it has a key.** A key can't be tried without calling the provider with it. A turn
  the agent refuses for auth marks the profile signed out, and its sign-in card opens the key form. A card for a
  profile the app hasn't heard of yet (added from another app) opens no sign-in: its kind isn't known.
- **No usage to read**, and nothing to share: the agent runs in its own home, with its own setup and sessions.

## What a slot shares

A slot separates more than the login: skills, rules, MCP servers, settings and sessions live in the same folder, and
an agent started on an empty one would lose them without a word. Before each start the host brings the slot up to
date with the user's own setup:

- **Folders are linked** (a junction on Windows, which needs no privilege), so both sides see one copy. That includes
  the folders sessions are stored in: a bot moved to another account picks its conversation up. A session folder the
  user doesn't have yet (Claude Code's, Codex's `sessions`) is made first, so the slot never grows one of its own
  that would go with the account.
- **Files the agent rewrites are copied.** A rewrite by rename replaces a link with a plain file.
- **Claude Code** shares only what is named (`skills`, `agents`, `commands`, `plugins`, `rules`, `output-styles`, the
  session folders, `CLAUDE.md`, `keybindings.json`), since it keeps runtime state beside its setup. `keybindings.json`
  is copied; `settings.json` is copied without the settings that choose a login (`apiKeyHelper`, `forceLoginMethod`,
  the token variables in `env`). The user's own MCP servers are one key of `~/.claude.json`, a file that also says who
  is signed in, so only that key is carried over.
- **Claude Code's global `CLAUDE.md` loads once.** The slot's `CLAUDE.md` is a link to `~/.claude/CLAUDE.md`, so an
  edit shows at once; when the user has none, the slot keeps its own. A bot whose folder is under the user's home
  would also find `~/.claude/CLAUDE.md` walking up from it and load it a second time, as project instructions. Claude
  Code skips a file it already read through a link, and the slot's `settings.json` also lists that path in
  `claudeMdExcludes` (after the user's own) for where the link is a copy (Windows without the privilege). A slot that
  can't be set up keeps its agent from starting and is counted (`login_profile_setup_failed`: `agent`, `reason`).
- **Codex** links everything in `~/.codex` except the files that hold the login (`auth.json`, its locks,
  `models_cache.json`). **Pi** does the same with `~/.pi/agent` (but `auth.json`), and **Gemini CLI** with
  `~/.gemini` into the slot's `.gemini`.
- **Google Antigravity** links everything in `~/.gemini` except its ACP server's folder, where only the
  conversations (`conversations`, `brain`) are shared: the sign-in and the choice of sign-in stay the slot's.
- **OpenCode and Devin** need nothing: their setup is in `~/.config`, which every account reads. Their sessions are
  in the data folder, so a bot moved to another account starts a new one. The variables are XDG's own, so the
  programs the agent runs see them too.

Known limits: a setup folder the slot already filled stays its own, and a Codex file rewritten by rename
(`config.toml`) is the slot's own copy from then on. In Codex's keyring mode the sign-ins of MCP servers are shared
by every slot (its keyring names them by server, not by home).

## The MCP servers a login brings (`agentMcp`)

A login's account decides some MCP servers that no file on the computer lists: Claude Code's `claude.ai *` connectors,
Codex's ChatGPT apps. `agentGear` only scans the user's home, so it can't show them. `agentMcp {backend, loginProfile?,
refresh?}` asks the agent run on that login (`agent/mcp_status/`), in the environment a bot's agent would start with
(`auth::launch_env`, so keys and homes saved for the agent count): Claude Code through `claude mcp list` (the
`CLAUDE_CONFIG_DIR` of the slot; about 9 s), Codex through its `app-server` (`app/list`, the apps the account connected
that are reachable, OpenAI's own `connector_openai_*` tools left out, and `mcpServerStatus/list` with `detail:
toolsAndAuthOnly`; the apps list takes about 45 s on a login with many apps). It answers `{supported, checkedAt,
servers: [{name, group, state, detail, reason?}]}`: `group` is `account` or `shared` (the user's setup and plugins),
`state` is `connected`, `needsAuth`, `failed`, `unchecked` (Claude didn't try it: a folder it doesn't trust) or
`disabled` (a Codex app switched off). `detail` is a URL's origin or a command with credentials removed, the same rule
as `agentGear`. Other agents answer `supported: false` and keep the static connectors row.

The last answer is kept per agent and login (`kv` `mcp.<backend>/<profile>`): a kept answer comes at once, one older
than 5 minutes is read again behind it, `refresh: true` and no kept answer wait for a read, and a failed read keeps the
old answer and is an error to the client. When only Codex's `app/list` fails, the read answers the new shared servers
with the kept account ones, under the kept `checkedAt`. Asks for the same login that come meanwhile share one read
(`Hub::mcp_views`); signing in to a login or removing it drops its answer. Every read reports `agent_mcp_read` (`agent`,
`outcome`, `reason` `unavailable`/`failed`, `servers`, `account_servers`, `background`, `seconds`).

`hello.backends` marks each supported agent with `agentMcp: true` (absent on older hosts, which keep the static
Connectors row). Marketplace → Login profiles shows it as a read-only **MCP servers** card under an agent's *Brought in
by default* (skills, rules, plugins: `agentGear`, the same for every login); its connectors row is left out there, since
the card replaces it. The card's title row has a login picker like the computer's (Default login, then the agent's login
profiles; an API key profile is marked *Shared setup only* and has no account servers). It opens on Default login from
Marketplace, and on the bot's login when opened from a bot's model panel or settings (iPhone, Android and desktop). Rows
show the state as text only: *Connected* in tertiary ink, *Needs authentication* amber, *Failed* red with its reason on
tap, *Not checked* and *Disabled* tertiary. States: skeleton rows while loading (the picker stays usable and a later
pick drops an earlier answer), *No account connectors on this login*, *Sign in to see this login's connectors* for a
signed-out login, and *Couldn't load this login's connectors.* with Refresh. The terminal sheet (`What the agent brings`)
has the same two groups under its counts, ←/→ steps the login, Enter/Space expands a server's reason, and `r` reads
again.

Checked against two signed-in Claude Code accounts on one computer: `claude mcp list` with each slot's
`CLAUDE_CONFIG_DIR` listed 20 `claude.ai *` connectors for one account and a single one (Claude Docs) for the other, and
none for an empty slot, so they really come with the account. Codex was read on the default login only.

## Bots, limits and removal

- `loginProfile` on a bot is the id, or absent for the default one. A bot moved to another agent, or given a
  custom command, leaves its login profile behind. A bot whose account is gone doesn't start: it never runs on another
  login in silence.
- Changing a bot's login profile restarts its agent at the next idle point, like a model change. Its next message
  carries a recap of the chat, as on a move down the fallback chain, and a line in the chat says so
  ([user switches](agent-fallback.md)).
- **The model list is the login's own**: `agentModels {backend, loginProfile?}` reads it on the bot's, fallback's or
  threads' agent's login profile, so an account on another plan shows its own models
  ([model selection](marketplace.md#model-selection)).
- **A fallback step names its own login profile** (`fallbacks[].loginProfile`), or none for the default one. A login profile belongs
  to one agent. The chain has each login once per model, so an agent comes again on another of its login profiles or
  with another model: Claude Code → Claude Code on a second login profile → Codex. Steps, parked sessions and rests go by login
  (`fallback::login`: the agent, or `<agent>#profile-<id>`). Moving on when a login profile runs out is account
  rotation, which a provider's terms may not allow: it is the user's to set up, and nothing does it unasked.
- **A login profile's saved keys stay out.** A process on a login profile starts without the login keys saved for the agent
  (Claude Code: `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `CLAUDE_CODE_OAUTH_TOKEN`; Codex: `OPENAI_API_KEY`,
  `CODEX_API_KEY`), the address saved with one, and a cloud computer's proxied ones: the agent prefers a key, and
  would run on it while the bot shows the login profile (`auth::launch_env`). The same keys in the host's own
  environment (a host started from a shell that exports one) are taken away from that process too, in its sign-in,
  sign-in check and usage check as well (`login_profiles::only_own_login`, `shell::apply_env`).
- **Each login is told apart everywhere it has state**: signed in or out, the refusal that outranks a check that still
  says signed in, the sign-in card (its `connectionRequest` carries `loginProfile`, and the apps open that login profile's
  sign-in), and the [fallback rest](agent-fallback.md) (`rest.<agent>#profile-<id>`). A usage
  limit or sign-out on a login profile never rests or signs out the computer's own login.
- The Usage screens list each signed-in account under its agent, beside the default login, each with its own limits
  ([usage limits](usage-limits.md#login-profiles)). An API key has no plan to read.
- Removing a login profile is refused while a bot or one of its fallbacks uses it (saving that bot would fail once the
  account is gone), while an agent process still runs on it (a bot moved off it mid-turn restarts only when the
  turn ends), while its usage is being checked (up to a minute) and while its sign-in is open, in a terminal or in the agent's own browser flow. Otherwise an account's
  CLI signs it out and the slot is deleted; an API key profile's vault record is deleted, which needs no open vault. While that
  cleanup runs the profile already counts as gone, so no bot is set to it meanwhile.

### Where a sign-in ends

`codex login` ends in a browser that reaches a port on the computer itself; `codex login --device-auth` ends on any
device, but a ChatGPT Team, Business or Enterprise workspace can turn device codes off. So `agentSetup` takes
`loginMode: "browser"` (`term::LoginMode`, for the default login and a login profile alike), and only a client drawn
on the computer's own screen sends it: the desktop app for its own computer (`store === app.local`, not a computer
over SSH, which is loopback too), and the terminal UI without `--url` or `--token`, outside SSH and, on Linux, with a
display. Everyone else, older clients and phones included, gets the device code, and the host ignores `browser` from
a device. A browser sign-in that is open is never handed to a phone: it gets a terminal of its own. Only Codex has two
ways (`backends::browser_login_command`). Someone on a phone whose workspace refuses device codes finishes on the computer.

API: `addLoginProfile` (with `kind`), `renameLoginProfile`, `removeLoginProfile`, `setLoginProfileKeys`,
`loginShellVariables`; `agentSetup` (a terminal sign-in), `agentAuthenticate` (the agent's own, for an agent whose
`loginProfileSignIn` is `browser`) and `agentAuth` with `loginProfile`; each agent's `loginProfiles`,
`defaultLoginProfile`, `defaultLogin`, `loginProfileSignIn` and `loginKeys` in `hello.backends`; `loginProfile` on a bot, on each of
its fallbacks, on `agentStep`, on each `resting` entry and on a sign-in card. All additive, so no `minApp` change.

## Tests

- **Host**: `host/src/agent/login_profiles/tests.rs` and the `codync-agent` crate's `accounts` tests, on scratch folders; [OpenCode's](login-profiles/opencode.md#tests).
- **Desktop, every time**: `apps/desktop/e2e/login-profiles.spec.ts` and `changed-keys.spec.ts` walk the screens on
  stand-in CLIs, so no real agent starts and no real account is touched: what they walk and how the stand-ins work is in
  [stand-in agents](../guides/test-stack/stand-ins.md). `e2e/usage-logins.spec.ts` checks the limits per login
  on the computer's real Claude Code (`claude -p /usage` on the default login, the CLI's checks on an empty throwaway
  login profile); it never signs in, and skips itself without Claude Code.
- **Phones**: `apps/maestro/login-profiles.yaml` (tag `agents`) adds its login profiles through the host API and
  never opens a sign-in. Paired with a `--cdp` sandbox, Android's half runs on the stand-in Devin and the iPhone's on
  the first real agent.
- **A real agent's sign-in, only when the maintainer asks**: `e2e/login-profiles-real.spec.ts` with
  `CODYNC_E2E_REAL_LOGINS=1` ([real login tests](../guides/test-stack/real-agents.md#real-login-tests)). Repeated automated
  sign-ins can get an account banned by its provider.

## Not built

- **Limits of an account** of an agent other than Claude Code, Codex and Google Antigravity: its row says **No reading yet**.
- **A second real account on each agent.** Only Claude Code has had two accounts signed in at once here. The
  others are checked as far as the table says.
- **Adopting a folder the user already has** (`~/.claude-work`) without a new sign-in.
- **Windows.** The code builds and lints for Windows (junctions for folders, a copy where a file link needs a
  privilege), but nothing has run there yet.

## Why not another way

- **Swapping the computer's one login.** Only one account at a time, and it races the agents already running.
- **A long-lived token in the environment.** Codync would have to keep the token, and the agent can do less with it.
- **A proxy or account pool.** It calls the provider with the agent's credentials, which the
  [usage rule](../../AGENTS.md#architecture-rules) forbids and providers' terms name.
- **Each account as its own agent id.** Many places compare agent ids as strings and would break in silence.
