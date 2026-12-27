import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Bot } from '@shared/models'
import type { BotStore } from '../store/bot-store'
import { leadItems, offersDelete, voiceTarget } from './lead-menus.ts'

/** A computer's store as the menus read it, logging the bots given and taken the role. */
function computer(hasLeadChoice = true, canRemoveLead = hasLeadChoice) {
  const made: string[] = []
  const removed: string[] = []
  const store = {
    hasLeadChoice, canRemoveLead, lead: { give: (bot: Bot) => made.push(bot.id), take: (bot: Bot) => removed.push(bot.id) },
  } as unknown as BotStore
  return { store, made, removed }
}

const lead = { id: 'lead', lead: true } as Bot
const bot = { id: 'bot', lead: false } as Bot
const group = { id: 'group', lead: false, kind: 'group' } as Bot

test('any other bot can be made the lead, and the lead deleted', () => {
  const { store, made } = computer()
  const items = leadItems(bot, store)
  assert.deepEqual(items.map((i) => [i.title, i.icon]), [['Make lead agent', 'star']])
  items[0]!.action?.()
  assert.deepEqual(made, ['bot'])
  assert.deepEqual(leadItems(group, store), [], 'a group can\'t lead')
  assert.ok(offersDelete(lead, store) && offersDelete(bot, store))
})

test('the lead can give up the role, on a computer that can go without one', () => {
  const { store, removed } = computer()
  const items = leadItems(lead, store)
  assert.deepEqual(items.map((i) => [i.title, i.icon]), [['Remove as lead agent', 'star.slash']])
  items[0]!.action?.()
  assert.deepEqual(removed, ['lead'])
  const older = computer(true, false).store
  assert.deepEqual(leadItems(lead, older), [], 'an older computer has no way to')
  assert.equal(leadItems(bot, older).length, 1, 'and still moves the role')
})

test('a computer that has not answered keeps its lead', () => {
  const { store } = computer(false)
  assert.deepEqual(leadItems(bot, store), [])
  assert.deepEqual(leadItems(lead, store), [])
  assert.ok(!offersDelete(lead, store) && offersDelete(bot, store))
})

test('the voice shortcut talks to the lead, else the top bot', () => {
  const row = (b: Bot) => ({ bot: b })
  assert.equal(voiceTarget({ items: [row(bot), row(lead)], navigable: [row(bot)] })?.bot, lead)
  assert.equal(voiceTarget({ items: [row(group), row(bot)], navigable: [row(bot)] })?.bot, bot, 'no lead: the top bot shown')
  assert.equal(voiceTarget({ items: [], navigable: [] }), undefined)
})
