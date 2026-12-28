import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Bot } from '@shared/models'
import type { HostClient } from '../client/host-client'
import { BotLead } from './bot-lead.ts'

/** A computer with bots a and b, `lead` leading; `refuse` refuses the last call. */
function computer(lead?: string) {
  const bots = new Map(['a', 'b'].map((id) => [id, { id, lead: id === lead } as Bot]))
  const sent: unknown[][] = []
  let undo = () => {}
  const role = new BotLead(() => bots, () => {}, (op, back) => {
    void op({ call: async (method: string, body: unknown) => sent.push([method, body]) } as unknown as HostClient)
    undo = back
  })
  return {
    role, sent,
    bot: (id: string) => bots.get(id)!,
    leads: () => [...bots.values()].filter((b) => b.lead).map((b) => b.id),
    /** Another app's pick arrives. */
    picked: (lead: string) => { for (const [id, b] of bots) bots.set(id, { ...b, lead: id === lead }) },
    refuse: () => undo(),
  }
}

test('a lead given or taken shows at once, and a refusal puts it back', () => {
  const { role, sent, bot, leads, refuse } = computer('a')
  role.give(bot('b'))
  assert.deepEqual(leads(), ['b'])
  refuse()
  assert.deepEqual(leads(), ['a'])
  role.take(bot('a'))
  assert.deepEqual(leads(), [])
  refuse()
  assert.deepEqual(leads(), ['a'])
  assert.deepEqual(sent, [['setLead', { botId: 'b' }], ['removeLead', { botId: 'a' }]])
})

test('a lead another app picked keeps its star when the one before is removed from a menu still open', () => {
  const { role, bot, leads, picked, refuse } = computer('a')
  const inMenu = bot('a')
  picked('b')
  role.take(inMenu)
  assert.deepEqual(leads(), ['b'])
  refuse()
  assert.deepEqual(leads(), ['b'])
})

test('a refused removal leaves the lead another app picked meanwhile', () => {
  const { role, bot, leads, picked, refuse } = computer('a')
  role.take(bot('a'))
  picked('b')
  refuse()
  assert.deepEqual(leads(), ['b'])
})
