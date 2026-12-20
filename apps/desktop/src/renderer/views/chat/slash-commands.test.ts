import assert from 'node:assert/strict'
import { test } from 'node:test'
import { normalizeBot } from '../../../shared/models.ts'
import { agentMark, builtInCommand, capsules, chatCommands, isChatCommand, markedAgent, offeredAt, PLAN_UNAVAILABLE_DETAIL, returnRuns, slashCommands } from './slash-commands.ts'

const installed = [
  { id: 'pdf', name: 'PDF', description: 'PDFs' },
  { id: 'code-review', name: 'Code Review', description: '' },
  { id: 'xlsx', name: 'xlsx', description: '' },
]

test('a slash later in the text offers only the skills', () => {
  const bot = normalizeBot({ id: 'b', backend: 'claude', skills: ['pdf'], fastModeSupport: 'offered', agentCommands: [{ name: 'review', description: '' }] })
  const all = slashCommands(bot, '', installed)
  assert.deepEqual(offeredAt(all, 'wholeDraft').map((c) => c.name), ['side', 'new', 'codync-context', 'pdf', 'review'])
  assert.deepEqual(offeredAt(all, 'midText').map((c) => c.name), ['pdf'])
})

test('every command is a capsule with its source\'s symbol; a skill reaches past the start', () => {
  const agentCommands = [
    { name: 'review', description: '' },
    { name: 'gstack', description: '', skill: true, source: 'skill' as const },
    { name: 'figma:figma-use', description: '', skill: true, source: 'plugin' as const },
    { name: 'vercel:deploy', description: '', source: 'plugin' as const },
    { name: 'mcp:github:fix', description: '', source: 'mcp' as const },
    { name: 'tidy', description: '', skill: true },
    { name: 'later', description: '', source: 'hook' as never },
  ]
  const bot = normalizeBot({ id: 'b', backend: 'claude', skills: ['pdf'], agentCommands })
  const all = slashCommands(bot, '', installed, [], true)
  const shown = (map: ReturnType<typeof capsules>) => [...map].map(([name, c]) => [name, c.icon, c.reach])
  assert.deepEqual(shown(capsules(all)), [
    ['side', 'questionmark.circle', 'start'],
    ['new', 'arrow.counterclockwise', 'start'],
    ['codync-context', 'chart.bar', 'start'],
    ['plan', 'list.bullet.clipboard', 'start'],
    ['pdf', 'book.pages', 'codync'],
    ['review', 'agent:claude', 'start'],
    ['gstack', 'agent:claude', 'agentSkill'],
    ['figma:figma-use', 'puzzlepiece.extension', 'agentSkill'],
    ['vercel:deploy', 'puzzlepiece.extension', 'start'],
    ['mcp:github:fix', 'point.3.connected.trianglepath.dotted', 'start'],
    ['tidy', 'agent:claude', 'agentSkill'],
    ['later', 'agent:claude', 'start'],
  ])
  assert.deepEqual(all.filter((c) => c.icon === capsules(all).get(c.name)?.icon).length, all.length, 'the list row shows the capsule\'s symbol')
  assert.equal(capsules(all).get('plan')?.title, 'Plan')
  assert.equal(markedAgent(agentMark('claude')), 'claude')
  assert.equal(markedAgent('terminal'), null)
})

test('the agent\'s own skills the host hands over by file are offered later in the text and drawn as chips', () => {
  const agentCommands = [{ name: 'eli5', description: 'Explain simply', skill: true }, { name: 'compact', description: '' }]
  const bot = normalizeBot({ id: 'b', backend: 'claude', skills: ['pdf'], fastModeSupport: 'unsupported', agentCommands })
  const all = slashCommands(bot, '', installed)
  assert.deepEqual(offeredAt(all, 'midText').map((c) => c.name), ['pdf', 'eli5'], 'not the agent\'s other commands')
  assert.deepEqual([...capsules(all)].filter(([, c]) => c.reach !== 'start').map(([id, c]) => [id, c.reach]), [['pdf', 'codync'], ['eli5', 'agentSkill']])
})

test('built-in commands come first, then only the bot\'s own skills, by name or title', () => {
  const bot = normalizeBot({ id: 'b', skills: ['pdf', 'code-review'], fastModeSupport: 'offered' })
  assert.deepEqual(slashCommands(bot, '', installed).map((c) => c.name), ['side', 'new', 'codync-context', 'pdf', 'code-review'])
  assert.deepEqual(slashCommands(bot, 'review', installed).map((c) => c.name), ['code-review'])
  assert.deepEqual(slashCommands(bot, 'new', installed).map((c) => c.name), ['new'], 'the bot menu\'s New session, typed')
  assert.deepEqual(slashCommands(bot, 'codync-context', installed).map((c) => c.name), ['codync-context'])
  assert.deepEqual(slashCommands(normalizeBot({ id: 'b', skills: ['pdf'] }), 'xl', installed), [])
  assert.deepEqual(slashCommands(normalizeBot({ id: 'b', fastModeSupport: 'offered' }), '', []).map((c) => c.name), ['side', 'new', 'codync-context'], 'Fast mode lives in the run options, not here')
})

test('a bot\'s agent commands follow its skills, matched by name, and fill in like a skill', () => {
  const agentCommands = [{ name: 'review', description: 'Review the changes' }, { name: 'compact', description: '', hint: 'what to keep' }]
  const bot = normalizeBot({ id: 'b', backend: 'claude', skills: ['pdf'], fastModeSupport: 'unsupported', agentCommands })
  const listed = slashCommands(bot, '', installed)
  assert.deepEqual(listed.map((c) => c.name), ['side', 'new', 'codync-context', 'pdf', 'review', 'compact'])
  assert.deepEqual(listed[4].action, { kind: 'agent', agent: 'claude', skill: false })
  assert.equal(listed[5].detail, 'what to keep', 'the hint stands in for a missing description')
  assert.deepEqual(slashCommands(bot, 'rev', installed).map((c) => c.name), ['review'])
  const onFallback = normalizeBot({ ...bot, agentStep: { step: 1, agent: 'codex', model: null, since: 0, reason: null } })
  assert.deepEqual(slashCommands(onFallback, 'rev', installed)[0].action, { kind: 'agent', agent: 'codex', skill: false }, 'the agent answering now')
  assert.equal(returnRuns(listed[4], 'rev'), true)
  assert.equal(returnRuns(listed[4], 'review'), false, 'typed out, Return sends it')
  const group = normalizeBot({ id: 'g', kind: 'group', members: ['b'], agentCommands })
  assert.deepEqual(slashCommands(group, '', installed, [bot]).map((c) => c.name), ['pdf'], 'a group has no agent of its own')
})

test('a group lists every skill one of its bots has, and no Fast mode', () => {
  const group = normalizeBot({ id: 'g', kind: 'group', members: ['a', 'b'] })
  const a = normalizeBot({ id: 'a', name: 'Ada', skills: ['pdf'], fastModeSupport: 'offered' })
  const b = normalizeBot({ id: 'b', name: 'Bo', skills: ['pdf', 'xlsx'], fastModeSupport: 'unsupported' })
  assert.deepEqual(slashCommands(group, '', installed, [a, b]).map((c) => c.name), ['pdf', 'xlsx'])
  assert.equal(builtInCommand(group, '/fast'), null)
})

test('sending just a built-in command runs it; anything else is a message', () => {
  const bot = normalizeBot({ id: 'b', fastModeSupport: 'offered' })
  assert.equal(builtInCommand(bot, '/fast'), null, 'Fast mode is no command: it goes as typed')
  assert.equal(builtInCommand(bot, '/new')?.action.kind, 'new', 'a bare /new starts a new session, with no confirm')
  assert.equal(builtInCommand(bot, '/codync-context')?.action.kind, 'context', 'a bare /codync-context opens the sheet')
  assert.equal(builtInCommand(bot, '/context'), null, "Claude Code's own /context stays a message")
  assert.equal(builtInCommand(normalizeBot({ id: 'g', kind: 'group' }), '/new'), null, 'a group has no session of its own')
  assert.equal(builtInCommand(bot, '/new please'), null)
})

test('Return runs the highlighted command, but sends a skill already typed out', () => {
  const bot = normalizeBot({ id: 'b', skills: ['pdf'], fastModeSupport: 'offered' })
  const commands = slashCommands(bot, '', installed)
  const fresh = commands.find((c) => c.name === 'new')!
  const pdf = commands.find((c) => c.name === 'pdf')!
  assert.equal(returnRuns(fresh, 'new'), true)
  assert.equal(returnRuns(pdf, 'pd'), true)
  assert.equal(returnRuns(pdf, 'pdf'), false)
})

test('side question is listed in a bot chat, not in a group, and fills the draft', () => {
  const bot = normalizeBot({ id: 'b', fastModeSupport: 'offered' })
  const own = slashCommands(bot, 'side', installed)
  assert.equal(own.find((c) => c.name === 'side')?.action.kind, 'side')
  assert.equal(returnRuns(own.find((c) => c.name === 'side')!, 'side'), true, 'a bare /side fills in the question')
  const group = normalizeBot({ id: 'g', kind: 'group', members: ['b'] })
  assert.equal(slashCommands(group, 'side', installed).find((c) => c.name === 'side'), undefined)
  assert.equal(builtInCommand(bot, '/side')?.action.kind, 'side')
})

test('side question says why where no OS sandbox holds the bot, still filling the draft', () => {
  const why = "Side questions run in the OS sandbox, which can't hold this bot's agent here: no sandbox."
  const open = slashCommands(normalizeBot({ id: 'b' }), 'side', installed).find((c) => c.name === 'side')
  assert.equal(open?.detail, 'Ask one question about the chat so far, read only, without a new turn')
  const held = slashCommands(normalizeBot({ id: 'b', sideUnavailable: why }), 'side', installed).find((c) => c.name === 'side')
  assert.equal(held?.detail, why, "the host's words, as on every client")
  assert.equal(held?.action.kind, 'side', 'sent, the host answers with the same reason')
})

test('plan is listed beside side only on a host with plan threads, in a bot chat, and fills the draft', () => {
  const bot = normalizeBot({ id: 'b', fastModeSupport: 'unsupported' })
  assert.deepEqual(slashCommands(bot, '', [], [], true).map((c) => c.name), ['side', 'new', 'codync-context', 'plan'])
  assert.equal(slashCommands(bot, 'plan', [], []).length, 0, 'an older host has no plan threads')
  const plan = slashCommands(bot, 'plan', [], [], true)[0]!
  assert.equal(plan.action.kind, 'plan')
  assert.equal(isChatCommand(plan), true, 'kept out of a thread')
  assert.equal(returnRuns(plan, 'plan'), true, 'a bare /plan fills in the topic')
  const group = normalizeBot({ id: 'g', kind: 'group', members: ['b'] })
  assert.equal(slashCommands(group, 'plan', [], [], true).length, 0)
  assert.equal(builtInCommand(bot, '/plan', true)?.action.kind, 'plan')
  assert.equal(builtInCommand(bot, '/plan'), null)
})

test('without plan mode here, plan is still listed but unavailable, says why, and a typed /plan goes to the host', () => {
  const planUnavailable = { reason: 'computer' as const, text: "Plan mode isn't available here: this computer can't run the OS sandbox." }
  const bot = normalizeBot({ id: 'b', fastModeSupport: 'unsupported', planUnavailable })
  const plan = slashCommands(bot, 'plan', [], [], true)[0]!
  assert.equal(plan.name, 'plan')
  assert.equal(plan.detail, PLAN_UNAVAILABLE_DETAIL)
  assert.deepEqual(plan.unavailable, planUnavailable, 'picking it shows the host\'s words')
  assert.equal(capsules([plan]).get('plan')?.title, 'Plan', 'a sent /plan still draws its capsule')
  assert.equal(builtInCommand(bot, '/plan', true), null, 'sent as typed: the host refuses it with its notice')
  assert.equal(slashCommands(normalizeBot({ id: 'b' }), 'plan', [], [], true)[0]!.unavailable, undefined, 'available elsewhere')
})

test('a thread lists /codync-context and still drops side, new and plan', () => {
  const bot = normalizeBot({ id: 'b', skills: ['pdf'], agentCommands: [{ name: 'review', description: '' }] })
  const all = slashCommands(bot, '', installed, [], true)
  assert.deepEqual(chatCommands(all, true).map((c) => c.name), ['codync-context', 'pdf', 'review'])
  assert.equal(builtInCommand(bot, '/codync-context', true, true)?.action.kind, 'context')
  assert.equal(builtInCommand(bot, '/new', true, true), null)
  assert.equal(builtInCommand(bot, '/side', true, true), null)
  assert.equal(builtInCommand(bot, '/plan', true, true), null)
  const context = all.find((c) => c.name === 'codync-context')!
  assert.equal(returnRuns(context, 'codync-context'), true, 'typed out, Return opens the sheet')
})
