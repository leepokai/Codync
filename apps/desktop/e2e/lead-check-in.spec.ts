import { expect, test } from '@playwright/test'
import { localBots } from './app-model.ts'
import { api, attach, hostStore } from './sandbox.ts'

// `npm run dev` pauses it at every start (tools/lead-check-in.mjs): tools/dev.test.mjs runs that on a stand-in host, and
// this checks what the real one made of it, and that it still keeps the routine's id where the pause looks for it.
test("the sandbox's lead bot has its own Check in paused", async () => {
  const { browser, page } = await attach()
  try {
    await expect.poll(async () => {
      const lead = (await localBots(page)).find((bot) => bot.lead)
      if (!lead) return 'no lead bot yet'
      const { routines } = await api<{ routines: { id: string; enabled: boolean }[] }>(page, 'routines', { botId: lead.id })
      const kept = hostStore((db) => db.prepare("SELECT v FROM kv WHERE k = 'lead.checkIn'").get())
      return routines.find((routine) => routine.id === kept?.v)?.enabled
    }, { timeout: 45_000 }).toBe(false)
  } finally {
    await browser.close()
  }
})
