import { test, expect } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { api, attach, openPage, withPrefs, workBot } from './sandbox.ts'

type Pr = { number: number; url: string; state: string; checks?: string }
type Work = { bot: { work: { id: string; title: string; status: string; pr?: Pr }[] } }

// A real, merged pull request of this repository: the host looks it up with this computer's own `gh`.
const PR = 'https://github.com/leepokai/Codync/pull/684'
const ghSignedIn = (() => {
  try {
    execFileSync('gh', ['auth', 'status'], { stdio: 'ignore' })
    return true
  } catch {
    return false
  }
})()

test("a thread that links a pull request shows it in the window's bar and its row's menu", async ({}, info) => {
  test.skip(!ghSignedIn, 'needs the GitHub CLI signed in on this computer')
  test.setTimeout(150_000)
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const name = `PR chip e2e ${Date.now()}`
  const title = 'Ship the fix'
  const restore = await withPrefs(page, { listHidden: false, threadsGroup: 'bot' })
  let botId: string | undefined
  try {
    await cdp.send('Emulation.setDeviceMetricsOverride', { width: 1300, height: 760, deviceScaleFactor: 2, mobile: false })
    botId = (await workBot(page, name)).id
    await api(page, 'send', { botId, text: `ADD ${title}|Done` })
    const task = async () => (await api<Work>(page, 'updateBot', { id: botId })).bot.work.find((t) => t.title === title)
    await expect.poll(async () => (await task())?.status, { timeout: 30_000 }).toBe('done')
    expect((await task())?.pr).toBeUndefined()
    await openPage(page, 'Threads')
    const row = page.getByRole('group', { name }).locator(`[data-thread-row="${title}"]`)
    await row.click()
    const chip = page.locator('.window-bar-title .pull-chip')
    await expect(page.locator('.window-bar-title .window-bar-status')).toContainText('Done')
    await expect(chip).toHaveCount(0)
    for (const scheme of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme: scheme })
      await page.screenshot({ path: info.outputPath(`thread-before-${scheme}.png`) })
    }
    await page.emulateMedia({ colorScheme: null })

    // Its thread says the link (the fixture's reply repeats what it is told); the turn's end looks it up, and the
    // open thread shows it.
    await api(page, 'send', { botId, taskId: (await task())!.id, text: `Opened ${PR}` })
    await expect.poll(async () => (await task())?.pr?.number, { timeout: 60_000 }).toBe(684)
    const pr = (await task())!.pr!
    expect(pr).toMatchObject({ url: PR, state: 'merged' })
    await expect(chip).toBeVisible()
    // Only its state's glyph shows (merged: the git-merge Octicon, purple), in the bar and the row; hovering it says
    // "#684 · Merged", and the label names the rest.
    const mark = row.locator('.pull-row-mark')
    for (const shown of [chip, mark]) {
      await expect(shown).toHaveText('')
      await expect(shown).toHaveAttribute('title', /^#684 · Merged/)
    }
    for (const symbol of [chip.locator('.pull-state'), mark.locator('.pull-state')]) {
      const merged = await symbol.evaluate((el) => {
        const probe = document.body.appendChild(document.createElement('span'))
        probe.style.color = 'var(--pr-merged)'
        const want = getComputedStyle(probe).color
        probe.remove()
        return getComputedStyle(el).color === want
      })
      expect(merged).toBe(true)
    }
    await expect(chip).toHaveAttribute('aria-label', /^Pull request #684, Merged/)
    for (const scheme of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme: scheme })
      await chip.hover()
      await page.screenshot({ path: info.outputPath(`thread-pr-${scheme}.png`) })
    }
    await page.emulateMedia({ colorScheme: null })

    // The row's menu opens it too.
    await row.click({ button: 'right' })
    await expect(page.getByRole('menuitem', { name: 'Open pull request' })).toBeVisible()
    await page.screenshot({ path: info.outputPath('thread-pr-menu.png') })
    await page.keyboard.press('Escape')
  } finally {
    await page.emulateMedia({ colorScheme: null }).catch(() => {})
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await restore()
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
