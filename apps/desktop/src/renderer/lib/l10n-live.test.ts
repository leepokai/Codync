import assert from 'node:assert/strict'
import { test } from 'node:test'
import { languageName, trNow } from './tr-now.ts'
import { fill } from '../../shared/fill.ts'
import { stepBannerPhrase } from '../../shared/fallbacks.ts'
import { normalizeBot } from '../../shared/models.ts'
import type { RoutineRun } from '../views/routines/routine.ts'

// trNow reads the language saved in Settings on every call; the stub below stands in for localStorage.
let lang = 'ru'
Object.defineProperty(globalThis, 'localStorage', {
  value: { getItem: (key: string) => (key === 'appLanguage' ? JSON.stringify(lang) : null) },
  configurable: true,
  writable: true,
})

test('static labels stay English data and translate when shown, not when the module loads', async () => {
  // Loaded only now, while the saved language is Russian: a label translated at import would stay Russian.
  const { repeatChoices, runLabel } = await import('../views/routines/routine.ts')

  const daily = repeatChoices.find((c) => c.id === 'daily')
  assert.equal(daily?.label, 'Daily')
  assert.equal(trNow(daily!.label), 'Каждый день')
  assert.equal(runLabel({ id: 'r', routineId: 'x', botId: 'b', status: 'running', createdAt: 0, notBefore: null } as RoutineRun), 'Выполняется')

  lang = 'en'
  assert.equal(trNow(daily!.label), 'Daily')
  assert.equal(runLabel({ id: 'r', routineId: 'x', botId: 'b', status: 'running', createdAt: 0, notBefore: null } as RoutineRun), 'Running')
})

test('the Agent card names the fallback banner in the saved language', () => {
  lang = 'zh'
  assert.equal(trNow('Using Codex: Claude Code reached its usage limit, resets 3:00 PM'), '正在用 Codex：Claude Code 已达用量上限，3:00 PM 重置')
  assert.equal(trNow('Using Codex while Claude Code is signed out'), '正在使用 Codex，Claude Code 已退出登录')
  assert.equal(trNow("Using Codex while Claude Code can't answer"), '正在使用 Codex，Claude Code 暂时无法回答')
  lang = 'de'
  assert.equal(trNow('Using Codex while Claude Code is rate limited'), 'Codex wird verwendet, da Claude Code rate-limitiert ist')
  lang = 'en'
  assert.equal(trNow('Using Codex while Claude Code is signed out'), 'Using Codex while Claude Code is signed out')
})

test('the banner is translated as a phrase, so a name holding " while " stays whole', () => {
  lang = 'zh'
  const phrase = 'Using {to} while {own} is signed out'
  // "Work while traveling" is a login profile's name; the phrase is translated before it goes in.
  assert.equal(fill(trNow(phrase), { to: 'Codex', own: 'Claude Code (Work while traveling)' }), '正在使用 Codex，Claude Code (Work while traveling) 已退出登录')
  lang = 'en'
  assert.equal(fill(trNow(phrase), { to: 'Codex', own: 'Claude Code (Work while traveling)' }), 'Using Codex while Claude Code (Work while traveling) is signed out')
})

test('every banner the host can cause has its phrase in the catalogs', () => {
  lang = 'zh-Hant'
  const step = { step: 1, agent: 'codex', model: null, since: 0, reason: 'signedOut' }
  const banner = (reason: string | null) => stepBannerPhrase(normalizeBot({ id: 'b', backend: 'claude', agentStep: step,
    resting: reason ? [{ agent: 'claude', until: Date.now() + 3_600_000, reason }] : [] }), (l) => l.backend, Date.now())!.key
  // The reasons `rest::record` rests an agent for; a missing model or mode never rests one.
  for (const reason of [null, 'usageLimit', 'outOfCredits', 'rateLimited', 'overloaded', 'signedOut', 'notStarting']) {
    assert.notEqual(trNow(banner(reason)), banner(reason), String(reason))
  }
  assert.equal(fill(trNow(banner('signedOut')), { to: 'Codex', own: 'Kimi Code' }), '正在使用 Codex，Kimi Code 已登出')
})

test("a resting agent's line follows the saved language", () => {
  lang = 'zh'
  assert.equal(trNow('Usage resets 3:00 PM'), '用量将在 3:00 PM 重置')
  assert.equal(trNow('Resting until 3:00 PM'), '休息到 3:00 PM')
  lang = 'de'
  assert.equal(trNow('Usage resets 3:00 PM'), 'Nutzung wird um 3:00 PM zurückgesetzt')
  lang = 'en'
  assert.equal(trNow('Resting until 3:00 PM'), 'Resting until 3:00 PM')
})

test('the update card names its action in the saved language', () => {
  // The button carries data (`Update now`), translated where the card draws it; the phone apps read
  // these same catalog files, so one entry reaches all three.
  lang = 'zh'
  assert.equal(trNow('Update now'), '立即更新')
  assert.equal(trNow('Update Codync'), '更新 Codync')
  lang = 'ru'
  assert.equal(trNow('Update now'), 'Обновить сейчас')
  lang = 'en'
  assert.equal(trNow('Update now'), 'Update now')
})

test("a language on-device speech hears goes by its name, in either way it's saved", () => {
  const names = (saved: string) => {
    lang = saved
    return ['zh-TW', 'zh_TW', 'ks-IN', 'mul-IN', 'not a language'].map(languageName)
  }
  assert.deepEqual(names('en'), ['Chinese (Taiwan)', 'Chinese (Taiwan)', 'Kashmiri (India)', 'Multiple languages (India)', 'not a language'])
  assert.deepEqual(names('zh-Hant').slice(2, 4), ['喀什米爾文（印度）', '多種語言（印度）'])
  lang = 'en'
})
