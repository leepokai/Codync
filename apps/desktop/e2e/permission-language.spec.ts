import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, typeMessage } from './sandbox.ts'

// A scripted agent that asks before editing a.txt, then replies with the answer it got (host/tests/fake_agent.py).
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fake_agent.py')

test('an approval card reads in the app language, its answers and outcome in the agent\'s own words', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    await page.evaluate(() => localStorage.setItem('appLanguage', JSON.stringify('zh')))
    await page.reload()
    const name = `Approval language e2e ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false, mode: 'ask',
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await typeMessage(page, 'go')

    const card = page.locator('.permission-card')
    await expect(card).toContainText('想要修改文件')
    await expect(card).toContainText('Edit a.txt') // what the agent wrote stays as it wrote it
    // The answers as numbered rows, named as the agent named them: allow before deny, once before always.
    await expect(card.locator('.approval-answer .decision-option-label')).toHaveText(['Allow', 'Always', 'Reject'])

    await card.getByRole('button', { name: 'Reject' }).click()
    // Answered, the card folds to its quiet line, ending in the answer the agent named.
    const line = page.locator('.request-line').last()
    await expect(line).toContainText('Reject')
    await expect(line).not.toContainText('已拒绝')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await page.evaluate(() => localStorage.removeItem('appLanguage'))
    await page.reload()
    await browser.close()
  }
})


test('the persistent reaches of one command read apart in the app language', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    await page.evaluate(() => localStorage.setItem('appLanguage', JSON.stringify('it')))
    await page.reload()
    const name = `Approval scopes e2e ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'devin', command: fixtureCommand(agent), connectors: [], skills: [], notify: false, mode: 'ask',
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await typeMessage(page, 'go [scoped-ask]')

    const card = page.locator('.permission-card')
    const labels = card.locator('.approval-answer .decision-option-label')
    await expect(labels).toHaveText([
      'Consenti una volta',
      'Consenti per questa sessione',
      'Consenti sempre in questo progetto',
      'Consenti sempre in tutti i progetti',
      'Nega',
    ])

    await card.getByRole('button', { name: 'Consenti sempre in questo progetto' }).click()
    await expect(page.locator('.request-line').last()).toContainText('Consentito sempre in questo progetto')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await page.evaluate(() => localStorage.removeItem('appLanguage'))
    await page.reload()
    await browser.close()
  }
})
