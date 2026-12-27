import { test, expect, type Page } from '@playwright/test'
import { api, attach, echoBot, keepPrefs, openGeneralSettings, openPage, pick, rosterRow, typeMessage, useEnglish } from './sandbox.ts'

useEnglish()

const REPLY = 'Sizes:\n\n# Heading\n\n```\ncode\n```'

/** The drawn font size of the open chat's parts and of the list's row, in px. */
const sizes = (page: Page, name: string) => page.evaluate((name) => {
  const px = (selector: string) => {
    const element = document.querySelector(selector)
    return element && parseFloat(getComputedStyle(element).fontSize)
  }
  const row = [...document.querySelectorAll('[data-roster-row] *')].find((e) => !e.children.length && e.textContent === name)
  return {
    bubble: px('.conversation .bubble'),
    reply: px('.conversation .md-body'),
    heading: px('.conversation .md-heading-1'),
    code: px('.conversation .md-code-text'),
    composer: px('.conversation .composer-input'),
    row: row ? parseFloat(getComputedStyle(row).fontSize) : null,
  }
}, name)

test('the chat, its headings and code, and the list keep their proportions at every text size', async ({}, info) => {
  const { browser, page } = await attach()
  const name = `Text size e2e ${Date.now()}`
  const restore = await keepPrefs(page, ['conversationFontSize'])
  let botId: string | undefined
  try {
    await page.evaluate(() => {
      localStorage.removeItem('conversationFontSize')
      window.dispatchEvent(new StorageEvent('storage', { key: 'conversationFontSize', newValue: null }))
    })
    botId = (await echoBot(page, name)).id
    await rosterRow(page, name).click()
    await typeMessage(page, REPLY)
    await expect(page.locator('.conversation .md-heading-1').last()).toBeVisible()

    const normal = await sizes(page, name)
    expect(normal).toMatchObject({ bubble: 12, reply: 12, heading: 15, code: 10, composer: 12 })
    await page.screenshot({ path: info.outputPath('default.png') })

    let shown = '12 pt (Default)'
    for (const [label, size] of [['18 pt', 18], ['11 pt', 11], ['12 pt (Default)', 12]] as const) {
      await openGeneralSettings(page)
      await pick(page, shown, label, 'Text size')
      shown = label
      await page.screenshot({ path: info.outputPath(`settings-${size}.png`) })
      await openPage(page, 'Bots')
      await expect(page.locator('.conversation .md-heading-1').last()).toBeVisible()
      const now = await sizes(page, name)
      for (const [part, base] of Object.entries(normal)) expect(now[part as keyof typeof now], `${part} at ${size} pt`).toBeCloseTo(base! * size / 12, 1)
      await page.screenshot({ path: info.outputPath(`chat-${size}.png`) })
    }
  } finally {
    await restore()
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
