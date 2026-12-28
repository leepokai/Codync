import { test, expect } from '@playwright/test'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { agents, api, attach, hostBinary, isStandIn, shoot, typeMessage } from './sandbox.ts'

// Codex's `app-server`, scripted: `skills.json` in its folder is what it lists (host/tests/fixtures/fake_codex.py).
const codex = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/fake_codex.py')

test("a Codex bot's skills are in the / list, and one that opens a message reaches Codex as its skill", async () => {
  test.skip(process.platform === 'win32', 'The scripted Codex starts by its #! line, which Windows does not read.')
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    const real = (await agents(page)).find((a) => a.id === 'codex')
    test.skip(!!real?.path && !isStandIn(real), "The host would file the scripted session in this computer's own Codex.")
    const name = `Codex skills ${Date.now()}`
    const field = page.locator('.composer .composer-input')
    const rows = page.getByRole('listbox', { name: 'Commands' }).getByRole('option')
    const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
      name, backend: 'custom', command: `'${hostBinary()}' agent-native codex '${codex}'`, connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    const skill = (id: string, description: string) => {
      const path = join(bot.cwd, '.agents/skills', id, 'SKILL.md')
      mkdirSync(dirname(path), { recursive: true })
      writeFileSync(path, `---\nname: ${id}\ndescription: ${description}\n---\n`)
      return { name: id, description, path, scope: 'repo', enabled: true }
    }
    const tidy = skill('tidy', 'Tidy up the text')
    writeFileSync(join(bot.cwd, 'skills.json'), JSON.stringify([tidy]))
    await page.locator('.roster-row', { hasText: name }).click()
    // Codex lists its skills once it has started for the bot.
    await typeMessage(page, 'hello')

    await field.fill('/')
    await expect(rows.filter({ hasText: 'Tidy up the text' })).toHaveCount(1, { timeout: 30_000 })
    await expect(rows.filter({ hasText: 'compact' })).toContainText('Summarize the conversation')
    await shoot(page.locator('.composer-menu'), 'test-results/codex-skills-menu.png')
    await rows.filter({ hasText: 'Tidy up the text' }).click()
    await expect(field.locator('.command-capsule[data-command="tidy"]')).toHaveCount(1)
    await field.press('End')
    await field.pressSequentially('the notes')
    await field.press('Enter')
    // What Codex got: the words as typed, and the skill as its own picker sends it.
    await expect.poll(() => {
      const requests = readFileSync(join(bot.cwd, 'requests.jsonl'), 'utf8').trim().split('\n').map((line) => JSON.parse(line))
      return requests.filter((r) => r.method === 'turn/start').at(-1)?.params.input
    }).toEqual([
      expect.objectContaining({ type: 'text', text: '/tidy the notes' }),
      { type: 'skill', name: 'tidy', path: tidy.path },
    ])
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
