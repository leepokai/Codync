import { modeWaitsOf, type ModeWaits } from './agent-mode.ts'
import type { NotificationLevel } from './alerts'
import type { ArtifactCard } from './artifacts'
import type { CallLine } from './calls'
import { normalizeDevServer, type DevServer } from './dev-servers.ts'
import { chatDot, type Dot } from './dot.ts'
import { fill } from './fill.ts'
import { normalizeOwner, normalizeRemoteMembers, type GroupOwner, type RemoteMember } from './groups-across.ts'
import { normalizeLimits, type Limit } from './limits.ts'
import { planUnavailableOf, type PlanUnavailable } from './plans.ts'
import { normalizeMaxThreads, normalizeOutside, normalizeGroupChats, normalizeWork, wireMaxThreads, type MaxThreads, type OutsideStatus, type GroupChat, type WorkTask } from './work.ts'

// Wire types for codync-host (see host/src/api/). Field names match the
// host's camelCase JSON. Timestamps are epoch milliseconds.

export type BotStatus = 'idle' | 'working' | 'needsYou' | 'failed'

/** A bot's status in today's words: a host before 2.57.0 says `needsInput` and `error`. */
export const botStatus = (raw: unknown): string =>
  raw === 'needsInput' ? 'needsYou' : raw === 'error' ? 'failed' : typeof raw === 'string' ? raw : 'idle'

export interface Bot {
  customIcon?: import('./custom-icons').CustomIcon
  id: string
  /** `agent`, or `group`: several bots and the user in one chat. */
  kind: string
  members: string[]
  /** A group's bots of other computers, beside `members`. */
  remoteMembers: RemoteMember[]
  /** The computer that has this group, where that is another one; its name and members aren't changed here. */
  ownedBy: GroupOwner | null
  /** Set on a conversation between two bots (a group of its own kind). */
  conversation: Conversation | null
  name: string
  description: string
  avatarColor: string
  avatarShape: string
  backend: string
  command?: string | null
  /** The login profile it runs on; absent for the login the computer already has. */
  loginProfile?: string | null
  cwd: string
  /** The bot's own folder, which the host made and keeps versions of, rather than a project the user chose. */
  managedWorkspace: boolean
  /** The agent mode it works in (Claude's Manual / Plan / Auto…): the agent's id, `auto` for its Auto mode under any
   *  id, or for an agent without modes Codync's `ask` / `approveAll`. Null keeps the agent's default. */
  mode: string | null
  model?: string | null
  /** The model's own settings (effort, fast…): agent option id → value. */
  modelOptions: Record<string, string>
  /** The agent's Fast mode (Claude Code, Codex): faster replies for more usage. */
  fastMode: boolean
  /** What the agent says about Fast mode: `unknown` (no session yet), `offered`, `unsupported`,
   *  or `refused` (it turned it off; `fastModeIssue` says why). */
  fastModeSupport: string
  fastModeIssue: string | null
  /** Agents that carry on, in order, when the bot's own can't answer. */
  fallbacks: Fallback[]
  /** The bot may set its own fallbacks; null from an older host (no fallbacks there). */
  selfFallbacks: boolean | null
  /** Thread settings: the agent its threads run on, null when they run on the bot's own. */
  threadAgent: Fallback | null
  /** With Thread settings on, the threads' fallbacks; null from an older host (no Thread settings there). */
  threadFallbacks: Fallback[] | null
  /** With Thread settings on, the threads' own mode, Fast mode and compaction; null follows the chat's (Fast mode: only
   *  where the threads' agent is the chat's, `threadsOptions`). */
  threadMode: string | null
  threadFastMode: boolean | null
  threadCompaction: CompactionThreshold | null
  runningMode?: string | null
  /** The running turn works in `runningMode` while the picked `mode` waits for the next one. */
  modeWaits?: ModeWaits | null
  /** The fallback the bot is on right now; null on its own agent. */
  agentStep: AgentStep | null
  /** Agents of its chain (its own included) resting now; one whose `until` passed isn't. */
  resting: Resting[]
  /** What it keeps running (`dev-servers.ts`). */
  devServers: DevServer[]
  pinned: boolean
  /** The computer's lead bot: the host makes the first, and the user may pick another (`setLead`) or delete it. Placed in the roster like any bot, never hidden. */
  lead: boolean
  /** Where the user dragged it, lowest first within its band (`rosterBand`); ties sort by recent activity. */
  position: number
  /** The roster section the user put it in (`Work`, `Personal`); none when absent. */
  section?: string
  hidden: boolean
  /** The computer's box for threads without a bot: an agent on its own. Never a bot to the user. */
  plain: boolean
  notify?: boolean | null
  /** This bot's level on every device; unset follows each device's own. */
  notificationLevel?: NotificationLevel | null
  connectors: string[]
  skills: string[]
  /** The `/` commands of the agent it runs on now, as the agent lists them; none for a group. */
  agentCommands: AgentCommand[]
  /** Why side questions (`/side`) don't run for it on this computer (no OS sandbox holds its agent); null where they do. */
  sideUnavailable: string | null
  /** The bot can see and operate the computer's desktop. */
  computer: boolean
  /** The bot has a browser of its own on its computer (the built-in `browser` tools). */
  browser: boolean
  /** The bot can create bots (which can too) and change any bot's setup (the built-in `manage` tools); null from an older host. */
  manageTeam: boolean | null
  /** Other computers in the user's networks list this bot and may message it; null from an older host. */
  offeredToNetwork: boolean | null
  /** The user's cloud assistant lists this bot and may message it; null from an older host. */
  reachableByAssistants: boolean | null
  /** The bot that created this one; null when the user did. */
  createdBy: string | null
  /** Uses the memory all the user's bots share ("About you"). */
  sharedMemory: boolean
  /** Keeps the harness's own memory (Claude Code's…) on beside Codync's; null where it has no switch. */
  harnessMemory: boolean | null
  /** The harness keeps one memory for all its sessions that Codync can't turn off (Hermes Agent, Gemini CLI): every bot on it shares it. */
  harnessMemoryShared: boolean
  /** Codync's own memory; off only beside the harness's own, which is then the bot's only memory. */
  codyncMemory: boolean
  /** Memory keeps what the user says about themselves, not only the work. */
  rememberPerson: boolean
  /** The bot keeps what the user says about themselves, as its switch and its memories make it (only in the memory all bots share, unless its harness's own is its only memory): the line under the switch. */
  rememberingPerson: boolean
  /** Dreaming's own agent, login and model (null: the bot's own agent, on `dreamModelRule`'s model), the model per
   *  agent id under Per agent, quiet minutes and messages a run (null: the host's defaults, 20 and 15). */
  dreamAgent: Fallback | null
  dreamModelRule: DreamModelRule
  dreamModels: Record<string, string>
  dreamIdleMinutes: number | null
  dreamBatch: number | null
  /** When Codync summarizes the chat ahead of time; null where it doesn't (an agent it can't ask, an older host). */
  compaction: CompactionThreshold | null
  /** The sizes the chat's window allows; null until its agent has told the window. */
  compactionTokens: CompactionSizes | null
  /** Where the agent compacts on its own by the user's settings (Claude Code's `autoCompactWindow`), shown beside Auto; null when unknown. */
  agentCompactSize: number | null
  /** *Compact while idle*: summarizes a long chat before its cache expires; null where it isn't shown (exactly when
   *  `compaction` is null). */
  idleCompaction: boolean | null
  /** `agent` where the user's own agent config decides `idleCompaction`: shown, not changed here. */
  idleCompactionFrom: SettingSource | null
  /** What *Compact while idle* runs: the agent's own compact command (`/compact`), or null where it has none and
   *  Codync starts a new session with a summary. */
  idleCompactionVia: string | null
  /** The user's own time (minutes) and size (tokens) for *Compact while idle*; null: the recommended ones. */
  idleCompactionAfter: number | null
  idleCompactionSize: number | null
  /** What to show beside them; null where the switch isn't shown, or from a host without them. */
  idleCompactionAdvice: IdleAdvice | null
  /** *Keep the cache warm*: the agent's own keep-warm pings; null where the agent sends none, or (with
   *  `cacheWarmingFrom` set) where its own config's state is unknown. */
  cacheWarming: boolean | null
  /** `agent` where the agent's own config decides `cacheWarming`: shown, not changed here. */
  cacheWarmingFrom: SettingSource | null
  /** Moves whenever memory changes, so an open memory screen fetches it again. */
  memoryRev: number
  autoName: boolean
  createdAt: number
  rev: number
  status: BotStatus | string
  activity: string
  startedAt?: number | null
  /** A group or a conversation: who is answering there now, or still to. */
  answering: Answering[]
  workingChat?: string | null
  /** Its box (`work.ts`): the live and waiting tasks in dispatch order, then those ended in the last day; none from
   * a host before the box. */
  work: WorkTask[]
  /** The most threads it runs at once, 1 to 6 or `unlimited`; null from a host before the box. */
  maxThreads: MaxThreads
  /** Its group chats that work now (or wait on the user in their group), oldest first: threads outside its
   * box and its seats. None from a host before them. */
  groupChats: GroupChat[]
  /** A thread that starts while another of the bot's works in the same git repository gets a worktree of its own;
   * null from a host before worktrees. */
  threadWorktrees: boolean | null
  /** Usage limits, the bot's usage brakes (off by default). Past `slowNearLimitPercent` of its agent's usage limit it
   * runs one thread at a time (waiting tasks say `wait.kind` usage); off, up to `maxThreads`. Null from a host before
   * the setting. */
  slowNearLimit: boolean | null
  slowNearLimitPercent: number | null
  /** Past `pauseNearLimitPercent` of an agent's usage limit, work bots hand each other without the user pauses for a
   * Continue. Null from a host before the setting. */
  pauseNearLimit: boolean | null
  pauseNearLimitPercent: number | null
  /** The agent's own messaging between sessions of the computer, allowed in Limits (off by default); null for an agent
   * with none Codync can close, or a host before it (docs/features/bot-collaboration.md#the-agents-own-session-messaging). */
  agentMessaging: boolean | null
  harnessMcp: boolean | null
  /** The bot's limits (a group's on its room turns), each off by default, by key (`shared/limits.ts`); null from a host
   * before them. */
  limits: Record<string, Limit> | null
  /** The bot's folder is in a git repository: where `threadWorktrees` matters. */
  gitRepo: boolean
  /** The user's folders it sends work to, the first its default; empty from a host before projects (`hello.projects`),
   * whose `cwd` is still the bot's one folder. */
  projects: string[]
  /** Whether each of `projects`, in the same order, is in a git repository: where `worktreeMode` matters. */
  projectGitRepos: boolean[]
  /** The default project's own agent settings and whether the chat uses them; null without a default project, one
   * with no agent config the chat doesn't use, or from a host before them. Only `setProjectSettings` changes it. */
  projectSettings: ProjectSettings | null
  /** What its Sandbox section shows (`setBotSandbox` changes it); null for a group and from a host before it. */
  sandbox: BotSandbox | null
  /** When its threads get a worktree; null from a host before projects (it has `threadWorktrees`). */
  worktreeMode: WorktreeMode | null
  /** Per project (its path), the folders of its main checkout linked into each new worktree of it (`node_modules`);
   * null from a host before them (`hello.worktreeFill`). */
  sharedFolders: Record<string, string[]> | null
  /** Git is on the bot's computer; a host that doesn't say counts as having it. */
  gitInstalled: boolean
  /** Why its chat offers no plan mode on this computer (its Plan item shows unavailable and says this); null where it
   * does, and from a host before it. */
  planUnavailable: PlanUnavailable | null
  /** How it stands outside its chat (`outsideStatus`); null from a host before it. `status` is the chat's alone. */
  outside: OutsideStatus | null
  unread: number
  /** How many of `unread` are cards waiting on the user. 0 from an older host. */
  waiting: number
  /** The chat's one notification dot (`dot.ts`): amber while a card waits, else the ink while something is unread;
   * from a host before dots, read from `unread` and `waiting`. */
  dot: Dot | null
  lastMessage?: string | null
  /** The user wrote `lastMessage`: it begins with "You: ". False from an older host. */
  lastMine: boolean
  lastAt: number
}

/** Lenient: a host that is a little newer or older than the app still yields a usable bot. */
/** The messages in a bot's badge the user hasn't read: what `markRead` clears (waiting cards stay counted). */
export function unseen(bot: Pick<Bot, 'unread' | 'waiting'>): number {
  return bot.unread - bot.waiting
}

export function normalizeBot(raw: Partial<Bot> & { id: string }): Bot {
  const createdAt = raw.createdAt ?? 0
  return {
    id: raw.id,
    kind: raw.kind ?? 'agent',
    members: raw.members ?? [],
    remoteMembers: normalizeRemoteMembers(raw.remoteMembers),
    ownedBy: normalizeOwner(raw.ownedBy),
    conversation: raw.conversation ? { topic: raw.conversation.topic, sides: raw.conversation.sides, peer: raw.conversation.peer ?? null, level: raw.conversation.level ?? null, threads: raw.conversation.threads ?? [] } : null,
    name: raw.name ?? 'Bot',
    description: raw.description ?? '',
    avatarColor: raw.avatarColor ?? 'blue',
    avatarShape: raw.avatarShape ?? 'blob',
    backend: raw.backend ?? 'custom',
    command: raw.command ?? null,
    loginProfile: raw.loginProfile ?? null,
    cwd: raw.cwd ?? '',
    managedWorkspace: raw.managedWorkspace ?? false,
    mode: raw.mode ?? null,
    model: raw.model ?? null,
    modelOptions: raw.modelOptions ?? {},
    fastMode: raw.fastMode ?? false,
    fastModeSupport: raw.fastModeSupport ?? 'unknown',
    fastModeIssue: raw.fastModeIssue ?? null,
    fallbacks: raw.fallbacks ?? [],
    selfFallbacks: raw.selfFallbacks ?? null,
    threadAgent: raw.threadAgent ?? null,
    threadFallbacks: raw.threadFallbacks ?? null,
    threadMode: raw.threadMode ?? null,
    threadFastMode: raw.threadFastMode ?? null,
    threadCompaction: raw.threadCompaction ?? null,
    runningMode: raw.runningMode ?? null,
    modeWaits: modeWaitsOf(raw.modeWaits),
    agentStep: raw.agentStep ?? null,
    agentCommands: raw.agentCommands ?? [],
    sideUnavailable: raw.sideUnavailable ?? null,
    resting: raw.resting ?? [],
    devServers: (raw.devServers ?? []).map(normalizeDevServer),
    pinned: raw.pinned ?? false,
    lead: raw.lead ?? false,
    position: raw.position ?? 0,
    // A cleared section (null, or an empty name) reads as none.
    section: raw.section || undefined,
    hidden: raw.hidden ?? false,
    plain: raw.plain === true,
    notify: raw.notify ?? null,
    notificationLevel: raw.notificationLevel ?? null,
    connectors: raw.connectors ?? [],
    skills: raw.skills ?? [],
    computer: raw.computer ?? false,
    browser: raw.browser ?? false,
    manageTeam: raw.manageTeam ?? null,
    offeredToNetwork: raw.offeredToNetwork ?? null,
    reachableByAssistants: raw.reachableByAssistants ?? null,
    createdBy: raw.createdBy ?? null,
    sharedMemory: raw.sharedMemory ?? true,
    harnessMemory: raw.harnessMemory ?? null,
    harnessMemoryShared: raw.harnessMemoryShared ?? false,
    codyncMemory: raw.codyncMemory ?? true,
    rememberPerson: raw.rememberPerson ?? true,
    rememberingPerson: raw.rememberingPerson ?? raw.rememberPerson ?? true,
    dreamAgent: raw.dreamAgent ?? null,
    dreamModelRule: DREAM_MODEL_RULES.includes(raw.dreamModelRule as DreamModelRule) ? raw.dreamModelRule as DreamModelRule : 'cheapest',
    dreamModels: raw.dreamModels ?? {},
    dreamIdleMinutes: raw.dreamIdleMinutes ?? null,
    dreamBatch: raw.dreamBatch ?? null,
    compaction: raw.compaction ?? null,
    compactionTokens: raw.compactionTokens ?? null,
    agentCompactSize: raw.agentCompactSize ?? null,
    idleCompaction: raw.idleCompaction ?? null,
    idleCompactionFrom: raw.idleCompactionFrom === 'agent' ? 'agent' : null,
    idleCompactionVia: typeof raw.idleCompactionVia === 'string' ? raw.idleCompactionVia : null,
    idleCompactionAfter: raw.idleCompactionAfter ?? null,
    idleCompactionSize: raw.idleCompactionSize ?? null,
    idleCompactionAdvice: raw.idleCompactionAdvice ?? null,
    cacheWarming: raw.cacheWarming ?? null,
    cacheWarmingFrom: raw.cacheWarmingFrom === 'agent' ? 'agent' : null,
    memoryRev: raw.memoryRev ?? 0,
    autoName: raw.autoName ?? false,
    createdAt,
    rev: raw.rev ?? 0,
    status: botStatus(raw.status),
    activity: raw.activity ?? '',
    startedAt: raw.startedAt ?? null,
    answering: raw.answering ?? [],
    workingChat: raw.workingChat ?? null,
    work: normalizeWork(raw.work),
    maxThreads: normalizeMaxThreads(raw.maxThreads),
    groupChats: normalizeGroupChats(raw.groupChats),
    threadWorktrees: raw.threadWorktrees ?? null,
    slowNearLimit: raw.slowNearLimit ?? null,
    slowNearLimitPercent: raw.slowNearLimitPercent ?? null,
    pauseNearLimit: raw.pauseNearLimit ?? null,
    pauseNearLimitPercent: raw.pauseNearLimitPercent ?? null,
    agentMessaging: raw.agentMessaging ?? null,
    harnessMcp: raw.harnessMcp ?? null,
    limits: normalizeLimits(raw.limits),
    gitRepo: raw.gitRepo ?? false,
    projects: raw.projects ?? [],
    projectGitRepos: raw.projectGitRepos ?? [],
    projectSettings: raw.projectSettings ?? null,
    sandbox: raw.sandbox ?? null,
    worktreeMode: raw.worktreeMode ?? null,
    sharedFolders: raw.sharedFolders ?? null,
    gitInstalled: raw.gitInstalled ?? true,
    planUnavailable: planUnavailableOf(raw.planUnavailable),
    outside: normalizeOutside(raw.outside),
    unread: raw.unread ?? 0,
    waiting: raw.waiting ?? 0,
    dot: chatDot(raw),
    lastMessage: raw.lastMessage ?? null,
    lastMine: raw.lastMine ?? false,
    lastAt: raw.lastAt ?? createdAt,
  }
}

/** A model with its own settings, as a model panel picks it (null: the agent's default). */
export interface ModelPick { id: string | null; options: Record<string, string> }

/** One step of a bot's fallback chain: another agent and the model to use on it. */
export interface Fallback {
  backend: string
  /** A custom command, only from the bot itself (the apps don't offer one). */
  command?: string
  /** The login profile the step runs on; absent for the login the computer already has. */
  loginProfile?: string | null
  model: string | null
  modelOptions: Record<string, string>
}

/** Why an agent can't answer: usageLimit · outOfCredits · rateLimited · overloaded · signedOut · providerAuth · notStarting · modelMissing · optionRefused · modeMissing */
export type FallbackReason = string

/** One of an agent's own `/` commands (ACP `available_commands_update`). */
export interface AgentCommand {
  /** What follows the `/`. */
  name: string
  description: string
  /** What to type after the name, for a command that takes input. */
  hint?: string
  /** One of the agent's skills whose `SKILL.md` the host found: it counts later in a message too. */
  skill?: boolean
  /** Where it comes from (host `CommandSource`); absent from a host older than it. */
  source?: AgentCommandSource
}

/** Where one of the agent's commands comes from: its own command, its skill, a plugin's, or an MCP server's prompt. */
export type AgentCommandSource = 'command' | 'skill' | 'plugin' | 'mcp'

/** The fallback a bot runs on: which step, its agent and model, since when, and why it left the one before. */
export interface AgentStep {
  step: number
  agent: string
  /** The login profile the step runs on; absent for the computer's own login. */
  loginProfile?: string | null
  model: string | null
  /** The model's settings on the step; absent from an older host. */
  modelOptions?: Record<string, string>
  /** The bot's own login rests no more: its next message goes back to it. Absent from an older host. */
  headBack?: boolean
  /** How the bot's own agent rests: its login, or its own model on it; null once it doesn't. Absent from an older host. */
  headRest?: { until: number; reason: FallbackReason } | null
  since: number
  reason: FallbackReason | null
}

/** An agent that can't answer until `until`. */
export interface Resting {
  agent: string
  /** The login profile that rests; absent for the computer's own login. */
  loginProfile?: string | null
  until: number
  reason: FallbackReason
  /** The one model that rests on that login: Claude Code's family ("fable", "opus"), else the model's id (`default`: the agent's own); absent when the whole login rests. */
  model?: string
}

export const isGroup = (b: Bot) => b.kind === 'group'
export const isWorking = (b: Bot) => b.status === 'working' || b.status === 'needsYou'
export const needsYou = (b: Bot) => b.status === 'needsYou'
/** Working right now in this chat (its own, or a group it's in). */
export const isWorkingIn = (b: Bot, chat: string) => isWorking(b) && (b.workingChat ?? b.id) === chat
/** Where the bot works, as a list shows it: its default project's name, else its own folder, or (an older host) its
 * project folder's name. */
export const folderName = (b: Bot, tr: (text: string) => string) => {
  const folder = b.projects[0] ?? (b.managedWorkspace ? null : b.cwd)
  return folder === null ? tr('Own folder') : (folder.split(/[\\/]/).filter(Boolean).pop() ?? folder)
}

/** When a bot's threads get a git worktree of their own, in a project that is a git repository. */
export type WorktreeMode = 'off' | 'sideBySide' | 'always'

/** A bot's sandbox (`docs/features/codync-sandbox.md`): what the user chose, what holds it now, and what it may change. */
export interface BotSandbox {
  /** The user's choice, kept while the agent's own sandbox takes its place. */
  hold: 'off' | 'codync'
  /** Threads outside apps start on it, at a level below Allow, run isolated. */
  isolateApps: boolean
  /** `agent`: the agent's own is on, whatever the choice. */
  inEffect: 'off' | 'codync' | 'agent'
  /** The agent's own sandbox, `by` what turned it on; null for an agent without one. */
  own: { state: 'on' | 'off' | 'unknown'; by?: 'mode' | 'settings' } | null
  /** Why Codync's can't be chosen for it here. */
  unavailable: { reason: string; text: string } | null
  /** Why it can't hold an outside app's thread on it. */
  appsUnavailable: string | null
  folders: SandboxFolder[]
  /** Where it may connect to in Codync's sandbox; missing from a host that can't limit it yet. */
  network?: SandboxNetwork
  /** On `allowlist`: what it may reach without asking (`example.com`, `*.example.com`). */
  domains?: string[]
  /** This computer's ports it may connect to where the network isn't `open`. */
  localPorts?: number[]
  /** Why this computer can't limit the network. */
  networkUnavailable?: string | null
}

/** Anywhere, its model and a list (it asks about the rest), or its model alone. */
export type SandboxNetwork = 'open' | 'allowlist' | 'modelOnly'

/** What a network card asks: may `bot` connect to `host`. */
export interface NetworkRequest {
  host: string
  bot: string
}

/** A folder a sandboxed bot may change; `refused` says why the sandbox keeps it read only all the same. */
export interface SandboxFolder {
  path: string
  kind: 'own' | 'project' | 'added'
  refused?: string
}

/** What a client changes of it (`setBotSandbox`); a field left out stays. */
export interface SandboxChange {
  hold?: BotSandbox['hold']
  writable?: string[]
  isolateApps?: boolean
  network?: SandboxNetwork
  domains?: string[]
  localPorts?: number[]
}

/** `sandbox` as it shows while `change` is being saved. A folder taken out goes at once, so a second change made before
 * the host answers doesn't send it back; one added shows once the host has checked it. */
export function sandboxWhileSaving(sandbox: BotSandbox, { writable, domains, localPorts, ...shown }: SandboxChange): BotSandbox {
  return {
    ...sandbox,
    ...shown,
    domains: domains ? sandbox.domains?.filter((d) => domains.includes(d)) : sandbox.domains,
    localPorts: localPorts ? sandbox.localPorts?.filter((p) => localPorts.includes(p)) : sandbox.localPorts,
    inEffect: sandbox.inEffect === 'agent' ? 'agent' : shown.hold ?? sandbox.inEffect,
    folders: writable ? sandbox.folders.filter((f) => f.kind !== 'added' || writable.includes(f.path)) : sandbox.folders,
  }
}

/** The default project's agent settings (`docs/features/project-agent-settings.md`): `ask` until the user answers. */
export interface ProjectSettings {
  project: string
  state: 'ask' | 'on' | 'off'
  files: ProjectSettingsFile[]
}

/** One of the project's agent files and how it reaches the chat: `linked`, `layered` under the bot's own (linked as
 * `at`), `kept` out by the bot's own, `untrusted` (Codex doesn't trust the folder yet) or `failed` (its link couldn't
 * be made); a newer host may send another, shown without a status. */
export interface ProjectSettingsFile {
  path: string
  /** Its name within its category: a folder's entry by its own name (`animate` for `.claude/skills/animate`), a file by
   * its path. None from a host before it. */
  name?: string
  /** The agent that reads it (`claude`, `codex`…). */
  agent: string
  /** What it is for; none from a host before it, and a newer host may send another (both shown as Files). */
  category?: 'instructions' | 'settings' | 'mcp' | 'skills' | 'agents' | 'commands' | 'rules' | (string & {})
  status: 'linked' | 'layered' | 'kept' | 'untrusted' | 'failed' | (string & {})
  at?: string
  /** `.mcp.json`'s servers, each with the name the session gets it under. */
  servers?: { name: string; as: string }[]
  /** Why `.mcp.json` couldn't be read. */
  error?: string
}

/** A subagent, as its launching call reports it: the totals once it finished in the foreground. */
export interface Subagent {
  kind?: string
  model?: string
  background?: boolean
  tokens?: number
  toolUses?: number
  durationMs?: number
}

export interface FileDiff {
  path: string
  added: number
  removed: number
  isNew: boolean
  startLine: number
  patch: string
}

export interface PermissionOption {
  optionId: string
  name: string
  /** allow_once | allow_conversation | allow_always | reject_once | reject_always */
  kind: string
}

export interface PlanItem {
  content: string
  status: string
  priority?: string
}

/** One bot's emoji on a message. */
export interface BotReaction {
  bot: string
  emoji: string
}

/** The bots' reactions on one message, by emoji in the order each first appeared. */
export function groupBotReactions(reactions: BotReaction[]): { emoji: string; bots: string[] }[] {
  const groups: { emoji: string; bots: string[] }[] = []
  for (const r of reactions) {
    const group = groups.find((g) => g.emoji === r.emoji)
    if (group) group.bots.push(r.bot)
    else groups.push({ emoji: r.emoji, bots: [r.bot] })
  }
  return groups
}

/** The message a user message replies to, as the host quoted it. */
export interface ReplyQuote {
  id: string
  /** `user`, or the bot that wrote it. */
  author: string
  /** Its text (or file names), at most 500 characters; the part the user selected in it when `part` is set. */
  text: string
  /** The reply answers the part of the message the user selected, not all of it. */
  part?: boolean
  /** The artifact, when it quotes an artifact card: the message is about that artifact. */
  artifact?: string
}

export interface Attachment {
  id: string
  name: string
  size: number
  /** A picture's size in pixels as it shows; missing from other files, and from an older host. */
  width?: number
  height?: number
}

export interface SharedFile extends Attachment {
  sha256: string
  /** A sound the chat plays in place, as the host stamps it; missing (an older host) means a plain file card. */
  playsInChat?: boolean
  /** How the app shows it in place, as the host stamps it; missing means download only. */
  preview?: 'pdf' | 'text'
}

export const isImageName = (name: string) =>
  ['png', 'jpg', 'jpeg', 'heic', 'gif', 'webp', 'tiff', 'bmp'].includes(name.split('.').pop()?.toLowerCase() ?? '')

export const isAudioName = (name: string) => ['mp3', 'm4a', 'wav', 'aac'].includes(name.split('.').pop()?.toLowerCase() ?? '')

/** The largest shared image a chat fetches whole to show. */
const INLINE_BYTES = 20 * 1024 * 1024

/** A shared image small enough to show in the chat. */
export const showsAsImage = (file: SharedFile) => isImageName(file.name) && file.size <= INLINE_BYTES


/** The voice note playing at the top of a message's bubble; none when its files show as their own cards. */
export const voiceNoteOf = (data: EntryData) => {
  const file = data.voiceNote ? data.files?.[0] : undefined
  return file?.playsInChat ? file : undefined
}

export interface ConnectionRequest {
  [key: string]: unknown
}

/** A group that is the conversation between two sides (bots or threads): not in any list, reached from its capsule.
 * `peer` is the other side when it isn't on this computer, `label` its name apart from `place`, the computer it is on. */
export interface Conversation {
  topic?: string | null
  /** Who talks there, in order, each named as the others may see it (a title the host hides never shows). */
  sides?: Party[]
  peer: { id: string; name: string; label?: string; place?: string } | null
  /** The level its side session here runs at now: allow | auto | ask. */
  level: string | null
  /** The members that are threads, which no list shows. */
  threads: { id: string; taskId: string; title: string; botId: string }[]
}

/** A side of a conversation or a member of a group, as a page names it; `bot` is the bot on this computer whose mark it has. */
export interface Party { id: string; name: string; bot?: string }

/** One that was asked and how its answer stands; no `state` for a side that wasn't asked. */
export interface Asked extends Omit<Party, 'name'> { name?: string; state?: RoundState }

/** One with a turn in a group or a conversation now (`working`), or still to answer there. */
export interface Answering extends Party {
  working: boolean
  /** It answers last, once it has read the others. */
  sumsUp: boolean
  activity?: string
  startedAt?: number | null
  needsYou?: boolean
}

/** Where a round of a conversation, or work that was handed out, stands: one set of words on every client. */
export type RoundState = 'waiting' | 'answered' | 'passed' | 'failed' | 'done' | 'stopped'

/** notice: one round of a conversation, or work handed out, in a chat or thread that is a side of it: its capsule. */
export interface ConversationLink {
  /** The page it opens; null for work whose page is gone or never was. */
  id: string | null
  /** The other side's name; the title of handed out work. */
  name: string
  /** The bot on this computer whose mark the other side shows (a thread's is its bot's). */
  bot?: string
  /** Each of the others on a page of three or more. */
  with?: Asked[]
  /** The page is a group the user made: `name` is the group's. */
  group?: boolean
  /** The outside app whose thread the other side is. */
  app?: { label: string }
  topic?: string | null
  state?: RoundState
  /** allow | auto | ask */
  level?: string
  /** Handed out work, not a talk. */
  work?: boolean
  /** It brought a conclusion or an outcome here: it lights the dot and stays out of the folded line. */
  brought?: boolean
  /** What came of it, when it has no page to open. */
  words?: string
}

/** notice: where a round of a page begins, as its divider says it. */
export interface RoundInfo {
  n: number
  /** The rounds whose records it began with, oldest first. */
  carries: { n: number; topic: string | null; state: RoundState | null }[]
  topic?: string | null
  state?: RoundState | null
  level?: string
  open?: boolean
  /** A report opened it. */
  work?: boolean
}

/** notice: what a side of a page handed on to its own chat or thread, where it did. */
export interface Conclusion {
  home: string
  /** Its side, by name; none when the host doesn't say. */
  to?: string | null
  topic?: string | null
  text: string
  level: string
  /** Long enough to fold. */
  foldable?: boolean
}

/** Where a setting's value comes from: `agent`, the user's own agent config (read-only in Codync). */
export type SettingSource = 'agent'

/** When Codync summarizes a bot's chat ahead of time: a preset, or at a size in tokens. */
export type CompactionThreshold = 'early' | 'nearLimit' | 'off' | number

/** The sizes a chat's window allows: `min`..`max` by `step` tokens, and the few a menu lists. */
export interface CompactionSizes {
  min: number
  max: number
  step: number
  presets: number[]
}

/** What the host says of *Compact while idle*'s time and size, in English. `text` and `tokens` are the recommended ones,
 *  `reason` why. A time costs what the last of `past` it reaches says, a size smaller than `tokens` what `under` says.
 *  `minutes` bounds a time of the user's own. */
export interface IdleAdvice {
  time: { text: string; reason: string; past: { minutes: number; note: string }[] }
  size: { tokens: number; reason: string; under: string }
  minutes: { min: number; max: number; presets: number[] }
}

/** "Earlier context was summarized": the harness's summary, when it gave one. */
export interface Compaction {
  summary?: string | null
  /** The host started it ahead of time; otherwise the harness did when its context filled. */
  byHost?: boolean
}

/** What a new conversation carries when the bot's own chat starts over; editable until the next message sends it. */
export interface HandoffCard {
  /** draft · sent · kept */
  status: string
  /** cold · away · full */
  reason?: string
  text?: string
}

/** notice: another agent of the bot's chain carried on, or (`back`) the bot's own is back. */
export interface AgentSwitch {
  /** The host's short reason or return translation key for automatic moves. */
  label?: string
  from: string
  to: string
  back: boolean
  reason: FallbackReason | null
  resetsAt: number | null
  /** What the new agent was told, unfolded under the line. */
  carried: string | null
  /** The user made the switch (another agent or login profile): the next message carries the conversation. */
  manual?: boolean
  /** Where a switch the user made is: its next message hasn't gone yet, it carried the conversation, or nothing. */
  state?: 'pending' | 'handedOff' | 'switched'
  /** Switched to another login of the same agent, which reopened the session it was in: nothing was carried. */
  resumed?: boolean
  /** What the chat calls each side: the agent, with its login profile ("Claude Code (Work)"). */
  fromName?: string
  toName?: string
}

/** A turn that waits for a limit to reset: when it goes out again, and whether it went or the user called it off. */
export interface Resend {
  at: number
  state: 'pending' | 'sent' | 'cancelled'
}

/** The model that reached its own limit and the one that carries on, by name ("Fable", "Opus"). */
export interface ModelFallback {
  agent: string
  from: string
  to: string
  resetsAt?: number
}

/** A choice card's (`request_decision`) lifecycle, as the host writes it in `status`. */
export type DecisionStatus = 'pending' | 'answered' | 'expired'

/** What a labeled tool call's symbol stands for: the app feature a Codync tool acts on, or `mcp` for an outside one. */
export type ToolIconKind =
  | 'task' | 'thread' | 'bot' | 'network' | 'memory' | 'routine' | 'workflow' | 'connector' | 'login' | 'extensions'
  | 'computer' | 'plan' | 'skill' | 'artifact' | 'file' | 'devServer' | 'fallbacks' | 'decision' | 'question' | 'rename'
  | 'react' | 'message' | 'mcp'

/** A tool call in words (`tool` on a tool or permission entry): the host reads every way an agent names an MCP tool. */
export interface ToolLabel {
  /** The server as Codync names it (`chat`), or the outside one's. */
  server: string
  name: string
  /** An English sentence the apps translate through their `{token}` phrases ("Add task: Fix login"). */
  title: string
  icon: ToolIconKind
  /** An outside service's domain, for its logo. */
  site?: string
}

/** `note`: the agent's own words · `phrase`: a sentence of Codync's, translated through its `{token}` phrases · `code`:
 * the command, shortened. */
export interface RequestSummary {
  kind: 'note' | 'phrase' | 'code'
  text: string
}

export interface EntryData {
  conversation?: ConversationLink
  /** The entry of its page a capsule opens at: its round's divider. */
  conversationAnchor?: string
  round?: RoundInfo
  conclusion?: Conclusion
  foldable?: boolean
  /** notice: why a turn ended early (`cancelled`: the user stopped it). */
  stopReason?: string
  /** notice: the agent summarized its context; kept out of the chat. */
  compaction?: Compaction
  /** notice: the bot's chat starts over with this handoff (see `HandoffNotice`). */
  handoff?: HandoffCard
  agentSwitch?: AgentSwitch
  /** notice: every agent of the chain rests, so the turn goes out again once the first resets (`cancelResend`). */
  resend?: Resend
  /** notice: one model of the login reached its own limit, and the next model of that agent carries on. */
  modelFallback?: ModelFallback
  /** notice (error): the bot has no fallbacks and its agent ran out; offers to add one. */
  addFallback?: boolean
  /** notice: its bot's sandbox kept the turn from starting, which its Sandbox settings fix. */
  sandboxSettings?: boolean
  /** notice: the user started a new session here (the bot's menu or `/new`); drawn as a divider, and nothing above it reaches the agent. */
  newSession?: boolean
  /** notice: a bot chain paused near its usage limit; Continue (`continueChain`) lets it go on, once. */
  continueChain?: boolean
  /** notice (info): offers the bot's default project's agent settings (this path); answered with `setProjectSettings`. */
  projectSettings?: string
  /** The offer's answer, once given: it then offers nothing more. */
  projectSettingsAnswer?: 'on' | 'off'
  heading?: string
  connectionRequest?: ConnectionRequest
  /** A memory line an older host put in the chat. Memory lives in the bot's memory settings, so it isn't shown. */
  memory?: unknown
  memoryFile?: unknown
  routineId?: string
  runId?: string
  /** notice: a failed routine run the user can run again (`retryRoutineRun`). */
  retry?: boolean
  text?: string
  final?: boolean
  /** user: queued | sent | cancelled | failed · tool: pending | in_progress | completed | failed · permission: pending | answered | cancelled | expired */
  status?: string
  /** user, agent: the computer that has the group and has yet to get this message; `failed` with `error` once it refused
   * it (`isUndelivered`). */
  waitsFor?: string
  /** user, in a group: the other computer it was written on. */
  fromComputer?: string
  /** user: taken back from the queue before it went out (`unqueue`); no view reads it (`isShown`). */
  removed?: boolean
  /** A queued message Send now handed to the agent, which hasn't said yet whether it takes it: its buttons wait. */
  steering?: boolean
  clientNonce?: string
  title?: string
  toolKind?: string
  /** tool and permission: the call in words, for one of an MCP server's tools (host 2.58.3+); missing for a command or
   * file, which keep `title`: docs/features/chat-messages.md, "Tool calls". */
  tool?: ToolLabel
  /** permission: what the request did, on the one line its answered card folds to; missing where `tool` says it, or the
   * title does. */
  summary?: RequestSummary
  /** permission: the call it allowed failed, and the end of what that call returned. */
  failed?: boolean
  error?: string
  /** tool and permission: the call's arguments, secrets hidden and long values cut by the host. */
  input?: Record<string, unknown>
  /** permission: the whole arguments, without what the card's command and changes already say (host 2.65.0+). */
  arguments?: Record<string, unknown>
  /** permission: what the host says about the request, a line each, in English for the app to translate: that the agent
   * didn't say which action of its script asks (host 2.66.0+). */
  note?: string
  /** tool and permission: the agent's id for the call, so an approval finds the tool entry with what it returned. */
  toolCallId?: string
  /** tool: whether it's the bot's own bookkeeping (composing its message, keeping its memory), left out of the
   * working steps; a host older than 2.25.0 leaves it out, and the steps then leave out the call too. */
  bookkeeping?: boolean
  /** tool: the call that launched the subagent making this one (Claude Code only). */
  parent?: string
  /** tool: what a subagent's launch says about it (Claude Code only). */
  subagent?: Subagent
  output?: string
  diffs?: FileDiff[]
  locations?: { path: string; line?: number }[]
  options?: PermissionOption[]
  selected?: string
  /** permission: the bot's sandbox asks whether it may connect to this domain (`isNetworkRequest`). */
  network?: NetworkRequest
  /** An additive notice card; older clients still display its text. Its `status` is a `DecisionStatus`. */
  decision?: boolean
  /** A bot's message that asks others there: whom, each with how it stands. */
  request?: { to: Asked[] }
  /** A bot wrote it in a group from its own chat, not in a turn there. */
  fromChat?: boolean
  /** What the bot asks the user to choose (`request_decision`). */
  question?: string
  /** decision: the choices, in the order the bot offered them. */
  choices?: string[]
  /** decision: which choice the bot suggests (`choices`' index). */
  recommended?: number | null
  /** decision: `false` when only an option answers it (an agent's own question); missing: own words answer it too. */
  ownWords?: boolean
  /** decision: a bot's side put it up in a conversation: that conversation's id. In the bot's own chat it is the copy of
   * that card, and `name` is whom the conversation is with. */
  page?: { id: string; name?: string }
  /** decision: answered, but the agent hasn't read the answer yet: why (the host's word for it; the card only says that it
   * waits). */
  answerWaits?: string
  /** decision: the bot's chat answered a thread's card for the user, on their word in their message `message`. */
  forUser?: { message?: string }
  /** permission, decision: the last host's card, expired as the host restarted, whose request the agent sent again to the next one: its new card is below. */
  askedAgain?: boolean
  /** permission: the kind of Codync's own action an approval card asks about (`remoteGrant`: another computer's bot
   * asks to use this one; `groupJoin`: another computer's group asks for a bot here); absent for an agent's request, and from a host that doesn't say. */
  actionKind?: string
  command?: string
  detail?: string
  cwd?: string
  entries?: PlanItem[]
  /** notice: info | error */
  style?: string
  author?: string
  /** user: the message this one replies to. */
  replyTo?: ReplyQuote
  reactions?: string[]
  /** The bots' reactions, one per bot, oldest first. */
  botReactions?: BotReaction[]
  attachments?: Attachment[]
  files?: SharedFile[]
  /** agent: `files` holds the voice note of this message, which plays at the top of its bubble. */
  voiceNote?: boolean
  /** agent: an artifact the bot published (or updated) in this turn. */
  artifact?: ArtifactCard
  callSeconds?: number
  /** The voice call it was said in (user), answered during (agent), or that it ends (notice): the chat shows those
   * messages only in the call's conversation. */
  call?: string
  /** user: `voice` when a call's voice wrote it for the user (`send_to_bot`), `host` when the host did (what a
   * thread was told). */
  from?: string
  /** user, in a thread: the thread that sent it (its task's id and title; `ended`: it ended without answering), `app`
   * the outside app that started it, `titleHidden`: `title` is the host's stand-in and isn't shown. agent, in a
   * conversation between bots: the author's thread that asked, `botId` the bot whose work it is. */
  fromThread?: { taskId: string; title: string; botId?: string; ended?: boolean; titleHidden?: boolean; app?: { label: string } }
  /** user, in a thread: the chat passed it on, or an answer to what the thread asked came back. */
  relay?: boolean
  /** user, in a thread: the level the turn that read it was lowered to (`ask`, `auto`); none when it wasn't. */
  held?: string
  /** user: the outside app that wrote it over MCP (host `work::external`). */
  mcp?: { label: string; client: string }
  /** The thread this chat entry comes from (its approval card): its id, and the title of the task it works on. */
  thread?: { id: string; title: string }
  /** The task of the bot's box that thread works on: its id. */
  task?: string | null
  /** notice: what was said on a realtime call, oldest first. */
  transcript?: CallLine[]
  /** notice in a manager's chat (`Created bot …`): the new bot, whose chat it opens (host 2.66.2+). */
  createdBotId?: string
  /** notice in a bot's chat: the plan thread it opens (`Planning · …`, `Working from plan · …`). */
  planThread?: { id: string; title: string }
  /** user: the first message of a plan thread opened from the chat carries the chat's last messages, as plain text. */
  planContext?: string
  /** notice in a plan thread: the version a save made (`Plan saved · v3 · …`), which it opens. */
  planDoc?: { version: number; title: string }
  /** decision: the computer asks it itself (a plan's card): its choices, and its question up to the first blank line, are
   * Codync's words, not a bot's. user: the computer wrote its text (a connection's setup is done). */
  ours?: boolean
  /** decision in a plan thread: its start card, for the plan's `version`. */
  planStart?: { version: number; parts?: unknown[] }
  /** notice in a plan thread: the working threads it started (`Working · … started`). */
  planWork?: string[]
  /** agent in a group: a member's message about a task it started there, read through `groupTaskOf` (`group-task.ts`);
   * `text` keeps an English fallback. */
  groupTask?: unknown
}

export interface Entry {
  id: string
  seq: number
  botId: string
  rev: number
  /** user | agent | thought | tool | plan | permission | notice */
  kind: string
  turn: number
  data: EntryData
  createdAt: number
  updatedAt: number
}

/** A message of the user's waiting behind the bot's work: the computer hasn't given it to the agent yet. */
export function isQueued(e: Entry): boolean {
  return e.kind === 'user' && e.data.status === 'queued'
}

/** Whether the views list `e`: not a message taken back (`unqueue`), nor an option pressed on a choice card that the
 *  agent hasn't read yet, which only its card shows (`answerWaits`). */
export function isShown(e: Entry): boolean {
  return !e.data.removed && !(isQueued(e) && e.data.from === 'decision')
}

const shownOf = new WeakMap<Entry[], Entry[]>()

/**
 * `list` as the views read it (`isShown`): the store keeps the rest, for its rev guard against a late response. One array
 * per list, because the chat's memos depend on its identity.
 */
export function shownEntries(list: Entry[]): Entry[] {
  let shown = shownOf.get(list)
  if (!shown) {
    shown = list.filter(isShown)
    shownOf.set(list, shown)
  }
  return shown
}

/** Chat-visible (Grok Bot model): user messages, final replies, approval cards, notices. */
export function isChat(e: Entry): boolean {
  switch (e.kind) {
    case 'user':
    case 'permission':
      return true
    case 'notice':
      // Only a fresh conversation gets a line: memory lives in the bot's memory settings, a summary keeps the same
      // conversation going, and a kept handoff changed nothing.
      return !e.data.memory && !e.data.memoryFile && !e.data.compaction && e.data.handoff?.status !== 'kept'
    case 'agent':
      return e.data.final === true
    default:
      return false
  }
}

/** Messages a reply can quote: the user's and the bots' final replies, once the computer has them. */
export function isReplyable(e: Entry): boolean {
  return !e.id.startsWith('local-') && (e.kind === 'user' || (e.kind === 'agent' && e.data.final === true))
}

/** The quote a sending reply shows until the computer's own replaces it; of `part`, the text selected in the message, when there is one. */
export function quoteOf(e: Entry, part = ''): ReplyQuote {
  const names = [...(e.data.attachments ?? []), ...(e.data.files ?? [])].map((f) => f.name).join(', ')
  const quote: ReplyQuote = { id: e.id, author: e.kind === 'user' ? 'user' : (e.data.author ?? e.botId), text: (e.data.text || names).slice(0, 500) }
  if (e.data.artifact) quote.artifact = e.data.artifact.id
  else if (part.trim()) Object.assign(quote, { text: part.trim().slice(0, 4000), part: true })
  return quote
}

export interface UsageWindow {
  id: string
  label: string
  percent: number
  resetsAt?: number | null
  resetsText?: string | null
  /** A reading that isn't a share of a cap. Shown instead of the percent, and never the tightest limit. */
  text?: string | null
}

/** "Session" for the 5-hour window, "Opus" for "Weekly · Opus", else the label: a plan window as the Usage page and a
 * thread's ring name it. */
export function windowTitle(w: { label: string }) {
  if (w.label === '5-hour') return 'Session'
  const model = w.label.split(' · ')[1]
  return model ?? w.label
}

/** "62% used": the share of the cap already spent, said so (a bare percent reads as what's left). */
export const usedText = (percent: number, tr: (text: string) => string) =>
  fill(tr('{percent}% used'), { percent: String(Math.round(percent)) })

/** One login profile's plan windows: none while it has no reading yet. */
export interface UsageLoginProfile {
  id: string
  name: string
  windows: UsageWindow[]
  updatedAt: number
  /** Since when its checks fail, which leaves `windows` from before. Absent while they work. */
  failedAt?: number
}

export interface UsageProvider {
  id: string
  name: string
  /** The default login's windows. */
  windows: UsageWindow[]
  source: string
  updatedAt: number
  /** Since when the default login's checks fail, which leaves `windows` from before. Absent while they work. */
  failedAt?: number
  /** The agent's ACP registry id, which its logo goes by. Absent from a host that doesn't name it. */
  registry?: string
  /** What the default login is called, when the agent has login profiles to tell it from. */
  defaultLoginProfile?: string
  /** The agent's signed-in account login profiles, each with its own windows. Absent when it has one login. */
  loginProfiles?: UsageLoginProfile[]
}

/** An agent the Usage screen can show or hide. The host keeps the choice, so every app follows it. */
export interface UsageService {
  id: string
  name: string
  shown: boolean
  /** The agent's ACP registry id, which its logo goes by. */
  registry?: string
}

export interface Usage {
  providers: UsageProvider[]
  /** Absent from a host older than the chooser. */
  services?: UsageService[]
}

/** Which model of the bot's own agent dreaming runs on: the bot's, the agent's cheapest, or one per agent. */
export const DREAM_MODEL_RULES = ['same', 'cheapest', 'perAgent'] as const
export type DreamModelRule = (typeof DREAM_MODEL_RULES)[number]

export interface Backend {
  id: string
  name: string
  /** Its cheapest model, an alias the agent moves to its newest release (Claude's `haiku`); null where it has none. */
  cheapest?: string | null
  available: boolean
  command: string
  installHint: string
  registry?: string
  description?: string
  installed?: boolean
  curated?: boolean
  signedIn?: boolean
  /** Whether the computer's own login of it is there to run on (`hasDefaultLogin`; absent from older hosts). */
  defaultLogin?: boolean
  canInstall?: boolean
  /** Only for an agent that runs on Node.js, on a computer without its own: Codync's copy is missing or added. */
  node?: 'missing' | 'added' | null
  /** Its login profiles beside the default one (absent from older hosts, which hide the feature). */
  loginProfiles?: LoginProfile[]
  /** The login the computer already has, beside `loginProfiles`: the name the user gave it and who it signs in, when known. */
  defaultLoginProfile?: { name: string | null; label?: string | null; email?: string | null }
  /** How an account profile of it signs in: its CLI in a terminal, or the agent itself in a browser on the computer. Null: it keeps one sign-in of its own, so it only takes API key profiles. */
  loginProfileSignIn?: 'terminal' | 'browser' | null
  /** The variable names its API key usually goes in, which the key form starts with. */
  loginKeys?: string[]
  /** True when the host lists this agent's MCP servers per login (`agentMcp`). Absent on older hosts. */
  agentMcp?: boolean
  agentMcpOffHint?: string
}

/** One more login to an agent, beside the one the computer already has: the agent's own sign-in in a folder of the profile's (`account`), or named environment variables (`apiKey`). */
export interface LoginProfile {
  id: string
  kind: 'account' | 'apiKey'
  /** The user's name for it, else who it signs in once it has. */
  name: string | null
  /** The name the user gave it. */
  label?: string | null
  email?: string | null
  signedIn: boolean
  /** An API key profile's variable names; their values never leave the host. */
  vars?: string[]
}

/** Whether `backend`'s default login (the one the computer already has) is there to run on, so the agent pickers list it:
 *  the host says; an older one doesn't, so any not known to be signed out is. */
export const hasDefaultLogin = (backend: Backend): boolean => backend.defaultLogin ?? backend.signedIn !== false

/** The login profiles a bot on `backend` can pick. One that isn't signed in can't run a bot; `picked`, the bot's own, stays listed so its row shows it. */
export const loginProfileChoices = (backend: Backend, picked: string | null): LoginProfile[] =>
  (backend.loginProfiles ?? []).filter((p) => p.signedIn || p.id === picked)

export interface ScreenDisplay {
  id: number
  name: string
  width: number
  height: number
  main: boolean
}

/** The browser bots of a computer get (`hello.browser`, then the `browser` event): whether it can have one there, and how
 * its download goes, once for all of them. */
export interface BrowserState {
  preferences?: { idleMinutes: 10 | 30; mutedBots: string[] }
  shareAddress?: boolean
  supported: boolean
  /** `text`: why it failed, in the computer's words (English, a phrase of the catalogs). */
  setup: { state: 'missing' | 'downloading' | 'ready' | 'failed'; percent?: number; text?: string }
  /** The conversations whose browser is open. Absent from hosts that offer no live view. */
  open?: OpenBrowser[]
}

/** Who has a bot's browser: the bot, the user in this conversation, or the user in another one of the bot. */
export type BrowserControl = 'bot' | 'user' | 'elsewhere'

/** One conversation's tabs in its bot's browser. */
export interface OpenBrowser {
  ownerId?: string
  instance?: string
  /** The chat or thread. */
  botId: string
  /** The site in front; null on a blank page. */
  site: string | null
  control: BrowserControl
  /** The bot asked the user to do something there. */
  asks: boolean
}

export type BrowserDetails = { open: false } | {
  open: true
  instance: string
  ownerId: string
  botId: string
  control: BrowserControl
  asks: boolean
  inactiveSeconds: number
  tabs: { id: string; site: string | null }[]
}

/** What `browserFrame` answers: the tab in front, with a picture when it isn't the one asked from. */
export type BrowserFrame =
  | { open: false }
  | {
      open: true
      number: number
      instance?: string
      control: BrowserControl
      url: string | null
      dialog: BrowserDialog | null
      picture?: BrowserPicture
    }

/** A question the page asks (`alert`, `confirm`, `prompt`…). */
export interface BrowserDialog { kind: string; text: string }

export interface BrowserPicture { jpeg: string; width: number; height: number }

/** What the user does in the browser (`browserInput`); places are parts of the picture, from 0 to 1. */
export type BrowserInput =
  | { type: 'pointer'; phase: 'down' | 'move' | 'drag' | 'up'; x: number; y: number; button?: 'left' | 'middle' | 'right'; count?: number }
  | { type: 'scroll'; x: number; y: number; dx: number; dy: number }
  | { type: 'text'; text: string }
  | { type: 'key'; key: string; shift?: boolean }
  | { type: 'selectAll' | 'back' | 'forward' | 'reload' }
  | { type: 'go'; url: string }
  | { type: 'dialog'; accept: boolean; text?: string }

/** Whether bots can use a computer, or people view its screen, and why not. */
export interface ScreenCapability {
  feature: 'computerUse' | 'remoteScreen'
  level: 'full' | 'partial' | 'unsupported'
  /** What bots act through: the computer-use driver, or GNOME's and KDE's portal. */
  backend?: 'driver' | 'portal'
  /** The host's name for it; one this app doesn't know shows no explanation. */
  reason?: string
  /** The package or version `reason` is about. */
  detail?: string
}

export interface ScreenState {
  /** The helper's display name in operating-system permission settings. */
  permissionApp?: string
  enabled: boolean
  connected: boolean
  platform: string
  capture: boolean
  input: boolean
  displays: ScreenDisplay[]
  userControl: boolean
  agentBot?: string | null
  /** Who `agentBot` is, for one that isn't a bot here (another computer's: "lead on laptop"); null from older hosts. */
  agentName?: string | null
  /** Bots with computer use can act here (Windows: always; elsewhere Remote screen is on). */
  computerUse: boolean
  /** What this computer can do and why not; empty from a host that doesn't say. */
  capabilities: ScreenCapability[]
  viewers: number
}

export function normalizeScreen(raw: Partial<ScreenState> | undefined | null): ScreenState | null {
  if (!raw) return null
  return {
    enabled: raw.enabled ?? false,
    connected: raw.connected ?? false,
    platform: raw.platform ?? '',
    permissionApp: raw.permissionApp,
    capture: raw.capture ?? false,
    input: raw.input ?? false,
    displays: raw.displays ?? [],
    userControl: raw.userControl ?? false,
    agentBot: raw.agentBot ?? null,
    agentName: raw.agentName ?? null,
    computerUse: raw.computerUse ?? false,
    capabilities: raw.capabilities ?? [],
    viewers: raw.viewers ?? 0,
  }
}

export interface Hello {
  iconsRevision?: number
  icons?: import('./custom-icons').CustomIcons
  hostId: string
  name: string
  version: string
  /** The host's store schema, which the mirror's rows were synced under (absent from older hosts). */
  schema?: number
  os: string
  device?: string
  home?: string
  backends: Backend[]
  rev: number
  screen?: ScreenState
  urls?: string[]
  computerId?: string
  signKey?: string
  boxKey?: string
  minApp?: string
  /** `installHostUpdate` can update this computer (absent before hosts could be updated from a client). */
  canUpdate?: boolean
  /** The latest release the computer found; null while unknown (development builds, Homebrew, Windows; absent from older hosts). */
  latestVersion?: string | null
  /** Bots' agents outlive the host, so an update doesn't interrupt them (absent from older hosts: it does). */
  keepsWork?: boolean
  cloud?: string | null
  /** Product analytics on this computer: on unless its owner turned it off. */
  analytics?: boolean
  /** The browser a bot can get (`Bot.browser`). Absent from older hosts, which have none. */
  browser?: BrowserState
  /** A bot with a new message moves to the top of the roster (`setAutoOrder`). Absent from older hosts. */
  autoOrder?: boolean
  /** The Threads lists show bot-started threads' status marks (`setBotThreadStatus`, off by default). Absent from
   * older hosts, which hide nothing. */
  botThreadStatus?: boolean
  /** What this computer's sandbox can enforce; a bot's Sandbox section shows its `gaps`. Absent from older hosts. */
  sandbox?: { support: 'full' | 'partial' | 'unsupported'; gaps?: string[]; reason?: string }
  /** Days after a thread last ended that the computer deletes it, 0 never (`setThreadKeepDays`); it lists older threads
   * (`olderThreads`). Absent from older hosts. */
  threadKeepDays?: number
  /** The user can start a thread with a bot themselves (`startThread`). Absent from older hosts. */
  startThread?: boolean
  /** A thread may start without a bot, on an agent the user names (`startThread` without `botId`). */
  threadsWithoutBot?: boolean
  /** A thread may be started to build one workflow (`startThread` with `setup.workflow`). */
  workflowThreads?: boolean
  /** A thread may be started on a login of its agent (`startThread` with `setup.loginProfile`). */
  threadLogins?: boolean
  /** A thread may start with files (`startThread` with `attachments`; `upload` without `botId` for one without a bot). */
  threadFiles?: boolean
  /** A routine may name the folder its runs work in (`saveRoutine` with `folder`). Absent from older hosts. */
  routineFolder?: boolean
  /** `resetCredentials` can be used on this computer (absent from older hosts, false on a Codync Cloud computer). */
  credentialsReset?: boolean
  /** `exportBots` writes this computer's bots to a file Import bots reads. Absent from older hosts. */
  botExport?: boolean
  /** The host can store workflows. Missing means it cannot. */
  workflows?: boolean
  /** Bots have `projects` and `worktreeMode`, and `cwd` is always the bot's own folder. */
  projects?: boolean
  /** A new thread may name its place in a git project (`startThread` with `setup.place`). */
  threadPlace?: boolean
  /** Bots have `sharedFolders`, linked into each new worktree of their projects. */
  worktreeFill?: boolean
  /** A thread without a bot sent no `cwd` gets a folder of its own (an older host: the home folder). */
  threadFolders?: boolean
  /** A bot's `maxThreads` may be null: no limit on its threads at once. */
  unlimitedThreads?: boolean
  /** The most a bot's `maxThreads` may be; a host without it takes up to 6. */
  maxThreadsLimit?: number
  /** Work rows name their thread's `model` (and `loginProfile`), which `setThreadModel` switches. */
  threadModel?: boolean
  /** `setThreadModel` also switches the thread's agent and login (`backend`, `loginProfile`). */
  threadAgent?: boolean
  /** A thread can be renamed (`renameWork`). */
  renameThreads?: boolean
  /** A routine's run takes messages like any thread (`talk` false only before its thread is there), and can be
   *  renamed. Absent from older hosts, whose runs take none and keep their name. */
  routineRunsTalk?: boolean
  /** A bot whose every agent rests sends its turn again once the first resets (`setAutoResend`; on by default).
   *  Absent from older hosts. */
  autoResend?: boolean
  /** A bot chat's message box picks the bot's own agent, login and model with `setChatModel`. */
  chatModel?: boolean
  /** A thread picked onto its own agent goes back to its bot's (`setThreadModel` with `follow`). */
  threadFollow?: boolean
  /** Plan threads: `/plan`, `readPlan`, and plan rows on `work` (`plans.ts`). */
  planThreads?: boolean
  /** `registerDevice` takes a `level` and a bot takes `notificationLevel`. */
  notificationLevels?: boolean
  /** A thread's permissions, Fast mode and compaction change in its model panel (`setThreadOptions`; work rows carry
   *  `fastMode` and `compaction`), and Thread settings have their own (`threadMode`, `threadFastMode`,
   *  `threadCompaction`). */
  threadOptions?: boolean
  /** A group there takes bots of the user's other computers (`groupBots`). */
  groupsAcross?: boolean
}

export interface PairingInfo {
  pairingUrl: string
  urls: string[]
  expiresAt?: number
}

export interface DirItem {
  name: string
  path: string
  isGit: boolean
}

export interface RecentWorkspace { path: string; usedAt: number }

export interface DirListing {
  recent?: RecentWorkspace[]
  ancestors?: DirItem[]
  path: string
  parent?: string | null
  isGit: boolean
  dirs: DirItem[]
}

/** A pending request as the computer shows it (loopback `accessRequests`). */
export interface AccessRequest {
  requestId: string
  deviceKey: string
  deviceName: string
  platform?: string | null
  email?: string | null
  /** The SAS; nil until the phone revealed its nonce (Approve stays disabled). */
  code?: string | null
  createdAt?: number | null
  expiresAt?: number | null
}

/** A signed-in phone that scanned a computer in no account, waiting to be let in (loopback `pairingRequests`). */
export interface PairingRequest {
  requestId: string
  deviceName: string
  platform?: string | null
  /** The phone's account, which the computer can join. */
  email?: string | null
  /** The 6 digits the phone shows too. */
  code: string
  /** The phone is signed in and the Codync cloud is on, so the computer can join its account. */
  canJoin?: boolean | null
  /** The computer can stay out of an account: the phone then connects only over Wi-Fi or Tailscale. */
  phoneOnly?: boolean | null
  /** The phones that lose access if the computer joins. */
  removes?: string[] | null
  expiresAt?: number | null
}

/** A device the host authorized (loopback `devices`). */
export interface AuthorizedDevice {
  key: string
  name: string
  platform?: string | null
  /** `local` (QR) or `account`. */
  source: string
  scopes?: string[]
  leaseUntil?: number | null
  createdAt?: number | null
  lastSeenAt?: number | null
  connected?: boolean | null
}

export interface CloudOwner {
  userId: string
  email?: string | null
}

/** `code`: compare the 6-digit code at the computer; `auto`: let account devices in. */
export type AccountApproval = 'code' | 'auto'

export interface CloudStatus {
  enabled: boolean
  url?: string | null
  /** A private relay's registration token is saved (the token itself never leaves the host). */
  tokenSet?: boolean | null
  registered?: boolean | null
  connected?: boolean | null
  owner?: CloudOwner | null
  lastError?: string | null
  approval?: AccountApproval | null
  /** Whose relay: a `private` one has no account, access requests or relayed screen. Absent from older hosts (always Codync's). */
  relay?: 'codync' | 'private' | null
  /** The user's cloud assistant may message this computer's bots (`setAssistants`). */
  assistants?: boolean | null
  /** In no account while it could join one: a signed-in phone that pairs asks to bring it into its account. Absent from older hosts. */
  canJoinAccount?: boolean | null
  /** Turned on, the cloud would leave it in no account on a Codync cloud; known with the cloud off too. Absent from older hosts, which just turn on. */
  joinsAccountOnEnable?: boolean | null
}

export interface ClaimSignature {
  computerId: string
  signKey: string
  boxKey: string
  name: string
  platform: string
  device?: string | null
  version: string
  sig: string
}

/** A computer this device talks to. Holds no secrets: only pinned public keys and addresses. */
export interface Computer {
  id: string
  name: string
  signKey: string
  boxKey?: string | null
  urls: string[]
  cloud?: string | null
  device?: string | null
  color?: string | null
}

/** Create / update payload for a bot. */
export interface BotDraft {
  id?: string
  name: string
  description: string
  avatarColor: string
  avatarShape: string
  backend: string
  command?: string | null
  /** Null for the login the computer already has: sent as is, so the host clears it. */
  loginProfile?: string | null
  cwd: string
  /** Null for the agent's default: sent as is, so the host clears it. */
  mode?: string | null
  model?: string | null
  modelOptions?: Record<string, string>
  fastMode?: boolean
  fallbacks?: Fallback[]
  selfFallbacks?: boolean
  /** Left out for a host before Thread settings; null turns it off. */
  threadAgent?: Fallback | null
  threadFallbacks?: Fallback[]
  /** With Thread settings on, the threads' own; null follows the chat's. Left out where the bot has none. */
  threadMode?: string | null
  threadFastMode?: boolean | null
  threadCompaction?: CompactionThreshold | null
  pinned?: boolean
  /** A name puts the bot in that roster section, null takes it out; left out, the host keeps it. */
  section?: string | null
  hidden?: boolean
  notify?: boolean | null
  notificationLevel?: NotificationLevel | null
  connectors?: string[]
  skills?: string[]
  computer?: boolean
  browser?: boolean
  manageTeam?: boolean
  offeredToNetwork?: boolean
  reachableByAssistants?: boolean
  sharedMemory?: boolean
  harnessMemory?: boolean
  codyncMemory?: boolean
  rememberPerson?: boolean
  dreamAgent?: Fallback | null
  dreamModelRule?: DreamModelRule
  dreamModels?: Record<string, string>
  dreamIdleMinutes?: number
  dreamBatch?: number
  /** Left out where the bot has none: the host keeps what it has. */
  compaction?: CompactionThreshold
  /** The bot's own switches; left out where the bot has none or the user's agent config decides them (`…From`), so
   *  a value read from that config is never saved as the bot's. Left out, the host keeps what it has. */
  idleCompaction?: boolean
  cacheWarming?: boolean
  /** *Compact while idle*'s own time and size, null for the recommended ones; left out for a host without them. */
  idleCompactionAfter?: number | null
  idleCompactionSize?: number | null
  /** The most threads at once, 1 to 99 or null for no limit; left out for a host before the box. */
  maxThreads?: number | null
  /** Left out for a host before worktrees, and for one with `worktreeMode`. */
  threadWorktrees?: boolean
  /** Left out for a host before the setting, as are the other usage brakes'. */
  slowNearLimit?: boolean
  slowNearLimitPercent?: number
  pauseNearLimit?: boolean
  pauseNearLimitPercent?: number
  /** Left out where the bot has no such switch. */
  agentMessaging?: boolean
  harnessMcp?: boolean
  /** Only the limits changed here: the host merges them into the saved ones, so another device's change to another
   * limit stays. */
  limits?: Record<string, Limit>
  /** The whole list, the default first; left out for a host before projects. */
  projects?: string[]
  /** Left out for a host before projects. */
  worktreeMode?: WorktreeMode
  /** The whole map, per project; left out for a host before shared folders. */
  sharedFolders?: Record<string, string[]>
}

export function draftOf(bot: Bot): BotDraft {
  return {
    id: bot.id,
    name: bot.name,
    description: bot.description,
    avatarColor: bot.avatarColor,
    avatarShape: bot.avatarShape,
    backend: bot.backend,
    command: bot.command ?? null,
    loginProfile: bot.loginProfile ?? null,
    cwd: bot.managedWorkspace ? '' : bot.cwd,
    mode: bot.mode,
    model: bot.model ?? null,
    modelOptions: bot.modelOptions,
    fastMode: bot.fastMode,
    fallbacks: bot.fallbacks,
    selfFallbacks: bot.selfFallbacks ?? undefined,
    ...(bot.threadFallbacks === null ? {} : { threadAgent: bot.threadAgent, threadFallbacks: bot.threadFallbacks }),
    ...(bot.threadMode === null ? {} : { threadMode: bot.threadMode }),
    ...(bot.threadFastMode === null ? {} : { threadFastMode: bot.threadFastMode }),
    ...(bot.threadCompaction === null ? {} : { threadCompaction: bot.threadCompaction }),
    pinned: bot.pinned,
    hidden: bot.hidden,
    notify: bot.notify ?? null,
    notificationLevel: bot.notificationLevel ?? null,
    connectors: bot.connectors,
    skills: bot.skills,
    computer: bot.computer,
    browser: bot.browser,
    manageTeam: bot.manageTeam ?? undefined,
    offeredToNetwork: bot.offeredToNetwork ?? undefined,
    reachableByAssistants: bot.reachableByAssistants ?? undefined,
    compaction: bot.compaction ?? undefined,
    ...(bot.idleCompaction === null || bot.idleCompactionFrom ? {} : { idleCompaction: bot.idleCompaction }),
    ...(bot.cacheWarming === null || bot.cacheWarmingFrom ? {} : { cacheWarming: bot.cacheWarming }),
    ...(bot.idleCompactionAdvice === null ? {} : { idleCompactionAfter: bot.idleCompactionAfter, idleCompactionSize: bot.idleCompactionSize }),
    maxThreads: wireMaxThreads(bot.maxThreads),
    slowNearLimit: bot.slowNearLimit ?? undefined,
    slowNearLimitPercent: bot.slowNearLimitPercent ?? undefined,
    pauseNearLimit: bot.pauseNearLimit ?? undefined,
    pauseNearLimitPercent: bot.pauseNearLimitPercent ?? undefined,
    agentMessaging: bot.agentMessaging ?? undefined,
    harnessMcp: bot.harnessMcp ?? undefined,
    ...(bot.worktreeMode === null
      ? { threadWorktrees: bot.threadWorktrees ?? undefined }
      : { projects: bot.projects, worktreeMode: bot.worktreeMode }),
    ...(bot.sharedFolders === null ? {} : { sharedFolders: bot.sharedFolders }),
  }
}

export interface GroupDraft {
  id?: string
  kind: 'group'
  name: string
  description: string
  members: string[]
  /** The bots of other computers, by address; left out where the computer takes none (`hello.groupsAcross`). */
  remoteMembers?: { id: string }[]
  pinned?: boolean
  /** Only the limits changed here (`Bot.limits`). */
  limits?: Record<string, Limit>
}
