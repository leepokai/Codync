import { test, expect, type Page } from '@playwright/test'
import { existsSync, lstatSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, join } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, echoAgent, openDetails, setPref } from './sandbox.ts'

// docs/features/project-agent-settings.md: a new bot whose default project has its own agent settings gets an offer
// in its chat; Use project settings links them into the bot's folder, and its settings list them.

const row = (page: Page, name: string) => page.locator('[data-roster-row]').filter({ has: page.getByText(name, { exact: true }) })

test.beforeAll(async () => {
  const { browser, page } = await attach()
  await setPref(page, 'appLanguage', 'en')
  await page.reload()
  await browser.close()
})

test.afterAll(async () => {
  const { browser, page } = await attach()
  await page.evaluate(() => localStorage.removeItem('appLanguage'))
  await page.reload()
  await browser.close()
})

test("the offer in the chat links the project's CLAUDE.md, and settings show it linked", async () => {
  test.setTimeout(60_000)
  const { browser, page } = await attach()
  const name = `Project settings e2e ${Date.now()}`
  const project = mkdtempSync(join(tmpdir(), 'codync-agent-settings-'))
  writeFileSync(join(project, 'CLAUDE.md'), '# Project rules\n')
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(echoAgent), projects: [project], connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await row(page, name).click()

    // The offer: its text names the project's file, with both answers.
    const offer = page.locator('.chat-row.notice', { hasText: `${basename(project)} has its own agent settings` })
    await expect(offer).toContainText('CLAUDE.md', { timeout: 15_000 })
    await expect(offer.getByRole('button', { name: 'Not now' })).toBeVisible()
    await offer.getByRole('button', { name: 'Use project settings' }).click()
    await expect(offer.getByText("Using the project's agent settings")).toBeVisible({ timeout: 15_000 })
    await expect(offer.getByRole('button')).toHaveCount(0)
    await expect.poll(() => existsSync(join(bot.cwd, 'CLAUDE.md')) && lstatSync(join(bot.cwd, 'CLAUDE.md')).isSymbolicLink()).toBe(true)

    // Settings › Workspace: the section, on, with the file linked.
    const details = await openDetails(page, 'Settings')
    await expect(details.getByText('Project agent settings')).toBeVisible()
    const toggle = details.getByRole('switch', { name: /Use the project's agent settings in the chat/ })
    await expect(toggle).toHaveAttribute('aria-checked', 'true')
    await expect(details.getByText(`From ${basename(project)}`)).toBeVisible()
    await expect(details.getByText('CLAUDE.md', { exact: true })).toBeVisible()
    await expect(details.getByText('Linked', { exact: true })).toBeVisible()

    // Off from settings: the link goes, the project's file stays.
    await toggle.click()
    await expect(toggle).toHaveAttribute('aria-checked', 'false')
    await expect.poll(() => existsSync(join(bot.cwd, 'CLAUDE.md'))).toBe(false)
    expect(existsSync(join(project, 'CLAUDE.md'))).toBe(true)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    rmSync(project, { recursive: true, force: true })
    await browser.close()
  }
})
