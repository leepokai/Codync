import { useEffect } from 'react'
import { islandReply, islandTurnSteps, type IslandBot, type IslandPermission, type IslandSummary } from '@shared/island'
import { folderName, isGroup, isWorking, type Bot } from '@shared/models'
import { outsideStatus, rosterLine, summaryLine } from '@shared/work'
import { parseRef, refKey } from '../lib/bot-ref'
import { messagePreview } from '../lib/message-preview'
import { useModels } from '../lib/observable'
import type { AppModel, RosterItem } from '../store/app-model'
import type { BotStore } from '../store/bot-store'
import { networkTitle, permissionHeadline, permissionOptionLabel, sortedOptions } from './chat/requests'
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
      publishIslandSummary(app)
    }, 150)
  })
}

export function publishIslandSummary(app: AppModel) {
  const summary = islandSummary(app)
  const json = JSON.stringify(summary)
  if (json === sent) return
  window.codync.island.setSummary(summary)
  sent = json
  const emitted = new Set(summary.bots.map(({ ref }) => ref))
  for (const [computerId, store] of app.stores) {
    store.acknowledgeOmittedCompletionRetractions((botId) => emitted.has(refKey({ computerId, botId })))
  }
  for (const { ref, completions, removedCompletionIds, hiddenCompletionIds, directFailures, removedDirectFailureIds, roomFailures } of summary.bots) {
    if (!completions?.length && !removedCompletionIds?.length && !hiddenCompletionIds?.length && !directFailures?.length
      && !removedDirectFailureIds?.length && !roomFailures?.length) continue
    const bot = parseRef(ref)
    const store = bot && app.store(bot.computerId)
    if (!store) continue
    for (const reply of completions ?? []) store.publishCompletion(bot.botId, reply.id)
    for (const id of removedCompletionIds ?? []) store.consumeCompletion(bot.botId, id)
    for (const id of hiddenCompletionIds ?? []) store.consumeCompletion(bot.botId, id)
    for (const failure of directFailures ?? []) store.consumeDirectFailure(bot.botId, failure.id)
    for (const id of removedDirectFailureIds ?? []) store.consumeRemovedDirectFailure(bot.botId, id)
    for (const failure of roomFailures ?? []) store.consumeRoomFailure(bot.botId, failure.id)
  }
}

function islandSummary(app: AppModel): IslandSummary {
  const many = app.computers.length > 1
  const roster = app.roster
  return {
    mirrorEpochs: Object.fromEntries([...app.stores].map(([id, store]) => [id, store.syncEpoch])),
    roomRefs: roster.filter((i) => isGroup(i.bot)).map((i) => refKey(i.ref)),
    bots: roster
      .filter((i) => !isGroup(i.bot))
      .map((i) => islandBot(i.store, i.bot, refKey(i.ref), many ? `${i.bot.name} · ${i.computer.name}` : i.bot.name)),
    permissions: [...roster, ...app.conversations].flatMap(pendingCards),
    usage: app.local?.usage.providers ?? [],
  }
}

function islandBot(store: BotStore, bot: Bot, ref: string, name: string): IslandBot {
  const entries = store.allEntries(bot.id)
  const workingEntries = isWorking(bot) && bot.workingChat && bot.workingChat !== bot.id ? store.allEntries(bot.workingChat) : entries
  const { chat, away, awayRev, failure, staleAwayPreview } = store.islandTurn(bot.id)
  const directFailures = store.directFailuresFor(bot.id).map(({ id, rev, data }) => ({ id, rev, text: data.text ?? '' }))
  const roomFailures = store.roomFailuresFor(bot.id).map(({ id, rev, botId, data }) =>
    ({ id, rev, text: data.text ?? '', roomRef: refKey({ computerId: store.computer.id, botId }) }))
  const completions = store.completionIdsFor(bot)?.flatMap((id) => {
    const entry = store.completionEntry(bot.id, id)
    const reply = entry && islandReply([entry], messagePreview)
    return reply ? [reply] : []
  })
  const removedCompletionIds = store.retractedCompletionIdsFor(bot.id, 'removed')
  const hiddenCompletionIds = store.retractedCompletionIdsFor(bot.id, 'hidden')
  const removedDirectFailureIds = store.removedDirectFailureIdsFor(bot.id)
  const folder = folderName(bot, trNow)
  return {
    ref,
    name,
    shape: bot.avatarShape,
    customIcon: bot.customIcon,
    color: bot.avatarColor,
    status: outsideStatus(bot),
    chat,
    rosterChat: bot.status !== chat ? bot.status : undefined,
    away,
    awayRev,
    staleAwayPreview: staleAwayPreview && !rosterLine(bot, trNow) ? staleAwayPreview : undefined,
    completions,
    removedCompletionIds: removedCompletionIds.length ? removedCompletionIds : undefined,
    hiddenCompletionIds: hiddenCompletionIds.length ? hiddenCompletionIds : undefined,
    bufferedHideCompletionGroups: hiddenCompletionIds.length ? store.bufferedHideCompletionGroupsFor(bot.id) : undefined,
    reply: bot.completionReplyId === undefined ? islandReply(entries, messagePreview) : undefined,
    legacyStreamRev: bot.completionReplyId === undefined ? store.replayedThrough : undefined,
    backend: store.backendName(bot.backend),
    folder,
    detail: summaryLine(bot, trNow) ?? folder,
    steps: islandTurnSteps(bot, entries, workingEntries, STEPS, (data) => toolTitle(data, trNow) ?? (data.title || trNow('Use a tool'))),
    error: failure?.data.text || null,
    errorId: failure?.id ?? null,
    errorRev: failure?.rev,
    directFailures,
    removedDirectFailureIds: removedDirectFailureIds.length ? removedDirectFailureIds : undefined,
    roomFailures,
  }
}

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
        headline: e.data.decision ? trNow('Asks you to choose') : permissionHeadline(e.data.toolKind, trNow),
        title: e.data.decision ? (e.data.question ?? '') : (networkTitle(e.data, trNow) ?? toolTitle(e.data, trNow) ?? e.data.title ?? ''),
        options: e.data.decision
          ? (e.data.choices ?? []).map((c) => ({ id: c, label: c, kind: 'choice' }))
          : sortedOptions(e.data.options ?? []).map((o) => ({ id: o.optionId, label: permissionOptionLabel(o, trNow), kind: o.kind })),
        answering: store.answering.get(e.id) ?? null,
      }
    })
}
