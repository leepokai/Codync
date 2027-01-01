import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { GroupHomes, otherComputers, type GroupBar, type GroupComputer, type GroupPick } from './group-home.ts'

/** A computer of the table, or the same one in another state (`as`). */
type Written = Omit<GroupComputer, 'id'> & { as?: string }

interface Case {
  says: string
  of: string[]
  picks: string[]
  chosen?: string
  on: string | null
  options: string[]
  asleep?: boolean
  bar?: GroupBar
  members?: string[]
  others?: string[]
  barred?: Record<string, GroupBar | null>
}

// The iPhone's GroupHomeTests.swift and Android's GroupHomeTest.kt run the same cases.
const table = JSON.parse(readFileSync(new URL('../../../../docs/reference/fixtures/group-home.json', import.meta.url), 'utf8')) as { computers: Record<string, Written>; cases: Case[] }

const computer = (name: string): GroupComputer => {
  const { as, ...own } = table.computers[name]!
  return { ...(as ? table.computers[as] : {}), ...own, id: as ?? name } as GroupComputer
}

/** `mini/m-scout`: a bot by its id there; `desk/@review`: one only others know, by its name in the network. */
const pick = (at: string): GroupPick => {
  const [on, bot] = at.split('/') as [string, string]
  return bot.startsWith('@') ? { computer: on, bot: bot.slice(1), name: bot.slice(1), named: true } : { computer: on, bot, name: bot }
}

for (const one of table.cases) {
  test(one.says, () => {
    const homes = new GroupHomes(one.of.map(computer))
    const picks = one.picks.map(pick)
    const home = homes.home(picks, one.chosen)
    assert.deepEqual({ on: home.computer?.id ?? null, options: home.options.map((c) => c.id), bar: home.bar }, { on: one.on, options: one.options, bar: one.bar ?? null })
    assert.equal(home.computer?.live === false, one.asleep ?? false)
    if (one.others) {
      assert.deepEqual(picks.filter((p) => p.computer === one.on).map((p) => p.bot), one.members)
      assert.deepEqual(picks.filter((p) => p.computer !== one.on).map((p) => homes.address(p, home.computer!)), one.others)
    }
    for (const [at, bar] of Object.entries(one.barred ?? {})) assert.deepEqual(homes.barred(pick(at), picks, one.chosen), bar, at)
  })
}

const network = (me: string, others: { name: string; own?: boolean; kind?: string }[], name = 'home', key = `k-${name}`) => ({
  key, name, computer: me,
  computers: [{ name: me, me: true, agents: [] }, ...others.map((o) => ({ name: o.name, me: false, own: o.own ?? true, agents: [{ id: 'one', name: 'One', kind: o.kind ?? 'codync' }] }))],
}) as unknown as NonNullable<GroupComputer['networks']>[number]
const reached = (id: string, networks: GroupComputer['networks'], live = true): GroupComputer => ({ id, name: id, live, takes: true, networks })

test("the user's computers only a network knows are found once, and none of the app's own", () => {
  const mini = reached('1', [network('mini', [{ name: 'book' }, { name: 'desk' }, { name: 'friend', own: false }])])
  const book = reached('2', [network('book', [{ name: 'mini' }, { name: 'desk' }])])
  const others = otherComputers([mini, book])
  assert.deepEqual(others.map(({ computer, knownTo }) => [computer.name, computer.live, knownTo]), [['desk', false, [{ id: '1', address: 'desk' }, { id: '2', address: 'desk' }]]])
  assert.deepEqual(otherComputers([{ ...mini, live: false }, book]), others, 'also while one that knows it is away')
})

// Who has to be asked follows from it: nobody tells mini of another computer's first bot.
test('one that had no bot yet when mini last heard of it is found too', () => {
  const mini = reached('1', [network('mini', [{ name: 'desk', kind: 'claude-code' }])])
  assert.deepEqual(otherComputers([mini]).map(({ computer, knownTo }) => [computer.name, knownTo]), [['desk', [{ id: '1', address: 'desk' }]]])
})

test('one of several networks is part of what a computer calls another', () => {
  const mini = reached('1', [network('mini', [{ name: 'desk' }]), network('mini', [{ name: 'server' }], 'work')])
  assert.deepEqual(otherComputers([mini]).flatMap((o) => o.knownTo), [{ id: '1', address: 'desk.home' }, { id: '1', address: 'server.work' }])
})

test("one the app reaches that never said its networks may be the one another names, so none is listed", () => {
  assert.deepEqual(otherComputers([reached('1', [network('mini', [{ name: 'desk' }])]), reached('2', null, false)]), [])
})
