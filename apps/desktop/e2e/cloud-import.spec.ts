import { test, expect, type Page } from '@playwright/test'
import { attach, openPage } from './sandbox.ts'

// Computers → Codync Cloud → "+": E2B among the providers; a provider's name step offers the machines already in its
// account (Existing on {provider}); one the provider won't wake shows why and adds nothing, one that runs is added under
// its own name, and deleting it says the machine stays in the provider account
// (docs/features/codync-cloud/providers.md).
// Makes no machine: it needs a local cloud offering Codync Cloud (CLOUD_SECRET_KEYS) whose INSTABOX_API_URL, E2B_API_URL,
// BOAT_API_URL and BOXD_API_URL are cloud/test/e2e/provider-stub.ts (`stub-awake` running, `stub-sleeper` refused a
// wake); the sandbox runs on that cloud
// (`CODYNC_CLOUD_URL=<url> CODYNC_DEVICE_CERT_KEY=<certPub> npm run dev -- --cdp --cloud`). Skips on any other cloud, and on an account that already holds a cloud computer or provider key.

type Offer = { available?: boolean; cloudComputers?: { cloudComputerId: string }[]; providers?: { provider: string; credential: unknown }[] }
type Bridge = { codync: { cloud: { request(m: string, p: string, b: unknown, s: boolean): Promise<{ ok: boolean; value?: unknown }> } } }

const cloud = (page: Page, method: string, path: string, body?: unknown) =>
  page.evaluate(([method, path, body]) => (window as unknown as Bridge).codync.cloud.request(method, path, body, false), [method, path, body] as const)

/** A key InstaBox's pattern takes; only the stub ever sees it. */
const STUB_KEY = `ibk_${'a'.repeat(52)}`

test('New cloud computer adds a machine already in the provider account', async () => {
  test.skip(Boolean(process.env.CI), "CI's sandbox is on the dev cloud, where the stub key would reach the real InstaBox.")
  const { browser, page } = await attach()
  // Set once the account is known to hold nothing of the user's: only then does the cleanup below delete anything.
  let owned = false
  try {
    const offer = (await cloud(page, 'GET', 'v1/cloud-computers')).value as Offer | undefined
    const listed = (p: string) => offer?.providers?.some((x) => x.provider === p)
    const empty = offer?.cloudComputers?.length === 0 && !offer.providers?.some((p) => p.credential)
    test.skip(!offer?.available || !listed('e2b') || !listed('boxd') || !listed('instabox') || !empty, 'Needs a cloud with stubbed providers and no cloud computer or provider key: see the top of this file.')
    owned = true
    const saved = (await cloud(page, 'PUT', 'v1/cloud-credentials/instabox', { key: STUB_KEY })).ok
    const importable = saved
      ? ((await cloud(page, 'GET', 'v1/cloud-computers/importable?provider=instabox')).value as { machines?: { name: string }[] } | undefined)?.machines
      : undefined
    test.skip(!importable?.some((m) => m.name === 'stub-awake'), "The cloud's InstaBox isn't the stub: see the top of this file.")
    await page.reload()
    await openPage(page, 'Computers')

    const section = page.locator('section.card-section').filter({ has: page.getByRole('heading', { name: 'Codync Cloud' }) })
    const newSheet = page.getByRole('dialog').filter({ has: page.locator('.cloud-new-sheet') })
    const existing = newSheet.locator('section.card-section').filter({ has: page.getByRole('heading', { name: 'Existing on InstaBox' }) })
    const machine = (name: string) => existing.locator('.settings-row').filter({ has: page.getByText(name, { exact: true }) })
    const row = (name: string) => section.locator('.settings-row').filter({ has: page.getByText(name, { exact: true }) })

    // Every provider on its logo tile, E2B and boxd among them.
    await section.getByRole('button', { name: 'New cloud computer' }).click()
    await expect(newSheet.locator('button.cloud-provider-pick', { hasText: 'E2B' })).toBeVisible()
    await expect(newSheet.locator('button.cloud-provider-pick', { hasText: 'boxd' })).toContainText('EU · $5 free to start')
    await expect(newSheet.locator('.cloud-provider-tile .agent-icon')).toHaveCount(4)

    // InstaBox's name step lists its machines with their state.
    await newSheet.locator('button.cloud-provider-pick', { hasText: 'InstaBox' }).click()
    await expect(existing).toBeVisible({ timeout: 20_000 })
    await expect(machine('stub-awake')).toContainText('Running')
    await expect(machine('stub-sleeper')).toBeVisible()

    // The provider won't wake the sleeping one: the sheet says why and nothing is added.
    await machine('stub-sleeper').getByRole('button', { name: 'Add to Codync' }).click()
    await expect(newSheet.getByText(/as many machines as its plan allows/)).toBeVisible({ timeout: 20_000 })
    expect(((await cloud(page, 'GET', 'v1/cloud-computers')).value as Offer).cloudComputers).toEqual([])

    // The running one is added under its own name, and the sheet closes.
    await machine('stub-awake').getByRole('button', { name: 'Add to Codync' }).click()
    await expect(newSheet).toHaveCount(0, { timeout: 30_000 })
    await expect(row('stub-awake')).toBeVisible()

    // Deleting it says the machine stays at the provider.
    await row('stub-awake').getByRole('button', { name: 'More' }).click()
    await page.getByRole('menuitem', { name: 'Delete cloud computer' }).click()
    const asking = page.getByRole('alertdialog').filter({ hasText: 'Delete stub-awake?' })
    await expect(asking).toContainText("The machine and what's on it stay in your provider account.")
    await asking.getByRole('button', { name: 'Delete' }).click()
    await expect(row('stub-awake')).toHaveCount(0, { timeout: 30_000 })
  } finally {
    if (owned) await cleanUp(page)
    await browser.close()
  }
})

/** Deletes the cloud computers and the InstaBox key the test left in an account it found empty. */
async function cleanUp(page: Page) {
  const left = ((await cloud(page, 'GET', 'v1/cloud-computers')).value as Offer | undefined)?.cloudComputers ?? []
  for (const m of left) await cloud(page, 'DELETE', `v1/cloud-computers/${m.cloudComputerId}`)
  await cloud(page, 'DELETE', 'v1/cloud-credentials/instabox')
  await page.reload()
}
