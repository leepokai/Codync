import { test, expect } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { existsSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { api, appPage, attach, openPage, sandbox } from './sandbox.ts'
import { fixtureCommand } from './fixture-command.ts'

type View = { cloudAssistants?: { clientId: string; address: string; label: string; domain: string | null }[] }

const cloudDir = resolve(__dirname, '../../../cloud')
const USER = 'user_e2e_assistants'
const GPT = 'https://chatgpt.com/oauth/e2e/client.json'
const CLAUDE = 'https://claude.ai/oauth/mcp-oauth-client-metadata'
// A scripted agent whose `TRY <to> <message>` sends message_bot (host/tests/fixtures/team_agent.py).
const agent = resolve(__dirname, '../../../host/tests/fixtures/team_agent.py')

/** Runs `sql` on the sandbox's own local cloud (`npm run dev` starts one on a branch that changes cloud/). */
function d1(sql: string): unknown[] {
  const out = execFileSync('npx', ['wrangler', 'd1', 'execute', 'DB', '--local', '--env', 'local', '--persist-to', join(sandbox().home, 'cloud/wrangler'), '--json', '--command', sql], { cwd: cloudDir, encoding: 'utf8' })
  return (JSON.parse(out.slice(out.indexOf('['))) as { results: unknown[] }[]).flatMap((r) => r.results)
}

test("the account's cloud assistants show on the Network page with their letters waiting, and one is renamed and another forgotten there", async () => {
  test.skip(!existsSync(join(sandbox().home, 'cloud/local-cloud.json')), 'Needs the sandbox\'s own local cloud (npm run dev -- --cdp --local-cloud).')
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    // The sandbox's computer in an account with two assistant apps, as the cloud gives them on their first calls.
    const [computer] = d1('SELECT id FROM computers LIMIT 1') as { id: string }[]
    const now = Date.now()
    d1(`DELETE FROM assistant_clients WHERE owner_user_id = '${USER}'; DELETE FROM assistant_retired WHERE owner_user_id = '${USER}';
      INSERT OR IGNORE INTO accounts(user_id, email, created_at) VALUES ('${USER}', NULL, ${now});
      UPDATE computers SET owner_user_id = '${USER}', claimed_at = ${now} WHERE id = '${computer!.id}';
      INSERT INTO assistant_clients(owner_user_id, client_id, address, label, domain, created_at, last_seen_at) VALUES
        ('${USER}', '${GPT}', 'chatgpt', 'ChatGPT', 'chatgpt.com', ${now}, ${now}),
        ('${USER}', '${CLAUDE}', 'claude', 'Claude', 'claude.ai', ${now + 1}, ${now + 1})`)
    // A new connection pulls the account's state at once.
    await api(page, 'setCloud', { enabled: false })
    await api(page, 'setCloud', { enabled: true })
    await expect.poll(async () => (await api<View>(page, 'networkView', {})).cloudAssistants?.length ?? 0, { timeout: 30_000 }).toBe(2)

    await openPage(page, 'Network')
    const settings = appPage(page)
    await expect(settings.getByText('Cloud assistants', { exact: true }).first()).toBeVisible()
    const claude = settings.locator('.settings-row', { hasText: 'claude@cloud · claude.ai' })
    await expect(claude).toContainText('Claude')
    // A bot writes to chatgpt@cloud: the letter waits in its mailbox here, and the card counts it.
    const gptRow = settings.locator('.settings-row', { hasText: 'chatgpt@cloud · chatgpt.com' })
    await expect(gptRow).not.toContainText('waiting')
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name: `Mail e2e ${Date.now()}`, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await api(page, 'send', { botId, text: 'TRY chatgpt@cloud A letter for the assistant' })
    await expect(gptRow).toContainText('1 letter waiting', { timeout: 20_000 })
    await expect(claude).not.toContainText('waiting')
    if (process.env.SHOT) await settings.screenshot({ path: process.env.SHOT })

    await claude.getByRole('button', { name: 'More' }).click()
    await page.getByRole('menuitem', { name: 'Rename…' }).click()
    const dialog = page.getByRole('alertdialog', { name: 'Rename assistant' })
    const field = dialog.getByRole('textbox', { name: 'Name' })
    await expect(field).toHaveValue('claude')
    await field.fill('Claude Web')
    await dialog.getByRole('button', { name: 'Save' }).click()
    await expect(settings.locator('.settings-row', { hasText: 'claude-web@cloud · claude.ai' })).toBeVisible()
    // On the account, for every computer, with the old address retired.
    expect(d1(`SELECT address FROM assistant_clients WHERE client_id = '${CLAUDE}' AND owner_user_id = '${USER}'`)).toEqual([{ address: 'claude-web' }])
    expect(d1(`SELECT address FROM assistant_retired WHERE owner_user_id = '${USER}'`)).toEqual([{ address: 'claude' }])

    const gpt = settings.locator('.settings-row', { hasText: 'chatgpt@cloud · chatgpt.com' })
    await gpt.getByRole('button', { name: 'More' }).click()
    await page.getByRole('menuitem', { name: 'Forget' }).click()
    const forget = page.getByRole('alertdialog', { name: 'Forget ChatGPT?' })
    await forget.getByRole('button', { name: 'Forget' }).click()
    await expect(gpt).toHaveCount(0)
    expect((await api<View>(page, 'networkView', {})).cloudAssistants?.map((a) => a.address)).toEqual(['claude-web'])
    await openPage(page, 'Bots')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
