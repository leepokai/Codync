import { listedModels, type AgentModels } from './agent-models.ts'
import { clockTime } from './clock-time.ts'
import { hasDefaultLogin, isGroup, type Backend, type Bot, type BotDraft, type CompactionThreshold, type Fallback, type FallbackReason, type ModelFallback, type ModelPick, type Resend, type Resting } from './models.ts'

/** A login of the chain: an agent on one of its login profiles, or (none) on the login the computer already has. */
export type Login = { backend: string; loginProfile?: string | null }

/** Two steps are on the same login when they run the same agent on the same login. */
export const sameLogin = (a: Login, b: Login) => a.backend === b.backend && (a.loginProfile ?? null) === (b.loginProfile ?? null)

/** A step of the chain: a login and the model it runs (none: the agent's default). */
export type Step = Login & { model?: string | null }

/** A model as the chain compares it: none, empty and `default` are all the agent's default (the host's `step_key`). */
const chainModel = (model?: string | null) => (model && model !== 'default' ? model : null)

/** Two steps are the same when they run the same login on the same model: one login comes again on another model. */
export const sameStep = (a: Step, b: Step) => sameLogin(a, b) && chainModel(a.model) === chainModel(b.model)

/** `step`'s rest, while it lasts (the host's `step_rest`): its whole login's, else its own model's there. Another model's
 *  leaves it free. */
export function restOf(bot: Bot, step: Step, now: number): Resting | null {
  const rests = bot.resting.filter((r) => sameLogin({ backend: r.agent, loginProfile: r.loginProfile }, step) && r.until > now)
  return rests.find((r) => !r.model) ?? rests.find((r) => restsModel(r, step.model)) ?? null
}

/** Whether `rest`, one model's alone, is `model`'s, as the host names it (`rest::model_key`): Claude Code's by family (its
 *  default is Opus), any other agent's by its id. */
const restsModel = (rest: Resting, model?: string | null) => {
  const runs = chainModel(model)
  return rest.agent === 'claude' ? (runs ?? 'opus').toLowerCase().includes(rest.model ?? '') : rest.model === (runs ?? 'default')
}

/** What a seat of the model panel says while its login rests: when its usage resets, or why it can't answer ("Signed out");
 *  while only some of its models rest, the same of the first to end (`model` its name, `modelName`: "Fable · Resets
 *  3:00 PM"). Null while nothing of it rests. */
export function seatRest(resting: Resting[], login: Login, now: number): (FallbackPhrase & { model?: string }) | null {
  const rests = resting.filter((r) => sameLogin({ backend: r.agent, loginProfile: r.loginProfile }, login) && r.until > now)
  const whole = rests.find((r) => !r.model)
  if (whole) return restShortLine(whole, now)
  const first = rests.reduce<Resting | undefined>((a, r) => (a && a.until <= r.until ? a : r), undefined)
  return first?.model ? { ...restShortLine(first, now), model: modelName(first.agent, first.model) } : null
}

/** A rest in short, as the phones' `shortLine`: "Resets 3:00 PM" at a usage limit, else why it rests ("Signed out"). */
const restShortLine = (rest: Pick<Resting, 'until' | 'reason'>, now: number): FallbackPhrase =>
  rest.reason === 'usageLimit' ? { key: 'Resets {time}', values: { time: clockTime(rest.until, now) } } : { key: restReason(rest.reason), values: {} }

/** A resting model as the user reads it: Claude Code's by its family ("fable" → "Fable"), any other agent's by its id, as
 *  its provider writes it (`default`: the agent's own, for the view to translate). */
const modelName = (agent: string, model: string) => (agent === 'claude' ? model.charAt(0).toUpperCase() + model.slice(1) : model)

/** The logins of agent `backend` a step can run on: its login profiles that are signed in and, first as `null`, the
 *  computer's own while it's there (`hasDefaultLogin`). Empty: nothing to run the agent on, so no picker lists it. */
export function agentLogins(backend: Backend): (string | null)[] {
  const own: (string | null)[] = hasDefaultLogin(backend) ? [null] : []
  return own.concat((backend.loginProfiles ?? []).filter((p) => p.signedIn).map((p) => p.id))
}

/** The first agent that can run here with a login, on its first one (none: no agent has a login). */
export function firstLogin(backends: Backend[]): Login | undefined {
  const first = backends.find((b) => b.available && agentLogins(b).length)
  return first && { backend: first.id, loginProfile: agentLogins(first)[0] }
}

/** Where dreaming starts when the user picks its agent: the bot's own agent and login, else (a custom command, which the
 *  apps can't pick) the first login here. None: no agent to pick, so dreaming stays on the bot's. */
export function dreamLogin(bot: Login, backends: Backend[]): Login | undefined {
  if (backends.some((b) => b.id === bot.backend)) return { backend: bot.backend, loginProfile: bot.loginProfile ?? null }
  return firstLogin(backends)
}

/** What a thread without a bot starts on until the user picks: Claude Code's default login where it's there, else the
 *  first login here (the phones' `defaultLogin`). With no login at all still an agent, so the thread says what's missing;
 *  `profiles` is false for a host that starts threads on default logins only. */
export function plainLogin(backends: Backend[], profiles: boolean): Login {
  const able = profiles ? backends : backends.filter(hasDefaultLogin)
  const claude = able.find((b) => b.id === 'claude' && b.available && hasDefaultLogin(b))
  const start = claude ? { backend: claude.id, loginProfile: null } : firstLogin(able)
  return start ?? { backend: backends.find((b) => b.available)?.id ?? '', loginProfile: null }
}

/** What a thread with `bot` starts on until the user picks, as the host starts it (`fallback::threads`; the phones'
 *  `threadsAgent`): with Thread settings on its threads' agent, else its own, each with its login and model. */
export const threadsAgent = (bot: Pick<Bot, 'backend' | 'loginProfile' | 'model' | 'modelOptions' | 'threadAgent'>): Fallback =>
  bot.threadAgent ?? { backend: bot.backend, loginProfile: bot.loginProfile ?? null, model: bot.model ?? null, modelOptions: bot.modelOptions }

/** The logins of agent `backend` the chain (`taken`) doesn't have yet. A login it has comes again only on another model. */
export function freeLogins(backend: Backend, taken: Login[]): (string | null)[] {
  return agentLogins(backend).filter((loginProfile) => !taken.some((t) => sameLogin(t, { backend: backend.id, loginProfile })))
}

/** The logins `step` can pick on its agent: every signed-in one (a login the chain has, on another model), and its own,
 *  even one that has signed out since. */
export function stepLogins(agent: Backend, step: Login): (string | null)[] {
  const all = agentLogins(agent)
  const own = step.loginProfile ?? null
  return all.includes(own) ? all : [...all, own]
}

/** A step on `agent`: `own` (the step before it changed agent) when it's on that agent, else the agent's first login
 *  the chain (`taken`) doesn't have (else its first: the user picks another model there) with its default model. */
export const stepOn = (agent: Backend, taken: Login[], own: Fallback | null = null): Fallback =>
  own?.backend === agent.id
    ? own
    : { backend: agent.id, loginProfile: freeLogins(agent, taken)[0] ?? null, model: null, modelOptions: {} }

/** A login's model list as the computer gave it last; null while it hasn't come. */
export type ModelsOf = (login: Login) => AgentModels | null

/** The step `login` can take in a chain that has `taken`: `keep` there (its model and settings) where no step has that
 *  model, else the agent's default on a login the chain doesn't have, else the first listed model it doesn't run yet (the
 *  default last). `used`: it runs every model it lists; `unknown`: its list hasn't come, or is empty, so nobody can say. */
export function freeStep(login: Login, taken: Step[], models: AgentModels | null, keep: Fallback | null = null): Fallback | 'used' | 'unknown' {
  const on = { ...keep, backend: login.backend, loginProfile: login.loginProfile ?? null }
  const free = (model: string | null) => !taken.some((t) => sameStep(t, { ...on, model }))
  if (keep && free(keep.model ?? null)) return { ...keep, ...on }
  const listed = listedModels(models)
  const model = taken.some((t) => sameLogin(t, on)) ? [...listed, null].find(free) : null
  if (model !== undefined) return { ...on, model, modelOptions: {} }
  return listed.length ? 'used' : 'unknown'
}

/** One choice of the fallback editor's +: the step it adds, and whether it is suggested (another login of the head's
 *  agent, which picks up the same session, so nothing of the conversation is lost). One that isn't opens on its pickers.
 *  `unknown`: the login runs its default model already and its list hasn't come, so it can't be added yet. */
export interface AddChoice { step: Fallback; suggested: boolean; unknown?: boolean }

/** What the fallback editor's + offers: first the head's agent on its other signed-in logins the chain (`taken`) doesn't
 *  have, each on the head's model; then that agent's logins the chain has, each on a model it doesn't run yet (a plan that
 *  counts each model's usage apart: Opus, then Sonnet); then every other installed agent's, the logins the chain doesn't
 *  have first. A login that runs all its models already isn't offered; one whose list hasn't come comes last. */
export function addChoices(backends: Backend[], head: Step & { modelOptions?: Record<string, string> }, taken: Step[], models: ModelsOf): AddChoice[] {
  const own = backends.find((b) => b.id === head.backend && b.id !== 'custom')
  const logins = own ? freeLogins(own, taken) : []
  const suggested = logins.map((loginProfile) => ({ step: { backend: head.backend, loginProfile, model: head.model ?? null, modelOptions: head.modelOptions ?? {} }, suggested: true }))
  const onLogin = (backend: string, loginProfile: string | null): AddChoice[] => {
    const step = freeStep({ backend, loginProfile }, taken, models({ backend, loginProfile }))
    if (step === 'used') return []
    return [step === 'unknown' ? { step: { backend, loginProfile, model: null, modelOptions: {} }, suggested: false, unknown: true } : { step, suggested: false }]
  }
  const again = (b: Backend, all: (string | null)[]) => all.filter((p) => !freeLogins(b, taken).includes(p))
  const rest = [
    ...(own ? again(own, stepLogins(own, head)).flatMap((p) => onLogin(own.id, p)) : []),
    ...backends.filter((b) => b.id !== head.backend && b.available)
      .flatMap((b) => [...freeLogins(b, taken), ...again(b, agentLogins(b))].flatMap((p) => onLogin(b.id, p))),
  ]
  // The ones that can't be added yet go last.
  return [...suggested, ...rest.filter((c) => !c.unknown), ...rest.filter((c) => c.unknown)]
}

/** The agent a bot runs on right now: its fallback's while it's on one. */
export const runningAgent = (bot: Bot) => bot.agentStep?.agent ?? bot.backend

/** What a bot's chat runs on now, as its message box shows it: the fallback it is on (`fallback`), else its own agent. */
export interface ChatRun { login: Login; model: ModelPick; fallback: boolean }

export function chatRun(bot: Bot): ChatRun {
  const step = bot.agentStep
  return step
    ? { login: { backend: step.agent, loginProfile: step.loginProfile ?? null }, model: { id: step.model, options: step.modelOptions ?? {} }, fallback: true }
    : { login: { backend: bot.backend, loginProfile: bot.loginProfile }, model: { id: bot.model ?? null, options: bot.modelOptions }, fallback: false }
}

/** The bots run more than one agent, so the roster marks each with its agent's logo. */
export const mixesAgents = (bots: Bot[]) => new Set(bots.filter((b) => !isGroup(b)).map(runningAgent)).size > 1

/** A resting agent's second line: "Usage resets 3:00 PM", or "Resting until 3:00 PM". */
export const restLine = (rest: Resting, now: number) =>
  `${rest.reason === 'usageLimit' ? 'Usage resets' : 'Resting until'} ${clockTime(rest.until, now)}`

/** Why an agent rests, in the banner's words: "is signed out", "is rate limited"… A usage limit says when it resets instead, and a missing model or mode never rests an agent (`rest::record`). */
export function restPhrase(reason: FallbackReason): string {
  switch (reason) {
    case 'outOfCredits': return 'is out of credits'
    case 'rateLimited': return 'is rate limited'
    case 'overloaded': return 'is overloaded'
    case 'signedOut': return 'is signed out'
    case 'notStarting': return "couldn't start"
    default: return "can't answer"
  }
}

/** A sentence before it's translated: the phrase, and the names to put in once it's read in the app's language. */
export interface FallbackPhrase {
  key: string
  values: Record<string, string>
}

/** A chat or thread on a fallback step: the step, the login heading its chain, that one's rest, and whether it is back
 *  (it rests no more: the next message goes back to it). */
export interface FallbackState {
  step: Step
  head: Step
  headRest: { until: number; reason: FallbackReason } | null
  headBack: boolean
}

/** A bot's chat on a fallback, as a `FallbackState`; null on its own agent. */
export function chatFallback(bot: Bot, now: number): FallbackState | null {
  const step = bot.agentStep && { backend: bot.agentStep.agent, loginProfile: bot.agentStep.loginProfile, model: bot.agentStep.model }
  // The host says how the head rests; an older one doesn't.
  const headRest = bot.agentStep?.headRest !== undefined ? bot.agentStep.headRest : restOf(bot, bot, now)
  return step && { step, head: { backend: bot.backend, loginProfile: bot.loginProfile, model: bot.model }, headRest, headBack: bot.agentStep?.headBack === true }
}

/** The names a fallback's lines put in: the step and the head. `name` says what to call a login ("Claude Code (Work)" on
 *  a login profile); `own` asks for the computer's own login by its name too, which tells two logins of one agent apart.
 *  Two models of one login are told apart by their models ("Claude Code · opus"; `defaultModel`: the agent's default). */
export function fallbackNames(state: FallbackState, name: (login: Login, own: boolean) => string, defaultModel = 'Default') {
  if (sameLogin(state.step, state.head)) {
    const named = (s: Step) => `${name(s, false)} · ${chainModel(s.model) ?? defaultModel}`
    return { to: named(state.step), own: named(state.head) }
  }
  const same = state.step.backend === state.head.backend
  return { to: name(state.step, same), own: name(state.head, same) }
}

/**
 * Why a chat or thread is on a fallback, as a phrase and its names: its head is back (the next message goes back to
 * it), resets at a time (a usage limit), rests for another reason (signed out, rate limited…), or can't answer.
 * Translating the phrase before the names go in keeps a name that holds " while " from being read as the sentence's own word.
 */
export function fallbackPhrase(state: FallbackState, name: (login: Login, own: boolean) => string, now: number, defaultModel = 'Default'): FallbackPhrase {
  const { to, own } = fallbackNames(state, name, defaultModel)
  if (state.headBack) return { key: '{own} has recovered; your next message goes back to it', values: { own } }
  const rest = state.headRest && state.headRest.until > now ? state.headRest : null
  if (!rest) return { key: "Using {to} while {own} can't answer", values: { to, own } }
  // A reset time is real only for a usage limit; another rest names what it is (signed out, rate limited…).
  return rest.reason === 'usageLimit'
    ? { key: 'Using {to}: {own} reached its usage limit, resets {time}', values: { to, own, time: clockTime(rest.until, now) } }
    : { key: `Using {to} while {own} ${restPhrase(rest.reason)}`, values: { to, own } }
}

/** Why a head can't answer, in a word or two: "Signed out", "Rate limited"… (a usage limit says when it resets beside it). */
export function restReason(reason: FallbackReason): string {
  switch (reason) {
    case 'usageLimit': return 'Usage limit'
    case 'outOfCredits': return 'Out of credits'
    case 'rateLimited': return 'Rate limited'
    case 'overloaded': return 'Overloaded'
    case 'signedOut': return 'Signed out'
    case 'providerAuth': return 'Provider refused'
    case 'notStarting': return "Couldn't start"
    default: return "Can't answer"
  }
}

/** The model panel's one-line status on a fallback (the whole sentence is `fallbackPhrase`): the head's model where the
 *  step runs the head's login on another (`defaultModel`: the agent's default), why it can't answer (a key), and when it
 *  resets or that it is back. The login it stands in for shows as its icon, not its name. */
export interface FallbackShort { model: string | null; reason: string; detail: FallbackPhrase | null }

export function fallbackShort(state: FallbackState, now: number, defaultModel = 'Default'): FallbackShort {
  const model = sameLogin(state.step, state.head) ? chainModel(state.head.model) ?? defaultModel : null
  if (state.headBack) return { model, reason: 'Recovered', detail: { key: 'Your next message goes back to it', values: {} } }
  const rest = state.headRest && state.headRest.until > now ? state.headRest : null
  if (!rest) return { model, reason: "Can't answer", detail: null }
  const detail = rest.reason === 'usageLimit' ? restShortLine(rest, now) : null
  return { model, reason: restReason(rest.reason), detail }
}

/** The Agent card's first line while the bot runs on a fallback (`fallbackPhrase`); null on its own agent. */
export function stepBannerPhrase(bot: Bot, name: (login: Login, own: boolean) => string, now: number, defaultModel = 'Default'): FallbackPhrase | null {
  const state = chatFallback(bot, now)
  return state && fallbackPhrase(state, name, now, defaultModel)
}

/** A resend notice's line: when the turn goes out again, or that it went or was called off. */
export function resendPhrase(resend: Resend, now: number): FallbackPhrase {
  switch (resend.state) {
    case 'sent': return { key: 'Resent at {time}', values: { time: clockTime(resend.at, now) } }
    case 'cancelled': return { key: 'Resend cancelled', values: {} }
    default: return { key: 'Will resend at {time}', values: { time: clockTime(resend.at, now) } }
  }
}

/** A model that reached its own limit, and the one carrying on: "Fable reached its weekly limit; Opus carries on". */
export const modelFallbackPhrase = (change: ModelFallback): FallbackPhrase =>
  ({ key: '{from} reached its weekly limit; {to} carries on', values: { from: change.from, to: change.to } })

/** Thread settings on: its threads start on the bot's own agent, model and fallbacks, and in its mode, Fast mode (on its
 * own agent only) and compaction, for the user to change (on a custom command, which the threads' picker doesn't offer,
 * on the first agent that is installed); off: none (the host clears the threads' mode, Fast mode and compaction). */
export function withThreadSettings(d: BotDraft, on: boolean, backends: Backend[]): BotDraft {
  if (!on) return { ...d, threadAgent: null, threadFallbacks: [], threadMode: undefined, threadFastMode: undefined, threadCompaction: undefined }
  const options = (threadAgent: Fallback) => ({
    threadMode: d.mode ?? null,
    threadFastMode: (d.fastMode ?? false) && threadAgent.backend === d.backend,
    threadCompaction: d.compaction ?? null,
  })
  if (d.backend !== 'custom') {
    const own = { backend: d.backend, loginProfile: d.loginProfile ?? null, model: d.model ?? null, modelOptions: d.modelOptions ?? {} }
    return { ...d, threadAgent: own, threadFallbacks: d.fallbacks ?? [], ...options(own) }
  }
  const first = backends.find((b) => b.available && agentLogins(b).length) ?? backends[0]
  if (!first) return d
  const threadAgent = stepOn(first, [])
  return { ...d, threadAgent, threadFallbacks: [], ...options(threadAgent) }
}

/** How the bot's threads run with Thread settings on: their own mode, Fast mode and compaction, else the chat's (Fast
 *  mode only where they run on the chat's agent). */
export function threadsOptions(d: BotDraft): { mode: string | null; fastMode: boolean; compaction: CompactionThreshold | null } {
  return {
    mode: d.threadMode ?? d.mode ?? null,
    fastMode: d.threadFastMode ?? ((d.fastMode ?? false) && d.threadAgent?.backend === d.backend),
    compaction: d.threadCompaction ?? d.compaction ?? null,
  }
}

/** Its threads on `login`, as `withBackend` puts the bot on one: a threads' fallback on that login goes (`behind`). */
export function withThreadBackend(d: BotDraft, login: Login): BotDraft {
  const on = d.threadAgent
  if (on && sameLogin(on, login)) return d
  const loginProfile = login.loginProfile ?? null
  const threadAgent = on?.backend === login.backend ? { ...on, loginProfile } : { backend: login.backend, loginProfile, model: null, modelOptions: {} }
  return { ...d, threadAgent, threadFallbacks: d.threadFallbacks && behind(d.threadFallbacks, threadAgent) }
}

/** `list` behind a head now on `head`, as the host's `chain::behind` keeps it: its steps on the head's login go, but a
 *  login it has more than once (the user's steps from one model to another) keeps its steps on other models. */
function behind(list: Fallback[], head: Step): Fallback[] {
  const onLogin = list.filter((f) => sameLogin(f, head)).length
  return list.filter((f) => !sameLogin(f, head) || (onLogin > 1 && !sameStep(f, head)))
}

/** The bot on `login` (an agent on one of its logins, by default the computer's own): a fallback on that login goes
 * (`behind`; a login and model are in the chain once, as the host keeps them). Another agent starts on its default model
 * and keeps the picked mode, which one that lacks it runs in its freest mode no freer than that (the host's stand-in). */
export function withBackend(d: BotDraft, login: Login): BotDraft {
  if (sameLogin(d, login)) return d
  const loginProfile = login.loginProfile ?? null
  const next = d.backend === login.backend ? { ...d, loginProfile } : { ...d, backend: login.backend, loginProfile, model: null, modelOptions: {} }
  return { ...next, fallbacks: d.fallbacks && behind(d.fallbacks, next) }
}
