import { test, expect, type Locator, type Page } from '@playwright/test'
import { mkdirSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, frames, setViewport, useEnglish } from './sandbox.ts'

const SHOTS = '/tmp/ui4-screenshots'
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/team_agent.py')
const DIRECTIONS = ['n', 's', 'e', 'w', 'ne', 'nw', 'se', 'sw'] as const

useEnglish()

type Box = { x: number; y: number; width: number; height: number }
type Point = { x: number; y: number }

function center(box: Box): Point {
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 }
}

function approx(actual: number, expected: number, tolerance = 2) {
  expect(Math.abs(actual - expected)).toBeLessThanOrEqual(tolerance)
}

async function boxOf(locator: Locator): Promise<Box> {
  const box = await locator.boundingBox()
  if (!box) throw new Error('locator has no bounding box')
  return box
}

async function drag(page: Page, from: Point, to: Point, steps = 8) {
  await page.mouse.move(from.x, from.y)
  await page.mouse.down()
  await page.mouse.move(to.x, to.y, { steps })
  await page.mouse.up()
  await frames(page, 2)
}

test('side ask has a back entry, eight resizable edges, hairline feedback and safe keyboard handling', async () => {
  test.setTimeout(180_000)
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  mkdirSync(SHOTS, { recursive: true })
  let botId: string | undefined
  let groupId: string | undefined
  try {
    await setViewport(cdp, 1280, 900)
    const name = `Side ask e2e ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()

    const bar = page.locator('.window-bar-end')
    await expect(bar.getByRole('button', { name: 'Side question' })).toHaveCount(0)
    const transcript = page.locator('.transcript')
    const mainMessages = transcript.locator('.bubble.user')
    const beforeMessages = await mainMessages.count()
    const draft = page.locator('.composer .composer-input')
    await draft.fill('/side')
    await draft.press('Enter')
    await expect(draft).toHaveAttribute('data-value', '')

    const panel = page.locator('.floating-side-ask')
    await expect(panel).toBeVisible()
    await expect(panel.locator('.floating-side-ask-title')).toHaveText('Side question')
    await expect(panel.locator('.floating-side-ask-name')).toHaveText(`· ${name}`)
    await expect(panel.locator('.side-ask-subtitle')).toHaveCount(0)
    await expect(panel.locator('.side-ask-context-chip')).toHaveCount(0)

    // The back entry is a real, secondary button: it is labelled, titled and keyboard reachable.
    const back = panel.getByRole('button', { name: 'Back to main conversation' })
    await expect(back).toBeVisible()
    await expect(back).toHaveAttribute('title', 'Back to main conversation')
    await expect(back.locator('.floating-side-ask-back-text')).toHaveText('Main conversation')
    await back.focus()
    await expect(back).toBeFocused()

    // The top resize hit zone must not cover the back button, including its top edge.
    const topEdgeBackBox = await boxOf(back)
    const topEdgeHit = await page.evaluate(({ x, y }) => {
      const hit = document.elementFromPoint(x, y)
      return { back: !!hit?.closest('.floating-side-ask-back'), resize: !!hit?.closest('[data-resize]'), close: !!hit?.closest('.icon-button') }
    }, { x: topEdgeBackBox.x + 20, y: topEdgeBackBox.y + 1 })
    expect(topEdgeHit.back).toBe(true)
    expect(topEdgeHit.resize).toBe(false)

    const topEdgeCloseBox = await boxOf(panel.locator('.icon-button'))
    const topEdgeCloseHit = await page.evaluate(({ x, y }) => {
      const hit = document.elementFromPoint(x, y)
      return { close: !!hit?.closest('.icon-button'), resize: !!hit?.closest('[data-resize]') }
    }, { x: topEdgeCloseBox.x + topEdgeCloseBox.width / 2, y: topEdgeCloseBox.y + 1 })
    expect(topEdgeCloseHit.close).toBe(true)
    expect(topEdgeCloseHit.resize).toBe(false)

    // Move the window into the middle so every edge has room to be dragged.
    const space = await boxOf(panel.locator('.floating-side-ask-space'))
    const spaceCenter = center(space)
    await drag(page, spaceCenter, { x: spaceCenter.x - 260, y: spaceCenter.y - 200 })

    // Eight independent hit zones, no permanent corner arrow.
    await expect(panel.locator('[data-resize]')).toHaveCount(8)
    for (const dir of DIRECTIONS) await expect(panel.locator(`[data-resize="${dir}"]`)).toHaveCount(1)
    await expect(panel.locator('[data-resize="n"]')).toHaveCSS('cursor', 'ns-resize')
    await expect(panel.locator('[data-resize="e"]')).toHaveCSS('cursor', 'ew-resize')
    await expect(panel.locator('[data-resize="ne"]')).toHaveCSS('cursor', 'nesw-resize')
    await expect(panel.locator('[data-resize="nw"]')).toHaveCSS('cursor', 'nwse-resize')
    const corner = await boxOf(panel.locator('[data-resize="se"]'))
    expect(corner.width).toBe(16)
    expect(corner.height).toBe(16)
    expect(await panel.locator('[data-resize="se"]').evaluate((el) => getComputedStyle(el, '::after').content)).toBe('none')

    // Borderless liquid-glass shell stays quiet at rest and on resize-handle hover.
    await page.mouse.move(6, 6)
    await frames(page, 3)
    const idleShadow = await panel.evaluate((el) => getComputedStyle(el).boxShadow)
    expect(await panel.evaluate((el) => getComputedStyle(el).borderTopWidth)).toBe('0px')
    await panel.locator('[data-resize="e"]').hover()
    await frames(page, 3)
    expect(await panel.evaluate((el) => getComputedStyle(el).borderTopWidth)).toBe('0px')
    expect(await panel.evaluate((el) => getComputedStyle(el).boxShadow)).toBe(idleShadow)
    const se = await boxOf(panel.locator('[data-resize="se"]'))
    await page.mouse.move(center(se).x, center(se).y)
    await page.mouse.down()
    await page.mouse.move(center(se).x + 10, center(se).y + 10, { steps: 3 })
    await expect(panel).toHaveClass(/is-resizing/)
    await page.mouse.up()
    await expect(panel).not.toHaveClass(/is-resizing/)

    // A lost pointer capture finishes the resize even when pointerup never arrives.
    const lostCaptureHandle = await boxOf(panel.locator('[data-resize="se"]'))
    const lostCaptureCenter = center(lostCaptureHandle)
    await page.mouse.move(lostCaptureCenter.x, lostCaptureCenter.y)
    await page.mouse.down()
    await page.mouse.move(lostCaptureCenter.x + 8, lostCaptureCenter.y + 8, { steps: 3 })
    await expect(panel).toHaveClass(/is-resizing/)
    await page.evaluate(() => {
      const handle = document.querySelector('[data-resize="se"]')
      handle?.dispatchEvent(new PointerEvent('lostpointercapture', { bubbles: true }))
    })
    await expect(panel).not.toHaveClass(/is-resizing/)
    await page.mouse.up()

    // Losing the app window's focus finishes a resize too.
    const windowBlurHandle = await boxOf(panel.locator('[data-resize="se"]'))
    const windowBlurCenter = center(windowBlurHandle)
    await page.mouse.move(windowBlurCenter.x, windowBlurCenter.y)
    await page.mouse.down()
    await page.mouse.move(windowBlurCenter.x + 8, windowBlurCenter.y + 8, { steps: 3 })
    await expect(panel).toHaveClass(/is-resizing/)
    await page.evaluate(() => window.dispatchEvent(new Event('blur')))
    await expect(panel).not.toHaveClass(/is-resizing/)
    await page.mouse.up()

    // Pressing the back entry never starts a titlebar move.
    const beforeButton = await boxOf(panel)
    const backBox = await boxOf(back)
    await page.mouse.move(center(backBox).x, center(backBox).y)
    await page.mouse.down()
    await page.mouse.move(center(backBox).x + 60, center(backBox).y + 40, { steps: 5 })
    await page.mouse.up()
    await expect(panel).toBeVisible()
    const afterButton = await boxOf(panel)
    approx(afterButton.x, beforeButton.x)
    approx(afterButton.y, beforeButton.y)

    // Bottom-right: fixed origin, both dimensions grow.
    let before = await boxOf(panel)
    let handle = await boxOf(panel.locator('[data-resize="se"]'))
    let handleCenter = center(handle)
    await drag(page, handleCenter, { x: handleCenter.x + 80, y: handleCenter.y + 60 })
    let after = await boxOf(panel)
    expect(after.width).toBeGreaterThan(before.width + 60)
    expect(after.height).toBeGreaterThan(before.height + 40)
    approx(after.x, before.x)
    approx(after.y, before.y)
    await page.screenshot({ path: `${SHOTS}/04-side-ask-resize-se.png` })

    // Top-left: the right and bottom edges stay put.
    before = after
    handle = await boxOf(panel.locator('[data-resize="nw"]'))
    handleCenter = center(handle)
    await drag(page, handleCenter, { x: handleCenter.x + 40, y: handleCenter.y + 30 })
    after = await boxOf(panel)
    expect(after.width).toBeLessThan(before.width - 30)
    expect(after.height).toBeLessThan(before.height - 20)
    approx(after.x + after.width, before.x + before.width)
    approx(after.y + after.height, before.y + before.height)
    await page.screenshot({ path: `${SHOTS}/03-side-ask-resize-nw.png` })

    // Left and top: only their own edge moves.
    before = after
    handle = await boxOf(panel.locator('[data-resize="w"]'))
    handleCenter = center(handle)
    await drag(page, handleCenter, { x: handleCenter.x + 30, y: handleCenter.y })
    after = await boxOf(panel)
    approx(after.x + after.width, before.x + before.width)
    expect(after.width).toBeLessThanOrEqual(before.width - 20)

    before = after
    handle = await boxOf(panel.locator('[data-resize="n"]'))
    handleCenter = center(handle)
    await drag(page, handleCenter, { x: handleCenter.x, y: handleCenter.y + 25 })
    after = await boxOf(panel)
    approx(after.y + after.height, before.y + before.height)
    expect(after.height).toBeLessThanOrEqual(before.height - 15)

    // Right and bottom: the left/top origin stays put.
    before = after
    handle = await boxOf(panel.locator('[data-resize="e"]'))
    handleCenter = center(handle)
    await drag(page, handleCenter, { x: handleCenter.x + 25, y: handleCenter.y })
    after = await boxOf(panel)
    approx(after.x, before.x)
    expect(after.width).toBeGreaterThan(before.width + 15)

    before = after
    handle = await boxOf(panel.locator('[data-resize="s"]'))
    handleCenter = center(handle)
    await drag(page, handleCenter, { x: handleCenter.x, y: handleCenter.y + 20 })
    after = await boxOf(panel)
    approx(after.y, before.y)
    expect(after.height).toBeGreaterThan(before.height + 10)

    // The other two corners keep their opposite edges fixed.
    before = after
    handle = await boxOf(panel.locator('[data-resize="ne"]'))
    handleCenter = center(handle)
    await drag(page, handleCenter, { x: handleCenter.x + 20, y: handleCenter.y - 20 })
    after = await boxOf(panel)
    approx(after.x, before.x)
    approx(after.y + after.height, before.y + before.height)

    before = after
    handle = await boxOf(panel.locator('[data-resize="sw"]'))
    handleCenter = center(handle)
    await drag(page, handleCenter, { x: handleCenter.x - 20, y: handleCenter.y + 20 })
    after = await boxOf(panel)
    approx(after.x + after.width, before.x + before.width)
    approx(after.y, before.y)

    // A huge drag clamps to the viewport, with the 12px breathing room kept.
    handle = await boxOf(panel.locator('[data-resize="se"]'))
    handleCenter = center(handle)
    await drag(page, handleCenter, { x: 5000, y: 5000 })
    after = await boxOf(panel)
    const viewportWidth = await page.evaluate(() => window.innerWidth)
    const viewportHeight = await page.evaluate(() => window.innerHeight)
    expect(after.x).toBeGreaterThanOrEqual(11)
    expect(after.y).toBeGreaterThanOrEqual(11)
    expect(after.x + after.width).toBeLessThanOrEqual(viewportWidth - 11)
    expect(after.y + after.height).toBeLessThanOrEqual(viewportHeight - 11)

    // Turns stay in the side window and its conclusion goes to the main draft, never the transcript.
    await panel.locator('.side-ask-input').fill('TRY_ECHO first?')
    await panel.locator('.side-ask-send').click()
    await expect(panel.locator('.side-ask-bubble.answer').first()).toContainText('Question: TRY_ECHO first?')
    await panel.locator('.side-ask-input').fill('TRY_ECHO second?')
    await panel.locator('.side-ask-send').click()
    await expect(panel.locator('.side-ask-bubble.answer').last()).toContainText('Q: TRY_ECHO first?')
    // The host echoes the whole side-agent prompt; the conclusion carried back is its first line.
    const answer = (await panel.locator('.side-ask-bubble.answer').last().textContent())?.trim() ?? ''
    expect(answer).toContain('Question: TRY_ECHO second?')
    const conclusion = answer.split('\n')[0]?.trim() ?? ''
    await expect(transcript).not.toContainText('TRY_ECHO')
    expect(await mainMessages.count()).toBe(beforeMessages)

    // No second bring-back control or manual Clear button in the footer; the top-left button carries bring-back.
    await expect(panel.getByRole('button', { name: 'Bring conclusion to chat' })).toHaveCount(0)
    await expect(panel.getByRole('button', { name: 'Clear', exact: true })).toHaveCount(0)
    await expect(panel.locator('.side-ask-clear')).toHaveCount(0)
    await expect(panel.locator('.side-ask-actions')).toHaveCount(0)

    await panel.locator('.side-ask-input').fill('draft cleared on close')
    await back.click()
    await expect(panel).toHaveCount(0)
    await expect(page.locator('.composer-reply-quote')).toContainText(`Side question: “${conclusion}”`)
    await expect(draft).toHaveAttribute('data-value', '')
    // Empty body with only the quote bar: Send button is enabled and carries the conclusion to the host.
    const sendButton = page.locator('.composer .composer-send')
    await expect(sendButton).toHaveAttribute('aria-label', 'Send')
    await expect(sendButton).toBeEnabled()
    await draft.press('Enter')
    await expect(page.locator('.composer-reply-quote')).toHaveCount(0)
    await expect(transcript.locator('.bubble.user').last()).toContainText(`Side question: “${conclusion}”`)
    expect(await mainMessages.count()).toBe(beforeMessages + 1)
    if (!botId) throw new Error('the side question needs a bot')
    const { entries } = await api<{ entries: { data: { replyTo?: { sideAsk?: boolean; text?: string } } }[] }>(page, 'history', { botId, limit: 10 })
    const stored = entries.find((e) => e.data.replyTo?.sideAsk)?.data.replyTo
    expect(stored?.sideAsk).toBe(true)
    expect(stored?.text).toContain('Question: TRY_ECHO second?')

    // Reopening via `/side` after close/bring-back starts with a cleared session.
    await draft.fill('/side')
    await draft.press('Enter')
    await expect(panel).toBeVisible()
    await expect(panel.locator('.side-ask-turn')).toHaveCount(0)
    await expect(panel.locator('.side-ask-input')).toHaveValue('')

    // Ask, verify history stays while open without a Clear button, close with ×, and verify history clears on next open.
    await panel.locator('.side-ask-input').fill('TRY_ECHO close-x?')
    await panel.locator('.side-ask-send').click()
    await expect(panel.locator('.side-ask-bubble.answer').first()).toContainText('Question: TRY_ECHO close-x?')
    await expect(panel.getByRole('button', { name: 'Clear', exact: true })).toHaveCount(0)
    await panel.getByRole('button', { name: 'Close side question' }).click()
    await expect(panel).toHaveCount(0)
    await expect(page.locator('.composer-reply-quote')).toHaveCount(0)

    await draft.fill('/side')
    await draft.press('Enter')
    await expect(panel).toBeVisible()
    await expect(panel.locator('.side-ask-turn')).toHaveCount(0)

    // Ask, verify IME Escape stays open, normal Escape closes, and history clears on next open.
    await panel.locator('.side-ask-input').fill('TRY_ECHO escape-close?')
    await panel.locator('.side-ask-send').click()
    await expect(panel.locator('.side-ask-bubble.answer').first()).toContainText('Question: TRY_ECHO escape-close?')
    await page.evaluate(() => {
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', isComposing: true, keyCode: 229, bubbles: true }))
    })
    await expect(panel).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(panel).toHaveCount(0)
    await expect(page.locator('.composer-reply-quote')).toHaveCount(0)

    // Reopen after Escape (history cleared automatically), verify no Clear button, and confirm top-left Back with no answer closes cleanly.
    await draft.fill('/side')
    await draft.press('Enter')
    await expect(panel).toBeVisible()
    await expect(panel.locator('.side-ask-turn')).toHaveCount(0)
    await expect(panel.getByRole('button', { name: 'Clear', exact: true })).toHaveCount(0)
    await expect(panel.locator('.side-ask-clear')).toHaveCount(0)
    await back.click()
    await expect(panel).toHaveCount(0)
    await expect(page.locator('.composer-reply-quote')).toHaveCount(0)
    await expect(draft).toHaveAttribute('data-value', '')
    expect(await mainMessages.count()).toBe(beforeMessages + 1)

    // Switching quoted messages clears previous side turns and keeps full >500-char quote text in the primary anchor.
    const msgAText = 'TOPIC_ALPHA build question'
    const msgBText = `Xingchi: loop detected\n${'detail '.repeat(90)}TAIL_MARKER`
    await api(page, 'send', { botId, text: msgAText })
    await expect(page.locator('.message.agent', { hasText: `reply: ${msgAText}` })).toBeVisible({ timeout: 20_000 })
    await api(page, 'send', { botId, text: msgBText })
    await expect(page.locator('.message.agent', { hasText: 'TAIL_MARKER' })).toBeVisible({ timeout: 20_000 })

    const msgABubble = page.locator('.message.agent .bubble', { hasText: `reply: ${msgAText}` }).last()
    await msgABubble.scrollIntoViewIfNeeded()
    await msgABubble.click({ button: 'right', position: { x: 16, y: 12 } })
    await page.getByRole('menuitem', { name: 'Side question' }).click()
    await expect(panel).toBeVisible()
    // Keep the floating window docked toward the right edge so message bubbles on the left remain clickable behind it.
    const openBox = await boxOf(panel)
    if (openBox.x < 640) {
      const wHandle = center(await boxOf(panel.locator('[data-resize="w"]')))
      await drag(page, wHandle, { x: Math.min(openBox.x + openBox.width - 340, 680), y: wHandle.y })
    }
    await expect(panel.locator('.side-ask-quote')).toContainText('TOPIC_ALPHA build question')
    await expect(panel.locator('.side-ask-quote').getByRole('button', { name: 'Clear' })).toBeVisible()
    await expect(panel.locator('.side-ask-clear')).toHaveCount(0)
    await panel.locator('.side-ask-input').fill('TRY_ECHO about A?')
    await panel.locator('.side-ask-send').click()
    await expect(panel.locator('.side-ask-bubble.answer').first()).toContainText('PRIMARY FOCUS — QUOTED MESSAGE')
    await expect(panel.locator('.side-ask-bubble.answer').first()).toContainText('Question (about the quoted message above): TRY_ECHO about A?')
    await expect(panel.getByRole('button', { name: 'Clear', exact: true })).toHaveCount(0)

    const msgBBubble = page.locator('.message.agent .bubble', { hasText: 'TAIL_MARKER' }).last()
    await msgBBubble.scrollIntoViewIfNeeded()
    await msgBBubble.click({ button: 'right', position: { x: 16, y: 12 } })
    await page.getByRole('menuitem', { name: 'Side question' }).click()
    await expect(panel).toBeVisible()
    await expect(panel.locator('.side-ask-turn')).toHaveCount(0)
    await expect(panel.locator('.side-ask-quote')).toContainText('Xingchi: loop detected')
    await panel.locator('.side-ask-input').fill('TRY_ECHO about B?')
    await panel.locator('.side-ask-send').click()
    const switchedAnswer = panel.locator('.side-ask-bubble.answer').first()
    await expect(switchedAnswer).toContainText('PRIMARY FOCUS — QUOTED MESSAGE')
    await expect(switchedAnswer).toContainText('TAIL_MARKER')
    await expect(switchedAnswer).toContainText('Question (about the quoted message above): TRY_ECHO about B?')
    await expect(switchedAnswer).not.toContainText('TRY_ECHO about A?')
    await panel.getByRole('button', { name: 'Close side question' }).click()
    await expect(panel).toHaveCount(0)

    // Both appearances use the same tokens; the narrow title folds to the arrow only.
    await draft.fill('/side')
    await draft.press('Enter')
    await expect(panel).toBeVisible()
    await page.emulateMedia({ colorScheme: 'light' })
    await frames(page, 3)
    const lightBackground = await panel.evaluate((el) => getComputedStyle(el).backgroundColor)
    await page.screenshot({ path: `${SHOTS}/01-side-ask-light.png` })
    await page.emulateMedia({ colorScheme: 'dark' })
    await frames(page, 3)
    expect(await panel.evaluate((el) => getComputedStyle(el).backgroundColor)).not.toBe(lightBackground)
    await page.screenshot({ path: `${SHOTS}/02-side-ask-dark.png` })
    await page.emulateMedia({ colorScheme: null })

    await setViewport(cdp, 340, 600)
    await expect(panel.locator('.floating-side-ask-back-text')).toHaveCSS('display', 'none')
    await expect(panel.getByRole('button', { name: 'Back to main conversation' })).toBeVisible()
    await page.screenshot({ path: `${SHOTS}/05-side-ask-narrow.png` })
    await setViewport(cdp, 1280, 900)

    await panel.getByRole('button', { name: 'Close side question' }).click()
    await expect(panel).toHaveCount(0)

    const { bot: group } = await api<{ bot: { id: string } }>(page, 'createBot', { name: `${name} group`, kind: 'group', members: [botId] })
    groupId = group.id
    await page.locator('.roster-row', { hasText: `${name} group` }).click()
    await expect(bar.getByRole('button', { name: 'Side question' })).toHaveCount(0)
    await draft.fill('/side')
    await draft.press('Enter')
    await expect(draft).toHaveAttribute('data-value', '')
    await expect(panel).toBeVisible()
    await expect(panel.locator('.floating-side-ask-title')).toHaveText('Side question')
    await expect(panel.locator('.floating-side-ask-name')).toHaveText(`· ${name} group`)
    await expect(panel.locator('.side-ask-input')).toBeEnabled()
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await page.emulateMedia({ colorScheme: null }).catch(() => {})
    if (groupId) await api(page, 'deleteBot', { botId: groupId }).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
