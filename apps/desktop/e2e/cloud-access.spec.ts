import { test, expect, type Page } from '@playwright/test'
import { api, attach, hostBinary, hostStore, openDetails, openPage, rosterRow, withPrefs, workBot } from './sandbox.ts'
import { markCloud, secondHost } from './second-host.ts'

// docs/features/remote-computers/cloud-computers.md: before a cloud computer's bot gets files, shell or the screen of
// another computer, Codync says that its provider could use that too. The sandbox's host and a second one of this
// test's own share a private network; one of them is marked a cloud computer, as Codync Cloud's setup marks its own.

const WARNING = /is a cloud computer\. Its provider could use this access too, not only your bot: allow it only if you trust them\./
const LAST_LINE = "Allow only what you'd let that bot, and whoever runs its computer, do here; you can turn it off any time."

type Host = Awaited<ReturnType<typeof secondHost>>
type Grants = { files: boolean; shell: boolean; screen: boolean; sandbox?: string; folders: string[] }
type Row = { computer: string; reach: string; sandboxSupport: string | null; allowed: Grants | null; pending: Grants | null }
const computers = async (page: Page, botId: string) => (await api<{ computers: Row[] }>(page, 'botComputers', { botId })).computers

/** The name the sandbox's bot goes by in the network, which a grant is for, once `other` heard of it. */
async function addressName(other: Host, name: string) {
  type Peers = { networks: { computers: { name: string; agents: { id: string; name: string }[] }[] }[] }
  const heard = async () => (await other.call<Peers>('networkPeers')).networks[0]!.computers
    .find((c) => c.name === 'first')?.agents.find((a) => a.name === name)?.id
  await expect.poll(heard, { timeout: 20_000 }).toBeTruthy()
  return (await heard())!
}

/** The sandbox's computer in the private network of a second one: `run`, then neither is in it. */
async function inOneNetwork(cloud: 'sandbox' | 'second', run: (page: Page, other: Host) => Promise<void>) {
  const { browser, page } = await attach()
  let other: Host | undefined
  let restorePrefs: (() => Promise<void>) | undefined
  let network: string | undefined
  try {
    restorePrefs = await withPrefs(page, { appLanguage: 'en' })
    other = await secondHost(hostBinary())
    await expect.poll(other.answers, { timeout: 30_000 }).toBe(true)
    // Before the network starts: each computer says what it is in its first hello.
    if (cloud === 'sandbox') hostStore((db) => markCloud(db, true))
    else other.store((db) => markCloud(db, true))
    await other.call('networkCreate', { name: 'second', connector: 'private' })
    const { invite } = await other.call<{ invite: string }>('networkInvite')
    const before = new Set((await api<{ networks: { id: string }[] }>(page, 'networkStatus', {})).networks.map((n) => n.id))
    await api(page, 'networkJoin', { invite, name: 'first', connector: 'private' })
    network = (await api<{ networks: { id: string }[] }>(page, 'networkStatus', {})).networks.find((n) => !before.has(n.id))?.id
    expect(network, 'the sandbox joined').toBeTruthy()
    await run(page, other)
  } finally {
    if (network) await api(page, 'networkLeave', { network }).catch(() => {})
    if (cloud === 'sandbox') hostStore((db) => markCloud(db, false))
    await other?.stop()
    await restorePrefs?.()
    await browser.close()
  }
}

test.skip(process.platform === 'win32', "the second host runs from the sandbox host's binary, which only macOS and Linux tell")

test("a cloud computer's bot gets more on another computer only after the warning is allowed", async () => {
  test.setTimeout(120_000)
  await inOneNetwork('sandbox', async (page, other) => {
    const name = `Cloud access e2e ${Date.now()}`
    const { id: botId } = await workBot(page, name)
    try {
      await expect.poll(async () => (await computers(page, botId)).find((c) => c.computer === 'second')?.reach, { timeout: 30_000 }).toBe('ready')
      // What it has to begin with, given on the other computer, which warns too and gives nothing until told.
      const files = { computer: 'first', bot: await addressName(other, name), files: true, folders: [other.shared] }
      expect((await other.call<{ confirm?: string }>('setRemoteGrants', files)).confirm).toMatch(WARNING)
      expect((await other.call<{ grants: unknown[] }>('remoteGrants')).grants).toHaveLength(0)
      await other.call('setRemoteGrants', { ...files, confirmCloud: true })
      const allowed = async () => (await computers(page, botId))[0]!
      await expect.poll(async () => (await allowed()).allowed?.files, { timeout: 20_000 }).toBe(true)

      await openPage(page, 'Bots')
      await rosterRow(page, name).click()
      const card = (await openDetails(page, 'Computer')).locator('.other-computer', { hasText: 'second' })
      const shell = card.getByRole('switch', { name: 'Shell', exact: true })
      await expect(card.getByRole('switch', { name: 'Files', exact: true })).toBeChecked()
      const warning = page.getByRole('alertdialog')

      // Cancel changes nothing.
      await shell.click()
      await expect(warning).toContainText('Give a cloud computer access to second?')
      await expect(warning).toContainText(WARNING)
      await page.screenshot({ path: test.info().outputPath('toggle-warning.png') })
      await warning.getByRole('button', { name: 'Cancel' }).click()
      await expect(warning).toHaveCount(0)
      await expect(shell).not.toBeChecked()
      expect((await allowed()).pending).toBeNull()

      // The prompt for a folder carries the same words.
      await card.getByRole('button', { name: 'Add folder' }).click()
      await expect(warning).toContainText(WARNING)
      await warning.getByRole('button', { name: 'Cancel' }).click()
      await expect(warning).toHaveCount(0)

      // Allow asks the other computer, whose own card waits.
      await shell.click()
      await warning.getByRole('button', { name: 'Allow' }).click()
      await expect(card).toContainText('Waiting for Allow on second')
      expect((await allowed()).pending?.shell).toBe(true)

      // Once it has Shell, its sandbox turned off warns too.
      await other.call('setRemoteGrants', { ...files, shell: true, confirmCloud: true })
      await expect.poll(async () => (await allowed()).allowed?.shell, { timeout: 20_000 }).toBe(true)
      await openDetails(page, 'Settings')
      await openDetails(page, 'Computer')
      const sandbox = card.getByRole('switch', { name: 'Sandbox', exact: true })
      if ((await allowed()).sandboxSupport !== 'unsupported') {
        await sandbox.click()
        await expect(warning).toContainText(WARNING)
        await warning.getByRole('button', { name: 'Cancel' }).click()
        await expect(sandbox).toBeChecked()
      }
      // Taking away needs no word.
      await shell.click()
      await expect(shell).not.toBeChecked()
      await expect(warning).toHaveCount(0)
      await expect.poll(async () => (await allowed()).allowed?.shell, { timeout: 20_000 }).toBe(false)
    } finally {
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
  })
})

test("the Allow card of a cloud computer's bot opens with the warning", async () => {
  test.setTimeout(120_000)
  await inOneNetwork('second', async (page, other) => {
    const { bot } = await other.call<{ bot: { id: string } }>('createBot', { name: 'Asker', backend: 'custom', command: 'unused', connectors: [], notify: false })
    await expect.poll(async () => (await other.call<{ computers: Row[] }>('botComputers', { botId: bot.id })).computers[0]?.reach, { timeout: 30_000 }).toBe('ready')
    await other.call('setBotComputer', { botId: bot.id, computer: 'first', on: true, files: true, folders: [other.shared] })
    const lead = hostStore((db) => db.prepare("SELECT bot FROM actions WHERE kind = 'remoteGrant' AND state = 'pending' ORDER BY rowid DESC LIMIT 1").get()) as { bot: string }
    const leadName = (await api<{ bot: { name: string } }>(page, 'updateBot', { id: lead.bot })).bot.name
    await openPage(page, 'Bots')
    await rosterRow(page, leadName).click()
    const card = page.locator('.permission-card', { hasText: 'on second asks to use this computer' })
    await expect(card).toContainText(WARNING)
    await expect(card).toContainText(LAST_LINE)
    const text = await card.innerText()
    expect(text.search(WARNING)).toBeLessThan(text.indexOf('Files: reads and changes files in'))
    await page.screenshot({ path: test.info().outputPath('allow-card.png') })
    await card.getByRole('button', { name: /^(Deny|Decline|Don't allow)/ }).click()
    await expect(card).toHaveCount(0)
    expect((await api<{ grants: unknown[] }>(page, 'remoteGrants', {})).grants).toHaveLength(0)
  })
})
