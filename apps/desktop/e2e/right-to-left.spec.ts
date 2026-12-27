import { test, expect, type Locator } from '@playwright/test'
import { api, attach, echoBot, rosterRow } from './sandbox.ts'

const left = async (locator: Locator) => (await locator.boundingBox())!.x
const direction = (locator: Locator) => locator.evaluate((element) => getComputedStyle(element).direction)

// #819: Arabic and Hebrew read from the right, block by block, while English and code around them read from the left.
test('a message in Arabic reads from the right, and its English and code from the left', async () => {
  const { browser, page } = await attach()
  const name = `Right to left e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await echoBot(page, name)).id
    await rosterRow(page, name).click()
    const text = 'مرحبا بك في Codync، هذه رسالة طويلة بما يكفي\n\n- عنصر\n\n> اقتباس\n\nIn English\n\n```\nnpm test\n```'
    await api(page, 'send', { botId, text })
    const reply = page.locator('.bubble.agent', { hasText: 'In English' })
    await expect(reply).toHaveCount(1)

    const arabic = reply.locator('.md-body', { hasText: 'مرحبا' })
    expect(await direction(arabic)).toBe('rtl')
    expect(await direction(reply.locator('.md-body', { hasText: 'In English' }))).toBe('ltr')
    expect(await direction(reply.locator('.md-code-text'))).toBe('ltr')
    expect(await direction(reply.locator('.md-quote'))).toBe('rtl')
    // The list's marker stands on the right of its words.
    expect(await left(reply.locator('.md-marker'))).toBeGreaterThan(await left(reply.locator('.md-bullet-text')))

    // The message box: Arabic starts at its right edge, English at its left one.
    const field = page.locator('.composer-input')
    const wordsLeft = () => field.evaluate((element) => {
      const range = document.createRange()
      range.selectNodeContents(element)
      return range.getBoundingClientRect().left - element.getBoundingClientRect().left
    })
    await field.fill('Hello')
    expect(await wordsLeft()).toBeLessThan(5)
    await field.fill('مرحبا')
    expect(await wordsLeft()).toBeGreaterThan(50)
    await field.fill('')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
