import { test, expect, type Page } from '@playwright/test'
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, echoAgent, openDetails, setPref, typeMessage } from './sandbox.ts'

// docs/features/project-agent-settings.md: a new bot whose default project has its own agent settings gets an offer
// in its chat; Use project settings links them into the bot's folder, and its settings list them.

const row = (page: Page, name: string) => page.locator('[data-roster-row]').filter({ has: page.getByText(name, { exact: true }) })

test.beforeAll(async () => {
  const { browser, page } = await attach()
  await setPref(page, 'appLanguage', 'en')
  await page.reload()
  await browser.close()
})

test.afterAll(async () => {
  const { browser, page } = await attach()
  await page.evaluate(() => localStorage.removeItem('appLanguage'))
  await page.reload()
  await browser.close()
})

test("the offer in the chat links the project's CLAUDE.md, and settings show it linked", async () => {
  test.setTimeout(60_000)
  const { browser, page } = await attach()
  const name = `Project settings e2e ${Date.now()}`
  const project = mkdtempSync(join(tmpdir(), 'codync-agent-settings-'))
  writeFileSync(join(project, 'CLAUDE.md'), '# Project rules\n')
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(echoAgent), projects: [project], connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await row(page, name).click()

    // The offer: its text names the project's file, with both answers.
    const offer = page.locator('.chat-row.notice', { hasText: `${basename(project)} has its own agent settings` })
    await expect(offer).toContainText('CLAUDE.md', { timeout: 15_000 })
    await expect(offer.getByRole('button', { name: 'Not now' })).toBeVisible()
    await offer.getByRole('button', { name: 'Use project settings' }).click()
    await expect(offer.getByText("Using the project's agent settings")).toBeVisible({ timeout: 15_000 })
    await expect(offer.getByRole('button')).toHaveCount(0)
    await expect.poll(() => existsSync(join(bot.cwd, 'CLAUDE.md')) && lstatSync(join(bot.cwd, 'CLAUDE.md')).isSymbolicLink()).toBe(true)

    // Settings › Workspace: the section, on, with the file linked.
    const details = await openDetails(page, 'Settings')
    await expect(details.getByText('Project agent settings')).toBeVisible()
    const toggle = details.getByRole('switch', { name: /Use the project's agent settings in the chat/ })
    await expect(toggle).toHaveAttribute('aria-checked', 'true')
    await expect(details.getByText(`From ${basename(project)}`)).toBeVisible()
    // Its group starts folded: the heading says how many and how they are.
    const instructions = details.getByRole('button', { name: /Instructions/ }).filter({ hasText: '1 linked' })
    await expect(instructions).toHaveAttribute('aria-expanded', 'false')
    await expect(details.getByText('CLAUDE.md', { exact: true })).toHaveCount(0)
    await instructions.click()
    await expect(details.getByText('CLAUDE.md', { exact: true })).toBeVisible()
    await expect(details.getByText('Linked', { exact: true })).toBeVisible()

    // Off from settings: the link goes, the project's file stays.
    await toggle.click()
    await expect(toggle).toHaveAttribute('aria-checked', 'false')
    await expect.poll(() => existsSync(join(bot.cwd, 'CLAUDE.md'))).toBe(false)
    expect(existsSync(join(project, 'CLAUDE.md'))).toBe(true)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    rmSync(project, { recursive: true, force: true })
    await browser.close()
  }
})

test("the offer links a project's DeepSeek Harness skills, and settings list them under that agent", async () => {
  test.setTimeout(60_000)
  const { browser, page } = await attach()
  const name = `Project dsh skills e2e ${Date.now()}`
  const project = mkdtempSync(join(tmpdir(), 'codync-dsh-skills-'))
  mkdirSync(join(project, '.dsh/skills/triage'), { recursive: true })
  writeFileSync(join(project, '.dsh/skills/triage/SKILL.md'), '---\nname: triage\ndescription: Sort issues\n---\n')
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(echoAgent), projects: [project], connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await row(page, name).click()
    const offer = page.locator('.chat-row.notice', { hasText: `${basename(project)} has its own agent settings` })
    await expect(offer).toContainText('.dsh/skills/triage', { timeout: 15_000 })
    await offer.getByRole('button', { name: 'Use project settings' }).click()
    await expect(offer.getByText("Using the project's agent settings")).toBeVisible({ timeout: 15_000 })
    const linked = join(bot.cwd, '.dsh/skills/triage')
    await expect.poll(() => existsSync(linked) && lstatSync(linked).isSymbolicLink()).toBe(true)
    expect(existsSync(join(linked, 'SKILL.md'))).toBe(true)

    const details = await openDetails(page, 'Settings')
    await expect(details.getByRole('button', { name: /^DeepSeek Harness/ })).toBeVisible()
    const skillsGroup = details.getByRole('button', { name: /Skills/ }).filter({ hasText: '1 linked' })
    await skillsGroup.click()
    await expect(details.getByText('triage', { exact: true })).toHaveAttribute('title', '.dsh/skills/triage')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    rmSync(project, { recursive: true, force: true })
    await browser.close()
  }
})

test('a long list groups by agent and kind, opens the group with a problem, and filters by name', async () => {
  test.setTimeout(60_000)
  const { browser, page } = await attach()
  const name = `Project groups e2e ${Date.now()}`
  const project = mkdtempSync(join(tmpdir(), 'codync-agent-groups-'))
  writeFileSync(join(project, 'CLAUDE.md'), '# Project rules\n')
  const skills = ['animate', 'animate-expo', 'animation-vocabulary', 'apple-design', 'ask-sonner', 'release', 'write-swift']
  for (const skill of skills) mkdirSync(join(project, '.claude/skills', skill), { recursive: true })
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(echoAgent), projects: [project], connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    // The bot's own skill of the same name wins: the project's isn't used, a problem its group opens for.
    mkdirSync(join(bot.cwd, '.claude/skills/release'), { recursive: true })
    await api(page, 'setProjectSettings', { botId, on: true })
    await row(page, name).click()
    const details = await openDetails(page, 'Settings')

    const skillsGroup = details.getByRole('button', { name: /Skills/ }).filter({ hasText: '6 linked · 1 not used' })
    await expect(skillsGroup).toHaveAttribute('aria-expanded', 'true', { timeout: 15_000 })
    await expect(details.getByRole('button', { name: /Instructions/ }).filter({ hasText: '1 linked' })).toHaveAttribute('aria-expanded', 'false')
    // In its group a skill shows by its name, its path on hover.
    const animate = details.getByText('animate', { exact: true })
    await expect(animate).toHaveAttribute('title', '.claude/skills/animate')
    await expect(details.getByText('Not used: the bot has its own')).toBeVisible()

    // Folding hides the files; the filter shows the matches only, in their group opened.
    await skillsGroup.click()
    await expect(skillsGroup).toHaveAttribute('aria-expanded', 'false')
    await expect(animate).toHaveCount(0)
    await details.getByPlaceholder('Filter files').fill('ANIM')
    await expect(details.getByText('animation-vocabulary', { exact: true })).toBeVisible()
    await expect(details.getByText('write-swift', { exact: true })).toHaveCount(0)
    await expect(details.getByText('CLAUDE.md', { exact: true })).toHaveCount(0)
    await details.getByPlaceholder('Filter files').fill('nothing like it')
    await expect(details.getByText('No files match')).toBeVisible()
    // Cleared, Skills comes back as the user left it: folded, though it has a problem.
    await details.getByPlaceholder('Filter files').fill('')
    await expect(skillsGroup).toHaveAttribute('aria-expanded', 'false')
    await expect(animate).toHaveCount(0)

    // The agent folds all its groups, its heading summing them up; a filter opens it, and it stays folded after.
    const agent = details.getByRole('button', { name: /^Claude Code/ })
    await expect(agent).toHaveAttribute('aria-expanded', 'true')
    await agent.click()
    await expect(agent).toHaveAttribute('aria-expanded', 'false')
    await expect(agent).toContainText('7 linked · 1 not used')
    await expect(skillsGroup).toHaveCount(0)
    // Kept on this device: still folded after the window reloads.
    await page.reload()
    await row(page, name).click()
    await openDetails(page, 'Settings')
    await expect(agent).toHaveAttribute('aria-expanded', 'false', { timeout: 15_000 })
    await expect(agent).toContainText('7 linked · 1 not used')
    await details.getByPlaceholder('Filter files').fill('write')
    await expect(agent).toHaveAttribute('aria-expanded', 'true')
    await expect(details.getByText('write-swift', { exact: true })).toBeVisible()
    await details.getByPlaceholder('Filter files').fill('')
    await expect(agent).toHaveAttribute('aria-expanded', 'false')
    await agent.click()
    await expect(agent).toHaveAttribute('aria-expanded', 'true')
    await expect(skillsGroup).toBeVisible()
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    rmSync(project, { recursive: true, force: true })
    await browser.close()
  }
})

test("a project with only AGENTS.md also reaches Claude Code under the bot's own CLAUDE.md", async () => {
  test.setTimeout(60_000)
  const { browser, page } = await attach()
  const name = `Project AGENTS.md e2e ${Date.now()}`
  const project = mkdtempSync(join(tmpdir(), 'codync-agents-md-'))
  writeFileSync(join(project, 'AGENTS.md'), '# Project rules\n')
  let botId: string | undefined
  type Settings = { files: { path: string; status: string }[] }
  try {
    const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(echoAgent), projects: [project], connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    const linkTo = (path: string) => {
      const at = join(bot.cwd, path)
      return existsSync(at) && lstatSync(at).isSymbolicLink() ? realpathSync(at) : null
    }
    const agents = realpathSync(join(project, 'AGENTS.md'))

    // Without a CLAUDE.md of the bot's own, Claude Code reads the linked AGENTS.md itself: no second link.
    const on = await api<{ bot: { projectSettings: Settings } }>(page, 'setProjectSettings', { botId, on: true })
    expect(on.bot.projectSettings.files).toEqual([expect.objectContaining({ path: 'AGENTS.md', status: 'linked' })])
    await expect.poll(() => linkTo('AGENTS.md')).toBe(agents)
    expect(existsSync(join(bot.cwd, '.claude/CLAUDE.md'))).toBe(false)

    // The bot's own CLAUDE.md would hide it: the project's AGENTS.md also goes at .claude/CLAUDE.md, under it.
    writeFileSync(join(bot.cwd, 'CLAUDE.md'), "# The bot's own\n")
    await api(page, 'setProjectSettings', { botId, on: true })
    await expect.poll(() => linkTo('.claude/CLAUDE.md')).toBe(agents)
    expect(linkTo('AGENTS.md')).toBe(agents)
    expect(readFileSync(join(bot.cwd, 'CLAUDE.md'), 'utf8')).toBe("# The bot's own\n")

    // Off: both links go, the bot's own file and the project's stay.
    await api(page, 'setProjectSettings', { botId, on: false })
    await expect.poll(() => existsSync(join(bot.cwd, '.claude/CLAUDE.md')) || existsSync(join(bot.cwd, 'AGENTS.md'))).toBe(false)
    expect(existsSync(join(bot.cwd, 'CLAUDE.md'))).toBe(true)
    expect(existsSync(join(project, 'AGENTS.md'))).toBe(true)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    rmSync(project, { recursive: true, force: true })
    await browser.close()
  }
})

// #1690: OpenCode's guide puts a provider of one's own in the project's opencode.jsonc, which a chat in the bot's own
// folder doesn't read. The chat says which project has the model and which switch brings it in; that switch links every
// file OpenCode reads there; and the model, picked again by its ID, answers.
test("a model only the project's OpenCode config sets up is named with the project, and answers once the chat uses its settings", async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const name = `Project provider e2e ${Date.now()}`
  const model = 'company/coder'
  // Has `current-a` and the models of the opencode.jsonc in the folder it works in, and refuses any other.
  const openCode = fixtureCommand(resolve(__dirname, '../../../host/tests/fixtures/refusing_model_agent.py'))
  const project = mkdtempSync(join(tmpdir(), 'codync-company-app-'))
  const files = ['opencode.json', 'opencode.jsonc', '.opencode/opencode.json', '.opencode/opencode.jsonc']
  mkdirSync(join(project, '.opencode'))
  for (const file of files) writeFileSync(join(project, file), '{}')
  // As the guide writes it: with comments and trailing commas.
  writeFileSync(join(project, 'opencode.jsonc'), `{
  "providers": {
    "company": {
      "settings": { "baseURL": "https://gateway.example.com/v1" }, // ours
      "models": { "coder": { "modelID": "upstream/coder-v2" }, },
    },
  },
}
`)
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
      name, backend: 'opencode', command: openCode, model, projects: [project], connectors: [], skills: [], notify: false, fallbacks: [],
    })
    botId = bot.id
    const saved = async () => (await api<{ bot: { model?: string | null } }>(page, 'updateBot', { id: bot.id })).bot.model ?? null
    await row(page, name).click()
    const chat = page.getByRole('log', { name: 'Messages' })
    await typeMessage(page, 'Hello')
    await expect(chat.getByText(`OpenCode doesn't have ${model} in this chat: the project ${basename(project)} sets it up in its own agent settings, which the chat doesn't use. Turn on “Use the project's agent settings in the chat” in this bot's settings, then set the model again.`)).toBeVisible({ timeout: 30_000 })
    await expect(chat.getByText('on current-a', { exact: true })).toBeVisible({ timeout: 30_000 })
    expect(await saved()).toBeNull()
    await page.screenshot({ path: 'test-results/project-provider-off.png' })

    const details = await openDetails(page, 'Settings')
    const toggle = details.getByRole('switch', { name: /Use the project's agent settings in the chat/ })
    await expect(toggle).toHaveAttribute('aria-checked', 'false')
    await toggle.click()
    await expect(toggle).toHaveAttribute('aria-checked', 'true')
    await details.getByRole('button', { name: /Settings/ }).filter({ hasText: '4 linked' }).click()
    for (const file of files) {
      await expect(details.getByText(file, { exact: true })).toBeVisible()
      await expect.poll(() => existsSync(join(bot.cwd, file)), file).toBe(true)
    }
    await expect(details.getByText('Linked', { exact: true })).toHaveCount(files.length)
    await page.screenshot({ path: 'test-results/project-provider-linked.png' })

    // The list has none of a project's own models: it is picked by its ID.
    await page.locator('.thread-option[title="Model"]').first().click()
    const picker = page.locator('.model-picker[data-open]')
    await picker.getByRole('combobox', { name: 'Search models' }).fill(model)
    await picker.getByRole('option', { name: model }).click()
    await expect.poll(saved).toBe(model)
    await page.keyboard.press('Escape')
    await typeMessage(page, 'And now')
    await expect(chat.getByText(`on ${model}`, { exact: true })).toBeVisible({ timeout: 30_000 })
    await page.screenshot({ path: 'test-results/project-provider-on.png' })
  } finally {
    // A model panel a failure left open would take the next spec's clicks.
    await page.keyboard.press('Escape').catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    rmSync(project, { recursive: true, force: true })
    await browser.close()
  }
})
