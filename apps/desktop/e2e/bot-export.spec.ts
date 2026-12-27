import { test, expect } from '@playwright/test'
import { existsSync, rmSync } from 'node:fs'
import { join } from 'node:path'
import { api, appPage, attach, openPage, sandbox, workBot } from './sandbox.ts'

type Preview = { plan: { bots: { name: string; description: string }[] } }

// Settings › General › Bots (docs/features/bot-import.md#export-hostsrcimportexportrs): Import… opens the import sheet; the file Export
// writes (`exportBots`, here called with a path, since the save dialog is the system's) reads back in the import.
test('Settings › Bots imports through the import sheet, and an export reads back with its bots', async () => {
  const { browser, page } = await attach()
  const name = `Export e2e ${Date.now()}`
  const file = join(sandbox().home, `export-e2e-${Date.now()}.zip`)
  let botId: string | undefined
  try {
    botId = (await workBot(page, name)).id
    await api(page, 'updateBot', { id: botId, description: 'Keeps the export honest.' })

    await page.reload()
    await openPage(page, 'Settings')
    const bots = appPage(page).locator('.settings-row', { hasText: 'Export bots' })
    await expect(bots.getByRole('button', { name: 'Export…', exact: true })).toBeVisible()
    await appPage(page).locator('.settings-row', { hasText: 'Import bots' }).getByRole('button', { name: 'Import…', exact: true }).click()
    const sheet = page.getByRole('dialog').filter({ hasText: 'Copy export skill' })
    await expect(sheet).toBeVisible()
    await sheet.getByRole('button', { name: 'Cancel', exact: true }).click()
    await expect(sheet).toBeHidden()

    const done = await api<{ bots: number }>(page, 'exportBots', { path: file })
    expect(done.bots).toBeGreaterThan(0)
    expect(existsSync(`${file}.part`)).toBe(false)
    const { plan } = await api<Preview>(page, 'previewImport', { path: file })
    expect(plan.bots.find((b) => b.name === name)?.description).toBe('Keeps the export honest.')
  } finally {
    rmSync(file, { force: true })
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
