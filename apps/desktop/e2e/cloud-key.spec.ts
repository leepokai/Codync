import { test, expect, type Page } from '@playwright/test'
import { attach, openPage } from './sandbox.ts'

// Computers → Codync Cloud → "+": each provider's key, reached only through that provider (docs/plans/codync-cloud.md,
// "Bring your own cloud"). Needs the sandbox on a cloud that offers Codync Cloud: dev-api offers it to every account
// (this then removes the account's keys and sends test keys to the real providers), or, to stay off the shared dev or
// when the branch changes cloud/, `npm run cloud:stack` in cloud/ with a provider key, then
// `CODYNC_CLOUD_URL=<its url> npm run dev -- --cdp --cloud` (docs/guides/cloud-computer-testing.md).
// CODYNC_E2E_BOAT_KEY, a key that cloud's Boat takes (the one in BOAT_API_KEY_FILE), adds saving,
// replacing and removing it; CODYNC_E2E_INSTABOX_KEY (the one in INSTABOX_API_KEY_FILE) does the same for InstaBox.
// Run with `--trace off`: a trace would keep the pasted keys. Skipped in CI: a provider outage would fail unrelated PRs.

type Offer = { available?: boolean; cloudComputers?: unknown[]; providers?: { provider: string; credential: unknown }[] }
type Bridge = { codync: { cloud: { request(m: string, p: string, b: unknown, s: boolean): Promise<{ ok: boolean; value?: unknown }> } } }

const cloud = (page: Page, method: string, path: string, body?: unknown) =>
  page.evaluate(([method, path, body]) => (window as unknown as Bridge).codync.cloud.request(method, path, body, false), [method, path, body] as const)

/** A key boxd's pattern takes; no account has it. */
const REFUSED_BOXD_KEY = `bxd_${'e'.repeat(43)}`

const REFUSED = /^(This key wasn't accepted|The provider refused this key)/

/** Starts with no provider in New cloud computer having a key. */
async function forgetKeys(page: Page, offer: Offer) {
  for (const p of offer.providers ?? []) if (p.credential) await cloud(page, 'DELETE', `v1/cloud-credentials/${p.provider}`)
}

/** Computers, then "+": New cloud computer, its steps (provider, key, name), and the key sheets its rows' ⋯ open. */
async function openNewComputer(page: Page) {
  await page.reload()
  await openPage(page, 'Computers')
  const card = page.locator('section.card-section').filter({ has: page.getByRole('heading', { name: 'Codync Cloud' }) })
  await expect(card).toBeVisible()
  // Keys are reached only through their provider: no row of their own.
  await expect(card.getByText('Cloud providers')).toHaveCount(0)
  await card.getByRole('button', { name: 'New cloud computer' }).click()
  const newSheet = page.getByRole('dialog').filter({ has: page.locator('.cloud-new-sheet') })
  const rowMenu = (name: string) => newSheet.locator('.cloud-provider-row', { hasText: name }).getByRole('button', { name: 'More' })
  return {
    newSheet,
    /** The step's title. */
    heading: (title: string) => newSheet.getByRole('heading', { name: title, exact: true }),
    providerRow: (name: string) => newSheet.locator('button.cloud-provider-pick', { hasText: name }),
    rowMenu,
    /** Picks `item` in that provider's row's ⋯. */
    providerMenu: async (name: string, item: string) => {
      await rowMenu(name).click()
      await page.getByRole('menuitem', { name: item }).click()
    },
    keySheet: (name: string) => page.getByRole('dialog').filter({ has: page.getByRole('heading', { name: `${name} API key` }) }),
    back: newSheet.getByRole('button', { name: 'Back', exact: true }),
    create: newSheet.getByRole('button', { name: 'Create', exact: true }),
  }
}

/** Skips in CI, and unless the cloud offers this account Codync Cloud and it has no cloud computer; then forgets its keys. */
async function noComputers(page: Page, provider: string) {
  test.skip(!!process.env.CI, 'Sends test keys to the real providers: not in CI.')
  const offer = await cloud(page, 'GET', 'v1/cloud-computers')
  const value = offer.value as Offer | undefined
  const listed = value?.providers?.some((p) => p.provider === provider)
  test.skip(!offer.ok || !value?.available || !listed || value.cloudComputers?.length !== 0, 'Needs a cloud offering Codync Cloud and no cloud computer: see the top of this file.')
  await forgetKeys(page, value!)
}

test('Codync Cloud keeps a Boat key only once Boat takes it, from Boat in New cloud computer', async () => {
  const { browser, page } = await attach()
  try {
    await noComputers(page, 'boat')
    const { newSheet, heading, providerRow, providerMenu, keySheet, back, create } = await openNewComputer(page)
    const boatRow = providerRow('Boat')

    // No key: every provider on its logo tile with what it costs, and without a ⋯ (Boat, InstaBox, E2B and boxd).
    await expect(heading('New cloud computer')).toBeVisible()
    await expect(newSheet.locator('.cloud-provider-tile .agent-icon')).toHaveCount(4)
    await expect(boatRow).toContainText('EU · From $20 a month')
    await expect(providerRow('InstaBox')).toContainText('US · Free plan available')
    await expect(newSheet.getByRole('button', { name: 'More' })).toHaveCount(0)

    // Boat's row walks on to Boat's key alone: its steps on its site first, no free plan, and its CLI folded away.
    await boatRow.click()
    await expect(heading('Connect Boat')).toBeVisible()
    const field = newSheet.getByLabel('Boat API key')
    const save = newSheet.getByRole('button', { name: 'Save', exact: true })
    await expect(newSheet.getByLabel('InstaBox API key')).toHaveCount(0)
    await expect(newSheet.getByText('Create an environment named codync and mark it safe for third parties.', { exact: true })).toBeVisible()
    await expect(newSheet.getByRole('button', { name: 'Open Boat' })).toBeVisible()
    await expect(newSheet.getByRole('button', { name: 'Get a free sandbox' })).toHaveCount(0)
    await expect(newSheet.getByText(/boat env new codync/)).toHaveCount(0)
    await newSheet.getByRole('button', { name: 'Use the command line instead' }).click()
    await expect(newSheet.getByText(/boat env new codync/)).toBeVisible()

    // Turned down: what to fix, under the key, and still on the key.
    await field.fill('not-a-key')
    await save.click()
    await expect(newSheet.getByText("That doesn't look like an API key from this provider.", { exact: true })).toBeInViewport()
    await field.fill('boat_e2e_revoked_key_0000')
    await save.click()
    await expect(newSheet.getByText(REFUSED)).toBeInViewport()
    await expect(heading('Connect Boat')).toBeVisible()
    // Back: the refusal was seen there, and the providers don't repeat it.
    await back.click()
    await expect(newSheet.getByText(REFUSED)).toHaveCount(0)
    await expect(boatRow).toContainText('EU · From $20 a month')

    const key = process.env.CODYNC_E2E_BOAT_KEY
    test.skip(!key, 'Set CODYNC_E2E_BOAT_KEY to a key the cloud’s Boat takes, to save, replace and remove one.')
    const hint = `${key!.slice(0, key!.indexOf('_') + 1)}…${key!.slice(-4)}`

    // Kept: on to the name, on Boat; back, Boat's row shows only its hint, with its ⋯.
    await boatRow.click()
    await field.fill(key!)
    await save.click()
    await expect(heading('New cloud computer')).toBeVisible({ timeout: 20_000 })
    await expect(newSheet.getByLabel('Name your cloud computer')).toHaveAttribute('placeholder', 'Cloud computer')
    await expect(newSheet.getByText('Runs on Boat · EU', { exact: true })).toBeVisible()
    await expect(create).toBeEnabled()
    await back.click()
    await expect(boatRow).toContainText(`EU · ${hint}`)

    // Its row's ⋯ opens its key sheet: a replacement Boat turns down leaves the saved key; Cancel goes back to it.
    await providerMenu('Boat', 'Boat API key')
    const sheet = keySheet('Boat')
    await expect(sheet.getByText(hint, { exact: true })).toBeVisible()
    await sheet.getByRole('button', { name: 'Replace key' }).click()
    await sheet.getByLabel('Boat API key').fill('boat_e2e_revoked_key_0000')
    await sheet.getByRole('button', { name: 'Save', exact: true }).click()
    await expect(sheet.getByText(REFUSED)).toBeInViewport()
    await sheet.getByRole('button', { name: 'Cancel', exact: true }).click()
    await expect(sheet.getByText(hint, { exact: true })).toBeVisible()
    // Closed, the refusal was seen there: New cloud computer doesn't repeat it.
    await sheet.getByRole('button', { name: 'Close' }).click()
    await expect(newSheet.getByText(REFUSED)).toHaveCount(0)

    // Removed (no computer runs on it): back to pasting one, and its row asks for a key again.
    await providerMenu('Boat', 'Boat API key')
    await sheet.getByRole('button', { name: 'Remove key' }).click()
    await expect(sheet.getByLabel('Boat API key')).toBeVisible()
    await sheet.getByRole('button', { name: 'Close' }).click()
    await expect(boatRow).toContainText('EU · From $20 a month')
    await boatRow.click()
    await expect(heading('Connect Boat')).toBeVisible()
  } finally {
    await page.reload() // Closes Settings, which would cover the next spec.
    await browser.close()
  }
})

test('Codync Cloud offers InstaBox beside Boat, with its own key, steps and free plan', async () => {
  const { browser, page } = await attach()
  try {
    await noComputers(page, 'instabox')
    const { newSheet, heading, providerRow, rowMenu, providerMenu, back, create } = await openNewComputer(page)
    const row = providerRow('InstaBox')
    await row.click()
    await expect(heading('Connect InstaBox')).toBeVisible()
    const field = newSheet.getByLabel('InstaBox API key')
    await expect(newSheet.getByLabel('Boat API key')).toHaveCount(0)
    await expect(newSheet.getByText('Sign in, or sign up for the free plan.', { exact: true })).toBeVisible()
    await expect(newSheet.getByRole('button', { name: 'Open InstaBox' })).toBeVisible()
    await expect(newSheet.getByText("InstaBox's free plan includes one machine (4 vCPU, 8 GiB).", { exact: true })).toBeVisible()
    await expect(newSheet.getByRole('button', { name: 'Get a free sandbox' })).toBeVisible()
    await newSheet.getByRole('button', { name: 'Use the command line instead' }).click()
    await expect(newSheet.getByText(/instabox keys create --name codync --scope machines:read,machines:write,machines:delete/)).toBeVisible()

    // Refusals are the first test's; an account may save 5 keys a minute (`CLOUD_KEY_LIMITER`).
    const key = process.env.CODYNC_E2E_INSTABOX_KEY
    test.skip(!key, 'Set CODYNC_E2E_INSTABOX_KEY to a key the cloud’s InstaBox takes, to save and remove one.')
    await field.fill(key!)
    await newSheet.getByRole('button', { name: 'Save', exact: true }).click()
    await expect(newSheet.getByText('Runs on InstaBox · US', { exact: true })).toBeVisible({ timeout: 20_000 })
    await expect(create).toBeEnabled()
    await back.click()
    await expect(row).toContainText(`US · ibk_…${key!.slice(-4)}`)
    // Its row's ⋯ removes it too, while no cloud computer runs there.
    await providerMenu('InstaBox', 'Remove key')
    await expect(row).toContainText('US · Free plan available')
    await expect(rowMenu('InstaBox')).toHaveCount(0)
  } finally {
    await page.reload()
    await browser.close()
  }
})

test('Codync Cloud offers boxd with its own steps, and shows why boxd refuses a key', async () => {
  const { browser, page } = await attach()
  try {
    await noComputers(page, 'boxd')
    const { newSheet, heading, providerRow, rowMenu, back } = await openNewComputer(page)
    const row = providerRow('boxd')
    await expect(row).toContainText('EU · $5 free to start')
    await expect(row.locator('.cloud-provider-tile .agent-icon')).toBeVisible()
    await row.click()
    await expect(heading('Connect boxd')).toBeVisible()
    await expect(newSheet.getByText('Sign in, or sign up and finish the setup boxd shows.', { exact: true })).toBeVisible()
    await expect(newSheet.getByRole('button', { name: 'Open boxd' })).toBeVisible()
    await expect(newSheet.getByRole('button', { name: 'Get a free sandbox' })).toBeVisible()
    await newSheet.getByRole('button', { name: 'Use the command line instead' }).click()
    await expect(newSheet.getByText(/boxd auth keys create codync/)).toBeVisible()

    // boxd says no inside an HTTP 200: still a refusal, and no key is kept. One try: an account may save 5 keys a minute.
    await newSheet.getByLabel('boxd API key').fill(REFUSED_BOXD_KEY)
    await newSheet.getByRole('button', { name: 'Save', exact: true }).click()
    await expect(newSheet.getByText(REFUSED)).toBeInViewport({ timeout: 20_000 })
    await expect(heading('Connect boxd')).toBeVisible()
    await back.click()
    await expect(row).toContainText('EU · $5 free to start')
    await expect(rowMenu('boxd')).toHaveCount(0)
  } finally {
    await page.reload()
    await browser.close()
  }
})
