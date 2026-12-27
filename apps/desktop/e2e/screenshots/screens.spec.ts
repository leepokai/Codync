import { picture, test } from './demo.ts'
import { screens } from './screens.ts'

for (const [name, open] of Object.entries(screens)) {
  test(name, async ({ page }) => {
    await open(page)
    await picture(page, name)
  })
}
