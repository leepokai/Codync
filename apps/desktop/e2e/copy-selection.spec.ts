import { test, expect, type Locator, type Page } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { api, attach, echoBot, frames } from './sandbox.ts'

/** Selects `part` inside `bubble` and returns the middle of the selection, where a person right-clicks it. */
async function selectIn(bubble: Locator, part: string) {
  await bubble.evaluate((el, part) => {
    const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT)
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      const at = node.textContent?.indexOf(part) ?? -1
      if (at < 0) continue
      // On screen, where a right-click can reach it: the echo bot's reply is taller than the window.
      node.parentElement?.scrollIntoView({ block: 'center', behavior: 'instant' })
      const range = document.createRange()
      range.setStart(node, at)
      range.setEnd(node, at + part.length)
      window.getSelection()?.removeAllRanges()
      window.getSelection()?.addRange(range)
      return
    }
    throw new Error(`${part} not found`)
  }, part)
  await settled(bubble.page())
  return bubble.page().evaluate(() => {
    const rect = window.getSelection()!.getRangeAt(0).getBoundingClientRect()
    return { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 }
  })
}

/** Waits until the chat stops scrolling (it follows a new reply down), so a point measured on a message stays on it. */
async function settled(page: Page) {
  const top = () => page.locator('[role=log]').evaluate((el) => el.scrollTop)
  await expect.poll(async () => { const before = await top(); await frames(page, 10); return (await top()) === before }).toBe(true)
}

/** The clipboard's text, read as UTF-8 whatever the shell's locale. */
const clipboard = () => execFileSync('pbpaste', { env: { ...process.env, LANG: 'en_US.UTF-8' } }).toString()

/** Clicks Copy in the open menu and waits for `expected` on the clipboard. */
async function copies(page: Page, expected: string) {
  await page.getByRole('menuitem', { name: 'Copy', exact: true }).click()
  await expect.poll(() => clipboard()).toBe(expected)
  // The menu fades out over the page: a right-click before it is gone only closes it.
  await expect(page.locator('.anchored')).toHaveCount(0)
}

// Issue #758: a message's right-click Copy copies the selected text when there is one, like Cmd+C.
test("a message's right-click Copy copies the selected text, and the whole message without a selection", async () => {
  test.skip(process.platform !== 'darwin', 'reads the clipboard with pbpaste')
  const { browser, page } = await attach()
  const name = `Copy selection e2e ${Date.now()}`
  const text = `alpha selected-part omega ${Date.now()}`
  const second = `second message ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await echoBot(page, name)).id
    await api(page, 'send', { botId, text, clientNonce: crypto.randomUUID() })
    await page.locator('.roster-row', { hasText: name }).click()
    const bubble = page.locator('.bubble.user', { hasText: text })
    const reply = page.locator('.bubble.agent', { hasText: text })
    // The echo bot's reply lands between messages: wait for it so nothing renders inside a selection once it is made.
    await expect(reply).toBeVisible()
    await settled(page)

    const actions = page.locator('.message.user', { hasText: text }).locator('.message-actions')
    const copy = actions.getByRole('button', { name: 'Copy', exact: true })
    await page.mouse.move(0, 0)
    // A key first: focus the keyboard gives shows the row, one a click or a script gives doesn't.
    await page.keyboard.press('Tab')
    await copy.focus()
    await expect(actions).toHaveCSS('opacity', '1')
    await copy.press('Enter')
    await expect.poll(() => clipboard()).toBe(text)
    await reply.hover()
    await page.locator('.message.agent', { hasText: text }).last().getByRole('button', { name: 'Copy', exact: true }).click()
    // Copy keeps the source Markdown, including list markers rendered as bullets.
    const { entries } = await api<{ entries: { kind: string; data: { text?: string } }[] }>(page, 'history', { botId })
    const source = entries.find(entry => entry.kind === 'agent' && entry.data.text?.includes(text))?.data.text
    expect(source).toBeTruthy()
    await expect.poll(() => clipboard() === source).toBe(true)
    await bubble.hover()
    await copy.click()
    await expect.poll(() => clipboard()).toBe(text)
    // Clicked, the button keeps the focus: its row goes with the pointer all the same.
    await page.mouse.move(0, 0)
    await expect(actions).toHaveCSS('opacity', '0')
    await expect(actions.getByRole('button', { name: 'More message actions' })).toHaveCount(0)

    // Right-clicked on the selected words, as a person does: the selection stays.
    const at = await selectIn(bubble, 'selected-part')
    await page.mouse.click(at.x, at.y, { button: 'right' })
    expect(await page.evaluate(() => window.getSelection()?.toString())).toBe('selected-part')
    await copies(page, 'selected-part')

    // Right-clicking another word of the message copies what was selected before the press, not the word under it.
    const omega = await selectIn(bubble, 'omega')
    await selectIn(bubble, 'selected-part')
    await page.mouse.click(omega.x, omega.y, { button: 'right' })
    await copies(page, 'selected-part')

    await page.evaluate(() => window.getSelection()?.removeAllRanges())
    await bubble.click({ button: 'right' })
    await copies(page, text)

    // A bot's reply copies its selected part too.
    const inReply = await selectIn(reply, 'selected-part')
    await page.mouse.click(inReply.x, inReply.y, { button: 'right' })
    await copies(page, 'selected-part')

    // A selection running across two messages: Copy on either copies all of it, as Cmd+C does.
    await api(page, 'send', { botId, text: second, clientNonce: crypto.randomUUID() })
    const next = page.locator('.bubble.user', { hasText: second })
    await expect(page.locator('.bubble.agent', { hasText: second })).toBeVisible()
    await settled(page)
    await page.evaluate(([from, to]) => {
      const bubbles = [...document.querySelectorAll('.bubble.user')]
      const start = bubbles.find((el) => el.textContent?.includes(from))
      const end = bubbles.find((el) => el.textContent?.includes(to))
      if (!start || !end) throw new Error('messages not found')
      const range = document.createRange()
      range.setStart(start, 0)
      range.setEnd(end, end.childNodes.length)
      window.getSelection()?.removeAllRanges()
      window.getSelection()?.addRange(range)
    }, [text, second])
    const across = await page.evaluate(() => window.getSelection()?.toString() ?? '')
    expect(across).toContain(text)
    expect(across).toContain(second)
    await next.click({ button: 'right' })
    await copies(page, across)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
