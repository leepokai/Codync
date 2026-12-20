import { test, expect, type Page } from '@playwright/test'
import { existsSync, readFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach } from './sandbox.ts'

// A change to a bot whose session's cache is warm reaches it as a `<warm_patch>` on its next message instead of a
// restart, except where the restart keeps the cache (docs/architecture/agent-prompt-and-cache.md). The scripted agent
// answers `initialize` as Claude's adapter does (`claude`: it defers its MCP tools) or as any other agent that can
// reopen its session (`resuming`: it loads them upfront), and logs every request to `requests.jsonl`
// (host/tests/fixtures/instructions_agent.py).
// Playwright loads specs as CommonJS here, so `__dirname` is defined.
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/instructions_agent.py')

type Request = { method: string; params: { prompt?: { text: string }[]; mcpServers?: unknown[] } }

const OPENS = ['session/new', 'session/load', 'session/resume']

/** Any command that is on this computer: the scripted agent never starts the connector, it only logs its servers. */
const present = process.platform === 'win32' ? 'C:\\Windows\\System32\\more.com' : '/bin/cat'

async function warmChat(page: Page, name: string, mode: 'claude' | 'resuming') {
  const bot = (await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
    name, backend: 'custom', command: `${fixtureCommand(agent)} ${mode}`, connectors: [], skills: [], notify: false,
  })).bot
  const log = join(bot.cwd, 'requests.jsonl')
  const requests = () => existsSync(log)
    ? readFileSync(log, 'utf8').trim().split('\n').map((l) => JSON.parse(l) as Request)
    : []
  const prompts = () => requests().filter((r) => r.method === 'session/prompt').map((r) => r.params.prompt?.[0].text ?? '')
  const replies = async () => (await api<{ entries: { data: { text?: string; final?: boolean } }[] }>(page, 'history', { botId: bot.id, limit: 100 }))
    .entries.filter((e) => e.data.final && e.data.text === 'ok').length
  /** Sends `text` and waits for its turn's reply; the prompt the agent got. */
  const say = async (text: string) => {
    const [before, answered] = [prompts().length, await replies()]
    await api(page, 'send', { botId: bot.id, text })
    await expect.poll(replies, { timeout: 20_000 }).toBe(answered + 1)
    return prompts()[before]
  }
  const opens = () => requests().filter((r) => OPENS.includes(r.method))
  return {
    id: bot.id,
    say,
    /** The session opens and reopens the agent was asked for: one more means the agent restarted. */
    opens: () => opens().length,
    /** The last session request: `session/load` reopens the same session. */
    lastOpen: () => opens().at(-1),
  }
}

test("a warm Claude bot's profile change goes with its next message, with no restart", async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    const chat = await warmChat(page, `Warm profile e2e ${Date.now()}`, 'claude')
    botId = chat.id
    await chat.say('hello')
    expect(chat.opens()).toBe(1)
    await api(page, 'updateBot', { id: botId, description: 'Ships releases' })
    const next = await chat.say('next please')
    expect(next).toContain('<warm_patch kind="profile">')
    expect(next.indexOf('next please'), 'the profile goes after the message').toBeLessThan(next.indexOf('<warm_patch kind="profile">'))
    expect(next).toContain('Ships releases')
    expect(chat.opens(), 'not restarted').toBe(1)
    expect(await chat.say('again'), 'said once').not.toContain('<warm_patch')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

for (const mode of ['claude', 'resuming'] as const) {
  test(`a connector turned on for a warm ${mode} bot ${mode === 'claude' ? 'restarts it with no patch' : 'goes as a patch, no restart'}; turned off it restarts`, async () => {
    const { browser, page } = await attach()
    const stamp = Date.now()
    let botId: string | undefined
    let connector: string | undefined
    try {
      connector = (await api<{ connector: { id: string } }>(page, 'installConnector', { name: `Warm tools e2e ${stamp}`, command: present })).connector.id
      const chat = await warmChat(page, `Warm connector ${mode} e2e ${stamp}`, mode)
      botId = chat.id
      await chat.say('hello')
      const opened = chat.opens()
      await api(page, 'updateBot', { id: botId, connectors: [connector] })
      const on = await chat.say('with tools')
      if (mode === 'claude') {
        expect(chat.opens(), 'Claude Code restarts into its session and announces the tools itself').toBe(opened + 1)
        expect(chat.lastOpen()?.method, 'into the same session').toBe('session/load')
        expect(JSON.stringify(chat.lastOpen()?.params.mcpServers), 'with the connector').toContain(`"--connector","${connector}"`)
        expect(on).not.toContain('<warm_patch kind="connectors">')
      } else {
        expect(chat.opens(), 'an upfront agent keeps its tool list while warm').toBe(opened)
        expect(on).toContain('<warm_patch kind="connectors">')
        expect(on).toContain(`Warm tools e2e ${stamp}`)
        // Its tools come once the conversation is folded in: after a summary the agent restarts into its session.
        // On Windows the stand-in, which starts no servers, counts as work its agent still runs
        // (`background_work::runs_something_else`), so that restart waits for a later turn and the patch is said again.
        if (process.platform !== 'win32') {
          await chat.say('COMPACT_NOW')
          const folded = chat.opens()
          expect(await chat.say('after the summary'), 'said once').not.toContain('<warm_patch kind="connectors">')
          expect(chat.opens(), 'restarted after the compaction').toBe(folded + 1)
          expect(chat.lastOpen()?.method, 'into the same session').toBe('session/load')
          expect(JSON.stringify(chat.lastOpen()?.params.mcpServers), 'with the connector').toContain(`"--connector","${connector}"`)
        }
      }
      const before = chat.opens()
      await api(page, 'updateBot', { id: botId, connectors: [] })
      await chat.say('without tools')
      expect(chat.opens(), 'a connector turned off goes at once').toBe(before + 1)
    } finally {
      if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
      if (connector) await api(page, 'removeConnector', { id: connector }).catch(() => {})
      await browser.close()
    }
  })
}
