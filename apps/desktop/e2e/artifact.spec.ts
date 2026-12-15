import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, shoot } from './sandbox.ts'

// Publish through the real host/MCP path, so the viewer has the same card and reply target as a real artifact.
test('artifact keyboard navigation preserves renaming, menus and the message box', async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const oldViewer = page.locator('.artifact-layer')
  if (await oldViewer.count()) await oldViewer.getByRole('button', { name: 'Close artifact', exact: true }).click()
  const name = `Artifact keyboard ${Date.now()}`
  let botId: string | undefined
  try {
    const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/artifact_agent.py')
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await api(page, 'send', { botId, text: 'make-artifact' })
    await page.locator('.roster-row', { hasText: name }).click()
    const card = page.locator('.artifact-card').last()
    await expect(card).toBeVisible()
    const layer = page.locator('.artifact-layer')
    await card.click()
    await expect(layer).toBeFocused()
    await page.keyboard.press('Tab')
    await expect(layer.getByRole('button', { name: 'Close artifact', exact: true })).toBeFocused()
    await page.keyboard.press('Escape')
    await expect(layer).toBeHidden()
    await expect(card).toBeVisible()

    await card.click()
    await layer.getByTitle('Rename artifact').click()
    const title = layer.getByRole('textbox', { name: 'Artifact title', exact: true })
    await title.fill('Canceled title')
    await title.press('Escape')
    await expect(layer).toBeVisible()
    await expect(layer.getByTitle('Rename artifact')).toContainText('Weekly report')
    await expect(layer).toBeFocused()
    await page.keyboard.press('Escape')
    await expect(layer).toBeHidden()

    await card.click()
    await layer.getByTitle('Rename artifact').click()
    await title.fill('Renamed report')
    await title.press('Enter')
    await expect(layer.getByTitle('Rename artifact')).toContainText('Renamed report')
    await expect(layer).toBeFocused()
    await layer.getByTitle('Rename artifact').click()
    const composer = layer.locator('.composer .composer-input')
    await composer.click()
    await expect(composer).toBeFocused()
    await composer.fill('Draft stays here')
    await composer.press('Escape')
    await expect(layer).toBeVisible()
    await expect(composer).toHaveAttribute('data-value', 'Draft stays here')

    await layer.getByRole('button', { name: 'Share artifact' }).click()
    await expect(page.getByRole('menuitem', { name: 'Save as HTML' })).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.getByRole('menuitem', { name: 'Save as HTML' })).toBeHidden()
    await expect(layer).toBeVisible()
    await layer.locator('iframe').contentFrame().locator('h1').click()
    await layer.getByRole('button', { name: 'Close artifact', exact: true }).click()
    await expect(layer).toBeHidden()
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

// The viewer's header is the chat's blurred edge over the artifact: the page starts below it and scrolls under it.
test('an artifact starts below the viewer header and scrolls under its blur', async () => {
  const { browser, page } = await attach()
  const name = `Artifact header ${Date.now()}`
  let botId: string | undefined
  try {
    const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/artifact_agent.py')
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await api(page, 'send', { botId, text: 'tall-artifact' })
    await page.locator('.roster-row', { hasText: name }).click()
    await page.locator('.artifact-card').last().click()
    const layer = page.locator('.artifact-layer')
    const frame = layer.locator('iframe')
    const header = await layer.locator('.top-chrome-row').boundingBox()
    const body = await frame.boundingBox()
    // The frame runs under the header, which blurs what passes beneath it.
    expect(body?.y).toBe((await layer.boundingBox())?.y)
    await expect(layer.locator('.top-chrome .scroll-edge')).toHaveCSS('backdrop-filter', 'blur(6px)')
    // Unscrolled, the artifact's first line sits below the header.
    const title = frame.contentFrame().getByRole('heading', { name: 'Tall report' })
    await expect(title).toBeVisible()
    const top = await title.boundingBox()
    expect(top!.y).toBeGreaterThanOrEqual(header!.y + header!.height)
    await shoot(layer, test.info().outputPath('artifact-top.png'))
    await frame.contentFrame().locator('html').evaluate(() => window.scrollTo(0, 300))
    await expect.poll(() => frame.contentFrame().locator('html').evaluate(() => window.scrollY)).toBe(300)
    await shoot(layer, test.info().outputPath('artifact-scrolled.png'))
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

// Chromium has no obscured inset (WebKit's on the iPhone), so the viewer moves a page's own top bar below its header.
test("an artifact's sticky top bar stays below the viewer header", async () => {
  const { browser, page } = await attach()
  const name = `Artifact sticky ${Date.now()}`
  let botId: string | undefined
  try {
    const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/artifact_agent.py')
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await api(page, 'send', { botId, text: 'sticky-artifact' })
    await page.locator('.roster-row', { hasText: name }).click()
    await page.locator('.artifact-card').last().click()
    const layer = page.locator('.artifact-layer')
    const frame = layer.locator('iframe').contentFrame()
    await expect(frame.getByText('Sticky bar')).toBeVisible()
    await frame.locator('html').evaluate(() => window.scrollTo(0, 600))
    await expect.poll(() => frame.locator('html').evaluate(() => window.scrollY)).toBe(600)
    // Stuck to the page's top, it sits just below the header; one stuck inside its own scrolling box stays put.
    await expect.poll(() => frame.locator('#bar').evaluate((bar) => bar.getBoundingClientRect().top)).toBe(60)
    await expect(frame.locator('#inner')).toHaveCSS('top', '0px')
    await shoot(layer, test.info().outputPath('artifact-sticky.png'))
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
