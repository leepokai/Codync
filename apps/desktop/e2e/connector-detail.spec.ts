import { test, expect, type Page } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { fixtureCommand } from './fixture-command.ts'
import { api, appPage, attach, openPage } from './sandbox.ts'

type Option = { id: string; kind: string; inputs: unknown[]; missing?: string | null }
type Item = { name: string; title: string; description?: string | null; options: Option[] }
type Connector = { id: string; registryName: string | null }

const installedFrom = async (page: Page, name: string) =>
  (await api<{ items: Connector[] }>(page, 'connectors', {})).items.filter((c) => c.registryName === name)

/**
 * A local catalog connector with nothing to fill in (a remote one would open its sign-in page on Connect) that a search
 * for its name shows once: the registry has entries sharing a title and description.
 */
async function keylessConnector(page: Page) {
  const { items } = await api<{ items: Item[] }>(page, 'marketConnectors', { search: '', cursor: '' })
  const keyless = items.filter((i) => i.options.length === 1 && i.options[0].kind !== 'remote' && i.options[0].inputs.length === 0 && !i.options[0].missing && i.description)
  for (const candidate of keyless.slice(0, 6)) {
    const found = (await api<{ items: Item[] }>(page, 'marketConnectors', { search: candidate.name, cursor: '' })).items
    if (found.filter((i) => i.title === candidate.title && i.description === candidate.description).length === 1) return candidate
  }
  return undefined
}

async function search(page: Page, text: string) {
  await openPage(page, 'Extensions')
  await page.getByRole('tab', { name: 'Connectors' }).click()
  const field = page.getByRole('textbox', { name: 'Search agents, connectors and skills' })
  await field.fill(text)
  await field.press('Enter')
}

// The reported bug: Add on a connector with nothing to fill in installed it the moment its sheet opened. Now the row
// and its Add both open its page, which only reads what's installed; Connect is what connects, and Disconnect undoes it.
test('opening a connector connects nothing until Connect', async () => {
  test.setTimeout(150_000)
  const { browser, page } = await attach()
  let item: Item | undefined
  try {
    item = await keylessConnector(page)
    test.skip(!item, 'no local catalog connector without keys that its search shows once')
    const { name, title, description } = item!
    for (const c of await installedFrom(page, name)) await api(page, 'removeConnector', { id: c.id })
    await page.reload()
    await search(page, name)
    // Matched by its description too: another catalog entry can have the same title.
    const row = appPage(page).locator('.market-panel-scroll .market-row', { has: page.getByText(title, { exact: true }), hasText: description ?? '' }).first()
    await row.locator('.capsule-action', { hasText: 'Add' }).click()

    const sheet = page.locator('.modal-content', { has: page.locator('.connector-detail') })
    await expect(sheet.getByRole('heading', { name: title })).toBeVisible()
    await expect(sheet.getByText('Not connected', { exact: true })).toBeVisible()
    const connect = sheet.getByRole('button', { name: 'Connect', exact: true })
    await expect(connect).toBeEnabled()
    // Long enough for the old sheet's install to have landed.
    await page.waitForTimeout(3000)
    expect(await installedFrom(page, name), 'opening it installed nothing').toHaveLength(0)

    await connect.click()
    await expect.poll(async () => (await installedFrom(page, name)).length, { timeout: 60_000 }).toBe(1)
    await expect(sheet.getByRole('button', { name: 'Disconnect', exact: true })).toBeVisible({ timeout: 90_000 })

    await sheet.getByRole('button', { name: 'Disconnect', exact: true }).click()
    await page.getByRole('button', { name: 'Disconnect', exact: true }).last().click()
    await expect.poll(async () => (await installedFrom(page, name)).length).toBe(0)
    await expect(sheet.getByText('Not connected', { exact: true })).toBeVisible()
    await expect(connect).toBeVisible()
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    if (item) for (const c of await installedFrom(page, item.name).catch((): Connector[] => [])) await api(page, 'removeConnector', { id: c.id }).catch(() => {})
    await page.reload().catch(() => {})
    await browser.close()
  }
})

// A connector with a choice of where it runs and keys to fill in shows them only after the first Connect.
test('Connect shows where it runs and its keys before connecting', async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const registryName = 'io.github.github/github-mcp-server'
  try {
    for (const c of await installedFrom(page, registryName)) await api(page, 'removeConnector', { id: c.id })
    await page.reload()
    await search(page, 'github-mcp-server')
    const row = appPage(page).locator('.market-row', { hasText: 'Connect AI assistants to GitHub - manage repos' }).first()
    await row.getByText('GitHub', { exact: true }).click()
    const sheet = page.locator('.modal-content', { has: page.locator('.connector-detail') })
    await expect(sheet.getByText('Not connected', { exact: true })).toBeVisible()
    await expect(sheet.getByText('Runs', { exact: true })).toHaveCount(0)
    await sheet.getByRole('button', { name: 'Connect', exact: true }).click()
    await expect(sheet.getByText('Runs', { exact: true })).toBeVisible()
    await expect(sheet.getByPlaceholder('Authorization', { exact: true })).toBeVisible()
    expect(await installedFrom(page, registryName)).toHaveLength(0)
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    await page.reload().catch(() => {})
    await browser.close()
  }
})

// A scripted agent: `REQUEST <registryName>` asks for that connector with the connectors tools' request_connection.
const requestAgent = `import json,subprocess,sys
servers=[]
def send(m): sys.stdout.write(json.dumps(m)+"\\n"); sys.stdout.flush()
def say(t): send({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":t}}}})
def request(name):
    s=next(s for s in servers if s["name"]=="connectors")
    with subprocess.Popen([s["command"],*s["args"]],stdin=subprocess.PIPE,stdout=subprocess.PIPE,encoding="utf-8") as p:
        def rpc(i,m,a):
            p.stdin.write(json.dumps({"jsonrpc":"2.0","id":i,"method":m,"params":a})+"\\n"); p.stdin.flush()
            return json.loads(p.stdout.readline())
        rpc(0,"initialize",{"protocolVersion":"2025-06-18"})
        out=rpc(1,"tools/call",{"name":"request_connection","arguments":{"registryName":name,"reason":"to test the card"}})
        p.stdin.close()
        return json.dumps(out)
for line in sys.stdin:
    m=json.loads(line); meth=m.get("method")
    if meth=="initialize": send({"jsonrpc":"2.0","id":m["id"],"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":False}}})
    elif meth=="session/new":
        servers=m["params"]["mcpServers"]; send({"jsonrpc":"2.0","id":m["id"],"result":{"sessionId":"s1"}})
    elif meth=="session/prompt":
        last=m["params"]["prompt"][0]["text"].splitlines()[-1]
        say("Requested: "+request(last.split(" ",1)[1]) if last.startswith("REQUEST ") else "ok")
        send({"jsonrpc":"2.0","id":m["id"],"result":{"stopReason":"end_turn"}})
`

// A chat's connection request: the card's Connect opens the connector's page, which installs nothing until its own
// Connect, which then answers the request and goes back to the chat.
test("a chat's connection request opens the connector's page, which connects only on Connect", async () => {
  test.setTimeout(150_000)
  const { browser, page } = await attach()
  const script = test.info().outputPath('request_agent.py')
  writeFileSync(script, requestAgent)
  const name = `Connection request e2e ${Date.now()}`
  let item: Item | undefined
  let botId: string | undefined
  try {
    item = await keylessConnector(page)
    test.skip(!item, 'no local catalog connector without keys that its search shows once')
    const { name: registryName, title } = item!
    for (const c of await installedFrom(page, registryName)) await api(page, 'removeConnector', { id: c.id })
    botId = (await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(script), connectors: [], skills: [], notify: false,
    })).bot.id
    await api(page, 'send', { botId, text: `REQUEST ${registryName}` })
    await page.locator('.roster-row', { hasText: name }).click()
    const card = page.locator('.request-card', { hasText: title })
    await card.getByRole('button', { name: 'Connect', exact: true }).click({ timeout: 30_000 })

    const sheet = page.locator('.modal-content', { has: page.locator('.connector-detail') })
    await expect(sheet.getByRole('heading', { name: title })).toBeVisible()
    await expect(sheet.getByText('Not connected', { exact: true })).toBeVisible()
    await page.waitForTimeout(3000)
    expect(await installedFrom(page, registryName), 'opening it installed nothing').toHaveLength(0)

    await sheet.getByRole('button', { name: 'Connect', exact: true }).click()
    await expect(sheet).toHaveCount(0, { timeout: 90_000 })
    expect(await installedFrom(page, registryName)).toHaveLength(1)
    await expect(card.getByText('Connected', { exact: true })).toBeVisible()
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    if (item) for (const c of await installedFrom(page, item.name).catch((): Connector[] => [])) await api(page, 'removeConnector', { id: c.id }).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
