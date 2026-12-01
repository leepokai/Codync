import assert from 'node:assert/strict'
import { test } from 'node:test'
import { moveInOrder } from './computer-roster.ts'
import { computerOrders, mergedRoster, savedOrder } from './merged-roster.ts'

const bot = (computerId: string, botId: string, pinned = false, section?: string) => ({ ref: { computerId, botId }, bot: { pinned, section } })
const keys = (items: { ref: { computerId: string; botId: string } }[]) => items.map((i) => `${i.ref.computerId}/${i.ref.botId}`)
// Computer by computer, each in its host's order (what `app.roster` gives).
const items = [bot('A', 'a1'), bot('A', 'a2'), bot('B', 'b1'), bot('B', 'b2')]
// Each host's order as `items` has it.
const hostsOf = (list: typeof items) => (computerId: string) => list.filter((i) => i.ref.computerId === computerId).map((i) => i.ref.botId)

test('with nothing saved the list is computer by computer', () => {
  assert.deepEqual(keys(mergedRoster(items, [])), ['A/a1', 'A/a2', 'B/b1', 'B/b2'])
})

test("a bot dragged between another computer's bots stays there, and no host's own order changes", () => {
  const dragged = moveInOrder(keys(mergedRoster(items, [])), 'B/b1', 'A/a2')
  assert.deepEqual(dragged, ['A/a1', 'B/b1', 'A/a2', 'B/b2'])
  const merged = mergedRoster(items, dragged)
  assert.deepEqual(keys(merged), dragged)
  assert.deepEqual(computerOrders(merged, hostsOf(items)), new Map([['A', ['a1', 'a2']], ['B', ['b1', 'b2']]]))
})

test("filtered to one computer the merged list is that host's order, even after another device reordered it", () => {
  const saved = ['A/a1', 'B/b1', 'A/a2', 'B/b2']
  const reordered = [bot('A', 'a2'), bot('A', 'a1'), bot('B', 'b1'), bot('B', 'b2')]
  const merged = mergedRoster(reordered, saved)
  assert.deepEqual(keys(merged), ['A/a2', 'B/b1', 'A/a1', 'B/b2'])
  assert.deepEqual(computerOrders(merged, hostsOf(reordered)).get('A'), ['a2', 'a1'])
})

test("a new bot goes after its computer's last bot; a new computer's bots go last; gone ones leave no slot", () => {
  const saved = ['B/b1', 'A/a1', 'A/gone', 'B/b2']
  const now = [bot('A', 'a1'), bot('A', 'a3'), bot('B', 'b1'), bot('B', 'b2'), bot('C', 'c1')]
  assert.deepEqual(keys(mergedRoster(now, saved)), ['B/b1', 'A/a1', 'A/a3', 'B/b2', 'C/c1'])
})

// Each host sorts its pinned bots first: a drop that left the pins' slots among the rest's would bounce back.
test('pinned bots of every computer stay on top, and a drop below them holds', () => {
  const pinned = [bot('A', 'a1', true), bot('A', 'a2'), bot('B', 'b1', true), bot('B', 'b2')]
  assert.deepEqual(keys(mergedRoster(pinned, [])), ['A/a1', 'B/b1', 'A/a2', 'B/b2'])
  const dropped = moveInOrder(keys(mergedRoster(pinned, [])), 'B/b2', 'A/a2')
  assert.deepEqual(keys(mergedRoster(pinned, dropped)), ['A/a1', 'B/b1', 'B/b2', 'A/a2'])
  assert.deepEqual(computerOrders(mergedRoster(pinned, dropped), hostsOf(pinned)), new Map([['A', ['a1', 'a2']], ['B', ['b1', 'b2']]]))
  // Only B pins: its unpinned bot dragged to the top of the rest.
  const onlyB = [bot('A', 'a1'), bot('A', 'a2'), bot('B', 'b1', true), bot('B', 'b2')]
  const top = moveInOrder(keys(mergedRoster(onlyB, [])), 'B/b2', 'A/a1')
  assert.deepEqual(keys(mergedRoster(onlyB, top)), ['B/b1', 'B/b2', 'A/a1', 'A/a2'])
})

test("same-named sections across computers: a bot moves among them, its host's other bots keep their places", () => {
  // A's Work bots w1, w2 around its unsectioned a1, B's Work bots v1, v2: one Work section; v2 dropped first of it.
  const work = [bot('A', 'w1', false, 'Work'), bot('A', 'a1'), bot('A', 'w2', false, 'Work'), bot('B', 'v1', false, 'Work'), bot('B', 'v2', false, 'Work')]
  const dropped = moveInOrder(keys(mergedRoster(work, [])), 'B/v2', 'A/w1')
  assert.deepEqual(dropped, ['B/v2', 'A/w1', 'A/w2', 'B/v1', 'A/a1'])
  const placed = dropped.map((key) => work.find((item) => keys([item])[0] === key)!)
  const hosts = computerOrders(placed, hostsOf(work))
  assert.deepEqual(hosts, new Map([['A', ['w1', 'a1', 'w2']], ['B', ['v2', 'v1']]]))
  // The hosts took it: the list reads back as dropped.
  const synced = [...hosts].flatMap(([computerId, ids]) => ids.map((id) => work.find((i) => i.ref.computerId === computerId && i.ref.botId === id)!))
  assert.deepEqual(keys(mergedRoster(synced, savedOrder([], dropped))), dropped)
})

test("a drag saved while a computer is filtered out keeps that computer's slots", () => {
  const saved = ['A/a1', 'C/c1', 'B/b1', 'C/c2', 'A/a2']
  assert.deepEqual(savedOrder(saved, ['A/a1', 'A/a2', 'B/b1']), ['A/a1', 'C/c1', 'A/a2', 'C/c2', 'B/b1'])
  assert.deepEqual(savedOrder([], ['A/a1', 'B/b1']), ['A/a1', 'B/b1'])
})

// A drag group is a band and a section: one computer's order changing elsewhere doesn't flip another group's interleaving.
test("a host reordering its bots in another section keeps the order dragged in this one", () => {
  const x = (computerId: string, botId: string) => ({ ref: { computerId, botId }, bot: { pinned: false, section: 'X' } })
  const before = [bot('A', 'a1'), x('A', 'a2'), bot('B', 'b4'), x('B', 'b2'), bot('B', 'b1')]
  const saved = ['A/a1', 'B/b4', 'B/b2', 'A/a2', 'B/b1']
  const section = (items: typeof before) => keys(mergedRoster(items, saved).filter((item) => item.bot.section === 'X'))
  assert.deepEqual(section(before), ['B/b2', 'A/a2'])
  assert.deepEqual(section([bot('A', 'a1'), x('A', 'a2'), bot('B', 'b1'), bot('B', 'b4'), x('B', 'b2')]), ['B/b2', 'A/a2'])
})
