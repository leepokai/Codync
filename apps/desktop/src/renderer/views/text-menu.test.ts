import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { TextMenuTarget } from '../../shared/ipc.ts'
import { terminalMenuItems, textMenuItems } from './text-menu.ts'

const everything: TextMenuTarget['can'] = { cut: true, copy: true, paste: true, select_all: true }

/** The menu's titles, a `—` where a divider starts a part; the dimmed ones; and what each row did. */
function menu(found: Partial<TextMenuTarget>, rows = textMenuItems) {
  const did: string[] = []
  const items = rows({ x: 0, y: 0, misspelled: '', suggestions: [], can: everything, ...found }, {
    replace: (word) => did.push(`replace ${word}`),
    learn: () => did.push('learn'),
    edit: (command) => did.push(command),
  })
  return {
    items,
    did,
    titles: items.flatMap((i) => (i.divider ? ['—', i.title] : [i.title])),
    dimmed: items.filter((i) => i.disabled).map((i) => i.title),
  }
}

test('a misspelled word lists its suggestions, then Add to dictionary, over the editing commands', () => {
  const { titles, items, did } = menu({ misspelled: 'helo', suggestions: ['hello', 'help'] })
  assert.deepEqual(titles, ['hello', 'help', 'Add to dictionary', '—', 'Cut', 'Copy', 'Paste', 'Select all'])
  for (const item of items) item.action?.()
  assert.deepEqual(did, ['replace hello', 'replace help', 'learn', 'cut', 'copy', 'paste', 'select_all'])
})

test('a suggestion is shown as it is spelled, never translated', () => {
  const { items } = menu({ misspelled: 'Coppy', suggestions: ['Copy'] })
  assert.equal(items[0]?.verbatim, true)
})

test('a misspelled word without a suggestion says so and can still be added to the dictionary', () => {
  const { titles, dimmed } = menu({ misspelled: 'qwxzv' })
  assert.deepEqual(titles.slice(0, 3), ['No spelling suggestions', 'Add to dictionary', '—'])
  assert.deepEqual(dimmed, ['No spelling suggestions'])
})

test('anywhere else in a field the menu has only the editing commands, dimmed when they have nothing to do', () => {
  const { titles, dimmed } = menu({ can: { cut: false, copy: false, paste: true, select_all: false } })
  assert.deepEqual(titles, ['Cut', 'Copy', 'Paste', 'Select all'])
  assert.deepEqual(dimmed, ['Cut', 'Copy', 'Select all'])
})

test('a terminal offers Copy, dimmed with nothing selected in it, and Paste', () => {
  const { titles, dimmed, items, did } = menu({ can: { cut: true, copy: false, paste: true, select_all: true } }, terminalMenuItems)
  assert.deepEqual(titles, ['Copy', 'Paste'])
  assert.deepEqual(dimmed, ['Copy'])
  items[1]?.action?.()
  assert.deepEqual(did, ['paste'])
})
