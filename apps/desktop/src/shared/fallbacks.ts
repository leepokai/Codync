import { clockTime } from './clock-time.ts'
import { isGroup, type Backend, type Bot, type BotDraft, type Fallback, type FallbackReason, type ModelFallback, type ModelPick, type Resend, type Resting } from './models.ts'

/** The host refuses more. */
export const MAX_FALLBACKS = 3

/** A login of the chain: an agent on one of its login profiles, or (none) on the login the computer already has. */
export type Login = { backend: string; loginProfile?: string | null }

/** Two steps are the same when they run the same agent on the same login. */
export const sameLogin = (a: Login, b: Login) => a.backend === b.backend && (a.loginProfile ?? null) === (b.loginProfile ?? null)

/** `login`'s rest, while it lasts: the whole login's (a rest of one of its models leaves the login free). */
export const restOf = (bot: Bot, login: Login, now: number): Resting | null =>
  bot.resting.find((r) => !r.model && sameLogin({ backend: r.agent, loginProfile: r.loginProfile }, login) && r.until > now) ?? null

/** What a seat of the model panel says while its login rests: when its usage resets (or its rest ends), or, while only
 *  some of its models rest, when the first of them resets (`model` its name: "Fable · Resets 3:00 PM"). Null while
 *  nothing of it rests. */
export function seatRest(resting: Resting[], login: Login, now: number): (FallbackPhrase & { model?: string }) | null {
  const rests = resting.filter((r) => sameLogin({ backend: r.agent, loginProfile: r.loginProfile }, login) && r.until > now)
  const whole = rests.find((r) => !r.model)
  if (whole) return { key: whole.reason === 'usageLimit' ? 'Resets {time}' : 'Resting until {time}', values: { time: clockTime(whole.until, now) } }
  const first = rests.reduce<Resting | undefined>((a, r) => (a && a.until <= r.until ? a : r), undefined)
  return first?.model ? { key: 'Resets {time}', values: { time: clockTime(first.until, now) }, model: familyName(first.model) } : null
}

/** A model family as the user reads it: "fable" → "Fable". */
export const familyName = (family: string) => family.charAt(0).toUpperCase() + family.slice(1)

/** The step the bot runs on right now, as a login; null on its own agent. */
export const stepLogin = (bot: Bot): Login | null => bot.agentStep && { backend: bot.agentStep.agent, loginProfile: bot.agentStep.loginProfile }

/** The logins of agent `backend` a new step can still take: its login profiles that are signed in and, first as `null`, the computer's own, without the ones the chain has. */
export function freeLogins(backend: Backend, taken: Login[]): (string | null)[] {
  const own: (string | null)[] = [null]
  const all = own.concat((backend.loginProfiles ?? []).filter((p) => p.signedIn).map((p) => p.id))
  return all.filter((loginProfile) => !taken.some((t) => sameLogin(t, { backend: backend.id, loginProfile })))
}

/** The agents a step can use: each with a login the rest of the chain (`taken`) doesn't have, and the ones `keep` is on
 * while no other step has that login (a step keeps its own login, even one that has signed out since). */
export const stepAgents = (backends: Backend[], taken: Login[], keep: (Login | null)[] = []): Backend[] =>
  backends.filter((b) => keep.some((k) => k?.backend === b.id && !taken.some((t) => sameLogin(t, k))) || freeLogins(b, taken).length > 0)

/** The logins `step` can pick on its agent: the free ones, and its own, even one that has signed out since. */
export function stepLogins(agent: Backend, step: Login, taken: Login[]): (string | null)[] {
  const free = freeLogins(agent, taken)
  const own = step.loginProfile ?? null
  return free.includes(own) ? free : [...free, own]
}

/** A step on `agent`: `own` (the step before it changed agent) when it's on that agent and its login isn't elsewhere in the
 * chain (`taken`), else the agent's first free login with its default model. */
export const stepOn = (agent: Backend, taken: Login[], own: Fallback | null = null): Fallback =>
  own?.backend === agent.id && !taken.some((t) => sameLogin(t, own))
    ? own
    : { backend: agent.id, loginProfile: freeLogins(agent, taken)[0] ?? null, model: null, modelOptions: {} }

/** One choice of the fallback editor's +: the step it adds, and whether it is suggested (another login of the head's
 *  agent, which picks up the same session, so nothing of the conversation is lost). */
export interface AddChoice { step: Fallback; suggested: boolean }

/** What the fallback editor's + offers: first the head's agent on its other signed-in logins, each on the head's model;
 *  then every other installed agent with a login the chain (`taken`) doesn't have, on its first free one. */
export function addChoices(backends: Backend[], head: Login & { model?: string | null; modelOptions?: Record<string, string> }, taken: Login[]): AddChoice[] {
  const own = backends.find((b) => b.id === head.backend)
  // The computer's own login of the agent is offered only while it's signed in.
  const logins = own ? freeLogins(own, taken).filter((p) => p !== null || own.signedIn !== false) : []
  const suggested = logins.map((loginProfile) => ({ step: { backend: head.backend, loginProfile, model: head.model ?? null, modelOptions: head.modelOptions ?? {} }, suggested: true }))
  const others = stepAgents(backends.filter((b) => b.id !== head.backend && b.available), taken).map((b) => ({ step: stepOn(b, taken), suggested: false }))
  return [...suggested, ...others]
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
  step: Login
  head: Login
  headRest: { until: number; reason: FallbackReason } | null
  headBack: boolean
}

/** A bot's chat on a fallback, as a `FallbackState`; null on its own agent. */
export function chatFallback(bot: Bot, now: number): FallbackState | null {
  const step = stepLogin(bot)
  return step && { step, head: bot, headRest: restOf(bot, bot, now), headBack: bot.agentStep?.headBack === true }
}

/** The names a fallback's lines put in: the step and the head. `name` says what to call a login ("Claude Code (Work)" on
 *  a login profile); `own` asks for the computer's own login by its name too, which tells two logins of one agent apart. */
export function fallbackNames(state: FallbackState, name: (login: Login, own: boolean) => string) {
  const same = state.step.backend === state.head.backend
  return { to: name(state.step, same), own: name(state.head, same) }
}

/**
 * Why a chat or thread is on a fallback, as a phrase and its names: its head is back (the next message goes back to
 * it), resets at a time (a usage limit), rests for another reason (signed out, rate limited…), or can't answer.
 * Translating the phrase before the names go in keeps a name that holds " while " from being read as the sentence's own word.
 */
export function fallbackPhrase(state: FallbackState, name: (login: Login, own: boolean) => string, now: number): FallbackPhrase {
  const { to, own } = fallbackNames(state, name)
  if (state.headBack) return { key: '{own} has recovered; your next message goes back to it', values: { own } }
  const rest = state.headRest && state.headRest.until > now ? state.headRest : null
  if (!rest) return { key: "Using {to} while {own} can't answer", values: { to, own } }
  // A reset time is real only for a usage limit; another rest names what it is (signed out, rate limited…).
  return rest.reason === 'usageLimit'
    ? { key: 'Using {to}: {own} reached its usage limit, resets {time}', values: { to, own, time: clockTime(rest.until, now) } }
    : { key: `Using {to} while {own} ${restPhrase(rest.reason)}`, values: { to, own } }
}

/** The Agent card's first line while the bot runs on a fallback (`fallbackPhrase`); null on its own agent. */
export function stepBannerPhrase(bot: Bot, name: (login: Login, own: boolean) => string, now: number): FallbackPhrase | null {
  const state = chatFallback(bot, now)
  return state && fallbackPhrase(state, name, now)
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

/** The list with the fallback at `index` moved `by` places (clamped to the ends). */
export function moveFallback(list: Fallback[], index: number, by: number): Fallback[] {
  const next = [...list]
  const [moved] = next.splice(index, 1)
  if (moved) next.splice(Math.max(0, Math.min(next.length, index + by)), 0, moved)
  return next
}

/** Thread settings on: its threads start on the bot's own agent, model and fallbacks, for the user to change (on a custom
 * command, which the threads' picker doesn't offer, on the first agent that is installed); off: none. */
export function withThreadSettings(d: BotDraft, on: boolean, backends: Backend[]): BotDraft {
  if (!on) return { ...d, threadAgent: null, threadFallbacks: [] }
  if (d.backend !== 'custom') {
    const own = { backend: d.backend, loginProfile: d.loginProfile ?? null, model: d.model ?? null, modelOptions: d.modelOptions ?? {} }
    return { ...d, threadAgent: own, threadFallbacks: d.fallbacks ?? [] }
  }
  const first = backends.find((b) => b.available) ?? backends[0]
  return first ? { ...d, threadAgent: stepOn(first, []), threadFallbacks: [] } : d
}

/** Its threads on `login`, as `withBackend` puts the bot on one: a threads' fallback on that login goes. */
export function withThreadBackend(d: BotDraft, login: Login): BotDraft {
  const on = d.threadAgent
  if (on && sameLogin(on, login)) return d
  const loginProfile = login.loginProfile ?? null
  const threadAgent = on?.backend === login.backend ? { ...on, loginProfile } : { backend: login.backend, loginProfile, model: null, modelOptions: {} }
  return { ...d, threadAgent, threadFallbacks: d.threadFallbacks?.filter((f) => !sameLogin(f, login)) }
}

/** The bot on `login` (an agent on one of its logins, by default the computer's own): a fallback on that login goes (a
 * login is in the chain once, as the host keeps it). Another agent starts on its default model and keeps the picked
 * mode, which one that lacks it runs in its freest mode no freer than that (the host's stand-in). */
export function withBackend(d: BotDraft, login: Login): BotDraft {
  if (sameLogin(d, login)) return d
  const loginProfile = login.loginProfile ?? null
  const fallbacks = d.fallbacks?.filter((f) => !sameLogin(f, login))
  if (d.backend === login.backend) return { ...d, loginProfile, fallbacks }
  return { ...d, backend: login.backend, loginProfile, model: null, modelOptions: {}, fallbacks }
}
