import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, rosterRow, typeMessage } from './sandbox.ts'

// A scripted agent that answers TRAILING_PASS with "Product newsletter, doesn't qualify. (pass)"
// (host/tests/fixtures/routine_agent.py). Playwright loads specs as CommonJS here, so `__dirname` is defined.
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/routine_agent.py')

// `(pass)` is how a bot says nothing; one that answers and then passes too said something, so its reply shows without the
// token, in its own chat and in a group.
test('a reply that says something and then passes too shows without the (pass)', async () => {
  const { browser, page } = await attach()
  const stamp = Date.now()
  const [name, room] = [`Passer ${stamp}`, `Room ${stamp}`]
  const made: string[] = []
  const reply = page.locator('.transcript .bubble.agent')
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    made.push(bot.id)
    const { bot: group } = await api<{ bot: { id: string } }>(page, 'createBot', { name: room, kind: 'group', members: [bot.id] })
    made.push(group.id)

    await rosterRow(page, name).click()
    await typeMessage(page, 'TRAILING_PASS')
    await expect(reply).toHaveText("Product newsletter, doesn't qualify.", { timeout: 20_000 })

    await rosterRow(page, room).click()
    await api(page, 'send', { botId: group.id, text: `@${name} TRAILING_PASS` })
    await expect(reply).toHaveText("Product newsletter, doesn't qualify.", { timeout: 20_000 })
  } finally {
    for (const botId of made.reverse()) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
