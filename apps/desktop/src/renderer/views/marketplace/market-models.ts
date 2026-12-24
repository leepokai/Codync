import type { HostClient } from '../../client/host-client'
import type { Backend } from '@shared/models'

// Marketplace wire types (host/src/market/): connectors are MCP servers,
// skills are instruction folders; agents come from `Hello.backends`. (kit Market.swift)

/** Agent rows allowed by Extensions' current view: disabled and uninstalled entries require the explicit switch. */
export function visibleMarketplaceAgents(backends: Backend[], query: string, showHidden: boolean): Backend[] {
  const needle = query.trim().toLowerCase()
  return backends.filter((backend) =>
    (showHidden || (backend.installed === true && backend.enabled !== false))
      && (!needle || backend.name.toLowerCase().includes(needle)),
  )
}

export interface InstalledConnector {
  id: string
  name: string
  description: string
  registryName?: string | null
  /** `local` (a command the agent starts), `remote` (a URL) or `composio` (an app connected through Composio). */
  kind: string
  command?: string | null
  url?: string | null
  /** Names of the keys and headers that are set; their values stay on the computer. */
  keys: string[]
  /** Composio apps: the app's logo. */
  logo?: string | null
  /** Remote servers: `none`, `signedOut` (waits for sign-in; bots don't get it yet) or `signedIn`. */
  auth?: string | null
  /** Set up with a saved token where signing in works now (GitHub): offer the sign-in. Older hosts omit it. */
  canSignIn?: boolean
  /** Its sign-in ended or its server refused the saved key: offer Reconnect. Older hosts omit it. */
  needsReconnect?: boolean
  /** How its last connection went (remote servers), or null when nothing is recorded. */
  health?: ConnectorHealth | null
}

/** A remote connector's last connection outcome (host/src/market/health.rs); `error` is the host's words. */
export interface ConnectorHealth {
  state: 'ok' | 'rejected' | 'failed'
  status?: number | null
  error?: string | null
  /** Unix seconds. */
  at: number
}

/** An installed connector's page (`connectorDetails`): never a key's value. */
export interface ConnectorDetails {
  id: string
  name: string
  description?: string | null
  source: 'registry' | 'remote' | 'local' | 'composio'
  registryName?: string | null
  url?: string | null
  /** The program only, never its arguments. */
  command?: string | null
  signIn: 'oauth' | 'key' | 'none'
  keys: string[]
  auth: string
  canSignIn?: boolean
  needsReconnect: boolean
  health?: ConnectorHealth | null
  tools: { name: string; description: string }[]
  /** Null when its start failed (see `error`). */
  toolCount?: number | null
  error?: string | null
}

export const needsSignIn = (c: InstalledConnector) => c.auth === 'signedOut'

/**
 * A sign-in just started has finished: signed in, and no longer refused (the host clears that when a sign-in lands).
 * A connector still signed in but refused would otherwise read finished before its new sign-in did.
 */
export const signInFinished = (c: InstalledConnector | undefined) => c?.auth === 'signedIn' && c.needsReconnect !== true

/** Reconnect: its sign-in ended or its server refused the key (a host without `needsReconnect`: signed out). */
export const needsReconnect = (c: InstalledConnector) => c.needsReconnect ?? needsSignIn(c)

/** Where a connector's sign-in page is and who catches its return: `app` or `host`; `code`: what to type there (GitHub). */
export interface ConnectorSignIn {
  url: string
  callback: string
  code?: string | null
}

export interface ComposioStatus {
  configured: boolean
  /** Where to get an API key. */
  keyUrl: string
}

export interface ComposioApp {
  slug: string
  name: string
  description?: string | null
  logo?: string | null
  /** Composio's status: `active`, `initiated`, `failed`, `expired`… */
  connection?: { id: string; status: string } | null
}

export const appConnected = (a: ComposioApp) => a.connection?.status === 'active'

export interface ComposioField {
  name: string
  label: string
  description?: string | null
  secret: boolean
  required: boolean
}

/** What connecting an app needs: a sign-in page, or fields for a key-based app. */
export interface ComposioConnect {
  /** `redirect` or `needsFields`. */
  status: string
  url?: string | null
  connection?: string | null
  mode?: string | null
  fields?: ComposioField[] | null
}

export interface ComposioConnectionState {
  id: string
  status: string
}

export interface MarketInput {
  name: string
  description?: string | null
  secret: boolean
  required: boolean
  default?: string | null
  placeholder?: string | null
}

export interface InstallOption {
  id: string
  /** npm | pypi | oci | remote */
  kind: string
  label: string
  inputs: MarketInput[]
  /** The runtime it needs that this computer hasn't got (`docker`, `npx`…): it can't be added this way. */
  missing?: string | null
}

export interface MarketConnector {
  name: string
  title: string
  description?: string | null
  version?: string | null
  website?: string | null
  options: InstallOption[]
}

export interface InstalledSkill {
  id: string
  name: string
  description: string
  source: string
  path: string
}

export interface MarketSkill {
  /** Folder name in anthropics/skills. */
  source: string
  /** The id the host installs it under (absent from hosts before 2.56.2). */
  installedId?: string
  name: string
  description: string
}

/** The id a catalog skill has once installed: the host's, or its lowercased folder from a host before 2.56.2. */
export const installedSkillId = (skill: Pick<MarketSkill, 'source' | 'installedId'>) =>
  skill.installedId ?? skill.source.toLowerCase()

export interface ConnectionRequest {
  toolkit?: string | null
  kind: string
  /** pending | ready | expired | cancelled; folderTrust: pending | ready | declined */
  status: string
  title: string
  botId: string
  registryName?: string | null
  connectorId?: string | null
  field?: string | null
  location?: string | null
  /** Login requests: the website's domain or the app's name. */
  site?: string | null
  /** Agent sign-in requests: the agent (backend id) to sign in to. */
  backend?: string | null
  /** Agent sign-in requests: the login profile to sign in, when it isn't the computer's own login. */
  loginProfile?: string | null
  /** App requests: the app's logo, when Composio lists it. */
  logo?: string | null
  /** Folder trust requests: the folder the agent refused to start in until it is trusted. */
  folder?: string | null
}

/** A saved website or app login; the password stays on the computer. */
export interface SavedLogin {
  id: string
  site: string
  username: string
}

export interface CredentialStatus {
  provider: string
  onePasswordConnected: boolean
}

// Agent setup (kit Models.swift)

export type AuthMethodKind = 'terminal' | 'agent' | 'envVar'

export interface AuthVar {
  name: string
  label: string
  secret: boolean
  optional: boolean
}

export interface AuthMethod {
  id: string
  name: string
  description?: string | null
  kind?: AuthMethodKind | null
  vars?: AuthVar[] | null
  link?: string | null
}

/** How an agent can be signed in, from asking the agent itself. */
export interface AgentAuth {
  signedIn?: boolean | null
  /** The agent's own words when it wants signing in (can hold a pairing code). */
  detail?: string | null
  methods: AuthMethod[]
  /** Keys saved on the computer for this agent (names only). */
  savedEnv?: string[] | null
  /** Codync's own sign-in command is available. */
  login?: boolean | null
}

/** What a setup terminal on the computer runs. */
export type SetupStep = 'install' | 'node' | 'login'

const s = (n: number) => n * 1000

// Host calls, same methods and timeouts as kit's HostClient extensions.

export const market = {
  connectors: async (c: HostClient) => (await c.call<{ items: InstalledConnector[] }>('connectors')).items,
  /** A page of the MCP Registry (featured first), or of a search (can take ~30 s). */
  marketConnectors: async (c: HostClient, search: string, cursor: string | null = null) => {
    const res = await c.call<{ items: MarketConnector[]; nextCursor?: string | null }>('marketConnectors', { search, cursor: cursor ?? '' }, s(60))
    return { items: res.items, next: res.nextCursor || null }
  },
  installConnector: async (c: HostClient, registryName: string, option: string, inputs: Record<string, string>) =>
    (await c.call<{ connector: InstalledConnector }>('installConnector', { registryName, option, inputs }, s(45))).connector,
  /** A connector you describe yourself: a command line with env, or an https URL with headers. */
  addConnector: async (c: HostClient, body: { name: string; command: string | null; url: string | null; env: Record<string, string>; headers: Record<string, string> }) =>
    (await c.call<{ connector: InstalledConnector }>('installConnector', body, s(45))).connector,
  /** Adds every server in a pasted MCP config (`mcpServers` / `servers` JSON, or one server's entry). */
  importConnectors: async (c: HostClient, config: string) => (await c.call<{ items: InstalledConnector[] }>('importConnectors', { config }, s(60))).items,
  // `showsCode`: this app shows a device sign-in's code, so the host may answer with one.
  connectorSignIn: (c: HostClient, id: string) => c.call<ConnectorSignIn>('connectorSignIn', { id, showsCode: true }, s(60)),
  finishConnectorSignIn: async (c: HostClient, state: string, code: string | null, error: string | null) =>
    (await c.call<{ connector: InstalledConnector }>('connectorSignInFinish', { state, code, error }, s(60))).connector,
  removeConnector: (c: HostClient, id: string) => c.call('removeConnector', { id }),
  composioStatus: (c: HostClient) => c.call<ComposioStatus>('composioStatus'),
  /** Checks the key with Composio before keeping it; an empty key forgets Composio. */
  setComposioKey: (c: HostClient, key: string) => c.call<ComposioStatus>('setComposioKey', { key }, s(60)),
  composioApps: async (c: HostClient, search: string) => (await c.call<{ items: ComposioApp[] }>('composioToolkits', { search }, s(60))).items,
  composioConnect: (c: HostClient, app: string) => c.call<ComposioConnect>('composioConnect', { toolkit: app }, s(60)),
  composioConnectFields: (c: HostClient, app: string, mode: string, fields: Record<string, string>) =>
    c.call<ComposioConnectionState>('composioConnectFields', { toolkit: app, mode, fields }, s(60)),
  composioConnection: (c: HostClient, id: string) => c.call<ComposioConnectionState>('composioConnection', { id }, s(30)),
  skills: async (c: HostClient) => (await c.call<{ items: InstalledSkill[] }>('skills')).items,
  marketSkills: async (c: HostClient) => (await c.call<{ items: MarketSkill[] }>('marketSkills', {}, s(60))).items,
  installSkill: (c: HostClient, source: string) => c.call('installSkill', { source }, s(60)),
  addSkill: (c: HostClient, name: string, description: string, instructions: string) => c.call('installSkill', { name, description, instructions }),
  removeSkill: (c: HostClient, id: string) => c.call('removeSkill', { id }),
  /** A skill's `SKILL.md` without its front matter: an installed one by `id`, a catalog one by `source`. */
  skillDetails: async (c: HostClient, which: { id: string } | { source: string }) => (await c.call<{ markdown: string }>('skillDetails', which, s(60))).markdown,
  connectorInfo: (c: HostClient, registryName: string) => c.call<MarketConnector>('connectorInfo', { registryName }, s(60)),
  /** Starts the connector to list its tools, so it can take as long as a check. */
  connectorDetails: (c: HostClient, id: string) => c.call<ConnectorDetails>('connectorDetails', { id }, s(120)),
  verifyConnector: (c: HostClient, id: string) => c.call<{ status: string }>('connectorVerify', { id }, s(120)),
  finishConnectionRequest: (c: HostClient, entryId: string, opts: { connectorId?: string; value?: string; username?: string } = {}) =>
    c.call('connectorRequestFinish', { entryId, connectorId: opts.connectorId ?? null, value: opts.value ?? null, username: opts.username ?? null }, s(120)),
  /** Folder trust requests: the host trusts the folder or declines, and returns the updated card. */
  logins: async (c: HostClient) => (await c.call<{ items: SavedLogin[] }>('credentialLogins', {}, s(60))).items,
  saveLogin: (c: HostClient, site: string, username: string, password: string) => c.call('credentialSaveLogin', { site, username, password }, s(60)),
  removeLogin: (c: HostClient, id: string) => c.call('credentialRemoveLogin', { id }, s(60)),
  credentialStatus: (c: HostClient) => c.call<CredentialStatus>('credentialStatus', {}, s(60)),
  setOnePasswordToken: (c: HostClient, token: string) => c.call<CredentialStatus>('credentialSetOnePassword', { token }, s(60)),
  updateConnectorCredentials: (c: HostClient, id: string, fields: Record<string, string>) => c.call('credentialUpdateConnector', { id, fields }, s(120)),

  // Agent setup terminals
  /** The first sign-in through a registry build can download it. `loginMode` 'browser': it ends in this computer's browser. */
  agentSetup: async (c: HostClient, backend: string, step: SetupStep, method: string | null, cols: number, rows: number, loginProfile?: string, loginMode?: 'browser') =>
    (await c.call<{ term: string }>('agentSetup', { backend, step, method, loginProfile, loginMode, cols, rows }, s(300))).term,
  agentAuth: (c: HostClient, backend: string) => c.call<AgentAuth>('agentAuth', { backend }, s(300)),
  agentAuthenticate: (c: HostClient, backend: string, method: string) => c.call<AgentAuth>('agentAuthenticate', { backend, method }, s(660)),
  setAgentEnv: (c: HostClient, backend: string, vars: Record<string, string>) => c.call<AgentAuth>('setAgentEnv', { backend, vars }, s(300)),
  /** Offers an agent for new picks on this computer, or hides it from the pickers (bots already set to it keep running). */
  setAgentEnabled: (c: HostClient, backend: string, enabled: boolean) => c.call('setAgentEnabled', { backend, enabled }),
  /** Who still uses an agent, by name: the warning before disabling one. */
  agentUsage: async (c: HostClient, backend: string) => (await c.call<{ users: string[] }>('agentUsage', { backend })).users,
  /** Removes everything Codync installed for an agent on this computer; refused while it is still used. */
  uninstallAgent: (c: HostClient, backend: string) => c.call('uninstallAgent', { backend }, s(180)),
  termInput: (c: HostClient, term: string, data: string) => c.call('termInput', { term, data }),
  termResize: (c: HostClient, term: string, cols: number, rows: number) => c.call('termResize', { term, cols, rows }),
  termClose: (c: HostClient, term: string) => c.call('termClose', { term }),
}

/** Keep fetched catalog metadata in memory. The Extensions tabs scroll through it. */
export interface MarketplacePage<T> {
  items: T[]
}

export const emptyPage = <T>(): MarketplacePage<T> => ({ items: [] })

export function appendPage<T>(page: MarketplacePage<T>, more: T[], id: (t: T) => string): MarketplacePage<T> {
  const known = new Set(page.items.map(id))
  return { ...page, items: [...page.items, ...more.filter((t) => !known.has(id(t)) && (known.add(id(t)), true))] }
}

export const replacePage = <T>(items: T[], id: (t: T) => string) => appendPage(emptyPage<T>(), items, id)

export type ExtensionSection = 'agents' | 'logins' | 'connectors' | 'skills'

/** Where Extensions opens: a tab, and on Login profiles the agent (and optionally its bot's login profile) to focus. */
export interface ExtensionFocus {
  section: ExtensionSection
  agent?: string
  loginProfile?: string | null
}

/** Each section with the line saying where its items come from. */
export const EXTENSION_SECTIONS: { id: ExtensionSection; label: string; source: string }[] = [
  { id: 'agents', label: 'Agents', source: 'Agents come from the ACP registry and install on {name}.' },
  { id: 'logins', label: 'Login profiles', source: 'Each agent runs on the login {name} already has, or on a login profile of its own: another account or an API key.' },
  { id: 'connectors', label: 'Connectors', source: 'Connectors come from the official MCP Registry and install on {name}.' },
  { id: 'skills', label: 'Skills', source: 'Skills come from Anthropic and install on {name}.' },
]

export const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e))
export const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))
