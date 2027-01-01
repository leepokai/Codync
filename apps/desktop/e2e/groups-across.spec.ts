import { test, expect, type Page } from '@playwright/test'
import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { moveComputerTo } from './app-model.ts'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, d1, hostBinary, hostStore, openPage, rosterRow, sandbox, typeMessage, withPrefs } from './sandbox.ts'
import { secondHost } from './second-host.ts'

// A group with a bot of another of the user's computers (docs/features/groups-across-computers.md), from both
// sides: the sandbox and a second host in one network and one account on the sandbox's own local cloud. Each bot follows
// the rules the test writes in its folder (`script.json` of host/tests/fixtures/team_agent.py).
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/team_agent.py')
const USER = 'user_e2e_groups'
const LAPTOP = 'laptop'

type Host = Awaited<ReturnType<typeof secondHost>>
type Bot = { id: string; name: string; cwd: string }
type Entry = { id: string; kind: string; data: { status?: string } }
type Networks = { networks: { id: string }[] }
type Sides = { page: Page; laptop: Host; ada: Bot; rex: Bot; stamp: string }

const bot = (name: string) => ({ name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false })
// It lists a mode for each level another computer's rules can hold it to.
const modes = { currentModeId: 'bypassPermissions', availableModes: [{ id: 'bypassPermissions', name: 'Bypass' }, { id: 'default', name: 'Default' }] }
const follows = ({ cwd }: Bot, rules: { when: string; say?: string }[]) => {
  writeFileSync(join(cwd, 'modes.json'), JSON.stringify({ modes }))
  writeFileSync(join(cwd, 'script.json'), JSON.stringify(rules))
}
const picture = (page: Page, name: string) => page.screenshot({ path: test.info().outputPath(`${name}.png`), animations: 'disabled' })
const says = (page: Page, text: string) => page.locator('main').first().locator('.message.agent', { hasText: text })

/** The sandbox with Ada and `laptop` with Rex, each the user's own to the other. All of it is gone once `run` is over. */
async function twoComputers(run: (sides: Sides) => Promise<void>) {
  const { url, certPub } = JSON.parse(readFileSync(join(sandbox().home, 'cloud/local-cloud.json'), 'utf8')) as { url: string; certPub: string }
  const { browser, page } = await attach()
  const stamp = String(Date.now()).slice(-6)
  const undo: (() => Promise<unknown>)[] = [() => browser.close()]
  try {
    undo.push(await withPrefs(page, { appLanguage: 'en' }))
    const here = await moveComputerTo(page, USER)
    undo.push(here.restore)
    const computers = () => d1('SELECT id FROM computers').map((row) => (row as { id: string }).id)
    const known = computers()
    const laptop = await secondHost(hostBinary(), { CODYNC_CLOUD_URL: url, CODYNC_DEVICE_CERT_KEY: certPub })
    undo.push(laptop.stop)
    await expect.poll(laptop.answers, { timeout: 30_000 }).toBe(true)
    const enrolled = () => computers().find((id) => !known.includes(id))
    await expect.poll(enrolled, { timeout: 30_000 }).toBeTruthy()
    const id = enrolled()!
    undo.push(async () => d1(`UPDATE computers SET owner_user_id = NULL WHERE id = '${id}'`))
    d1(`UPDATE computers SET owner_user_id = '${USER}', claimed_at = ${Date.now()} WHERE id = '${id}'`)

    await laptop.call('networkCreate', { name: LAPTOP, connector: 'private' })
    const { invite } = await laptop.call<{ invite: string }>('networkInvite')
    const before = new Set((await api<Networks>(page, 'networkStatus', {})).networks.map((n) => n.id))
    await api(page, 'networkJoin', { invite, name: 'desk', connector: 'private' })
    const network = (await api<Networks>(page, 'networkStatus', {})).networks.find((n) => !before.has(n.id))!.id
    undo.push(() => api(page, 'networkLeave', { network }))

    const { bot: ada } = await api<{ bot: Bot }>(page, 'createBot', bot(`Ada${stamp}`))
    undo.push(() => api(page, 'deleteBot', { botId: ada.id }))
    // The test's groups go first, whichever computer has them.
    undo.push(async () => {
      const groups = hostStore((db) => db.prepare("SELECT id FROM bots WHERE config ->> 'name' LIKE ? AND deleted = 0 AND id != ?").all(`%${stamp}`, ada.id)) as { id: string }[]
      for (const { id: botId } of groups) await api(page, 'deleteBot', { botId })
    })
    const { bot: rex } = await laptop.call<{ bot: Bot }>('createBot', bot(`Rex${stamp}`))
    // A new connection pulls the account's keys at once; each computer sent its own as it joined the network.
    const reconnect = async () => {
      for (const enabled of [false, true]) await Promise.all([api(page, 'setCloud', { enabled }), laptop.call('setCloud', { enabled })])
    }
    await reconnect()
    const offered = async (call: (method: string) => Promise<unknown>) => ((await call('groupBots')) as { bots: { name: string }[] }).bots.map((b) => b.name)
    await expect(async () => {
      if (!(await offered((m) => api(page, m, {}))).includes(rex.name) || !(await offered((m) => laptop.call(m))).includes(ada.name)) {
        await reconnect()
        throw new Error('not each other\'s own yet')
      }
    }).toPass({ timeout: 60_000, intervals: [3000] })
    await openPage(page, 'Bots')
    await run({ page, laptop, ada, rex, stamp })
  } finally {
    for (const step of undo.reverse()) await step().catch((error: unknown) => console.warn('clean-up failed', error))
  }
}

test.beforeEach(() => {
  test.skip(!existsSync(join(sandbox().home, 'cloud/local-cloud.json')), "Needs the sandbox's own local cloud (npm run dev -- --cdp --local-cloud).")
  test.setTimeout(180_000)
})

test("a group made here takes in another computer's bot once that one's user allows it, and it answers here", async () => {
  await twoComputers(async ({ page, laptop, ada, rex, stamp }) => {
    follows(rex, [{ when: 'Is the login safe?', say: 'Yes, I looked.' }])
    const crew = `Crew ${stamp}`
    await page.locator('.sidebar-header').getByRole('button', { name: 'New', exact: true }).click()
    await page.getByRole('menuitem', { name: 'New group chat' }).click()
    const form = page.locator('.create-sheet')
    const elsewhere = form.getByRole('button', { name: rex.name })
    await expect(form.getByText(LAPTOP, { exact: true })).toBeVisible()
    await expect(elsewhere).toHaveAccessibleDescription(`On ${LAPTOP}`)
    // Rex alone: his computer is one this app doesn't reach, so the group can't be made there.
    await elsewhere.click()
    const home = form.locator('.create-footer').getByRole('status')
    await expect(home).toHaveText(`Connect ${LAPTOP} to create the group.`)
    await expect(form.getByRole('button', { name: 'Create' })).toBeDisabled()
    await form.getByRole('button', { name: ada.name }).click()
    await expect(home).toHaveText(/^The group works only while .+ is on and awake\.$/)
    await expect(form.getByText('A bot on another computer takes part once you allow it there.')).toBeVisible()
    await form.getByRole('textbox').first().fill(crew)
    await picture(page, 'new-group')
    await form.getByRole('button', { name: 'Create' }).click()
    await rosterRow(page, crew).click()

    const card = async () => {
      const { entries } = await laptop.call<{ entries: Entry[] }>('history', { botId: rex.id })
      return entries.find((e) => e.kind === 'permission' && e.data.status === 'pending')?.id
    }
    await expect.poll(card, { timeout: 30_000 }).toBeTruthy()
    await laptop.call('respondPermission', { entryId: await card(), optionId: 'allow' })
    await expect(page.getByText(`${rex.name} on ${LAPTOP} takes part now.`)).toBeVisible({ timeout: 30_000 })

    await typeMessage(page, `@${rex.name} Is the login safe?`)
    await expect(says(page, 'Yes, I looked.')).toBeVisible({ timeout: 60_000 })
    await expect(page.locator('main').first().getByText(rex.name, { exact: true }).first()).toBeVisible()
    await picture(page, 'answered')
  })
})

test("another computer's group shows here once its bot is let in, and what is written while that one is off waits for it", async () => {
  await twoComputers(async ({ page, laptop, ada, rex, stamp }) => {
    follows(ada, [{ when: 'What is left?', say: 'The release notes.' }])
    follows(rex, [{ when: 'Anyone home?', say: 'Back again.' }])
    const crew = `Team ${stamp}`
    const { bots } = await laptop.call<{ bots: { id: string }[] }>('groupBots')
    const { bot: group } = await laptop.call<{ bot: Bot }>('createBot', { name: crew, kind: 'group', members: [rex.id], remoteMembers: [{ id: bots.find((b) => b.id.startsWith(ada.name.toLowerCase()))!.id }] })

    await rosterRow(page, ada.name).click()
    const ask = page.locator('.permission-card', { hasText: `Let ${ada.name} take part in the group ${crew} on ${LAPTOP}?` })
    await expect(ask).toContainText(`Its answers go to ${LAPTOP}, which keeps the group. Its own chat stays here.`, { timeout: 30_000 })
    await picture(page, 'allow')
    await ask.getByRole('button', { name: 'Allow', exact: true }).click()

    const row = rosterRow(page, crew)
    await expect(row).toContainText(`on ${LAPTOP}`, { timeout: 30_000 })
    await row.click()
    await typeMessage(page, `@${ada.name} What is left?`)
    await expect(says(page, 'The release notes.')).toBeVisible({ timeout: 60_000 })
    await picture(page, 'elsewhere')

    await laptop.quit()
    await expect(row).toContainText(`${LAPTOP} is away`, { timeout: 90_000 })
    await expect(says(page, 'The release notes.')).toHaveCount(0)
    await typeMessage(page, `@${rex.name} Anyone home?`)
    const waiting = page.locator('.queued-row', { hasText: 'Anyone home?' })
    await expect(waiting).toContainText(`Waits for ${LAPTOP}`)
    await picture(page, 'away')
    // The form for a new group says so too, asked for anew each time it opens.
    await expect(async () => {
      await page.locator('.sidebar-header').getByRole('button', { name: 'New', exact: true }).click()
      await page.getByRole('menuitem', { name: 'New group chat' }).click()
      const form = page.locator('.create-sheet')
      const said = await form.getByText(`Asked once ${LAPTOP} is back`).waitFor({ timeout: 5_000 }).then(() => true, () => false)
      if (said) await picture(page, 'new-group-away')
      await form.getByRole('button', { name: 'Cancel' }).click()
      expect(said).toBe(true)
    }).toPass({ timeout: 60_000 })

    laptop.restart()
    await expect(says(page, 'Back again.')).toBeVisible({ timeout: 90_000 })
    await expect(waiting).toHaveCount(0)
    await expect(says(page, 'The release notes.')).toBeVisible()
    await laptop.call('deleteBot', { botId: group.id })
    await expect(row).toHaveCount(0, { timeout: 30_000 })
  })
})
