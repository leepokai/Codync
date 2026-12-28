import { useEffect } from 'react'
import type { IslandBot, IslandPermission, IslandSummary } from '@shared/island'
import { folderName, isGroup, isWorking, type Bot, type Entry } from '@shared/models'
import { outsideStatus } from '@shared/work'
import { useModels } from '../lib/observable'
import { refKey } from '../lib/bot-ref'
import type { AppModel, RosterItem } from '../store/app-model'
import type { BotStore } from '../store/bot-store'
import { botDetail } from './tray-summary'
import { permissionHeadline, sortedOptions } from './chat/PermissionCard'
import { decisionChoice, decisionQuestion, networkTitle, permissionOptionLabel, saysMore } from './chat/requests'
import { toolTitle } from './chat/tool-labels'
import { trNow } from '../lib/tr-now.ts'

/** Tool calls in the island's ticker. */
const STEPS = 3

let sent = ''
let pending: ReturnType<typeof setTimeout> | null = null

/**
 * Sends the notch island what it shows when the stores change: at most every 150 ms while
 * replies stream (reading the stores when it fires), and only when that changed.
 */
export function useIslandSummary(app: AppModel) {
  useModels([...app.stores.values()])
  useEffect(() => {
    if (pending) return
    pending = setTimeout(() => {
      pending = null
      const summary = islandSummary(app)
      const json = JSON.stringify(summary)
      if (json === sent) return
      sent = json
      window.codync.island.setSummary(summary)
    }, 150)
  })
}

/** What the island shows of `app`'s bots, approvals and limits, in the app's language. */
export function islandSummary(app: AppModel): IslandSummary {
  const many = app.computers.length > 1
  return {
    bots: app.roster
      .filter((i) => !isGroup(i.bot))
      .map((i) => islandBot(i.store, i.bot, refKey(i.ref), many ? `${i.bot.name} · ${i.computer.name}` : i.bot.name)),
    permissions: [...app.roster, ...app.conversations].flatMap(pendingCards),
    usage: app.local?.usage.providers ?? [],
  }
}

function islandBot(store: BotStore, bot: Bot, ref: string, name: string): IslandBot {
  const entries = store.allEntries(bot.id)
  return {
    ref,
    name,
    shape: bot.avatarShape,
    customIcon: bot.customIcon,
    color: bot.avatarColor,
    status: outsideStatus(bot),
    chat: bot.status,
    backend: store.backendName(bot.backend),
    folder: folderName(bot, trNow),
    detail: botDetail(bot),
    startedAt: bot.startedAt ?? null,
    reply: bot.lastMessage && !bot.lastMine ? { text: bot.lastMessage, at: bot.lastAt } : null,
    steps: isWorking(bot)
      ? entries.filter((e) => e.kind === 'tool').slice(-STEPS).map((e) => ({ title: toolTitle(e.data, trNow) ?? (e.data.title || trNow('Use a tool')), kind: e.data.toolKind ?? 'other' }))
      : [],
    error: bot.status === 'failed' ? (lastError(entries) ?? null) : null,
  }
}

/** The text of the conversation's last error notice. */
const lastError = (entries: Entry[]) => entries.findLast((e) => e.kind === 'notice' && e.data.style === 'error')?.data.text

// ponytail: more choices than this don't fit the island; they're answered in the chat.
const ISLAND_CHOICES = 4

/** A conversation's unanswered approval cards and short choice cards; in a group, the member that asks. */
function pendingCards({ ref, bot, store }: RosterItem): IslandPermission[] {
  return store
    .allEntries(bot.id)
    .filter((e) => {
      if (e.data.status !== 'pending') return false
      const choices = e.data.decision ? (e.data.choices?.length ?? 0) : 0
      return e.kind === 'permission' || (choices > 0 && choices <= ISLAND_CHOICES)
    })
    .map((e) => {
      const author = (e.data.author ? store.bots.get(e.data.author) : undefined) ?? bot
      return {
        ref: refKey(ref),
        entryId: e.id,
        bot: { customIcon: author.customIcon, name: author.name, shape: author.avatarShape, color: author.avatarColor, backend: store.backendName(author.backend) },
        headline: e.data.decision ? trNow('Asks you to choose') : permissionHeadline(e.data.toolKind),
        title: e.data.decision ? decisionQuestion(e.data, trNow) : (networkTitle(e.data, trNow) ?? toolTitle(e.data, trNow) ?? e.data.title ?? ''),
        more: e.kind === 'permission' && saysMore(e.data),
        options: e.data.decision
          ? (e.data.choices ?? []).map((c) => ({ id: c, label: decisionChoice(e.data, c, trNow), kind: 'choice' }))
          : sortedOptions(e.data.options ?? []).map((o) => ({ id: o.optionId, label: permissionOptionLabel(o, trNow), kind: o.kind })),
        answering: store.answering.get(e.id) ?? null,
      }
    })
}
