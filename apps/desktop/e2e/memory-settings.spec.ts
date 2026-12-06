import { test, expect, type Page } from '@playwright/test'
import { api, attach, echoBot, openDetails, rosterRow, useEnglish } from './sandbox.ts'

type MemorySettings = { rememberPerson?: boolean; dreamIdleMinutes?: number | null; dreamBatch?: number | null }
const settings = async (page: Page, id: string) => (await api<{ bot: MemorySettings }>(page, 'updateBot', { id })).bot

useEnglish()

test('remembering you is on by default, and dreaming runs at the pace the user picks', async () => {
  const { browser, page } = await attach()
  const name = `Memory settings e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await echoBot(page, name)).id
    expect((await settings(page, botId)).rememberPerson).toBe(true)

    await rosterRow(page, name).click()
    const details = await openDetails(page, 'Memory')
    await details.getByRole('tab', { name: 'This bot', exact: true }).click()
    // No harness memory switch on this agent: Codync's memory stays and offers no switch.
    await expect(details.getByRole('switch', { name: "Codync's memory" })).toHaveCount(0)
    const person = details.getByRole('switch', { name: 'Remember things about you' })
    await expect(person).toHaveAttribute('aria-checked', 'true')
    await person.click()
    await expect(person).toHaveAttribute('aria-checked', 'false')
    await expect(details.getByText('Off: this bot remembers only the work, nothing about you as a person.')).toBeVisible()
    await expect.poll(async () => (await settings(page, botId!)).rememberPerson).toBe(false)

    await details.getByRole('tab', { name: 'Dreams', exact: true }).click()
    // The host's defaults show until the user picks.
    await details.getByTitle('20 min', { exact: true }).click()
    await page.getByRole('menuitemradio', { name: '5 min', exact: true }).click()
    await expect.poll(async () => (await settings(page, botId!)).dreamIdleMinutes).toBe(5)
    await details.getByTitle('15', { exact: true }).click()
    await page.getByRole('menuitemradio', { name: '40', exact: true }).click()
    await expect.poll(async () => (await settings(page, botId!)).dreamBatch).toBe(40)
    await expect(details.getByTitle('Auto', { exact: true })).toBeVisible()
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
