import assert from 'node:assert/strict'
import { test } from 'node:test'
import { clockTime } from './clock-time.ts'
import { addChoices, chatFallback, chatRun, dreamLogin, fallbackPhrase, fallbackShort, firstLogin, freeLogins, mixesAgents, modelFallbackPhrase, plainLogin, resendPhrase, restLine, restOf, restPhrase, runningAgent, sameLogin, sameStep, seatRest, stepBannerPhrase, freeStep, type Login, stepLogins, stepOn, threadsOptions, withThreadSettings, withBackend, withThreadBackend } from './fallbacks.ts'
import { fill } from './fill.ts'
import { draftOf, normalizeBot, type Backend, type Bot } from './models.ts'
import type { AgentModels } from './agent-models.ts'

const now = new Date(2026, 9, 21, 10, 0).getTime()
const at3 = new Date(2026, 9, 21, 15, 0).getTime()
const time = (ms: number) => new Date(ms).toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' })
const names: Record<string, string> = { claude: 'Claude Code', codex: 'Codex' }
const name = (id: string) => names[id] ?? id
/** The banner as English reads it: the phrase with its names put in. */
const stepBanner = (bot: Bot, called: Parameters<typeof stepBannerPhrase>[1], at: number) => {
  const phrase = stepBannerPhrase(bot, called, at)
  return phrase && fill(phrase.key, phrase.values)
}

test('a time today is just the time; another day names the weekday', () => {
  assert.equal(clockTime(at3, now), time(at3))
  const friday = new Date(2026, 9, 23, 15, 0).getTime()
  assert.equal(clockTime(friday, now), `${new Date(friday).toLocaleDateString(undefined, { weekday: 'short' })} ${time(friday)}`)
})

test('a usage limit says when it resets; other rests say until when', () => {
  assert.equal(restLine({ agent: 'claude', until: at3, reason: 'usageLimit' }, now), `Usage resets ${time(at3)}`)
  assert.equal(restLine({ agent: 'claude', until: at3, reason: 'rateLimited' }, now), `Resting until ${time(at3)}`)
})

test('a rest that ended no longer counts', () => {
  const bot = normalizeBot({ id: 'b', resting: [{ agent: 'claude', until: now - 1, reason: 'usageLimit' }] })
  assert.equal(restOf(bot, { backend: 'claude' }, now), null)
  assert.equal(restOf(bot, { backend: 'claude' }, now - 2)?.reason, 'usageLimit')
})

test('a thread without a bot starts on an agent with a login, and on one at all when none has', () => {
  const agent = (id: string, more: Partial<Backend> = {}): Backend => ({ id, name: id, available: true, command: '', installHint: '', defaultLogin: false, ...more })
  const keyed = { loginProfiles: [{ id: 'k', kind: 'apiKey' as const, name: 'Key', signedIn: true }] }
  const [dirac, goose, codex, claude] = [agent('dirac'), agent('goose', keyed), agent('codex', { defaultLogin: true }), agent('claude', { defaultLogin: true })]
  assert.deepEqual(plainLogin([dirac, goose, codex, claude], true), { backend: 'claude', loginProfile: null })
  assert.deepEqual(plainLogin([dirac, goose, codex], true), { backend: 'goose', loginProfile: 'k' }, 'its login is the profile')
  assert.deepEqual(plainLogin([dirac, goose, codex], false), { backend: 'codex', loginProfile: null }, 'a host without logins for threads')
  assert.deepEqual(plainLogin([agent('kiro', { available: false }), dirac], true), { backend: 'dirac', loginProfile: null }, 'never an unknown agent')
  assert.equal(firstLogin([dirac]), undefined)
})

test("dreaming's own agent starts on the bot's, a custom command's on the first login, and on none without one", () => {
  const agent = (id: string, defaultLogin: boolean): Backend => ({ id, name: id, available: true, command: '', installHint: '', defaultLogin })
  const [dirac, codex] = [agent('dirac', false), agent('codex', true)]
  assert.deepEqual(dreamLogin({ backend: 'dirac', loginProfile: 'k' }, [codex, dirac]), { backend: 'dirac', loginProfile: 'k' })
  assert.deepEqual(dreamLogin({ backend: 'custom' }, [dirac, codex]), { backend: 'codex', loginProfile: null })
  assert.equal(dreamLogin({ backend: 'custom' }, [dirac]), undefined, 'the host refuses a custom command without its command')
})

test('an agent comes again in the chain only on another of its login profiles', () => {
  const claude: Backend = { id: 'claude', name: 'Claude Code', available: true, command: '', installHint: '',
    loginProfiles: [{ id: 'a1', kind: 'account', name: 'Work', signedIn: true }, { id: 'a2', kind: 'apiKey', name: null, signedIn: false }] }
  assert.deepEqual(freeLogins(claude, []), [null, 'a1'], "one that isn't signed in can't carry a turn")
  assert.deepEqual(freeLogins(claude, [{ backend: 'claude' }]), ['a1'], "the bot's own agent, on the computer's login")
  assert.deepEqual(freeLogins(claude, [{ backend: 'claude', loginProfile: 'a1' }, { backend: 'codex' }]), [null])
  assert.deepEqual(freeLogins({ ...claude, loginProfiles: undefined }, [{ backend: 'claude' }]), [], 'an agent with one login')
  assert.deepEqual(freeLogins({ ...claude, defaultLogin: false }, []), ['a1'], "the computer's own login isn't there")
  assert.deepEqual(addChoices([claude, { ...claude, id: 'dirac', defaultLogin: false, loginProfiles: [] }], { backend: 'claude' }, [{ backend: 'claude' }], () => null)
    .filter((c) => c.step.backend === 'dirac'), [], "an agent without a login isn't offered")
  // A rest is one login's: the login profile's leaves the computer's own free.
  const bot = normalizeBot({ id: 'b', resting: [{ agent: 'claude', loginProfile: 'a1', until: now + 1, reason: 'usageLimit' }] })
  assert.equal(restOf(bot, { backend: 'claude' }, now), null)
  assert.equal(restOf(bot, { backend: 'claude', loginProfile: 'a1' }, now)?.reason, 'usageLimit')
  assert.equal(sameLogin({ backend: 'claude', loginProfile: null }, { backend: 'claude' }), true)
})

test('the banner names the fallback, and when the own agent is back if it says', () => {
  const step = { step: 1, agent: 'codex', model: null, since: now, reason: 'usageLimit' }
  // "Claude Code (Work)" on a login profile; the computer's own login by name too when it's asked for.
  const called = (login: { backend: string; loginProfile?: string | null }, own: boolean) =>
    `${name(login.backend)}${login.loginProfile ? ' (Work)' : own ? ' (Default login profile)' : ''}`
  assert.equal(stepBanner(normalizeBot({ id: 'b', backend: 'claude' }), called, now), null)
  const switched = normalizeBot({ id: 'b', backend: 'claude', mode: 'bypassPermissions', runningMode: 'workspace', agentStep: step })
  assert.equal(switched.runningMode, 'workspace')
  assert.equal(switched.mode, 'bypassPermissions')
  const resting = normalizeBot({ id: 'b', backend: 'claude', agentStep: step, resting: [{ agent: 'claude', until: at3, reason: 'usageLimit' }] })
  assert.equal(stepBanner(resting, called, now), `Using Codex: Claude Code reached its usage limit, resets ${time(at3)}`)
  const failing = normalizeBot({ id: 'b', backend: 'claude', agentStep: step, resting: [{ agent: 'claude', until: now - 1, reason: 'usageLimit' }] })
  assert.equal(stepBanner(failing, called, now), "Using Codex while Claude Code can't answer")
  // Two logins of one agent go by their login profiles.
  const onProfile = normalizeBot({ id: 'b', backend: 'claude', agentStep: { ...step, agent: 'claude', loginProfile: 'a1' } })
  assert.equal(stepBanner(onProfile, called, now), "Using Claude Code (Work) while Claude Code (Default login profile) can't answer")
  // Two models of one login go by their models, and the host says how its own model rests.
  const onSonnet = normalizeBot({ id: 'b', backend: 'claude', model: 'opus', agentStep: { ...step, agent: 'claude', model: 'sonnet', headRest: { until: at3, reason: 'usageLimit' } } })
  assert.equal(stepBanner(onSonnet, called, now), `Using Claude Code · sonnet: Claude Code · opus reached its usage limit, resets ${time(at3)}`)
})

test('one login comes again in the chain on another model', () => {
  const claude: Backend = { id: 'claude', name: 'Claude Code', available: true, command: '', installHint: '' }
  const codex: Backend = { id: 'codex', name: 'Codex', available: true, command: '', installHint: '' }
  assert.equal(sameStep({ backend: 'claude', model: 'opus' }, { backend: 'claude', model: 'sonnet' }), false)
  assert.equal(sameStep({ backend: 'claude', model: null }, { backend: 'claude', model: 'default' }), true, 'default is no model')
  // The head's own login is offered again, on the agent's default for the user to pick another model.
  const head = { backend: 'claude', loginProfile: null, model: 'opus' }
  const none = () => null
  const choices = addChoices([claude, codex], head, [head], none)
  assert.deepEqual(choices.map((c) => [c.step.backend, c.step.loginProfile, c.step.model, c.suggested]), [['claude', null, null, false], ['codex', null, null, false]])
  // Codex runs its default model in the chain already: with its list, + offers it on the first model it doesn't run.
  const listed = (...ids: string[]): AgentModels => ({ models: [{ id: 'default', name: 'Default (recommended)' }, ...ids.map((id) => ({ id, name: id.toUpperCase() }))] })
  const codexModels = (login: Login) => (login.backend === 'codex' ? listed('o3', 'o4') : null)
  const onCodex = [head, { backend: 'codex' }]
  assert.deepEqual(addChoices([claude, codex], head, onCodex, codexModels).map((c) => [c.step.backend, c.step.model]), [['claude', null], ['codex', 'o3']])
  // Added twice, the same login goes on to its next model, and once it runs every model it isn't offered.
  assert.deepEqual(addChoices([claude, codex], head, [...onCodex, { backend: 'codex', model: 'o3' }], codexModels).map((c) => [c.step.backend, c.step.model]), [['claude', null], ['codex', 'o4']])
  assert.deepEqual(addChoices([claude, codex], head, [...onCodex, { backend: 'codex', model: 'o3' }, { backend: 'codex', model: 'o4' }], codexModels).map((c) => c.step.backend), ['claude'])
  // Its list not loaded yet: offered, but it can't be added (it would repeat a step), never taken for used up.
  assert.deepEqual(addChoices([claude, codex], head, onCodex, none).map((c) => [c.step.backend, c.unknown ?? false]), [['claude', false], ['codex', true]])
  // The head on the agent's default: its own login comes again on a listed model, the first it doesn't run.
  const onDefault = { backend: 'claude', loginProfile: null, model: null }
  const claudeModels = (login: Login) => (login.backend === 'claude' ? listed('sonnet', 'opus') : null)
  assert.deepEqual(addChoices([claude, codex], onDefault, [onDefault], claudeModels).map((c) => [c.step.backend, c.step.model]), [['claude', 'sonnet'], ['codex', null]])
  assert.deepEqual(addChoices([claude, codex], onDefault, [onDefault], none).map((c) => [c.step.backend, c.unknown ?? false]), [['codex', false], ['claude', true]], 'one that can\'t be added yet comes last')
  // A row moved to a login keeps its model there unless another step runs it, else takes one no step runs.
  assert.deepEqual(freeStep({ backend: 'codex' }, onCodex, listed('o3'), { backend: 'codex', loginProfile: 'p', model: 'o3', modelOptions: { effort: 'high' } }),
    { backend: 'codex', loginProfile: null, model: 'o3', modelOptions: { effort: 'high' } })
  assert.deepEqual(freeStep({ backend: 'codex' }, onCodex, listed('o3'), { backend: 'codex', loginProfile: 'p', model: null, modelOptions: {} }),
    { backend: 'codex', loginProfile: null, model: 'o3', modelOptions: {} })
  assert.equal(freeStep({ backend: 'codex' }, [...onCodex, { backend: 'codex', model: 'o3' }], listed('o3')), 'used')
  // Making the bot's own agent that of a fallback drops it; of a chain from one model to another on a login, only the
  // one that is now the same step.
  const draft = draftOf(normalizeBot({ id: 'b', backend: 'codex', model: null, fallbacks: [{ backend: 'claude', model: 'sonnet', modelOptions: {} }, { backend: 'claude', model: null, modelOptions: {} }] }))
  assert.deepEqual(withBackend(draft, { backend: 'claude' }).fallbacks?.map((f) => f.model), ['sonnet'])
})

test('only a usage limit gives the banner a reset time; other rests name their reason (#444)', () => {
  const step = { step: 1, agent: 'codex', model: null, since: now, reason: 'signedOut' }
  const called = (login: { backend: string }) => name(login.backend)
  const resting = (reason: string) =>
    normalizeBot({ id: 'b', backend: 'claude', agentStep: step, resting: [{ agent: 'claude', until: at3, reason }] })
  assert.equal(stepBanner(resting('usageLimit'), called, now), `Using Codex: Claude Code reached its usage limit, resets ${time(at3)}`)
  for (const reason of ['signedOut', 'rateLimited', 'outOfCredits', 'overloaded', 'notStarting']) {
    assert.doesNotMatch(stepBanner(resting(reason), called, now) ?? '', /resets/, reason)
  }
  assert.equal(stepBanner(resting('signedOut'), called, now), 'Using Codex while Claude Code is signed out')
  assert.equal(restPhrase('somethingElse'), "can't answer")
})

test('a login profile name holding " while " stays one name, not the banner\'s own word', () => {
  const step = { step: 1, agent: 'codex', model: null, since: now, reason: 'signedOut' }
  const called = (login: { backend: string; loginProfile?: string | null }, own: boolean) =>
    `${name(login.backend)}${login.loginProfile ? ' (Work while traveling)' : own ? ' (Default login profile)' : ''}`
  const signingOut = normalizeBot({ id: 'b', backend: 'claude', loginProfile: 'p1', agentStep: step, resting: [{ agent: 'claude', loginProfile: 'p1', until: at3, reason: 'signedOut' }] })
  const phrase = stepBannerPhrase(signingOut, called, now)
  // The phrase keeps its slot, and the whole name is one value: translating the phrase never sees the name.
  assert.equal(phrase?.key, 'Using {to} while {own} is signed out')
  assert.deepEqual(phrase?.values, { to: 'Codex', own: 'Claude Code (Work while traveling)' })
  assert.equal(fill(phrase!.key, phrase!.values), 'Using Codex while Claude Code (Work while traveling) is signed out')
})

test('making a fallback the bot\'s own agent drops it from the list', () => {
  const draft = draftOf(normalizeBot({ id: 'b', backend: 'claude', fallbacks: [{ backend: 'codex', model: 'gpt-5.5', modelOptions: {} }, { backend: 'gemini', model: null, modelOptions: {} }] }))
  const next = withBackend(draft, { backend: 'codex' })
  assert.equal(next.backend, 'codex')
  assert.deepEqual(next.fallbacks?.map((f) => f.backend), ['gemini'])
})

test('Thread settings starts the threads on the bot\'s own agent and chain, and another threads\' agent drops its login from theirs', () => {
  const codex = { backend: 'codex', model: null, modelOptions: {} }
  const draft = draftOf(normalizeBot({ id: 'b', backend: 'claude', model: 'opus', fallbacks: [codex], threadAgent: null, threadFallbacks: [] }))
  assert.equal(draft.threadAgent, null, 'a host with Thread settings: off is sent as null')
  const on = withThreadSettings(draft, true, [])
  assert.deepEqual(on.threadAgent, { backend: 'claude', loginProfile: null, model: 'opus', modelOptions: {} })
  assert.deepEqual(on.threadFallbacks, [codex])
  const moved = withThreadBackend(on, { backend: 'codex' })
  assert.deepEqual([moved.threadAgent?.backend, moved.threadAgent?.model, moved.threadFallbacks], ['codex', null, []])
  assert.equal(withThreadBackend(moved, { backend: 'codex' }), moved)
  assert.deepEqual(moved.fallbacks, [codex], 'the chat\'s chain is its own')
  assert.deepEqual([withThreadSettings(moved, false, []).threadAgent, withThreadSettings(moved, false, []).threadFallbacks], [null, []])
  const installed = { id: 'gemini', name: 'Gemini', available: true } as Backend
  assert.equal(withThreadSettings({ ...draft, backend: 'custom' }, true, [installed]).threadAgent?.backend, 'gemini', 'the picker has no custom command')
})

test("Thread settings start in the chat's mode, Fast mode (on its agent only) and compaction, and the threads' own win", () => {
  const draft = draftOf(normalizeBot({ id: 'b', backend: 'claude', mode: 'plan', fastMode: true, compaction: 'early', threadAgent: null, threadFallbacks: [] }))
  const on = withThreadSettings(draft, true, [])
  assert.deepEqual([on.threadMode, on.threadFastMode, on.threadCompaction], ['plan', true, 'early'])
  const installed = { id: 'gemini', name: 'Gemini', available: true } as Backend
  assert.equal(withThreadSettings({ ...draft, backend: 'custom' }, true, [installed]).threadFastMode, false, "another agent: not the chat's Fast mode")
  const off = withThreadSettings(on, false, [])
  assert.deepEqual([off.threadMode, off.threadFastMode, off.threadCompaction], [undefined, undefined, undefined], 'the host clears them')
  assert.deepEqual(threadsOptions({ ...on, threadMode: 'default', threadFastMode: false, threadCompaction: 'off' }), { mode: 'default', fastMode: false, compaction: 'off' })
  // None of their own: the chat's, its Fast mode only on its agent.
  const following = { ...on, threadMode: null, threadFastMode: null, threadCompaction: null }
  assert.deepEqual(threadsOptions(following), { mode: 'plan', fastMode: true, compaction: 'early' })
  assert.equal(threadsOptions(withThreadBackend(following, { backend: 'codex' })).fastMode, false)
  const saved = normalizeBot({ id: 'b', threadAgent: on.threadAgent, threadFallbacks: [], threadMode: 'plan', threadFastMode: false, threadCompaction: 9000 })
  assert.deepEqual([draftOf(saved).threadMode, draftOf(saved).threadFastMode, draftOf(saved).threadCompaction], ['plan', false, 9000])
  assert.equal('threadMode' in draftOf(normalizeBot({ id: 'b' })), false, 'left out where the bot has none')
})

test('an older host has no fallbacks to show or send', () => {
  const bot = normalizeBot({ id: 'b' })
  assert.equal(bot.selfFallbacks, null)
  assert.equal(draftOf(bot).selfFallbacks, undefined)
  assert.equal(bot.threadFallbacks, null)
  assert.equal('threadAgent' in draftOf(bot), false, 'nor Thread settings')
  assert.equal(normalizeBot({ id: 'b', selfFallbacks: false }).selfFallbacks, false)
})


test('switching harness clears its model and effort, selecting the same harness preserves them', () => {
  const draft = draftOf(normalizeBot({ id: 'b', backend: 'claude', loginProfile: 'a1', model: 'opus', modelOptions: { effort: 'high' } }))
  assert.equal(withBackend(draft, { backend: 'claude', loginProfile: 'a1' }), draft)
  const changed = withBackend(draft, { backend: 'codex' })
  assert.equal(changed.model, null)
  assert.equal(changed.loginProfile, null, 'a login profile is its own agent\'s')
  assert.deepEqual(changed.modelOptions, {})
  const defaultModel = withBackend({ ...draft, model: null }, { backend: 'codex' })
  assert.deepEqual(defaultModel.modelOptions, {})
})

test('a login of the chain picked for the bot or its threads leaves the chain, and another login of its agent keeps the model', () => {
  const work = { backend: 'codex', loginProfile: 'w', model: null, modelOptions: {} }
  const home = { backend: 'codex', loginProfile: null, model: null, modelOptions: {} }
  const draft = draftOf(normalizeBot({ id: 'b', backend: 'claude', model: 'opus', fallbacks: [home, work], threadAgent: null, threadFallbacks: [] }))
  const onWork = withBackend(draft, { backend: 'codex', loginProfile: 'w' })
  assert.deepEqual([onWork.backend, onWork.loginProfile, onWork.fallbacks], ['codex', 'w', [home]])
  const sameAgent = withBackend({ ...draft, backend: 'codex', model: 'gpt' }, { backend: 'codex', loginProfile: 'w' })
  assert.deepEqual([sameAgent.model, sameAgent.loginProfile, sameAgent.fallbacks], ['gpt', 'w', [home]])
  const threads = withThreadBackend(withThreadSettings(draft, true, []), { backend: 'codex', loginProfile: 'w' })
  assert.deepEqual([threads.threadAgent?.loginProfile, threads.threadFallbacks], ['w', [home]])
})

test('bots mix agents when they run more than one, counting a fallback and leaving groups out', () => {
  const claude = normalizeBot({ id: 'a', backend: 'claude' })
  const onCodex = normalizeBot({ id: 'b', backend: 'claude', agentStep: { step: 1, agent: 'codex', model: null, since: now, reason: 'usageLimit' } })
  const group = normalizeBot({ id: 'g', kind: 'group', backend: 'codex' })
  assert.equal(runningAgent(onCodex), 'codex')
  assert.equal(mixesAgents([claude, normalizeBot({ id: 'c', backend: 'claude' }), group]), false)
  assert.equal(mixesAgents([claude, onCodex]), true)
})

test('a step picked in place takes a free login, and gets its own back on its own agent', () => {
  const claude: Backend = { id: 'claude', name: 'Claude Code', available: true, command: '', installHint: '',
    loginProfiles: [{ id: 'a1', kind: 'account', name: 'Work', signedIn: true }, { id: 'a2', kind: 'account', name: 'Home', signedIn: false }] }
  const codex: Backend = { id: 'codex', name: 'Codex', available: true, command: '', installHint: '' }
  const taken = [{ backend: 'claude' }, { backend: 'codex' }]
  assert.deepEqual(stepOn(claude, taken), { backend: 'claude', loginProfile: 'a1', model: null, modelOptions: {} })
  const own = { backend: 'claude', loginProfile: 'a2', model: 'opus', modelOptions: { effort: 'high' } }
  assert.equal(stepOn(claude, taken, own), own, 'back on its own agent, its model and login come back')
  // Every login the chain has comes again on another model: a full agent lands on its first login, for a model to pick.
  assert.equal(stepOn(codex, taken).loginProfile, null)
  // Its signed-out login stays a choice, and so do the ones the chain has.
  assert.deepEqual(stepLogins(claude, own), [null, 'a1', 'a2'])
})

test("a chat on a fallback shows that step's agent, login, model and settings, not its own", () => {
  const own = normalizeBot({ id: 'b', backend: 'claude', loginProfile: 'p1', model: 'default', modelOptions: { effort: 'medium' } })
  assert.deepEqual(chatRun(own), { login: { backend: 'claude', loginProfile: 'p1' }, model: { id: 'default', options: { effort: 'medium' } }, fallback: false })
  const step = { step: 1, agent: 'antigravity', loginProfile: null, model: 'gemini-4-neon', modelOptions: { thinking_level: 'high' }, since: 0, reason: 'usageLimit' }
  assert.deepEqual(chatRun(normalizeBot({ ...own, agentStep: step })), { login: { backend: 'antigravity', loginProfile: null }, model: { id: 'gemini-4-neon', options: { thinking_level: 'high' } }, fallback: true })
  // An older host sends no settings with the step.
  const { modelOptions: _, ...older } = step
  assert.deepEqual(chatRun(normalizeBot({ ...own, agentStep: older })).model, { id: 'gemini-4-neon', options: {} })
})

test("the status row says the head is back, and the next message goes back to it", () => {
  const called = (login: { backend: string }) => name(login.backend)
  const bot = normalizeBot({ id: 'b', backend: 'claude', agentStep: { step: 1, agent: 'codex', model: null, since: now, reason: 'usageLimit', headBack: true } })
  const state = chatFallback(bot, now)
  assert.deepEqual(state, { step: { backend: 'codex', loginProfile: undefined, model: null }, head: { backend: 'claude', loginProfile: null, model: null }, headRest: null, headBack: true })
  const phrase = fallbackPhrase(state!, called, now)
  assert.equal(fill(phrase.key, phrase.values), 'Claude Code has recovered; your next message goes back to it')
  assert.equal(chatFallback(normalizeBot({ id: 'b', backend: 'claude' }), now), null)
  // A thread's head and its rest come with its row.
  const thread = { step: { backend: 'codex' }, head: { backend: 'claude' }, headRest: { until: at3, reason: 'usageLimit' }, headBack: false }
  const resets = fallbackPhrase(thread, called, now)
  assert.equal(fill(resets.key, resets.values), `Using Codex: Claude Code reached its usage limit, resets ${time(at3)}`)
  const over = fallbackPhrase(thread, called, at3 + 1)
  assert.equal(over.key, "Using {to} while {own} can't answer", 'a rest that ended says no time')
})

test('the status row says in short why the head rests, with its model when the step is on its login', () => {
  const thread = { step: { backend: 'codex' }, head: { backend: 'claude' }, headRest: { until: at3, reason: 'usageLimit' }, headBack: false }
  assert.deepEqual(fallbackShort(thread, now), { model: null, reason: 'Usage limit', detail: { key: 'Resets {time}', values: { time: time(at3) } } })
  assert.deepEqual(fallbackShort({ ...thread, headRest: { until: at3, reason: 'signedOut' } }, now), { model: null, reason: 'Signed out', detail: null }, 'only a usage limit says a time')
  assert.deepEqual(fallbackShort(thread, at3 + 1), { model: null, reason: "Can't answer", detail: null }, 'a rest that ended')
  assert.equal(fallbackShort({ ...thread, headBack: true }, now).reason, 'Recovered')
  const models = { ...thread, step: { backend: 'claude', model: 'sonnet' }, head: { backend: 'claude', model: 'opus' } }
  assert.equal(fallbackShort(models, now).model, 'opus')
  assert.equal(fallbackShort({ ...models, head: { backend: 'claude', model: 'default' } }, now, 'Standard').model, 'Standard')
})

test("a step rests while its own model does, and goes on while another model of its login rests", () => {
  const second = { backend: 'opencode', loginProfile: 'a1' }
  const rest = (agent: string, model: string, loginProfile?: string) => ({ agent, model, loginProfile, until: at3, reason: 'usageLimit' })
  const bot = normalizeBot({ id: 'b', resting: [rest('opencode', 'gateway/glm', 'a1'), rest('kimi', 'default'), rest('claude', 'opus')] })
  assert.equal(restOf(bot, { ...second, model: 'gateway/glm' }, now)?.until, at3)
  assert.equal(restOf(bot, { ...second, model: 'gateway/glm' }, at3 + 1), null, 'over')
  assert.equal(restOf(bot, { ...second, model: 'gateway/glm-5' }, now), null, 'another model whose id starts the same')
  assert.equal(restOf(bot, { backend: 'opencode', model: 'gateway/glm' }, now), null, "another login's")
  assert.equal(restOf(bot, { backend: 'kimi' }, now)?.until, at3, "the agent's default model")
  assert.equal(restOf(bot, { backend: 'claude', model: 'claude-opus-5-6' }, now)?.until, at3, "Claude Code's go by family")
  assert.equal(restOf(bot, { backend: 'claude', model: 'sonnet' }, now), null)
})

test("a model's own rest leaves its login free, and the seat says when that model resets", () => {
  const login = { backend: 'claude' }
  const fable = { agent: 'claude', until: at3, reason: 'usageLimit', model: 'fable' }
  const bot = normalizeBot({ id: 'b', resting: [fable] })
  assert.equal(restOf(bot, login, now), null)
  const said = seatRest(bot.resting, login, now)
  assert.deepEqual(said, { key: 'Resets {time}', values: { time: time(at3) }, model: 'Fable' })
  const whole = { agent: 'claude', until: at3 + 60_000, reason: 'usageLimit' }
  assert.deepEqual(seatRest([fable, whole], login, now), { key: 'Resets {time}', values: { time: time(at3 + 60_000) } }, "the whole login's rest says more")
  assert.equal(seatRest([fable], { backend: 'claude', loginProfile: 'w' }, now), null, "another login's")
  assert.equal(seatRest([fable], login, at3 + 1), null, 'once it reset')
})

test("a seat says why its login or model can't answer, and a time only when a usage limit resets", () => {
  const says = (reason: string, model?: string) => seatRest([{ agent: 'opencode', until: at3, reason, model }], { backend: 'opencode' }, now)
  assert.deepEqual(says('signedOut'), { key: 'Signed out', values: {} })
  assert.deepEqual(says('outOfCredits', 'gateway/glm'), { key: 'Out of credits', values: {}, model: 'gateway/glm' })
  assert.deepEqual(says('providerAuth', 'gateway/glm'), { key: 'Provider refused', values: {}, model: 'gateway/glm' })
  assert.deepEqual(says('usageLimit', 'gateway/glm'), { key: 'Resets {time}', values: { time: time(at3) }, model: 'gateway/glm' })
})

test("a seat names a resting model by Claude Code's family, or by any other agent's id as it is written", () => {
  const said = (agent: string, model: string) => seatRest([{ agent, until: at3, reason: 'usageLimit', model }], { backend: agent }, now)?.model
  assert.equal(said('claude', 'opus'), 'Opus')
  assert.equal(said('opencode', 'gateway/glm'), 'gateway/glm')
})

test('a resend notice says when it goes out, then that it went or was cancelled; a model fallback names both models', () => {
  assert.deepEqual(resendPhrase({ at: at3, state: 'pending' }, now), { key: 'Will resend at {time}', values: { time: time(at3) } })
  assert.deepEqual(resendPhrase({ at: at3, state: 'sent' }, now), { key: 'Resent at {time}', values: { time: time(at3) } })
  assert.equal(resendPhrase({ at: at3, state: 'cancelled' }, now).key, 'Resend cancelled')
  const phrase = modelFallbackPhrase({ agent: 'claude', from: 'Fable', to: 'Opus' })
  assert.equal(fill(phrase.key, phrase.values), 'Fable reached its weekly limit; Opus carries on')
})

test("the fallback editor's + suggests the head's other signed-in logins first, on its model, then the other agents", () => {
  const claude: Backend = { id: 'claude', name: 'Claude Code', available: true, command: '', installHint: '',
    loginProfiles: [{ id: 'w', kind: 'account', name: 'Work', signedIn: true }, { id: 'x', kind: 'account', name: 'Old', signedIn: false }] }
  const codex: Backend = { id: 'codex', name: 'Codex', available: true, command: '', installHint: '' }
  const kiro: Backend = { id: 'kiro', name: 'Kiro', available: false, command: '', installHint: '' }
  const head = { backend: 'claude', loginProfile: null, model: 'opus', modelOptions: { effort: 'high' } }
  const choices = addChoices([claude, codex, kiro], head, [head], () => null)
  assert.deepEqual(choices.map((c) => [c.step.backend, c.step.loginProfile, c.suggested]), [['claude', 'w', true], ['claude', null, false], ['codex', null, false]])
  assert.deepEqual([choices[0]?.step.model, choices[0]?.step.modelOptions], ['opus', { effort: 'high' }], "the head's model")
  // The computer's own login of the head's agent is suggested only while it's signed in.
  const onWork = { ...head, loginProfile: 'w' }
  assert.deepEqual(addChoices([claude, codex], onWork, [onWork], () => null).map((c) => c.step.loginProfile), [null, 'w', null])
  assert.deepEqual(addChoices([{ ...claude, signedIn: false }, codex], onWork, [onWork], () => null).map((c) => c.step.backend), ['claude', 'codex'], 'its own login, on another model')
})
