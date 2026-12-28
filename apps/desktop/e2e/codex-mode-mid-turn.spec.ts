import { test, expect } from '@playwright/test'
import { chmodSync, rmSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { agents, api, attach, hostBinary, jsonLines, NO_STAND_INS, useEnglish } from './sandbox.ts'

// Codex's running turn takes Auto review at once, and Default only once nothing of it is reviewed by Codex any more
// (docs/features/mode-switch.md#codex). The bot runs on a scripted app-server that does what the lines of a message say
// (host/crates/agent/tests/fixtures/codex_shell.py).
const root = resolve(__dirname, '../../..')
const standIn = join(root, 'host/tests/fixtures/bin/codex')
const codex = join(root, 'host/crates/agent/tests/fixtures/codex_shell.py')

// The installed `codex` while this spec runs, first on the sandbox host's search path: the host reads the names of
// Codex's modes from it. It answers as one from before sections (codex_section.rs), so the host files the scripted
// session nowhere and never turns to this computer's own Codex.
const installed = `#!/usr/bin/env python3
import json, sys
if 'login' in sys.argv: sys.exit(1)
answers = {
    'initialize': {},
    'thread/start': {'thread': {'id': 't0', 'turns': []}, 'model': 'gpt', 'approvalPolicy': 'on-request'},
    'model/list': {'data': [{'id': 'gpt', 'model': 'gpt', 'displayName': 'GPT'}]},
    'skills/list': {'data': []},
}
for line in sys.stdin:
    asked = json.loads(line)
    if 'id' not in asked or 'method' not in asked: continue
    known = asked['method'] in answers
    answer = {'result': answers[asked['method']]} if known else {'error': {'code': -32601, 'message': 'unknown method'}}
    print(json.dumps({'id': asked['id'], **answer}), flush=True)
`

type Entry = { id: string; kind: string; data: { text?: string; final?: boolean } }

useEnglish()

test("Codex's running turn takes Auto review at once and Default once it asks the user, and Auto review picked back stays", async () => {
  test.skip(process.platform === 'win32', NO_STAND_INS)
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const name = `Codex mode e2e ${Date.now()}`
  let botId: string | undefined
  try {
    writeFileSync(standIn, installed)
    chmodSync(standIn, 0o755)
    // Never the Codex this computer has.
    await expect.poll(async () => (await agents(page)).find((a) => a.id === 'codex')?.path).toBe(standIn)
    const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
      name, backend: 'codex', command: `'${hostBinary()}' agent-native codex '${codex}'`, mode: 'workspace', connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    const history = async () => (await api<{ entries: Entry[] }>(page, 'history', { botId })).entries
    const commands = async () => (await history()).filter((e) => e.kind === 'tool').length
    const say = async (text: string) => {
      const { entry } = await api<{ entry: Entry }>(page, 'send', { botId, text })
      await api(page, 'steer', { botId, entryId: entry.id })
    }
    const reviewers = () => jsonLines(join(bot.cwd, 'reviewers.jsonl')).map((r) => r.approvalsReviewer)
    const waits = page.locator('.model-picker .model-picker-mode-waits')
    const permissions = page.locator('.model-picker .model-picker-permissions')
    const pick = async (mode: string) => {
      await permissions.click()
      await page.getByRole('menuitemradio', { name: new RegExp(`^${mode}`) }).click()
    }

    await page.locator('.roster-row', { hasText: name }).click()
    await api(page, 'send', { botId, text: 'start build\nhang' })
    await expect.poll(commands, { timeout: 40_000 }).toBe(1)
    await page.locator('.composer-dock .thread-option[title="Model"]').click()
    await expect(permissions).toContainText('Default')

    await pick('Auto review')
    await expect(permissions).toContainText('Auto review')
    await expect.poll(reviewers).toEqual(['auto_review'])
    await expect(waits).toHaveCount(0)

    // The step under way is still reviewed by Codex, so the turn isn't said to ask yet.
    await pick('Default')
    await expect(waits).toContainText('Default applies from the next turn')
    await expect(permissions).toContainText('Auto review')
    await page.screenshot({ path: test.info().outputPath('codex-default-waits.png') })

    // Picked back before Default took: Codex hears of it, and the turn stays in Auto review steps later.
    await pick('Auto review')
    await expect(waits).toHaveCount(0)
    await expect.poll(reviewers).toEqual(['auto_review', 'user', 'auto_review'])
    await say('answer\nstart test\nanswer\nstart more')
    await expect.poll(commands).toBe(3)
    await expect(permissions).toContainText('Auto review')
    await expect(waits).toHaveCount(0)

    // Left to wait, Default is in effect once a step that began after the switch answered.
    await pick('Default')
    await expect(waits).toContainText('Default applies from the next turn')
    await say('answer\nstart last\nanswer')
    await expect(permissions).toContainText('Default')
    await expect(waits).toHaveCount(0)

    // Another sandbox waits for a new turn, and Stop and apply now goes on in it.
    await pick('Full access')
    await expect(waits).toContainText('Full access applies from the next turn')
    await expect(permissions).toContainText('Default')
    await page.screenshot({ path: test.info().outputPath('codex-full-access-waits.png') })
    await waits.getByRole('button', { name: 'Stop and apply now' }).click()
    await expect.poll(async () => (await history()).filter((e) => e.kind === 'agent' && e.data.final).at(-1)?.data.text, { timeout: 40_000 }).toBe('ok')
    await expect(waits).toHaveCount(0)
    await page.locator('.composer-dock .thread-option[title="Model"]').click()
    await expect(permissions).toContainText('Full access')
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    rmSync(standIn, { force: true })
    await browser.close()
  }
})
