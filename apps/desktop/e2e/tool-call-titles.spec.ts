import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, setPref } from './sandbox.ts'

// A scripted agent that calls Codync's and outside MCP tools, and asks to approve one whose arguments hold a
// token (host/tests/fixtures/mcp_tools_agent.py).
const fixtures = join(resolve(__dirname, '../../..'), 'host/tests/fixtures')
const mcpAgent = join(fixtures, 'mcp_tools_agent.py')
// One that calls Codync's tools by the names other agents make up for them (own_tool_names_agent.py).
const ownNamesAgent = join(fixtures, 'own_tool_names_agent.py')

test('MCP tool calls read as sentences with their symbols, and their arguments open with secrets hidden', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    await setPref(page, 'showThinkingDetails', true)
    const name = `Tool titles e2e ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(mcpAgent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await api(page, 'send', { botId, text: 'go' })

    // The approval: the host's sentence and the service's logo, its arguments as rows with the token hidden.
    const card = page.locator('.permission-card')
    await expect(card).toContainText('GitHub · Create pull request')
    await expect(card).toContainText('fix/login')
    await expect(card).toContainText('••••')
    await expect(card).not.toContainText('ghp_secret123')
    await expect(card).not.toContainText('github-create_pull_request')
    await expect(page.locator('.working')).toContainText('Needs approval: GitHub · Create pull request')
    await page.screenshot({ path: test.info().outputPath('approval.png') })
    await card.getByRole('button', { name: 'Allow once' }).click()

    // The steps: every call in words, none by its raw name.
    const pill = page.locator('.working').first()
    await pill.locator('.working-toggle').click()
    const steps = pill.locator('.working-steps')
    await expect(steps).toContainText('Add task: Fix login redirect')
    await expect(steps).toContainText('Message thread: nope')
    await expect(steps).toContainText('Linear · Create issue')
    await expect(steps).toContainText('GitHub · Create pull request')
    await expect(steps).not.toContainText('mcp__')
    await expect(steps.locator('[data-symbol="checklist"]')).toHaveCount(1)
    await expect(steps.locator('[data-symbol="arrow.triangle.branch"]')).toHaveCount(1)
    await page.screenshot({ path: test.info().outputPath('working-steps.png') })

    // Once it replied: Full conversation opens a call to its arguments.
    const answer = page.locator('.message.agent', { hasText: 'Opened the pull request.' }).last()
    await expect(answer).toBeVisible({ timeout: 20_000 })
    await answer.locator('.bubble').click({ button: 'right' })
    await page.getByRole('menuitem', { name: 'Show what it did' }).click()
    const trace = page.locator('.trace-content')
    await trace.getByText('Add task: Fix login redirect').click()
    await expect(trace).toContainText('Keep the return URL across sign-in.')
    await expect(trace).not.toContainText('mcp__')
    await expect(trace).not.toContainText('github-create_pull_request')
    await expect(trace).not.toContainText('ghp_secret123')
    await page.screenshot({ path: test.info().outputPath('full-conversation.png') })
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    await setPref(page, 'showThinkingDetails', false).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test("Codync's own tools read as its own whatever name their agent gives them", async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    await setPref(page, 'showThinkingDetails', true)
    const name = `Own tool names e2e ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(ownNamesAgent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await api(page, 'send', { botId, text: 'go' })

    const pill = page.locator('.working').first()
    await pill.locator('.working-toggle').click()
    const steps = pill.locator('.working-steps')
    const agents = ['Copilot', 'Kilo', 'Goose', 'Qwen', 'Hermes', 'Antigravity', 'Gemini', 'OpenCode', 'omp']
    for (const agent of agents) await expect(steps).toContainText(`Add task: From ${agent}`)
    await expect(steps.locator('[data-symbol="checklist"]')).toHaveCount(agents.length)
    // An outside server's tool, a command and code that does more than one call stay as they were.
    await expect(steps).toContainText('Linear · Create issue')
    await expect(steps).toContainText('memory-create_entities')
    await expect(steps).toContainText('ls memory_usage.txt')
    await expect(steps).toContainText('Tidy up and read memory')
    // The bot's memory stays out of the chat, and nothing shows a tool's raw name.
    await expect(steps).not.toContainText(/read_memory|add_task|execute|MCP/)
    await page.screenshot({ path: test.info().outputPath('own-tool-names.png') })
    await expect(page.locator('.message.agent', { hasText: 'All calls made.' })).toBeVisible({ timeout: 20_000 })
  } finally {
    await setPref(page, 'showThinkingDetails', false).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
