import assert from 'node:assert/strict'
import { test } from 'node:test'
import { cacheSwitches, compactionLabel, compactionMenu, compactionTooltip, compactionValue, fitSize, parseTypedSize, switchDetail, type CacheSwitchPatch } from './compaction-options.ts'

const million = { min: 50_000, max: 960_000, step: 10_000, presets: [100_000, 200_000, 300_000] }

test('a typed size goes to the nearest 10K the window takes', () => {
  assert.deepEqual([354_000, 355_000, 10_000, 5_000_000].map((n) => fitSize(million, n)), [350_000, 360_000, 50_000, 960_000])
})

test('a size is typed in thousands of tokens', () => {
  assert.deepEqual(['350', '350k', ' 1.5K ', 'abc', '', '0', '-5'].map(parseTypedSize), [350_000, 350_000, 1500, null, null, null, null])
})

test('the menu lists the presets, then the sizes and a custom one', () => {
  const picked: unknown[] = []
  let custom = 0
  const menu = compactionMenu(200_000, million, (t) => picked.push(t), () => custom++)
  assert.deepEqual(menu.map((m) => m.title), ['Auto (default)', 'Early', 'Near the limit', 'Set a size'])
  assert.ok(menu.slice(0, 3).every((m) => m.selected === false))
  const sizes = menu[3].submenu ?? []
  assert.deepEqual(sizes.map((m) => m.title), ['100K', '200K', '300K', 'Custom size…'])
  assert.deepEqual(sizes.filter((m) => m.selected).map((m) => m.title), ['200K'])
  sizes[0].action?.()
  menu[1].action?.()
  sizes.at(-1)?.action?.()
  assert.deepEqual(picked, [100_000, 'early'])
  assert.equal(custom, 1)
  const own = compactionMenu(350_000, million, () => {}, () => {})[3].submenu ?? []
  assert.deepEqual(own.filter((m) => m.selected).map((m) => m.title), ['Custom size…'], 'a size of the user\'s own')
})

test('before the window is known the sizes wait for the next reply', () => {
  const menu = compactionMenu('off', null, () => {}, () => {})
  assert.equal(menu[0].selected, true)
  assert.deepEqual(menu.at(-1), { title: "Sizes show after the bot's next reply", disabled: true, divider: true, action: menu.at(-1)?.action })
})

test('the pill shows a preset translated and a size as it is', () => {
  assert.deepEqual(compactionLabel('off'), { title: 'Auto (default)', verbatim: false })
  assert.deepEqual(compactionLabel(350_000), { title: '350K', verbatim: true })
  assert.deepEqual(compactionLabel('off', 400_000), { title: 'Default', verbatim: false, own: '400K' })
  assert.deepEqual(compactionLabel('early', 400_000), { title: 'Early', verbatim: false })
})

test("the panel's footer shows the value alone: Auto as the agent's own size where it is known", () => {
  assert.deepEqual(compactionValue('off'), { title: 'Auto', verbatim: false })
  assert.deepEqual(compactionValue('off', 400_000), { title: '400K', verbatim: true })
  assert.deepEqual(compactionValue(350_000, 400_000), { title: '350K', verbatim: true })
  assert.deepEqual(compactionValue('nearLimit', 400_000), { title: 'Near the limit', verbatim: false })
})

const fields = { idleCompaction: null, idleCompactionFrom: null, idleCompactionVia: null, cacheWarming: null, cacheWarmingFrom: null } as const

test('a bot from a host without the switches keeps the menu as it was', () => {
  const switches = cacheSwitches(fields, () => {}, 'Claude Code')
  assert.deepEqual(switches, { idle: null, warm: null })
  assert.deepEqual(compactionMenu('off', million, () => {}, () => {}, switches).map((m) => m.title), ['Auto (default)', 'Early', 'Near the limit', 'Set a size'])
})

test('the switches follow the threshold after a divider, checked when on, and send their own field flipped', () => {
  const sent: CacheSwitchPatch[] = []
  const switches = cacheSwitches({ ...fields, idleCompaction: true, idleCompactionVia: '/compact', cacheWarming: false }, (p) => sent.push(p), 'Claude Code')
  const menu = compactionMenu('off', million, () => {}, () => {}, switches)
  const rows = menu.slice(4)
  assert.deepEqual(rows.map((m) => m.title), ['Compact while idle', 'Keep the cache warm'])
  assert.deepEqual(rows.map((m) => [m.selected, m.disabled, m.divider ?? false]), [[true, false, true], [false, false, false]])
  assert.equal(rows[0].detail, "On · Codync runs Claude Code's own /compact")
  assert.match(rows[1].detail ?? '', /^Recommended off\. /)
  rows.forEach((r) => r.action?.())
  assert.deepEqual(sent, [{ idleCompaction: false }, { cacheWarming: true }])
})

test('a switch the agent\'s own settings decide is read-only and sends nothing', () => {
  const sent: CacheSwitchPatch[] = []
  const switches = cacheSwitches({ idleCompaction: false, idleCompactionFrom: 'agent', idleCompactionVia: '/compact', cacheWarming: null, cacheWarmingFrom: 'agent' }, (p) => sent.push(p), 'Claude Code')
  assert.deepEqual(switches.warm?.on, null, 'the agent\'s state unknown')
  const rows = compactionMenu('early', null, () => {}, () => {}, switches).filter((m) => m.title === 'Compact while idle' || m.title === 'Keep the cache warm')
  assert.deepEqual(rows.map((m) => [m.selected, m.disabled, m.detail]), [[false, true, "From your agent's settings"], [false, true, "From your agent's settings"]])
  rows.forEach((r) => r.action?.())
  assert.deepEqual(sent, [])
})

test('with only the cache switch, the menu is that row under the setting\'s name and the chip reads Auto', () => {
  const switches = cacheSwitches({ ...fields, cacheWarming: true }, () => {}, 'Claude Code')
  assert.equal(switches.idle, null)
  const menu = compactionMenu(null, null, () => {}, () => {}, switches)
  assert.deepEqual(menu.map((m) => [m.title, m.heading, m.divider ?? false, m.selected]), [['Keep the cache warm', 'Summarize long chats', false, true]])
  assert.deepEqual(compactionValue(null), { title: 'Auto', verbatim: false })
  const tip = compactionTooltip('Auto', false, switches, (t) => t)
  assert.equal(tip, 'Summarize long chats: Auto\nKeep the cache warm: On')
})

test('the tooltip names each switch\'s state after the threshold', () => {
  const switches = cacheSwitches({ idleCompaction: false, idleCompactionFrom: null, idleCompactionVia: '/compact', cacheWarming: null, cacheWarmingFrom: 'agent' }, () => {}, 'Claude Code')
  const lines = compactionTooltip('Early', true, switches, (t) => t).split('\n')
  assert.deepEqual([lines[0], ...lines.slice(2)], ['Summarize long chats: Early', 'Compact while idle: Off', "Keep the cache warm: From your agent's settings"])
})

test('compact while idle says what runs: the agent\'s own command, a new session, or off', () => {
  const idle = (on: boolean, via: string | null, from: 'agent' | null = null) =>
    cacheSwitches({ ...fields, idleCompaction: on, idleCompactionFrom: from, idleCompactionVia: via }, () => {}, 'OpenCode').idle
  const said = (on: boolean, via: string | null, from: 'agent' | null = null) => {
    const s = idle(on, via, from)
    assert.ok(s)
    return switchDetail(s, (t) => t)
  }
  assert.equal(said(true, '/compact'), "On · Codync runs OpenCode's own /compact")
  assert.equal(said(true, '/compress'), "On · Codync runs OpenCode's own /compress", 'the command the agent lists')
  assert.equal(said(true, null), 'On · a new session with a summary')
  assert.equal(said(false, '/compact'), 'Off')
  assert.equal(said(true, '/compact', 'agent'), "From your agent's settings", 'read-only where the agent\'s config decides')
  const zh = (t: string) => ({ "On · Codync runs {agent}'s own {command}": '開 · Codync 執行 {agent} 自己的 {command}' } as Record<string, string>)[t] ?? t
  const s = idle(true, '/compact')
  assert.ok(s)
  assert.equal(switchDetail(s, zh), '開 · Codync 執行 OpenCode 自己的 /compact', 'translated, then filled')
  const tip = compactionTooltip('Early', true, { idle: s, warm: null }, (t) => t).split('\n')
  assert.equal(tip[2], "Compact while idle: On · Codync runs OpenCode's own /compact")
})
