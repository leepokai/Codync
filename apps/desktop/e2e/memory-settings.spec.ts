import { test, expect, type Page } from '@playwright/test'
import { withoutDefaultLogins } from './app-model.ts'
import { agents, api, attach, dropLoginProfile, echoBot, keyedLogin, openDetails, rosterRow, useEnglish, workBot } from './sandbox.ts'

type MemorySettings = {
  rememberPerson?: boolean; harnessMemory?: boolean | null; codyncMemory?: boolean; dreamIdleMinutes?: number | null; dreamBatch?: number | null
  dreamAgent?: { backend: string; model: string | null } | null; dreamModelRule?: string; dreamModels?: Record<string, string>
}
const settings = async (page: Page, id: string) => (await api<{ bot: MemorySettings }>(page, 'updateBot', { id })).bot

useEnglish()

test('remembering you is on by default, and dreaming runs at the pace the user picks', async () => {
  const { browser, page } = await attach()
  const name = `Memory settings e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await echoBot(page, name)).id
    expect((await settings(page, botId)).rememberPerson).toBe(true)

    await rosterRow(page, name).click()
    const details = await openDetails(page, 'Memory')
    // Remembering you leads About you, above the shared facts, and says it is this bot's.
    await details.getByRole('tab', { name: 'About you', exact: true }).click()
    const rows = details.locator('.card-row')
    await expect(rows.first().getByRole('switch', { name: 'Remember things about you' })).toBeVisible()
    const person = details.getByRole('switch', { name: 'Remember things about you' })
    await expect(person).toHaveAttribute('aria-checked', 'true')
    await expect(details.getByText('This bot keeps what you tell it about yourself.')).toBeVisible()
    await person.click()
    await expect(person).toHaveAttribute('aria-checked', 'false')
    await expect(details.getByText('Off: this bot remembers only the work, nothing about you as a person.')).toBeVisible()
    await expect.poll(async () => (await settings(page, botId!)).rememberPerson).toBe(false)

    await details.getByRole('tab', { name: 'This bot', exact: true }).click()
    await expect(person).toHaveCount(0)
    // No harness memory switch on this agent: Codync's memory stays and offers no switch.
    await expect(details.getByRole('switch', { name: "Codync's memory" })).toHaveCount(0)

    await details.getByRole('tab', { name: 'Dreams', exact: true }).click()
    // The host's defaults show until the user picks.
    await details.getByTitle('20 min', { exact: true }).click()
    await page.getByRole('menuitemradio', { name: '5 min', exact: true }).click()
    await expect.poll(async () => (await settings(page, botId!)).dreamIdleMinutes).toBe(5)
    await details.getByTitle('15', { exact: true }).click()
    await page.getByRole('menuitemradio', { name: '40', exact: true }).click()
    await expect.poll(async () => (await settings(page, botId!)).dreamBatch).toBe(40)
    // A custom command has no cheapest model: dreaming runs on the bot's.
    await expect(details.getByTitle("Cheapest · uses the bot's model", { exact: true })).toBeVisible()
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('each memory switch has its own row, and keeping both memories asks first', async () => {
  const { browser, page } = await attach()
  const name = `Memory both on e2e ${Date.now()}`
  let botId: string | undefined
  try {
    // On Claude Code, whose own memory Codync can switch; the scripted agent never starts here.
    botId = (await workBot(page, name, 'claude')).id
    await rosterRow(page, name).click()
    const details = await openDetails(page, 'Memory')
    await details.getByRole('tab', { name: 'This bot', exact: true }).click()
    const rows = details.locator('.card-row')
    const own = details.getByRole('switch', { name: "Claude Code's own memory" })
    await own.click()
    const dialog = page.getByRole('alertdialog', { name: "Turn on Claude Code's own memory?" })
    await expect(dialog).toContainText('the two memories can disagree')
    await dialog.getByRole('button', { name: 'Cancel', exact: true }).click()
    await expect(dialog).toHaveCount(0)
    expect((await settings(page, botId)).harnessMemory).toBe(false)

    await own.click()
    await dialog.getByRole('button', { name: 'Turn on', exact: true }).click()
    await expect.poll(async () => (await settings(page, botId!)).harnessMemory).toBe(true)
    const codync = details.getByRole('switch', { name: "Codync's memory" })
    await expect(codync).toHaveAttribute('aria-checked', 'true')
    await expect(details.getByText("Both memories are on: things may be remembered twice, and edits here don't reach Claude Code's own memory.")).toBeVisible()
    // The agent's own memory and Codync's sit in rows of their own, one above the other.
    const inRow = (name: string) => page.getByRole('switch', { name, exact: true })
    await expect(rows.filter({ has: inRow("Codync's memory") })).toHaveCount(1)
    await expect(rows.filter({ has: inRow("Codync's memory") }).filter({ has: inRow("Claude Code's own memory") })).toHaveCount(0)
    const [above, below] = [await own.boundingBox(), await codync.boundingBox()]
    expect(below!.y).toBeGreaterThan(above!.y + above!.height)

    await codync.click()
    await expect.poll(async () => (await settings(page, botId!)).codyncMemory).toBe(false)
    await codync.click()
    const again = page.getByRole('alertdialog', { name: "Turn on Codync's memory?" })
    await again.getByRole('button', { name: 'Turn on', exact: true }).click()
    await expect.poll(async () => (await settings(page, botId!)).codyncMemory).toBe(true)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test("dreaming follows the bot's agent on its model rule, or the agent the user picks, whatever agent the bot moves to", async () => {
  const { browser, page } = await attach()
  const name = `Dreaming agent e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await workBot(page, name, 'claude')).id
    await rosterRow(page, name).click()
    const details = await openDetails(page, 'Memory')
    await details.getByRole('tab', { name: 'Dreams', exact: true }).click()
    await expect(details.getByTitle('Same as this bot', { exact: true })).toBeVisible()
    // Claude's cheapest, the default rule: haiku, by its name when Claude's model list has it ("Haiku 5.5").
    await details.getByTitle(/^Cheapest · haiku$|^Cheapest · Haiku\b/).click()
    await page.getByRole('menuitemradio', { name: 'Per agent', exact: true }).click()
    await expect.poll(async () => (await settings(page, botId!)).dreamModelRule).toBe('perAgent')
    await api(page, 'updateBot', { id: botId, dreamModels: { claude: 'sonnet', codex: 'gpt-e2e' } })

    // Another agent for the bot keeps the rule and the models picked per agent.
    await api(page, 'updateBot', { id: botId, backend: 'codex' })
    const moved = await settings(page, botId)
    expect([moved.dreamModelRule, moved.dreamModels]).toEqual(['perAgent', { claude: 'sonnet', codex: 'gpt-e2e' }])
    await details.getByTitle('Per agent', { exact: true }).click()
    await page.getByRole('menuitemradio', { name: 'Cheapest · uses the bot\'s model', exact: true }).click()
    await expect.poll(async () => (await settings(page, botId!)).dreamModelRule).toBe('cheapest')

    // Picked: its own agent row, which stays when the bot moves on.
    await details.getByTitle('Same as this bot', { exact: true }).click()
    await page.getByRole('menuitemradio', { name: 'Pick one', exact: true }).click()
    await expect.poll(async () => (await settings(page, botId!)).dreamAgent?.backend).toBe('codex')
    await expect(details.getByText("Dreaming's agent", { exact: true })).toBeVisible()
    await api(page, 'updateBot', { id: botId, backend: 'claude' })
    expect((await settings(page, botId)).dreamAgent?.backend).toBe('codex')
    await details.getByTitle('Pick one', { exact: true }).click()
    await page.getByRole('menuitemradio', { name: 'Same as this bot', exact: true }).click()
    await expect.poll(async () => (await settings(page, botId!)).dreamAgent ?? null).toBeNull()
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test("a custom command bot's dreaming starts on the first agent with a login, and stays on the bot's when there is none", async () => {
  const { browser, page } = await attach()
  const name = `Dreaming login e2e ${Date.now()}`
  let botId: string | undefined
  let login: string | undefined
  const open = async () => {
    await rosterRow(page, name).click()
    const details = await openDetails(page, 'Memory')
    await details.getByRole('tab', { name: 'Dreams', exact: true }).click()
    return details
  }
  const pickOne = async (details: Awaited<ReturnType<typeof open>>) => {
    await details.getByTitle('Same as this bot', { exact: true }).click()
    await page.getByRole('menuitemradio', { name: 'Pick one', exact: true }).click()
  }
  try {
    botId = (await echoBot(page, name)).id
    // Nothing to pick: the host would refuse a custom command without its command, so nothing is saved.
    await withoutDefaultLogins(page)
    const details = await open()
    await pickOne(details)
    await expect(details.getByTitle('Same as this bot', { exact: true })).toBeVisible()
    expect((await settings(page, botId)).dreamAgent ?? null).toBeNull()

    const keyed = (await agents(page)).find((b) => b.available && !b.loginProfiles?.length)!
    login = await keyedLogin(page, keyed.id, 'E2E key') // Loads the window again.
    await withoutDefaultLogins(page)
    await pickOne(await open())
    await expect.poll(async () => (await settings(page, botId!)).dreamAgent).toMatchObject({ backend: keyed.id, loginProfile: login })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (login) await dropLoginProfile(page, login).catch(() => {})
    await page.reload() // Back to the logins this computer has.
    await browser.close()
  }
})
