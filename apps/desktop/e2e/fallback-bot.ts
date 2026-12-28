import { expect, type Page } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, sandbox } from './sandbox.ts'

// A scripted agent that asks to sign in while `<name>.signedout` is in its folder (host/tests/fixtures/relay_agent.py).
const relayAgent = resolve(__dirname, '../../../host/tests/fixtures/relay_agent.py')
export const agent = (name: string) => `${fixtureCommand(relayAgent)} ${name}`

type Bot = { id: string; agentStep?: unknown; resting?: { reason: string }[] }

/** A Kimi Code bot (a harness Codync knows that this computer doesn't run, played by the scripted agent) that is signed out, so its Codex fallback answers. */
export async function signedOutBot(page: Page, name: string): Promise<string> {
  const { bot } = await api<{ bot: Bot }>(page, 'createBot', {
    name, backend: 'kimi', command: agent('primary'), connectors: [], skills: [], notify: false,
    fallbacks: [{ backend: 'codex', command: agent('standin'), model: null, modelOptions: {} }],
  })
  try {
    writeFileSync(join(sandbox().home, 'bots', bot.id, 'workspace', 'primary.signedout'), '')
    await api(page, 'send', { botId: bot.id, text: 'Hello', clientNonce: `n-${Date.now()}` })
    const current = async () => (await api<{ bot: Bot }>(page, 'updateBot', { id: bot.id })).bot
    await expect.poll(async () => (await current()).resting?.[0]?.reason, { timeout: 30_000 }).toBe('signedOut')
    await expect.poll(async () => Boolean((await current()).agentStep), { timeout: 30_000 }).toBe(true)
    return bot.id
  } catch (error) {
    // The caller only learns the id on success, so a failed setup deletes its own bot.
    await api(page, 'deleteBot', { botId: bot.id }).catch(() => {})
    throw error
  }
}
