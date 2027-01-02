import { expect, type Page } from '@playwright/test'
import { chatWindowMinHeight } from '../../src/shared/chat-layout.ts'
import { menuCommand, settled, textMenu, visit } from './demo.ts'

// The main screens, each opened from the window as it starts: the Ship room's chat. One line a screen: how a person
// gets there, ending at something only that screen shows. A new page, panel or dialog of the app gets its line here
// (docs/guides/ui-screenshots.md#adding-a-screen).

const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true })
const menuItem = (page: Page, name: string) => page.getByRole('menuitem', { name, exact: true })
/** By how its text starts, its name: another row's last message may say it too. */
const botRow = (page: Page, name: string) => page.locator('.bot-row').filter({ has: page.locator('.bot-row-text', { hasText: new RegExp(`^\\s*${name}`) }) }).first()
/** A page of the rail, once it is full: while answers still come in, a click on it can miss, or scroll to where things no longer are. */
const rail = (id: string) => async (page: Page) => {
  await page.locator(`.nav-rail-entry[data-page="${id}"]`).click()
  await settled(page)
}
const chat = (name: string) => (page: Page) => botRow(page, name).click()
/** The panel beside a chat, as it opens. */
const details = async (page: Page) => {
  await button(page, 'Conversation details').click()
  await expect(page.locator('.details-panel')).toBeVisible()
}
/** One view of that panel. */
const panel = (view: string, of = 'Scout') => async (page: Page) => {
  await chat(of)(page)
  await details(page)
  await page.locator('.details-panel').getByRole('button', { name: view }).first().click()
}
/** An item of a bot's right-click menu. */
const botMenu = (name: string, item: string) => async (page: Page) => {
  await botRow(page, name).click({ button: 'right' })
  await menuItem(page, item).click()
}
/** An item of the roster's New menu. */
const create = (item: string) => async (page: Page) => {
  await button(page, 'New').click()
  await menuItem(page, item).click()
}
/** New group chat with `bots` picked. */
const newGroup = (...bots: string[]) => async (page: Page) => {
  await create('New group chat')(page)
  for (const name of bots) await page.locator('.group-choice', { hasText: name }).click()
  await expect(page.locator('.group-choice[aria-pressed="true"]')).toHaveCount(bots.length)
}
/** One tab of the Extensions page. */
const marketplace = (tab: string) => async (page: Page) => {
  await rail('marketplace')(page)
  await page.getByRole('tab', { name: tab, exact: true }).click()
}
/** The canvas fits itself once, as it opens, which may be before a card has grown to hold what the host answers: fitted again. */
const workflows = async (page: Page) => {
  await rail('workflows')(page)
  await expect(page.getByText('Every Monday at 9:00 AM')).toBeVisible()
  await settled(page)
  // It learns that a card has grown when it is next drawn, so the first click may still fit the smaller one.
  const fit = button(page, 'Zoom to fit')
  await fit.click()
  await fit.click()
}
/** Opens the message box over the artifact. */
const messageAbout = (page: Page) => page.getByRole('button', { name: /^Message about “Weekly pace report/ })
/** The artifact in Atlas's chat. Its page stays blank here: only Electron serves it. */
const artifact = async (page: Page) => {
  await chat('Atlas')(page)
  await page.locator('.artifact-card').click()
  await expect(messageAbout(page)).toBeVisible()
}
const settings = (title: string) => async (page: Page) => {
  await rail('settings')(page)
  await button(page, title).click()
}
/** *Summarize long chats* in the model panel of Pacer's chat, with `rows` of its menu picked one after the other. */
const compactionMenu = (...rows: string[]) => async (page: Page) => {
  await chat('Pacer')(page)
  await page.locator('.composer .thread-option').first().click()
  await page.locator('.model-picker-compaction').click()
  for (const row of rows) await page.locator('.menu-row', { hasText: row }).click()
}
/** The notch island, a window of its own, on one of its tabs. */
const island = (tab: string) => async (page: Page) => {
  await visit(page, undefined, 'island')
  await button(page, tab).click()
}
/** In a window that shows the whole of a page longer (or wider) than the usual one. */
const tall = (open: (page: Page) => Promise<void>, height: number, width = 1280) => async (page: Page) => {
  await page.setViewportSize({ width, height })
  await open(page)
}

export const screens: Record<string, (page: Page) => Promise<void>> = {
  'chat-group': async () => {},
  'chat-group-answering': chat('Release room'),
  'chat-asked-several': async (page) => {
    await chat('Relay')(page)
    await page.locator('.conversation-capsule', { hasText: 'What goes into 1.4' }).click()
    await expect(page.locator('.party-marks')).toBeVisible()
  },
  'chat-approval': chat('Pacer'),
  'chat-work': chat('Scout'),
  'chat-quote': chat('Relay'),
  'chat-notice': chat('Reviewer'),
  'chat-files': tall(chat('Atlas'), 2600),
  artifact,
  'artifact-message': async (page) => {
    await artifact(page)
    await messageAbout(page).click()
    await expect(button(page, 'Collapse')).toBeVisible()
  },
  'chat-cards': tall(chat('Quill'), 2600),
  'chat-working': chat('Pilot'),
  'chat-command-menu': async (page) => {
    await chat('Scout')(page)
    await page.locator('.composer .composer-input').fill('/')
    await expect(page.getByRole('listbox', { name: 'Commands' })).toBeVisible()
  },
  'chat-model-picker': async (page) => {
    await chat('Pacer')(page)
    await page.locator('.composer .thread-option').first().click()
    await expect(page.locator('.model-picker')).toBeVisible()
  },
  'compaction-menu': async (page) => {
    await compactionMenu()(page)
    await expect(page.locator('.menu-row', { hasText: 'Chat size' })).toBeVisible()
  },
  'compaction-idle-time': async (page) => {
    await compactionMenu('Idle time')(page)
    await expect(page.locator('.menu-row', { hasText: 'Custom time…' })).toBeVisible()
  },
  'compaction-idle-size': async (page) => {
    await compactionMenu('Chat size')(page)
    await expect(page.locator('.menu-row', { hasText: 'Custom size…' })).toBeVisible()
  },
  'compaction-idle-time-custom': async (page) => {
    await compactionMenu('Idle time', 'Custom time…')(page)
    await expect(page.locator('.dialog-field')).toBeVisible()
  },
  'chat-message-menu': async (page) => {
    await page.locator('.message.agent').last().click({ button: 'right' })
    await expect(page.getByRole('menu')).toBeVisible()
  },
  'chat-text-menu': async (page) => {
    await chat('Scout')(page)
    const field = page.locator('.composer .composer-input')
    await field.fill('Check the recieve queue')
    const { x, y } = (await field.boundingBox())!
    const can = { cut: true, copy: true, paste: true, select_all: true }
    await textMenu(page, { x: x + 90, y: y + 12, misspelled: 'recieve', suggestions: ['receive', 'relieve'], can })
    await expect(page.getByRole('menu')).toBeVisible()
  },
  'chat-conversation': async (page) => {
    await chat('Scout')(page)
    await page.locator('.transcript .conversation-capsule').first().click()
    await expect(page.locator('.details-panel')).toBeVisible()
  },
  'chat-find': async (page) => {
    await chat('Scout')(page)
    await menuCommand(page, { kind: 'find' })
    await page.getByRole('search').getByRole('textbox').fill('week')
    await expect(page.locator('.find-count')).toBeVisible()
  },
  'chat-call': async (page) => {
    await chat('Relay')(page)
    await button(page, 'Call').click()
    await expect(page.locator('.call-bar')).toBeVisible()
  },
  'chat-group-details': details,
  'panel-chooser': async (page) => {
    await chat('Scout')(page)
    await details(page)
  },
  'panel-details': panel('Details'),
  'panel-computer': panel('Computer'),
  'panel-library': panel('Library'),
  'panel-memory': panel('Memory'),
  'panel-settings': tall(panel('Settings'), 2200),
  'panel-browser': panel('Browser'),
  routine: async (page) => {
    await panel('Details')(page)
    await button(page, 'Set up a routine').click()
  },
  'memory-note': async (page) => {
    await panel('Memory')(page)
    await page.locator('.details-panel').getByText('projects/').click()
    await page.locator('.details-panel').getByText('Release steps').click()
  },
  'memory-new': async (page) => {
    await panel('Memory')(page)
    await button(page, 'New note').click()
  },
  'memory-yours': async (page) => {
    await panel('Memory', 'Quill')(page)
    await page.locator('.details-panel').getByRole('tab', { name: 'About you' }).click()
  },
  'memory-dreams': async (page) => {
    await panel('Memory', 'Quill')(page)
    await page.locator('.details-panel').getByRole('tab', { name: 'Dreams' }).click()
  },
  'roster-menu': async (page) => {
    await botRow(page, 'Relay').click({ button: 'right' })
    await expect(page.getByRole('menu')).toBeVisible()
  },
  search: async (page) => {
    await button(page, 'Search').click()
  },
  'new-bot': create('New bot'),
  'new-group': newGroup(),
  'new-group-picked': newGroup('Pacer', 'Tester'),
  'new-group-offline': newGroup('Builder'),
  'import-bots': create('Import bots…'),
  'edit-bot': botMenu('Quill', 'Edit Profile…'),
  'edit-group': botMenu('Ship room', 'Edit Profile…'),
  'bot-section': async (page) => {
    await botMenu('Relay', 'Move to section')(page)
    await menuItem(page, 'New section…').click()
  },
  'delete-bot': async (page) => {
    await botMenu('Relay', 'Delete')(page)
    await expect(page.getByText(/^Delete Relay/)).toBeVisible()
  },
  threads: rail('threads'),
  thread: async (page) => {
    await rail('threads')(page)
    await page.locator('[data-thread-row^="Add a weekly pace chart"]').first().click()
    await expect(page.locator('.thread-chat')).toBeVisible()
  },
  'task-words': async (page) => {
    await rail('threads')(page)
    await page.locator('[data-thread-row^="Draft the 1.4 release notes"]').first().click()
    await page.locator('.title-pill').click()
    await expect(page.getByTestId('task-later')).toBeVisible()
  },
  browser: async (page) => {
    await rail('threads')(page)
    await page.locator('[data-thread-row^="Fix the flaky sync test"]').first().click()
    await page.locator('[data-browser-capsule]').click()
    await expect(page.getByRole('button', { name: 'Take over', exact: true })).toBeEnabled()
  },
  'thread-plan': async (page) => {
    await rail('threads')(page)
    await page.locator('[data-thread-row^="Offline sync"]').first().click()
    await expect(page.locator('.plan-panel')).toBeVisible()
  },
  'thread-new': async (page) => {
    await rail('threads')(page)
    await button(page, 'New thread').click()
    await expect(page.locator('.new-thread')).toBeVisible()
  },
  'thread-folder': async (page) => {
    await rail('threads')(page)
    await button(page, 'New thread').click()
    await page.locator('.new-thread [title="Workspace"]').click()
    await menuItem(page, 'Browse other folders').click()
  },
  workflows,
  workflow: tall(workflows, 1200, 2700),
  computers: tall(rail('computers'), 1600),
  network: tall(rail('network'), 1400),
  'network-rule': async (page) => {
    await rail('network')(page)
    await button(page, 'Add rule').first().click()
  },
  'computer-ssh': async (page) => {
    await rail('computers')(page)
    await button(page, 'Add SSH computer').click()
  },
  marketplace: rail('marketplace'),
  'marketplace-logins': marketplace('Login profiles'),
  'marketplace-connectors': marketplace('Connectors'),
  'marketplace-skills': marketplace('Skills'),
  agent: async (page) => {
    await rail('marketplace')(page)
    await page.locator('.agent-card', { hasText: 'Claude Code' }).click()
  },
  connector: async (page) => {
    await marketplace('Connectors')(page)
    await page.locator('.market-page').getByText(/^Sentry/).click()
  },
  'connector-custom': async (page) => {
    await marketplace('Connectors')(page)
    await page.getByText('Custom connector', { exact: true }).click()
  },
  skill: async (page) => {
    await marketplace('Skills')(page)
    await page.locator('.market-page').getByText(/^frontend-design/).click()
  },
  'skill-new': async (page) => {
    await marketplace('Skills')(page)
    await page.getByText('Your own skill', { exact: true }).click()
  },
  installed: async (page) => {
    await rail('marketplace')(page)
    await page.locator('.market-installed').click()
  },
  credentials: async (page) => {
    await rail('marketplace')(page)
    await button(page, 'Credentials').click()
  },
  // The lowest window: four pages of the rail stand under More, one of them shown.
  'rail-more': async (page) => {
    await page.setViewportSize({ width: 1000, height: chatWindowMinHeight })
    const more = page.locator('.nav-rail').getByRole('button', { name: 'More', exact: true })
    const network = page.getByRole('menuitemradio', { name: 'Network', exact: true })
    await more.click()
    await network.click()
    await settled(page)
    await more.click()
    await expect(network).toBeChecked()
  },
  usage: rail('usage'),
  'usage-arrange': async (page) => {
    await rail('usage')(page)
    await button(page, 'Choose and arrange').first().click()
  },
  'settings-general': tall(settings('General'), 1700),
  'settings-voice': settings('Voice chat'),
  'settings-access': settings('Computer access'),
  'settings-updates': settings('Updates'),
  welcome: (page) => visit(page, 'welcome'),
  'computer-access': async (page) => {
    await visit(page, 'access')
    // It first asks before there is a host to answer, then every two seconds.
    await expect(button(page, 'Continue')).toBeVisible()
  },
  'no-host': (page) => visit(page, 'no-host'),
  pairing: async (page) => {
    await visit(page, undefined, 'pairing')
    // The demo says over the code that it pairs nothing, for a few seconds.
    await page.clock.runFor(5_000)
    await expect(page.locator('.demo-notice.shown')).toHaveCount(0)
  },
  'island-approval': (page) => visit(page, undefined, 'island'),
  'island-bots': island('Bots'),
  'island-message': island('Message a bot'),
  'island-usage': island('Usage'),
  'island-failed': async (page) => {
    await visit(page, undefined, 'island')
    await page.evaluate(() => dispatchEvent(new CustomEvent('turn-ended', { detail: 'failed' })))
    await expect(page.locator('.island[data-mode="failed"]')).toBeVisible()
  },
  'computer-offline': async (page) => {
    await visit(page, 'offline')
    // Past the time in which the app only tries again, saying nothing.
    await page.clock.runFor(60_000)
    await expect(page.locator('.computer-roster-heading', { hasText: 'Offline' })).toBeVisible()
    await chat('Harbor')(page)
  },
}
