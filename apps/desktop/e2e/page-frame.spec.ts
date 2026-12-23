import { test, expect, type Locator, type Page } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { animationsDone, api, attach, frames, openDetails, openPage, rosterRow, setViewport, shoot, typeMessage, useEnglish, workBot } from './sandbox.ts'

// Every page with a header over scrolling content is built on the shared frame (components/PageFrame.tsx), so what
// scrolls fades out under the header on each, light and dark: the full chat, a conversation and a thread in the side
// panel, a thread and a new thread on their own, an artifact; and the search, whose results scroll under the field
// beside them. A thread's messages in a conversation carry its title, after its task ended too.
// `PAGE_FRAME_SHOTS=<dir>` also saves each page, light and dark.

useEnglish()

const fixture = (name: string) => fixtureCommand(join(resolve(__dirname, '../../..'), 'host/tests/fixtures', name))
type Entry = { kind: string; data: { conversation?: { id: string }; author?: string; fromThread?: { title: string } } }

/** Runs `check` with the page light, then dark, and saves `target` in each. */
async function inBothThemes(page: Page, target: Locator, name: string, check: () => Promise<void>) {
  const dir = process.env.PAGE_FRAME_SHOTS
  // CI's macOS runners have Reduce transparency on, which leaves the header's blur out. Both features go in one call:
  // each call replaces the one before, so `page.emulateMedia` would bring the runner's setting back.
  const cdp = await page.context().newCDPSession(page)
  try {
    for (const scheme of ['light', 'dark']) {
      await cdp.send('Emulation.setEmulatedMedia', {
        features: [{ name: 'prefers-color-scheme', value: scheme }, { name: 'prefers-reduced-transparency', value: 'no-preference' }],
      })
      await frames(page, 2)
      await check()
      if (dir) await shoot(target, join(dir, `${name}-${scheme}.png`))
    }
  } finally {
    await cdp.send('Emulation.setEmulatedMedia', { features: [] })
    await cdp.detach()
  }
}

/** `frame`'s top edge lies over the content from above its start to below its header, blurs it and fades it out. */
async function expectHeaderEdge(page: Page, frame: Locator, name: string, content = '.transcript') {
  const edge = frame.locator(':scope > .top-chrome > .scroll-edge.top')
  const scroller = frame.locator(content).first()
  await expect(edge, `${name}: one edge`).toHaveCount(1)
  await inBothThemes(page, frame, name, async () => {
    const [top, chrome, body] = [(await edge.boundingBox())!, (await frame.locator(':scope > .top-chrome').boundingBox())!, (await scroller.boundingBox())!]
    expect(await frame.locator(':scope > .top-chrome').evaluate((el) => el.scrollWidth - el.clientWidth), `${name}: the header fits its page`).toBeLessThanOrEqual(0)
    expect(body.y, `${name}: the content passes under the header`).toBeLessThanOrEqual(chrome.y + 1)
    expect(top.y, `${name}: from the content's top`).toBeLessThanOrEqual(body.y + 1)
    expect(top.y + top.height, `${name}: to below the header`).toBeGreaterThanOrEqual(chrome.y + chrome.height + 32)
    const style = await edge.evaluate((el) => {
      const { maskImage, backdropFilter, backgroundImage } = getComputedStyle(el)
      const probe = el.appendChild(document.createElement('i'))
      probe.style.color = 'var(--background)'
      const fill = getComputedStyle(probe).color
      probe.remove()
      return { maskImage, backdropFilter, filled: backgroundImage.includes(fill) }
    })
    expect(style.maskImage, `${name}: fades out`).toContain('linear-gradient')
    expect(style.backdropFilter, `${name}: blurs`).toBe('blur(6px)')
    expect(style.filled, `${name}: into this theme's page color`).toBe(true)
  })
}

/** `scroller`'s own top edge is in once it is scrolled, and off at rest. */
async function expectScrollEdge(page: Page, scroller: Locator, target: Locator, name: string) {
  const to = async (top: number) => {
    await scroller.evaluate((el, top) => { el.scrollTop = top }, top)
    await frames(page, 2)
  }
  const shown = () => scroller.evaluate((el) => Number(getComputedStyle(el, '::before').opacity))
  expect(await scroller.evaluate((el) => el.scrollHeight - el.clientHeight), `${name}: long enough to scroll`).toBeGreaterThan(40)
  await to(0)
  expect(await shown(), `${name}: off at rest`).toBe(0)
  await to(40)
  await inBothThemes(page, target, name, async () => expect(await shown(), `${name}: in once scrolled`).toBe(1))
}

/** Scrolls `frame`'s messages to their middle, so some lie under the header and some under the message box. */
const toMiddle = async (page: Page, frame: Locator) => {
  await frame.locator('.transcript').first().evaluate((el) => { el.scrollTop = (el.scrollHeight - el.clientHeight) / 2 })
  await frames(page, 2)
}

test('What scrolls fades out under the header of every page, light and dark, and an ended thread signs with its title', async () => {
  test.setTimeout(150_000)
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  await setViewport(cdp, 1280, 620)
  const stamp = Date.now()
  const bots: string[] = []
  const conversations = new Set<string>()
  const make = async (name: string, agent: string) => {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: 'custom', command: fixture(agent), connectors: [], skills: [], notify: false })
    bots.push(bot.id)
    return bot.id
  }
  const links = async (botId: string) => {
    const { entries } = await api<{ entries: Entry[] }>(page, 'history', { botId, limit: 50 })
    const ids = entries.flatMap((e) => e.data.conversation?.id ?? [])
    for (const id of ids) conversations.add(id)
    return ids
  }
  try {
    const sender = (await workBot(page, `Frame sender ${stamp}`)).id
    bots.push(sender)
    const writer = await make(`Frame writer ${stamp}`, 'long_reply_agent.py')
    const artist = await make(`Frame artist ${stamp}`, 'artifact_agent.py')

    // The full chat.
    await rosterRow(page, `Frame writer ${stamp}`).click()
    const chat = page.locator('.chat-view:not(.side-chat):not(.thread-chat) > .conversation')
    for (let i = 0; i < 2; i++) {
      await typeMessage(page, `Write it out ${i}`)
      await expect(chat.locator('.message.agent', { hasText: 'Fold line 12' })).toHaveCount(i + 1, { timeout: 30_000 })
    }
    await toMiddle(page, chat)
    await expectHeaderEdge(page, chat, 'chat')

    // A conversation in the side panel: its title is the header.
    await rosterRow(page, `Frame sender ${stamp}`).click()
    await typeMessage(page, `MESSAGE ${writer}|write the long version`)
    await page.locator('.transcript .conversation-capsule', { hasText: `Frame writer ${stamp}` }).first().click({ timeout: 30_000 })
    const side = page.locator('.details-panel .side-chat > .conversation')
    const long = side.locator('.message.agent', { hasText: 'Fold line 1:' }).first()
    await expect(long).toBeVisible({ timeout: 30_000 })
    await long.locator('.message-fold-toggle').click()
    await animationsDone(long)
    await toMiddle(page, side)
    await expectHeaderEdge(page, side, 'side-conversation')

    // A thread whose task ended: its report in the conversation it came from carries its title.
    const title = `Tidy the docs ${stamp}`
    await api(page, 'send', { botId: sender, text: `ADD ${title}|${'say what changed. '.repeat(40)}` })
    const signed = async () => {
      for (const id of await links(sender)) {
        const { entries } = await api<{ entries: Entry[] }>(page, 'history', { botId: id, limit: 50 })
        if (entries.some((e) => e.kind === 'agent' && e.data.fromThread?.title === title)) return id
      }
      return null
    }
    await expect.poll(signed, { timeout: 40_000 }).not.toBeNull()
    await page.locator('.transcript .conversation-capsule', { hasText: title }).last().click()
    const report = side.locator('.conversation-speaker', { hasText: title }).last()
    await expect(report.locator('.author-label')).toHaveText(title)
    await expect(side.getByText('A deleted bot')).toHaveCount(0)
    await expectHeaderEdge(page, side, 'thread-conversation')

    // The thread itself, as a tab of the panel, then on its own page.
    const details = await openDetails(page, 'Details')
    await details.locator('.work-row', { hasText: title }).last().locator('.work-row-open').click()
    await expectHeaderEdge(page, page.locator('.details-panel .thread-chat > .conversation'), 'side-thread')
    await openPage(page, 'Threads')
    await page.locator('.sidebar').getByText(title).first().click()
    await expectHeaderEdge(page, page.locator('.thread-chat:not(.new-thread) > .conversation').filter({ visible: true }), 'thread')
    await page.locator('.sidebar-header').getByRole('button', { name: 'New thread', exact: true }).click()
    await expectHeaderEdge(page, page.locator('.new-thread > .conversation').filter({ visible: true }), 'new-thread')

    // An artifact runs under its own header; its message box is below it, never over its end.
    await openPage(page, 'Bots')
    await api(page, 'send', { botId: artist, text: 'make-artifact' })
    await rosterRow(page, `Frame artist ${stamp}`).click()
    await page.locator('.artifact-card').last().click({ timeout: 30_000 })
    const artifact = page.locator('.artifact-layer')
    await expect(artifact.locator('iframe')).toBeVisible()
    await expectHeaderEdge(page, artifact, 'artifact', '.artifact-body')
    const [body, box, fade] = await Promise.all(['.artifact-body', '.composer-dock', '.composer-dock .scroll-edge'].map((part) => artifact.locator(part).boundingBox()))
    expect(body!.y + body!.height).toBeCloseTo(box!.y, 0)
    expect(fade!.y, 'nothing fades the end of the page').toBeGreaterThanOrEqual(box!.y - 1)
    await artifact.getByRole('button', { name: 'Close artifact', exact: true }).click()

    // The search's results under its field, in a window short enough for them to scroll.
    await setViewport(cdp, 1280, 320)
    await page.locator('aside.sidebar .sidebar-header-action[aria-label="Search"]').click()
    await expectScrollEdge(page, page.locator('.palette-list'), page.locator('.palette'), 'search')
    await page.keyboard.press('Escape')
  } finally {
    await links(bots[0]!).catch(() => {})
    for (const botId of [...conversations, ...bots]) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await browser.close()
  }
})

test('The arrow keys stop on a result clear of the edge it would fade under', async () => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  await setViewport(cdp, 1280, 480)
  const stamp = Date.now()
  const bots: string[] = []
  try {
    for (let i = 0; i < 8; i++) bots.push((await workBot(page, `Edge ${i} ${stamp}`)).id)
    await page.locator('aside.sidebar .sidebar-header-action[aria-label="Search"]').click()
    const list = page.locator('.palette-list')
    await expect.poll(() => list.locator('.palette-row').count()).toBeGreaterThanOrEqual(8)
    await expect.poll(async () => {
      await page.keyboard.press('ArrowDown')
      return await list.evaluate((el) => el.scrollTop)
    }, 'the arrow keys scroll the results').toBeGreaterThan(0)
    const [row, edge] = await list.evaluate((el) => [
      el.querySelector('[data-highlighted]')!.getBoundingClientRect().bottom,
      el.getBoundingClientRect().bottom - Number.parseFloat(getComputedStyle(el, '::after').height),
    ])
    expect(row!, 'the picked result is clear of the edge').toBeLessThanOrEqual(edge! + 1)
    await page.keyboard.press('Escape')
  } finally {
    for (const botId of bots) await api(page, 'deleteBot', { botId }).catch(() => {})
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await browser.close()
  }
})
