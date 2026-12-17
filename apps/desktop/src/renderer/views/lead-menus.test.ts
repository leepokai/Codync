import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Bot } from '@shared/models'
import type { BotStore } from '../store/bot-store'
import { fallbackSvg } from '../components/icon-fallbacks.ts'
import { makeLeadItems, offersDelete, pauseItems, voiceTarget } from './lead-menus.ts'

/** A computer's store as the menus read it, logging the bots made lead and paused. */
function computer(hasLeadChoice = true, hasBotPause = true) {
  const made: string[] = []
  const paused: [string, boolean][] = []
  const store = { hasLeadChoice, hasBotPause, setLead: (bot: Bot) => made.push(bot.id), setPaused: (bot: Bot, p: boolean) => paused.push([bot.id, p]) } as unknown as BotStore
  return { store, made, paused }
}

const lead = { id: 'lead', lead: true } as Bot
const bot = { id: 'bot', lead: false } as Bot
const group = { id: 'group', lead: false, kind: 'group' } as Bot

test('any other bot can be made the lead, and the lead deleted', () => {
  const { store, made } = computer()
  const items = makeLeadItems(bot, store)
  assert.deepEqual(items.map((i) => [i.title, i.icon]), [['Make lead agent', 'star']])
  items[0]!.action?.()
  assert.deepEqual(made, ['bot'])
  assert.deepEqual(makeLeadItems(lead, store), [], 'the lead already is')
  assert.deepEqual(makeLeadItems(group, store), [], 'a group can\'t lead')
  assert.ok(offersDelete(lead, store) && offersDelete(bot, store))
})

test('a computer that has not answered keeps its lead', () => {
  const { store } = computer(false)
  assert.deepEqual(makeLeadItems(bot, store), [])
  assert.ok(!offersDelete(lead, store) && offersDelete(bot, store))
})

test('the voice shortcut talks to the lead, else the top bot', () => {
  const row = (b: Bot) => ({ bot: b })
  assert.equal(voiceTarget({ items: [row(bot), row(lead)], navigable: [row(bot)] })?.bot, lead)
  assert.equal(voiceTarget({ items: [row(group), row(bot)], navigable: [row(bot)] })?.bot, bot, 'no lead: the top bot shown')
  assert.equal(voiceTarget({ items: [], navigable: [] }), undefined)
})

test('a bot row pauses and resumes it; a group has nothing to pause', () => {
  const { store, paused } = computer()
  const running = { id: 'bot', lead: false, paused: false } as Bot
  const pause = pauseItems(running, store)
  assert.deepEqual(pause.map((i) => [i.title, i.icon]), [['Pause bot', 'pause.circle']])
  pause[0]!.action?.()
  assert.deepEqual(paused, [['bot', true]])
  const resume = pauseItems({ ...running, paused: true } as Bot, store)
  assert.deepEqual(resume.map((i) => [i.title, i.icon]), [['Resume bot', 'play.circle']])
  resume[0]!.action?.()
  assert.deepEqual(paused, [['bot', true], ['bot', false]])
  assert.deepEqual(pauseItems(group, store), [], 'a group has no agent')
})

test('the pause and resume icons draw bars or a triangle inside a circle, not an empty circle', () => {
  const empty = fallbackSvg('not-a-real-icon')
  const pause = fallbackSvg('pause.circle')
  const play = fallbackSvg('play.circle')
  assert.notEqual(pause, empty, 'pause.circle must not fall through to the empty circle')
  assert.match(pause, /x1="10"/)
  assert.match(pause, /x1="14"/)
  assert.notEqual(play, empty, 'play.circle must not fall through to the empty circle')
  assert.match(play, /<circle /)
  assert.match(play, /<path /)
})

test('a flagless old host has no pause: it would ignore the field', () => {
  const { store } = computer(true, false)
  assert.deepEqual(pauseItems({ id: 'bot', lead: false, paused: false } as Bot, store), [], 'an old host is not offered it')
})
