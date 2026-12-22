import { expect, type Page } from '@playwright/test'
import { picture, test } from './demo.ts'

// The main screens, each opened from the window as it starts: the Ship room's chat. One line a screen: how a person
// gets there, ending at something only that screen shows. A new page, panel or dialog of the app gets its line here
// (docs/guides/ui-screenshots.md#adding-a-screen).

const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true })
const rail = (id: string) => (page: Page) => page.locator(`.nav-rail-entry[data-page="${id}"]`).click()
const chat = (name: string) => (page: Page) => page.locator('.bot-row', { hasText: name }).first().click()
/** One view of the panel beside Scout's chat. */
const panel = (view: string) => async (page: Page) => {
  await chat('Scout')(page)
  await button(page, 'Conversation details').click()
  await page.locator('.details-panel').getByRole('button', { name: view }).first().click()
}
const settings = (title: string) => async (page: Page) => {
  await rail('settings')(page)
  await button(page, title).click()
}
/** A page longer than the window is drawn whole. */
const tall = (open: (page: Page) => Promise<void>, height: number) => async (page: Page) => {
  await page.setViewportSize({ width: 1280, height })
  await open(page)
}

const screens: Record<string, (page: Page) => Promise<void>> = {
  'chat-group': async () => {},
  'chat-approval': chat('Pacer'),
  'chat-work': chat('Scout'),
  'chat-quote': chat('Relay'),
  'chat-notice': chat('Reviewer'),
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
  'delete-bot': async (page) => {
    await page.locator('.bot-row', { hasText: 'Relay' }).click({ button: 'right' })
    await page.getByRole('menuitem', { name: 'Delete', exact: true }).click()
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
  workflows: rail('workflows'),
  computers: tall(rail('computers'), 1600),
  network: tall(rail('network'), 1400),
  extensions: rail('extensions'),
  usage: rail('usage'),
  'settings-general': tall(settings('General'), 1700),
  'settings-voice': settings('Voice chat'),
  'settings-access': settings('Computer access'),
  'settings-updates': settings('Updates'),
}

for (const [name, open] of Object.entries(screens)) {
  test(name, async ({ page }) => {
    await open(page)
    await picture(page, name)
  })
}
