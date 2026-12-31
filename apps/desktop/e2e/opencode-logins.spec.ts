import { test, expect } from '@playwright/test'
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { agents, api, attach, dropLoginProfile, loginProfileRow, NO_STAND_INS, openDetails, signedInAccount, typeMessage, useEnglish } from './sandbox.ts'

// OpenCode 2 runs its sign-in through one background service per computer, so while the user's own OpenCode was open no
// other login could sign in, and none was a choice for a bot (#1690). The stand-in `opencode` leads the sandbox host's
// search path only while this spec runs, in a home of the spec's own: this computer's OpenCode is never read or written.
const root = resolve(__dirname, '../../..')
const standIn = join(root, 'host/tests/fixtures/bin/opencode')
// What it does to sign in (host/tests/fixtures/sign_in_opencode.py), after an Enter as the stand-in Devin's.
const signIn = join(root, 'host/tests/fixtures/sign_in_opencode.py')

// Its `opencode acp`: two models, and an answer that names the login it runs on.
const answering = `import json,os,sys
def send(m): print(json.dumps({"jsonrpc":"2.0",**m}),flush=True)
MODELS=[{"modelId":"acme/comet","name":"Comet"},{"modelId":"acme/meteor","name":"Meteor"}]
for line in sys.stdin:
    m=json.loads(line); method=m.get("method"); result={}
    if method is None or "id" not in m: continue
    if method=="initialize": result={"protocolVersion":1,"agentInfo":{"name":"OpenCode","version":"2.7.0"},"agentCapabilities":{}}
    elif method=="session/new": result={"sessionId":"s1","models":{"currentModelId":"acme/comet","availableModels":MODELS}}
    elif method=="session/prompt":
        text="OpenCode stand-in on "+os.environ.get("CODYNC_AGENT_ACCOUNT","the default login")
        send({"method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}}})
        result={"stopReason":"end_turn"}
    send({"id":m["id"],"result":result})
`

type Bot = { id: string; loginProfile?: string | null; model?: string | null; fallbacks: { loginProfile?: string | null }[] }

useEnglish()

test('three OpenCode accounts sign in while another OpenCode is open, and a bot and its fallbacks run on any of them', async () => {
  test.skip(process.platform === 'win32', NO_STAND_INS)
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const home = mkdtempSync(join(tmpdir(), 'opencode-logins-'))
  const name = `OpenCode logins e2e ${Date.now()}`
  const [first, second, third] = ['First OpenCode', 'Second OpenCode', 'Third OpenCode']
  const ids: string[] = []
  let botId: string | undefined
  try {
    writeFileSync(join(home, 'acp.py'), answering)
    writeFileSync(standIn, `#!/bin/sh
export HOME='${home}'
case "$*" in
  acp) exec python3 -X utf8 -u "$HOME/acp.py" ;;
  'auth login --help') ;;
  'auth login'*) printf 'Stand-in: press Enter to sign in. '; read -r _; python3 -X utf8 '${signIn}' "$@" && echo 'Signed in.'; exit ;;
esac
exec python3 -X utf8 '${signIn}' "$@"
`)
    chmodSync(standIn, 0o755)
    // The user's own OpenCode is open: its service holds the computer's one port for it.
    const own = join(home, '.local/state/opencode')
    writeFileSync(join(home, 'port'), own)
    // Never an OpenCode this computer has.
    const opencode = async () => (await agents(page)).find((a) => a.id === 'opencode')
    await expect.poll(async () => (await opencode())?.path).toBe(standIn)
    await page.reload()
    const agent = (await opencode())!

    for (const label of [first, second, third]) await signedInAccount(page, agent, label, (id) => ids.push(id))
    for (const id of ids) await expect(loginProfileRow(page, id)).toContainText('Signed in')
    expect(readFileSync(join(home, 'port'), 'utf8'), "the user's own OpenCode keeps its service").toBe(own)
    await expect(page.locator('.setup-terminal-surface')).toHaveCount(0)
    await page.screenshot({ path: test.info().outputPath('opencode-logins.png') })

    const { bot } = await api<{ bot: Bot }>(page, 'createBot', {
      name, backend: agent.id, loginProfile: ids[0], connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    const saved = async () => (await api<{ bot: Bot }>(page, 'updateBot', { id: bot.id })).bot
    await page.reload()
    await page.locator('.roster-row', { hasText: name }).click()

    // The chat's model panel has each of them, and a model picked on the third moves the bot there.
    await page.locator('.thread-option[title="Model"]').first().click()
    const panel = page.locator('.model-picker[data-open]')
    const seat = (login: string) => panel.locator(`.model-picker-agent[aria-label="${agent.name} · ${login}"]`)
    for (const login of [first, second, third]) await expect(seat(login)).toBeVisible()
    await seat(third).click()
    await panel.getByRole('option', { name: /^Meteor/ }).click()
    await expect.poll(async () => [(await saved()).loginProfile, (await saved()).model]).toEqual([ids[2], 'acme/meteor'])
    await page.screenshot({ path: test.info().outputPath('opencode-model-panel.png') })
    await page.keyboard.press('Escape')
    await typeMessage(page, 'hi')
    await expect(page.getByRole('log', { name: 'Messages' }).getByText(`OpenCode stand-in on ${ids[2]}`)).toBeVisible({ timeout: 30_000 })

    // The login it left is its first fallback, and + adds the one between them.
    const details = await openDetails(page, 'Settings')
    await details.getByRole('button', { name: 'Add fallback' }).click()
    await page.getByRole('menuitem', { name: `${agent.name} (${second})` }).click()
    await expect.poll(async () => (await saved()).fallbacks.map((f) => f.loginProfile)).toEqual([ids[0], ids[1]])
    const steps = details.locator('.fallback-number').locator('..').locator('.model-picker-field')
    await expect(steps).toContainText([`${agent.name} · ${first}`, `${agent.name} · ${second}`])
    await page.screenshot({ path: test.info().outputPath('opencode-fallbacks.png') })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    for (const id of ids) await dropLoginProfile(page, id).catch(() => {})
    rmSync(standIn, { force: true })
    rmSync(home, { recursive: true, force: true })
    await page.reload() // Leaves Marketplace, which would cover what the next spec clicks.
    await browser.close()
  }
})
