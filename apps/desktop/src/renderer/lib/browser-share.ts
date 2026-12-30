import type { BotStore } from '../store/bot-store'

/** Never consult the frame or send the unredacted URL to a host, even to validate it. */
export function shareAddress(raw: string): string | null {
  const url = URL.parse(raw)
  if (!url || !['https:', 'http:'].includes(url.protocol) || url.username || url.password) return null
  url.search = ''
  url.hash = ''
  return url.href.length <= 8192 ? url.href : null
}

export function recipients(stores: BotStore[]) {
  return stores.flatMap((store) => {
    if (store.shownConnection.kind !== 'online' || !store.browser?.shareAddress || store.browser.setup.state !== 'ready') return []
    return [...store.bots.values()].flatMap((bot) => {
      if (!bot.browser) return []
      const chat = { store, id: bot.id, name: [store.hostName, bot.name].join(' · ') }
      return [chat, ...bot.work.flatMap((item) => item.thread && (item.status === 'working' || item.status === 'needsYou')
        ? [{ store, id: item.thread, name: [chat.name, item.title].join(' · ') }]
        : [])]
    })
  })
}
