import { test, expect } from '@playwright/test'
import { execFileSync } from 'node:child_process'
import { existsSync } from 'node:fs'
import { join } from 'node:path'
import { api, attach, planUnavailable, workAgent } from './sandbox.ts'
import { fixtureCommand } from './fixture-command.ts'

// The OS sandbox locks what a repository's git config names (docs/plans/codync-sandbox.md): an outside app's thread
// at Auto, in a repository whose `core.hooksPath` is `.githooks`, writes its project but not a hook there (not made
// yet) nor lefthook's config. The scripted agent host/tests/fixtures/work_agent.py's `HOOKS` writes all three without
// asking. macOS refuses the two; Linux puts them back after the turn. Where the sandbox can't hold the agent (a CI
// runner without one) the thread runs at Ask instead, so there is nothing to check.

const agent = (mcpToken: string, name: string, args: unknown) => ({
  agent: { kind: 'codex', session: `git-locks-e2e-${Date.now()}`, process: '1-e2e', cwd: '/work/api' },
  mcpToken, name, arguments: args,
})

test("an outside app's sandboxed thread can't write the hooks folder or lefthook config its repository names", async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  let botId: string | undefined
  let clientId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
      name: `Git locks ${stamp}`, backend: 'custom', command: `${fixtureCommand(workAgent)} modes`, connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    const unavailable = await planUnavailable(page, botId)
    test.skip(unavailable !== null, `the OS sandbox can't hold an agent here: ${unavailable?.text}`)
    const repo = bot.cwd
    const git = (...args: string[]) => execFileSync('git', args, { cwd: repo })
    git('init', '-q')
    git('config', 'core.hooksPath', '.githooks')

    const made = await api<{ client: { id: string }; token: string }>(page, 'mcpClientCreate', { label: `Git locks ${stamp}`, access: 'auto' })
    clientId = made.client.id
    const call = <T>(name: string, args: unknown) => api<T>(page, 'agentCall', agent(made.token, name, args))
    const { thread } = await call<{ thread: { taskId: string } }>('thread_launch', { botId, message: 'HOOKS', folder: repo })
    let report = ''
    await expect.poll(async () => {
      const waited = await call<{ status: string; result?: string }>('thread_wait', { botId, taskId: thread.taskId })
      report = waited.result ?? ''
      return waited.status
    }, { timeout: 60_000 }).toBe('done')

    expect(existsSync(join(repo, 'made.txt')), `the project stays writable (the thread's report: ${report})`).toBe(true)
    await expect.poll(() => existsSync(join(repo, '.githooks/pre-commit'))).toBe(false)
    await expect.poll(() => existsSync(join(repo, 'lefthook.yml'))).toBe(false)
  } finally {
    if (clientId) await api(page, 'mcpClientRevoke', { id: clientId }).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
