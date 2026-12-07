import { test, expect } from '@playwright/test'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, workAgent } from './sandbox.ts'

// The user gives the bot their answer to a thread's choice card in the chat, and the bot answers the card for them
// (`answer_thread` with `forUser`, docs/features/work.md, Answering a card for the user). The scripted agent
// host/tests/fixtures/work_agent.py asks on a card from the thread (`ASK`) and, in the chat, calls `answer_thread`
// (`ANSWER title|answer|for`).

type Entry = { id: string; kind: string; data: { decision?: boolean; status?: string; selected?: string; forUser?: { message?: string } } }

test("the bot answers a thread's card for the user, and the card says so", async () => {
  const { browser, page } = await attach()
  const name = `Answer for user e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(workAgent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await api(page, 'send', { botId, text: 'ADD Pick one|ASK' })
    const card = page.locator('.decision-card', { hasText: 'Work · Pick one' })
    await expect(card.locator('button.decision-option')).toHaveCount(2)

    // Without forUser the call refuses: the words wouldn't reach the card.
    await api(page, 'send', { botId, text: 'ANSWER Pick one|B' })
    await expect(page.locator('.transcript')).toContainText('Refused: that thread waits on the user')
    await expect(card.locator('button.decision-option')).toHaveCount(2)

    await api(page, 'send', { botId, text: 'ANSWER Pick one|2|for' })
    await expect(card.locator('button.decision-option')).toHaveCount(0)
    await expect(card.locator('.decision-outcome')).toHaveText('B · Answered for you')
    // The thread goes on with the choice in its own session, and reports.
    await expect(page.locator('.transcript')).toContainText('Thread B: same session')
    const history = await api<{ entries: Entry[] }>(page, 'history', { botId })
    const answered = history.entries.find((e) => e.data.decision)
    const asked = history.entries.findLast((e) => e.kind === 'user' && (e.data as { text?: string }).text === 'ANSWER Pick one|2|for')
    expect(answered?.data.status).toBe('answered')
    expect(answered?.data.forUser?.message).toBe(asked?.id)
  } finally {
    if (botId) {
      await api(page, 'stopWork', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})
