import {
  FINISHED_MS, focusOf, inTurn, isActive, islandFrame, islandMode, islandRect, nextTurnStates, othersOf, stopsDictation, transitions,
  type BotTurnState, type IslandBot, type IslandNotice, type IslandPermission, type IslandScreen, type IslandSummary, type IslandTab,
} from '@shared/island'
import { VOICE_SHORTCUT_KEYS, type VoiceKey, type VoiceShortcut } from '@shared/voice-shortcut'
import { parseRef } from '../../lib/bot-ref'
import { Observable } from '../../lib/observable'
import { pref, prefs } from '../../lib/prefs'
import { Dictation } from '../chat/dictation'
import { dictationPlatform } from '../chat/dictation-platform'

/** The bare notch peeks at once and opens after a rest; the compact island opens sooner. */
const OPEN_FROM_PEEK_MS = 650
const OPEN_FROM_COMPACT_MS = 200
const UNPEEK_MS = 600
/** Opened by hover, it folds soon after the pointer leaves; opened by a click, after a countdown. */
const LEAVE_MS = 800
export const PINNED_LEAVE_MS = 10_000
/** Set once the voice input shortcut has been used; until then the message field shows how. */
const voiceShortcutUsed = pref('islandVoiceShortcutUsed', false)

type QueuedNotice = { notice: IslandNotice; expiresAt?: number }

/** The island window's state: the chat window's summary, the pointer, the header's tab and what was put off. */
export class IslandModel extends Observable {
  summary: IslandSummary = { bots: [], permissions: [], usage: [] }
  screen: IslandScreen = { notch: null }
  open = false
  tab: IslandTab = 'auto'
  /** Counting down to fold after the pointer left a pinned island. */
  closing = false
  /** The bot the message field writes to. */
  messageRef: string | null = null
  /** The message field's text. */
  draft = ''
  /** Talking into the message field (the field's mic, or the voice input shortcut). */
  readonly dictation = new Dictation((change) => this.update(() => (this.draft = change(this.draft))), dictationPlatform())
  /** The voice input shortcut, as Settings → General has it. */
  shortcut: VoiceShortcut = 'off'
  /** The shape grew on its last change: open with a spring, close without one. */
  growing = true
  private peek = false
  private pinned = false
  private hovering = false
  private deferred = new Set<string>()
  private activeNotice: QueuedNotice | undefined
  private pendingNotices: QueuedNotice[] = []
  private turnStates: Map<string, BotTurnState> | null = null
  private hoverTimer: ReturnType<typeof setTimeout> | undefined
  private noticeTimer: ReturnType<typeof setTimeout> | undefined
  private shape = { width: 0, height: 0 }
  private keys = false
  /** The window took the keyboard for the message field; it keeps it until the island closes. */
  private keyboard = false

  start() {
    const island = window.codync.island
    island.onSummary((s) => this.apply(s))
    island.onScreen((s) => this.update(() => (this.screen = s)))
    island.onHover((inside) => this.hover(inside))
    island.onKey((answer) => this.answerByKey(answer))
    island.onVoiceKey((key) => this.voiceKey(key))
    window.addEventListener('blur', () => {
      if (this.tab === 'message') this.close()
    })
    // Linux shapes the window to the island (main/island.ts): the pointer entering the window is the hover.
    if (window.codync.platform === 'linux') {
      document.documentElement.addEventListener('mouseenter', () => this.hover(true))
      document.documentElement.addEventListener('mouseleave', () => this.hover(false))
    }
    void island.state().then(({ screen, summary }) => {
      this.screen = screen
      this.apply(summary)
    })
  }

  get mode() {
    return islandMode(this.summary, { open: this.open, peek: this.peek, tab: this.tab, deferred: this.deferred, notice: this.notice })
  }

  get frame() {
    return islandFrame(this.mode, this.screen)
  }

  /** The approval to answer now: the first not put off, else the first. */
  get permission(): IslandPermission | null {
    const cards = this.summary.permissions
    return cards.find((p) => !this.deferred.has(p.entryId)) ?? cards[0] ?? null
  }

  get focus() {
    return focusOf(this.summary.bots)
  }

  /** The bots beside the big slot: pills (overview), the mini column and the compact cluster. */
  others(limit: number) {
    return othersOf(this.summary.bots, this.focus, limit)
  }

  get activeCount() {
    return this.summary.bots.filter(isActive).length
  }

  get notice(): IslandNotice | null {
    return this.activeNotice?.notice ?? null
  }

  bot(ref: string | null) {
    return this.summary.bots.find((b) => b.ref === ref) ?? null
  }

  get noticeBot(): IslandBot | null {
    return this.bot(this.notice?.ref ?? null)
  }

  get messageBot(): IslandBot | null {
    return this.bot(this.messageRef) ?? this.focus
  }

  /** How to talk from any app, under the message field until the shortcut is first used. */
  get voiceTip() {
    const key = VOICE_SHORTCUT_KEYS[this.shortcut]
    if (!key || voiceShortcutUsed.get()) return null
    return prefs.voiceShortcutTap.get() === 'stop'
      ? `Tip: double-tap ${key} to talk from any app, then tap it once to stop.`
      : `Tip: double-tap ${key} to talk from any app, then tap it once to send.`
  }

  /** A click on the closed island opens it and keeps it open. */
  openNow() {
    this.update(() => {
      this.open = true
      this.pinned = true
      this.peek = false
    })
    this.foldWhenAway()
  }

  /** The header's tabs. Bots puts the approvals on screen off until another arrives. */
  setTab(tab: IslandTab) {
    if (stopsDictation(this.tab, tab, this.dictation.busy)) this.dictation.finish()
    this.update(() => {
      if (tab === 'bots') for (const p of this.summary.permissions) this.deferred.add(p.entryId)
      if (tab === 'message' && !this.messageRef) this.messageRef = this.focus?.ref ?? null
      this.tab = tab
      this.open = true
      this.pinned = true
    })
    // Only the message field takes the keyboard. It goes back when the island closes, not on the
    // next tab: giving it back blinks the window on macOS.
    if (tab === 'message') {
      this.keyboard = true
      window.codync.island.setFocusable(true)
      this.readShortcut()
    }
    this.foldWhenAway()
  }

  /** The message field's bot chip steps through the bots. */
  nextMessageBot() {
    const bots = this.summary.bots
    if (!bots.length) return
    const at = bots.findIndex((b) => b.ref === this.messageBot?.ref)
    this.update(() => (this.messageRef = bots[(at + 1) % bots.length]!.ref))
  }

  /** From the message field: re-renders now so an IME's composition survives (#761). */
  setDraft(text: string) {
    this.update(() => (this.draft = text), 'now')
  }

  /** The message field lost an IME composition to a stale re-render: the failure event of #761. */
  compositionReset() {
    window.codync.island.track({ event: 'island_composition_reset' })
  }

  send() {
    const bot = this.messageBot
    if (!bot || !this.draft.trim()) return
    // Sent once the words still on their way are in the field, with what was typed.
    if (this.dictation.busy) return this.dictation.finish(() => this.send())
    window.codync.island.send(bot.ref, this.draft)
    this.close()
  }

  respond(card: IslandPermission, optionId: string) {
    window.codync.island.respond(card.ref, card.entryId, optionId)
    if (this.open) this.close()
  }

  openBot(ref: string) {
    window.codync.island.openBot(ref)
    this.dismissNotice()
    this.close()
  }

  newBot() {
    window.codync.island.newBot()
    this.close()
  }

  openApp() {
    window.codync.island.openApp()
    this.close()
  }

  openNotice(notice: IslandNotice) {
    if (this.notice === notice && this.available(notice)) this.openBot(notice.roomRef ?? notice.ref)
  }

  dismissNotice(notice = this.notice) {
    if (notice !== this.notice) return
    this.update(() => this.showNextNotice())
  }

  private available(notice: IslandNotice) {
    const bot = this.bot(notice.ref)
    if (!bot) return false
    if (notice.replyId !== undefined && bot.hiddenCompletionIds?.includes(notice.replyId)) return false
    if (this.completionRemoved(notice) || this.directFailureRemoved(notice)) return false
    if (notice.roomRef) return this.summary.roomRefs?.includes(notice.roomRef) ?? bot.roomFailures?.some((failure) => failure.roomRef === notice.roomRef) ?? false
    return notice.kind === 'finished' || notice.entryId != null || !inTurn(bot.chat)
  }

  private completionRemoved(notice: IslandNotice) {
    return notice.replyId !== undefined && this.bot(notice.ref)?.removedCompletionIds?.includes(notice.replyId)
  }

  private directFailureRemoved(notice: IslandNotice) {
    return notice.entryId !== undefined && this.bot(notice.ref)?.removedDirectFailureIds?.includes(notice.entryId)
  }

  close() {
    clearTimeout(this.hoverTimer)
    this.dictation.cancel()
    this.update(() => {
      this.draft = ''
      this.open = false
      this.pinned = false
      this.peek = false
      this.closing = false
      this.tab = 'auto'
    })
    if (this.keyboard) window.codync.island.setFocusable(false)
    this.keyboard = false
  }

  /** A double tap opens the message field and listens; the next tap sends what was said once the last words are in, or only stops. */
  private voiceKey(key: VoiceKey) {
    if (!this.dictation.shortcutKey(key, () => this.send())) return
    voiceShortcutUsed.set(true)
    this.setTab('message')
    if (this.messageBot) this.dictation.start(this.draft, true)
  }

  private readShortcut() {
    void window.codync.speech.shortcut().then((shortcut) => this.update(() => (this.shortcut = shortcut)))
  }

  private answerByKey(answer: 'allow' | 'deny') {
    const card = this.mode === 'approval' ? this.permission : null
    const option = card?.options.find((o) => o.kind === (answer === 'allow' ? 'allow_once' : 'reject_once'))
    if (card && option && card.answering === null) this.respond(card, option.id)
  }

  private apply(summary: IslandSummary) {
    const reset = new Set<string>()
    for (const [id, epoch] of Object.entries(summary.mirrorEpochs ?? {})) {
      const previous = this.summary.mirrorEpochs?.[id]
      if (previous !== undefined && previous !== epoch) reset.add(id)
    }
    const fromReset = (ref: string) => reset.size > 0 && reset.has(parseRef(ref)?.computerId ?? '')
    const before = this.turnStates
    if (before && reset.size) {
      for (const ref of before.keys()) if (fromReset(ref)) before.delete(ref)
    }
    const changes = before ? transitions(before, summary.bots) : []
    this.turnStates = nextTurnStates(before, summary.bots)
    this.update(() => {
      this.summary = summary
      // Answered and expired cards leave the put-off set.
      for (const id of this.deferred) if (!summary.permissions.some((p) => p.entryId === id)) this.deferred.delete(id)
      const now = Date.now()
      const incoming: QueuedNotice[] = changes.reverse().filter((notice) => this.available(notice))
        .map((notice) => ({ notice, expiresAt: notice.kind === 'finished' ? now + FINISHED_MS : undefined }))
      const discardedHideGroups = new Set<string[]>()
      const stillAvailable = ({ notice, expiresAt }: QueuedNotice, queued: boolean) => {
        if (fromReset(notice.ref)) return false
        if (expiresAt !== undefined && expiresAt <= now) {
          if (queued) window.codync.island.track({ event: 'island_queued_reply_expired' })
          return false
        }
        if (this.completionRemoved(notice)) {
          window.codync.island.track({ event: 'island_removed_completion_discarded' })
          return false
        }
        if (this.directFailureRemoved(notice)) {
          window.codync.island.track({ event: 'island_removed_direct_failure_discarded' })
          return false
        }
        const available = this.available(notice)
        const { replyId } = notice
        if (!available && replyId !== undefined) {
          const group = this.bot(notice.ref)?.bufferedHideCompletionGroups?.find((ids) => ids.includes(replyId))
          if (group) discardedHideGroups.add(group)
        }
        return available
      }
      const active = this.activeNotice && stillAvailable(this.activeNotice, false) ? this.activeNotice : undefined
      const pending = this.pendingNotices.filter((item) => stillAvailable(item, true))
      discardedHideGroups.forEach(() => window.codync.island.track({ event: 'island_buffered_hide_completion_discarded' }))
      if (incoming.length && active && (active.notice.kind === 'finished' || active.notice.roomRef || active.notice.entryId)) {
        pending.unshift(active)
      }
      this.pendingNotices = [...incoming, ...pending]
      if (incoming.length || !active) this.showNextNotice()
      if (before && !reset.size) this.reportStaleAwayPreview(before)
    })
  }

  private reportStaleAwayPreview(before: ReadonlyMap<string, BotTurnState>) {
    // The old Island replaced even an open banner with the last status-only completion in the summary.
    const bot = this.summary.bots.findLast(({ ref, rosterChat, chat }) => {
      const previous = before.get(ref)
      const status = rosterChat ?? chat
      return (status === 'idle' || status === 'failed') && inTurn(previous?.rosterChat ?? previous?.chat ?? null)
    })
    const stale = bot?.staleAwayPreview
    if (!bot || !stale || stale.fromRev !== before.get(bot.ref)?.awayRev || Date.now() >= stale.expiresAt) return
    const notice = { kind: 'finished', ref: bot.ref } as const
    if (islandMode(this.summary, { open: this.open, peek: this.peek, tab: this.tab, deferred: this.deferred, notice }) === 'finished') {
      window.codync.island.track({ event: 'island_stale_away_reply_blocked' })
    }
  }

  private showNextNotice() {
    clearTimeout(this.noticeTimer)
    const now = Date.now()
    let next = this.pendingNotices.shift()
    while (next?.expiresAt !== undefined && next.expiresAt <= now) {
      window.codync.island.track({ event: 'island_queued_reply_expired' })
      next = this.pendingNotices.shift()
    }
    this.activeNotice = next
    if (next?.expiresAt !== undefined) {
      const { notice, expiresAt } = next
      this.noticeTimer = setTimeout(() => this.dismissNotice(notice), expiresAt - now)
    }
  }

  private hover(inside: boolean) {
    this.hovering = inside
    clearTimeout(this.hoverTimer)
    const mode = this.mode
    if (inside) {
      if (this.closing) this.update(() => (this.closing = false))
      if (mode === 'hidden') {
        this.update(() => (this.peek = true))
        this.hoverTimer = setTimeout(() => this.openByHover(), OPEN_FROM_PEEK_MS)
      } else if (mode === 'peek' || mode === 'compact') {
        this.hoverTimer = setTimeout(() => this.openByHover(), OPEN_FROM_COMPACT_MS)
      }
      return
    }
    if (this.open) {
      if (this.pinned) this.foldWhenAway()
      else this.hoverTimer = setTimeout(() => this.close(), LEAVE_MS)
    } else if (this.peek) {
      this.hoverTimer = setTimeout(() => this.update(() => (this.peek = false)), UNPEEK_MS)
    }
  }

  /**
   * Kept open with the pointer elsewhere (it left, or a click came through accessibility): fold
   * after a countdown. The message field stays until it sends, Esc or a click in another app.
   */
  private foldWhenAway() {
    clearTimeout(this.hoverTimer)
    const counting = this.open && !this.hovering && this.tab !== 'message'
    if (counting !== this.closing) this.update(() => (this.closing = counting))
    if (counting) this.hoverTimer = setTimeout(() => this.close(), PINNED_LEAVE_MS)
  }

  private openByHover() {
    if (!this.hovering) return
    this.update(() => {
      this.open = true
      this.peek = false
    })
  }

  private update(change: () => void, notify: 'batched' | 'now' = 'batched') {
    change()
    const frame = this.frame
    if (frame.width !== this.shape.width || frame.height !== this.shape.height) {
      this.growing = frame.width * frame.height >= this.shape.width * this.shape.height
      this.shape = { width: frame.width, height: frame.height }
      window.codync.island.setShape(islandRect(frame, window.innerWidth))
    }
    const keys = this.mode === 'approval'
    if (keys !== this.keys) {
      this.keys = keys
      window.codync.island.setKeys(keys)
    }
    if (notify === 'now') this.changedNow()
    else this.changed()
  }
}
