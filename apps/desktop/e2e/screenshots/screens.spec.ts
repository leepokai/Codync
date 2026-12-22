import { picture, test } from './demo.ts'

const rail = (page: import('@playwright/test').Page, id: string) => page.locator(`.nav-rail-entry[data-page="${id}"]`).click()
const chat = (page: import('@playwright/test').Page, name: string) => page.locator('.bot-row', { hasText: name }).first().click()

for (const id of ['threads', 'computers', 'network', 'extensions', 'usage', 'settings']) {
  test(id, async ({ page }) => {
    await rail(page, id)
    await picture(page, `page-${id}`)
  })
}
for (const name of ['Pacer', 'Relay', 'Reviewer', 'Scout', 'Harbor', 'Tester']) {
  test(name, async ({ page }) => {
    await chat(page, name)
    await picture(page, `chat-${name}`)
  })
}
