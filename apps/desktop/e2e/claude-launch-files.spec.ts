import { test, expect, type Page } from '@playwright/test'
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { api, attach, hostBinary, jsonLines, rosterRow, sandbox, typeMessage } from './sandbox.ts'

// What Claude Code starts with (its instructions, settings and MCP servers) is in files only this user can read, there
// while it runs and gone with it (docs/architecture/native-adapters.md). Claude Code is scripted: it logs each start's
// arguments, with the text of each file it was given (host/tests/fixtures/fake_claude.py).

const host = resolve(__dirname, '../../../host')
const claude = join(host, 'tests/fixtures/fake_claude.py')
const turn = join(host, 'crates/agent/src/native/fixtures/claude-2.1.337-background-heard.jsonl')

/** The longest the host lets a Claude Code it stops take to end, on a busy computer: `EXIT_GRACE` and `UNWIND`
 *  (host/crates/agent), with time to spare. Its files go as it ends. */
const STOPPED = { timeout: 40_000 }

const launch = () => join(sandbox().home, 'launch')
const mode = (path: string) => (statSync(path).mode & 0o777).toString(8)

/** The folders in `dir` of starts with `instructions`: other bots' Claude Code may be starting there too. */
const starts = (dir: string, instructions: string) =>
  (existsSync(dir) ? readdirSync(dir) : []).map((name) => join(dir, name)).filter((start) => {
    try {
      return readFileSync(join(start, 'instructions.md'), 'utf8').includes(instructions)
    } catch (error) {
      // One that isn't written yet, or goes as its Claude Code ends.
      if ((error as NodeJS.ErrnoException).code === 'ENOENT') return false
      throw error
    }
  })

/** Sends `text` and waits for the scripted answer, the chat's `count`th. */
async function answered(page: Page, bot: { cwd: string }, text: string, count: number) {
  await typeMessage(page, text)
  await expect(page.locator('.chat-row', { hasText: 'FINAL seen=2' })).toHaveCount(count, { timeout: 30_000 })
  return jsonLines<string[]>(join(bot.cwd, 'launches.jsonl'))
}

/** One start's folder and the files in it are closed to other users. */
function isPrivate(start: string) {
  expect(mode(start)).toBe('700')
  const files = readdirSync(start)
  expect(files).toEqual(expect.arrayContaining(['instructions.md', 'mcp.json', 'settings.json']))
  expect(files.map((file) => mode(join(start, file)))).toEqual(files.map(() => '600'))
}

test('a Claude bot answers with long instructions of many lines, in private files that go when it ends', async () => {
  test.skip(process.platform === 'win32', 'The scripted Claude Code starts by its #! line, which Windows does not read.')
  test.setTimeout(180_000)
  const { browser, page } = await attach()
  const name = `Claude files ${Date.now()}`
  const instructions = [name, ...Array.from({ length: 900 }, (_, line) => `Line ${line}: be "kind" & brief, 100%.`)].join('\n')
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string; cwd: string; sandbox: { unavailable: { text: string } | null } } }>(page, 'createBot', {
      name, backend: 'claude', description: instructions, connectors: [], skills: [], notify: false,
      command: `env 'FAKE_CLAUDE_LINES=${turn}' FAKE_CLAUDE_LAUNCHES=launches.jsonl '${hostBinary()}' agent-native claude '${claude}'`,
    })
    botId = bot.id
    await rosterRow(page, name).click()
    const given = (args: string[]) => args[args.indexOf('--append-system-prompt-file') + 1]

    const first = await answered(page, bot, 'hello', 1)
    expect(given(first.at(-1)!)).toContain(instructions)
    const open = starts(launch(), instructions)
    expect(open).toHaveLength(1)
    isPrivate(open[0]!)
    const made = [...open]

    if (!bot.sandbox.unavailable) {
      // The sandboxed Claude Code takes the first one's place, with a folder of its bot's own.
      await api(page, 'setBotSandbox', { botId, change: { hold: 'codync' } })
      const second = await answered(page, bot, 'hello again', 2)
      expect(second.length).toBeGreaterThan(first.length)
      expect(given(second.at(-1)!)).toContain(instructions)
      await expect.poll(() => existsSync(open[0]!), STOPPED).toBe(false)
      const own = () => starts(join(launch(), bot.id), instructions)
      if (process.platform === 'darwin') {
        expect(own()).toHaveLength(1)
        isPrivate(own()[0]!)
        made.push(...own())
      } else {
        // The Linux sandboxes stop the agent with its turn, and its files go with it.
        await expect.poll(own, STOPPED).toEqual([])
      }
    }

    await api(page, 'deleteBot', { botId })
    botId = undefined
    await expect.poll(() => made.filter((start) => existsSync(start)), STOPPED).toEqual([])
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
