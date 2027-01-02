import { test, expect, type Page } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, jsonLines, leaveAlone } from './sandbox.ts'

// A change to a bot whose session's cache is warm reaches it as a `<warm_patch>` on its next message instead of a
// restart, except where the restart keeps the cache, or where nothing says when that cache goes, so it applies at once
// (docs/features/context-and-memory/changes-in-a-session.md, `Actor::changes_wait`). The scripted agent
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
  const requests = () => jsonLines<Request>(log)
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
  test(`a connector turned on for a warm ${mode} bot restarts it with no patch; turned off it restarts`, async () => {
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
      // Claude Code restarts into its session and announces the tools itself. An upfront agent keeps its tool list
      // only until its cache goes; nothing says when this one's does (a custom command), so the connector applies now
      // too (the next test has one that waits).
      expect(chat.opens(), 'restarted into its session').toBe(opened + 1)
      expect(chat.lastOpen()?.method, 'into the same session').toBe('session/load')
      expect(JSON.stringify(chat.lastOpen()?.params.mcpServers), 'with the connector').toContain(`"--connector","${connector}"`)
      expect(on, 'no patch').not.toContain('<warm_patch kind="connectors">')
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

test('a connector turned on for an upfront bot waits until its cache is gone, told meanwhile, then comes in the same chat', async () => {
  const { browser, page } = await attach()
  const stamp = Date.now()
  let botId: string | undefined
  let connector: string | undefined
  try {
    connector = (await api<{ connector: { id: string } }>(page, 'installConnector', { name: `Waiting tools e2e ${stamp}`, command: present })).connector.id
    const chat = await warmChat(page, `Waiting connector e2e ${stamp}`, 'resuming')
    botId = chat.id
    // Its turns report an hour-long cache.
    await chat.say('hello WROTE 1h')
    await api(page, 'updateBot', { id: botId, connectors: [connector] })
    const sent = Date.now()
    const told = await chat.say('with tools WROTE 1h')
    expect(told).toContain('<warm_patch kind="connectors">')
    expect(told).toContain('is on; its tools join your tool list later')
    expect(chat.opens(), 'the cached session goes on as it opened').toBe(1)

    await leaveAlone(botId, sent, 61)
    await chat.say('an hour later')
    expect(chat.opens(), 'restarted for it').toBe(2)
    expect(chat.lastOpen()?.method, 'into the same session, with no summary').toBe('session/load')
    expect(JSON.stringify(chat.lastOpen()?.params.mcpServers), 'with the connector').toContain(`"--connector","${connector}"`)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (connector) await api(page, 'removeConnector', { id: connector }).catch(() => {})
    await browser.close()
  }
})
