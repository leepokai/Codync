import assert from 'node:assert/strict'
import { test } from 'node:test'
import { moveInOrder } from './computer-roster.ts'
import { orderedSections, renamedSectionOrder } from './roster-section-order.ts'
import { rosterGroups, rosterLines, sectionOrderAfterMove, sectionOrderAfterRename, shownRows } from './roster-sections.ts'

test('whole sections move both ways across Bots while pinned rows stay first and navigation follows', () => {
  const item = (id: string, section?: string, pinned = false) => ({ bot: { id, section, pinned, unread: 0, waiting: 0 } })
  const items = [item('pin', 'Work', true), item('a', 'Work'), item('b', 'Work'), item('loose')]
  const order = moveInOrder(['Work', ''], 'Work', '')
  assert.deepEqual(shownRows(rosterLines(items, [], order)).map((i) => i.bot.id), ['pin', 'loose', 'a', 'b'])
  assert.deepEqual(shownRows(rosterLines(items, [], moveInOrder(order, 'Work', ''))).map((i) => i.bot.id), ['pin', 'a', 'b', 'loose'])
  assert.deepEqual(shownRows(rosterLines(items, ['Work'], order)).map((i) => i.bot.id), ['pin', 'loose'])
})

test('saved order ignores absent groups and appends new groups once', () => {
  assert.deepEqual(orderedSections(['Home', 'Work', ''], ['Work', 'missing', '', 'Work']), ['Work', '', 'Home'])
})

test('renaming keeps position and merging keeps the destination position', () => {
  assert.deepEqual(renamedSectionOrder(['Work', '', 'Home'], 'Work', 'Play'), ['Play', '', 'Home'])
  assert.deepEqual(renamedSectionOrder(['Work', '', 'Home'], 'Work', 'Home'), ['', 'Home'])
  assert.deepEqual(renamedSectionOrder(['Work', ''], 'Work', null), [''])
  assert.deepEqual(renamedSectionOrder(['Work', ''], 'Work', 'Work'), ['Work', ''])
})

test('merge into a newly created group keeps the destination in its displayed position', () => {
  const bots = [{ section: 'Work' }, {}, { section: 'Home' }].map((bot) => ({ bot: { ...bot, pinned: false, unread: 0, waiting: 0 } }))
  const displayed = rosterGroups(bots, [], ['Work', '']).map((group) => group.name)
  assert.deepEqual(renamedSectionOrder(displayed, 'Work', 'Home'), ['', 'Home'])
})

// #608: the saved order has to hold every section, not only the ones on screen, or a section the freeze
// hides drops out of it and `orderedSections` puts it last when the freeze is lifted.
const hiddenItem = (id: string, section?: string, lead = false, pinned = false) =>
  ({ bot: { id, section, pinned, unread: 0, waiting: 0, lead } })

test('renaming a section keeps a frozen lead\'s hidden section in the saved order, so unfreezing does not show it last (#608)', () => {
  const bots = [hiddenItem('lead', 'Lead', true), hiddenItem('a', 'Work'), hiddenItem('b', 'Work'), hiddenItem('c', 'Home')]
  const saved = ['Lead', 'Work', 'Home']
  // Frozen, the lead's section is off the screen, which is why the saved order used to lose it.
  assert.deepEqual(rosterGroups(bots, [], saved, true).map((group) => group.name), ['Work', 'Home'])
  const order = sectionOrderAfterRename(bots.map((item) => item.bot), saved, 'Work', 'Job')
  assert.deepEqual(order, ['Lead', 'Job', 'Home'])
  // The host applies the rename, then the freeze comes off: every section is on screen, each where it was.
  const renamed = bots.map((item) => ({ bot: { ...item.bot, section: item.bot.section === 'Work' ? 'Job' : item.bot.section } }))
  assert.deepEqual(rosterGroups(renamed, [], order).map((group) => group.name), ['Lead', 'Job', 'Home'])
})

test('merging a section keeps a frozen lead\'s hidden section too (#608)', () => {
  const bots = [hiddenItem('lead', 'Lead', true), hiddenItem('a', 'Work'), hiddenItem('c', 'Home')]
  assert.deepEqual(sectionOrderAfterRename(bots.map((item) => item.bot), ['Lead', 'Work', 'Home'], 'Work', 'Home'), ['Lead', 'Home'])
})

test('moving the sections on screen keeps a hidden section in its slot, so unfreezing does not show it last (#608)', () => {
  const bots = [hiddenItem('lead', 'Lead', true), hiddenItem('a', 'Work'), hiddenItem('b', 'Work'), hiddenItem('c', 'Home')]
  const saved = ['Lead', 'Work', 'Home']
  const shown = moveInOrder(['Work', 'Home'], 'Home', 'Work')
  const order = sectionOrderAfterMove(bots.map((item) => item.bot), saved, shown)
  assert.deepEqual(order, ['Lead', 'Home', 'Work'])
  assert.deepEqual(rosterGroups(bots, [], order).map((group) => group.name), ['Lead', 'Home', 'Work'])
})
