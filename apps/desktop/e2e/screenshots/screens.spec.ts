import { expect, type Page } from '@playwright/test'
import { menuCommand, picture, settled, test, visit } from './demo.ts'

// The main screens, each opened from the window as it starts: the Ship room's chat. One line a screen: how a person
// gets there, ending at something only that screen shows. A new page, panel or dialog of the app gets its line here
// (docs/guides/ui-screenshots.md#adding-a-screen).

const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true })
const rail = (id: string) => (page: Page) => page.locator(`.nav-rail-entry[data-page="${id}"]`).click()
const chat = (name: string) => (page: Page) => page.locator('.bot-row', { hasText: name }).first().click()
/** One view of the panel beside a chat. */
const panel = (view: string, of = 'Scout') => async (page: Page) => {
  await chat(of)(page)
  await button(page, 'Conversation details').click()
  await page.locator('.details-panel').getByRole('button', { name: view }).first().click()
}
/** An item of a bot's right-click menu. */
const botMenu = (name: string, item: string) => async (page: Page) => {
  await page.locator('.bot-row', { hasText: name }).first().click({ button: 'right' })
  await page.getByRole('menuitem', { name: item, exact: true }).click()
}
/** One tab of the Extensions page. */
const extensions = (tab: string) => async (page: Page) => {
  await rail('extensions')(page)
  await page.getByRole('tab', { name: tab, exact: true }).click()
}
const settings = (title: string) => async (page: Page) => {
  await rail('settings')(page)
  await button(page, title).click()
}
/** In a window that shows the whole of a page longer (or wider) than the usual one. */
const tall = (open: (page: Page) => Promise<void>, height: number, width = 1280) => async (page: Page) => {
  await page.setViewportSize({ width, height })
  await open(page)
}

const screens: Record<string, (page: Page) => Promise<void>> = {
  'chat-group': async () => {},
  'chat-approval': chat('Pacer'),
  'chat-work': chat('Scout'),
  'chat-quote': chat('Relay'),
  'chat-notice': chat('Reviewer'),
  'chat-files': tall(chat('Atlas'), 2600),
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
  'chat-full-conversation': async (page) => {
    await chat('Scout')(page)
    await button(page, 'Full conversation').click()
  },
  'chat-message-menu': async (page) => {
    await page.locator('.message.agent').first().click({ button: 'right' })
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
  'chat-group-details': async (page) => {
    await button(page, 'Conversation details').click()
    await expect(page.locator('.details-panel')).toBeVisible()
  },
  'panel-chooser': async (page) => {
    await chat('Scout')(page)
    await button(page, 'Conversation details').click()
    await expect(page.locator('.details-panel')).toBeVisible()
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
    await page.locator('.bot-row', { hasText: 'Relay' }).click({ button: 'right' })
    await expect(page.getByRole('menu')).toBeVisible()
  },
  search: async (page) => {
    await button(page, 'Search').click()
  },
  'new-bot': async (page) => {
    await button(page, 'New').click()
    await page.getByRole('menuitem', { name: 'New bot', exact: true }).click()
  },
  'new-group': async (page) => {
    await button(page, 'New').click()
    await page.getByRole('menuitem', { name: 'New group chat', exact: true }).click()
  },
  'import-bots': async (page) => {
    await button(page, 'New').click()
    await page.getByRole('menuitem', { name: 'Import bots…', exact: true }).click()
  },
  'edit-bot': botMenu('Quill', 'Edit Profile…'),
  'edit-group': botMenu('Ship room', 'Edit Profile…'),
  'bot-section': async (page) => {
    await page.locator('.bot-row', { hasText: 'Relay' }).first().click({ button: 'right' })
    await page.getByRole('menuitem', { name: 'Move to section', exact: true }).click()
    await page.getByRole('menuitem', { name: 'New section…', exact: true }).click()
  },
  'delete-bot': async (page) => {
    await botMenu('Relay', 'Delete')(page)
    await expect(page.getByText('Delete Relay?')).toBeVisible()
  },
  threads: rail('threads'),
  thread: async (page) => {
    await rail('threads')(page)
    await page.locator('[data-thread-row="Add a weekly pace chart"]').first().click()
    await expect(page.locator('.thread-chat')).toBeVisible()
  },
  'thread-plan': async (page) => {
    await rail('threads')(page)
    await page.locator('[data-thread-row="Offline sync"]').first().click()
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
    await page.getByRole('menuitem', { name: 'Browse other folders', exact: true }).click()
  },
  workflows: rail('workflows'),
  workflow: tall(async (page) => {
    await rail('workflows')(page)
    // The canvas fits itself once, as it opens, which may be before a card has grown to hold what the host answers.
    await expect(page.getByText('Every Monday at 9:00 AM')).toBeVisible()
    await settled(page)
    await button(page, 'Zoom to fit').click()
  }, 1200, 2700),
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
  extensions: rail('extensions'),
  'extensions-logins': extensions('Login profiles'),
  'extensions-connectors': extensions('Connectors'),
  'extensions-skills': extensions('Skills'),
  agent: async (page) => {
    await rail('extensions')(page)
    await page.locator('.agent-card', { hasText: 'Claude Code' }).click()
  },
  connector: async (page) => {
    await extensions('Connectors')(page)
    await page.locator('.market-page').getByText('Sentry', { exact: true }).click()
  },
  'connector-custom': async (page) => {
    await extensions('Connectors')(page)
    await page.getByText('Custom connector', { exact: true }).click()
  },
  skill: async (page) => {
    await extensions('Skills')(page)
    await page.locator('.market-page').getByText('frontend-design', { exact: true }).click()
  },
  'skill-new': async (page) => {
    await extensions('Skills')(page)
    await page.getByText('Your own skill', { exact: true }).click()
  },
  installed: async (page) => {
    await rail('extensions')(page)
    await page.locator('.market-installed').click()
  },
  credentials: async (page) => {
    await rail('extensions')(page)
    await button(page, 'Credentials').click()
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
  'computer-access': (page) => visit(page, 'access'),
  'no-host': (page) => visit(page, 'no-host'),
}

for (const [name, open] of Object.entries(screens)) {
  test(name, async ({ page }) => {
    await open(page)
    await picture(page, name)
  })
}
