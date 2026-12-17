import { useEffect, useRef, useState, useSyncExternalStore, type ReactNode } from 'react'
import { artifactDraftKey, artifactQuote, type Artifact } from '@shared/artifacts'
import { isGroup, isWorkingIn, type Bot, type ReplyQuote } from '@shared/models'
import { Icon } from '../../components/Icon'
import { IconButton } from '../../components/Controls'
import { RecordingPill } from '../../components/RecordingPill'
import { Dialog, Sheet, usePresence } from '../../components/Overlay'
import { VoiceChatSettingsView } from '../settings/VoiceChatSettingsView'
import { HStack, VStack } from '../../components/Stack'
import { useModel } from '../../lib/observable'
import type { OutgoingFile } from '../../store/outgoing-files'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { pluginsFor } from '../marketplace/plugins'
import { analytics } from '../../store/analytics'
import { canSchedule } from './queued-messages'
import { scheduleClick, schedulePasted, sheetStaysMounted } from './schedule-sheet'
import { ComposerField } from './ComposerField'
import { replaceOffsets } from './capsule-editor'
import { ScheduleSheet } from './ScheduleSheet'
import './schedule-sheet.css'
import { BotRunOptions } from './RunOptions'
import { CommandMenu, MentionMenu, useComposerMenu } from './ComposerMenu'
import { ComposerAttachment } from './ComposerAttachment'
import { useComposerFiles } from './use-composer-files'
import { QuoteRow } from './ChatRows'
import { useDictation } from './dictation-platform'
import { DictationEngineMenu } from './DictationEngineMenu'
import { mentionSuggestions, returnMentions, withMention } from './mentions'
import { builtInCommand, capsules as capsulesOf, chatCommands, matching, offeredAt, returnRuns, slashCommands, type SlashCommand } from './slash-commands'
import { commandInsert, removedCapsule, slashTrigger, type Caret } from './command-capsules'
import { useSubmitAfterRender, useVoiceShortcut } from './voice-shortcut-keys'

type Trailing = 'interrupt' | 'stop' | 'call' | 'send'

/** Where the box writes in place of the bot's chat: one of the bot's threads, or the one its first message starts. */
export interface ThreadBox {
  /** The draft's key: the bot's id first, so the draft goes with the bot (`removeBot`). */
  draftKey: string
  placeholder: string
  /** A turn runs there: the empty box stops it (`stop`). */
  working: boolean
  /** It takes files with a message too, as the chat does (a thread's first one too, where the host can). */
  files?: boolean
  /** The key its files are kept by, in place of `draftKey`: a new thread's box keeps them as its bot changes. */
  keepFiles?: string
  /** A promise makes the box wait, and keep the words when it fails. */
  send: (text: string, files: OutgoingFile[]) => void | Promise<unknown>
  stop?: () => void
  /** What the thread runs on, as chips in the box's row (the bot's chat shows its own). */
  controls?: ReactNode
  /** ↑ in the empty box: the thread's last queued message comes back to it; false when none waits. */
  recallLast?: () => boolean
}

/**
 * The message box under a chat: send, or stop while the bot (or the group) is working there. A leading `/` lists
 * the commands (a group's are its bots'), a `/` later in the text the skills, and a picked command shows as a capsule; in a group, typing `@` lists its bots. While `reply` is set, the
 * message it quotes sits at the top of the box and goes out with the next send. Under an artifact, `about` is the
 * artifact: the box keeps a draft of its own, and every message replies to the artifact's card. For a `thread` it is
 * the same box, writing there: text, dictation and files where the thread takes them, without what only the chat takes
 * (replies, calls).
 */
export function Composer({ botId, reply = null, about = null, thread = null, cancelReply, recallLast, onCall, onInterrupt }: {
  botId: string
  reply?: ReplyQuote | null
  about?: Artifact | null
  thread?: ThreadBox | null
  cancelReply?: () => void
  /** ↑ in the empty box: the chat's last queued message comes back to it; false when none waits. */
  recallLast?: () => boolean
  /** Starts a voice call; while the box is empty it takes the send button's place. */
  onCall?: (() => void) | null
  /** Interrupts the bot while it is speaking in a voice call. */
  onInterrupt?: (() => void) | null
}) {
  const store = useStore()
  // Remount transient editor state (selection, attachments, IME) when its destination changes.
  return <DestinationComposer key={JSON.stringify([store.contextId, store.computer.id, botId, about?.id, thread?.draftKey])}
    botId={botId} reply={reply} about={about} thread={thread} cancelReply={cancelReply} recallLast={thread?.recallLast ?? recallLast} onCall={onCall} onInterrupt={onInterrupt} />
}

function DestinationComposer({ botId, reply, about, thread, cancelReply, recallLast, onCall, onInterrupt }: {
  botId: string; reply: ReplyQuote | null; about: Artifact | null; thread: ThreadBox | null; cancelReply?: () => void; recallLast?: () => boolean
  onCall?: (() => void) | null; onInterrupt?: (() => void) | null
}) {
  const store = useStore()
  const tr = useTr()
  const plugins = useModel(pluginsFor(store))
  const bot = store.bots.get(botId) ?? null
  const drafts = store.composerDrafts
  const draftKey = thread?.draftKey ?? (about ? artifactDraftKey(about) : botId)
  const draft = useSyncExternalStore(drafts.subscribe, () => drafts.get(draftKey))
  const setDraft = (text: string) => drafts.set(draftKey, text)
  const [voiceSettings, setVoiceSettings] = useState(false)
  const dictation = useDictation((change) => drafts.set(draftKey, change(drafts.get(draftKey))), () => setVoiceSettings(true))
  const field = useRef<HTMLDivElement>(null)
  /** The clock that opened the schedule sheet, so Cancel returns focus to it. */
  const scheduleOpener = useRef<HTMLButtonElement>(null)
  /** Where the caret is in the draft; null while the box isn't focused (a query then ends the draft). */
  const [caret, setCaret] = useState<Caret | null>(null)
  /** Text pasted into this draft since the last send. */
  const pasted = useRef<string[]>([])
  const working = thread ? thread.working : !!bot && isWorkingIn(bot, botId)
  // A thread says itself whether it takes files: one about to start may have no bot yet.
  const canAttach = thread ? !!thread.files : !!bot
  const attach = useComposerFiles(canAttach, thread?.keepFiles ?? draftKey)
  const files = attach.files
  const empty = !draft.trim() && !files.length
  // A thread's first message waits for the computer's answer (`ThreadBox.send`).
  const [starting, setStarting] = useState(false)
  /** Why Plan can't run here, shown once the unavailable Plan item is picked (the host's words). */
  const [planWhy, setPlanWhy] = useState<string | null>(null)
  const canSend = !empty && !starting && (store.connection.kind === 'online' || (!thread && store.canQueue && !files.length))
  // "Schedule send…": an online 1:1 chat with a typed draft and no files (files and calls send immediately).
  const [scheduling, setScheduling] = useState(false)
  const canScheduleHere =
    !!bot && !thread && !isGroup(bot) && canSchedule(store.hello) && store.connection.kind === 'online'
  // A bare `/new` starts a fresh session when it is sent now; a time would only deliver its words to the agent.
  // The sheet says so as well, and the host refuses such a row.
  const newSessionDraft = !files.length && !thread && builtInCommand(bot, draft, store.hasPlanThreads)?.action.kind === 'new'
  // Mounted whenever this chat can schedule, so the first open is a close-to-open transition.
  // After it has opened, a connection drop during Cancel must not unmount the exit transition.
  const scheduleSheetHeld = useRef(false)
  if (scheduling) scheduleSheetHeld.current = true

  const members = bot && isGroup(bot) ? store.members(bot) : []

  const name = bot?.name ?? ''
  const placeholder = thread
    ? thread.placeholder
    : about
    ? tr('Message about “{title}”').replace('{title}', about.title)
    : reply
    ? tr('Reply…')
    : bot && isGroup(bot)
      ? tr('Ask everyone · @ to ask one bot')
      : working
        ? tr('Queue a message for {name}').replace('{name}', name)
        : tr('Ask {name}').replace('{name}', name)

  // The chat's sent bubbles draw its commands as capsules (CommandText), so read the skills once even before a `/` is typed.
  useEffect(() => { void plugins.load() }, [plugins])
  // Picking a message to reply to brings the caret here.
  useEffect(() => {
    if (reply) field.current?.focus()
  }, [reply])
  // A thread opened or about to start is there to be written to.
  useEffect(() => {
    if (thread) field.current?.focus({ preventScroll: true })
  }, [])

  const suggestions = mentionSuggestions(draft, members)
  const mention = (member: Bot) => {
    setDraft(withMention(draft, member))
    field.current?.focus()
  }
  const mentionMenu = useComposerMenu(draft, draft.length, suggestions, mention, (m) => returnMentions(m, draft))

  const trigger = caret && caret.start !== caret.end ? null : slashTrigger(draft, caret?.end ?? draft.length)
  const allCommands = slashCommands(bot, '', plugins.installedSkills, members, store.hasPlanThreads)
  const offered = chatCommands(allCommands, !!thread)
  const capsules = capsulesOf(offered)
  const commands = trigger === null ? [] : offeredAt(matching(offered, trigger.query), trigger.place)

  const run = (command: SlashCommand) => {
    if (!bot) return
    switch (command.action.kind) {
      case 'plan':
        // Listed but unavailable here: say why instead of filling in (a `/plan` typed out still goes to the host).
        if (command.unavailable) {
          analytics.track({ event: 'plan_unavailable', reason: command.unavailable.reason, at: 'command' })
          setPlanWhy(command.unavailable.text)
          return
        }
        setDraft(`/${command.name} `)
        break
      case 'side':
        setDraft(`/${command.name} `)
        break
      case 'new':
        store.newSession(bot.id, 'command')
        setDraft('')
        break
      case 'skill':
      case 'agent':
        // In place of the `/partial`, the way typing would, so it can be undone (an agent's command is listed only for a
        // whole-draft `/partial`, its skills later in the text too).
        if (trigger && field.current) replaceOffsets(field.current, trigger.start, trigger.end, commandInsert(draft, trigger, command.name))
        break
    }
    field.current?.focus()
  }
  const commandMenu = useComposerMenu(draft, trigger?.end ?? -1, commands, run, (c) => returnRuns(c, trigger?.query ?? ''))

  const submit = () => {
    const command = files.length || thread ? null : builtInCommand(bot, draft, store.hasPlanThreads)
    if (!command && !canSend) return
    // Sent once the words still on their way are in the box, with what was typed.
    if (dictation.busy) return dictation.finish(submitLater)
    if (command) return run(command)
    const sent = () => {
      cancelReply?.()
      pasted.current = []
      setDraft('')
      attach.clear()
      field.current?.focus()
    }
    const allPasted = [...store.takeRecalledPasted(draftKey), ...pasted.current]
    if (!thread) store.send(draft, botId, { files, pasted: allPasted, replyTo: reply ?? (about && artifactQuote(about)) })
    const waits = thread?.send(draft, files)
    if (!waits) return sent()
    setStarting(true)
    void waits.then(sent, () => {}).finally(() => setStarting(false))
  }
  const submitLater = useSubmitAfterRender(submit)
  // Same one-render delay as Send, so the sheet mounts holding the last dictated words.
  const openScheduleLater = useSubmitAfterRender(() => setScheduling(true))
  useVoiceShortcut(dictation, draft, submitLater, () => field.current?.focus())

  const trailing: Trailing = onInterrupt && !draft && !files.length ? 'interrupt' : working && !draft && !files.length ? 'stop' : onCall && !draft && !files.length ? 'call' : 'send'
  const [symbol, label] = ({
    interrupt: ['stop.fill', 'Interrupt'],
    stop: ['stop.fill', tr('Stop')],
    call: ['waveform', tr('Call')],
    send: ['arrow.up', 'Send'],
  } as const)[trailing]
  const enabled = trailing !== 'send' || canSend

  return (
    <VStack>
      <div className="composer" {...attach.drop}>
        <div className="composer-surface">
          <CommandMenu menu={commandMenu} agentName={(id) => store.backendName(id)} />
          <MentionMenu menu={mentionMenu} />
          <ComposerReveal open={!!reply}>
            {reply ? (
              <HStack gap={4} className="composer-reply">
                <QuoteRow quote={reply} className="composer-reply-quote" />
                <IconButton title="Cancel reply" icon="xmark" size={24} onClick={cancelReply} />
              </HStack>
            ) : null}
          </ComposerReveal>
          <RecallFlash draftKey={draftKey} />
          <ComposerFiles files={files} remove={attach.remove} />
          <div className="composer-box">
            {/* The field on top; under it a row of what it sends with: files, what the bot runs on, the mic and send /
                stop / call. */}
            <ComposerField
              field={field}
              value={draft}
              placeholder={placeholder}
              label={thread ? thread.placeholder : tr(reply ? 'Reply' : 'Message')}
              capsules={capsules}
              onCaret={setCaret}
              onChange={(text, at) => {
                const removed = removedCapsule(draft, text, capsules)
                if (removed) analytics.track({ event: 'skill_chip_removed', place: removed })
                setDraft(text)
                setCaret(at)
                // Starting a command: list the computer's skills again.
                if (bot && at && slashTrigger(text, at.end)?.query === '') void plugins.refresh()
              }}
              onSend={submit}
              onKey={(e, inInputMethod, at) => {
                if (commandMenu.onKey(e, inInputMethod, at) || mentionMenu.onKey(e, inInputMethod, at)) return true
                // ↑ in the empty box, or in one the last ↑ filled and nothing changed since: the last queued message
                // comes back to edit (again: the one before it).
                const last = store.lastRecall
                const again = last?.via === 'key' && last.draftKey === draftKey && last.text === draft
                if (e.key === 'ArrowUp' && !inInputMethod && (empty || again) && recallLast?.()) {
                  e.preventDefault()
                  return true
                }
                if (e.key !== 'Escape' || !reply) return false
                e.preventDefault()
                cancelReply?.()
                return true
              }}
              onPaste={(e) => {
                // Pasted text is sent marked as pasted: memory never takes it as the user's own words.
                if (e.clipboardData.types.includes('text/plain') && !e.clipboardData.files.length) pasted.current.push(e.clipboardData.getData('text/plain'))
                attach.paste(e)
              }}
            />
            <div className="composer-toolbar">
            {canAttach ? <AddFilesButton pick={attach.pick} /> : null}
            <span className="composer-toolbar-space" />
            {thread ? thread.controls : bot && !isGroup(bot) ? <BotRunOptions bot={bot} /> : null}
            {dictation.listening || dictation.transcribing ? (
              <RecordingPill
                startedAt={dictation.startedAt}
                sample={() => dictation}
                onStop={() => dictation.finish()}
                transcribing={dictation.transcribing}
                className="composer-recording"
              />
            ) : dictation.available ? (
              <HStack as="span" gap={0} className="composer-mic-group">
                <button className="press composer-mic" aria-label={tr('Dictate')} title={tr('Dictate')} onClick={() => dictation.start(draft)}>
                  <Icon name="mic" size={13} weight="medium" />
                </button>
                <DictationEngineMenu />
              </HStack>
            ) : null}
            {canScheduleHere ? (
              <button
                ref={scheduleOpener}
                className="press composer-schedule"
                disabled={!draft.trim() || files.length > 0 || newSessionDraft}
                aria-label={tr('Schedule send…')}
                title={tr('Schedule send…')}
                onClick={() => scheduleClick(
                  dictation.busy,
                  draft.trim().length > 0 && files.length === 0 && !newSessionDraft,
                  (done) => dictation.finish(done),
                  openScheduleLater,
                  () => setScheduling(true),
                )}
              >
                <Icon name="clock" size={13} weight="medium" />
              </button>
            ) : null}
            <button
              className={trailing === 'interrupt' ? 'press composer-send interrupt' : 'press composer-send'}
              disabled={!enabled}
              aria-label={label}
              title={label}
              onClick={() => {
                if (trailing === 'interrupt') onInterrupt?.()
                else if (trailing === 'stop' && thread) thread.stop?.()
                else if (trailing === 'stop') store.stop(botId)
                else if (trailing === 'call') onCall?.()
                else submit()
              }}
            >
              {(['stop.fill', 'waveform', 'arrow.up'] as const).map((name) => (
                <span key={name} aria-hidden="true" className={`composer-symbol ${name === symbol ? 'active' : ''}`}>
                  <Icon name={name} size={name === 'stop.fill' ? 12 : name === 'waveform' ? 15 : 14} weight="bold" />
                </span>
              ))}
            </button>
            </div>
          </div>
        </div>
      </div>
      <Sheet open={voiceSettings} onClose={() => setVoiceSettings(false)}>
        <VoiceChatSettingsView />
      </Sheet>
      {sheetStaysMounted(scheduling, canScheduleHere || scheduleSheetHeld.current) ? (
        <ScheduleSheet
          open={scheduling}
          botId={botId}
          draft={draft}
          replyTo={reply ?? (about && artifactQuote(about))}
          // A queued message recalled to this box brought its pasted blocks here, not into `pasted`; the sheet
          // schedules them too, without taking them (Cancel must leave them for a later send).
          pasted={schedulePasted(store.peekRecalledPasted(draftKey), pasted.current)}
          returnFocus={field}
          openerRef={scheduleOpener}
          onClose={() => setScheduling(false)}
          onScheduled={() => {
            setDraft('')
            pasted.current = []
            // The schedule landed, so the recalled blocks it carried are spent now.
            store.takeRecalledPasted(draftKey)
            cancelReply?.()
          }}
        />
      ) : null}
      <Dialog open={planWhy !== null} title={tr('Plan')} message={planWhy} actions={[]} cancel="OK" onClose={() => {
        setPlanWhy(null)
        field.current?.focus()
      }} />
    </VStack>
  )
}

/** The files going with the next message, each with its remove button. */
export function ComposerFiles({ files, remove }: { files: OutgoingFile[]; remove: (id: string) => void }) {
  return (
    <ComposerReveal open={files.length > 0}>
      <div className="file-chips">
        {files.map((f) => <ComposerAttachment key={f.id} file={f} remove={() => remove(f.id)} />)}
      </div>
    </ComposerReveal>
  )
}

/** The box's + : pick files to send. */
export function AddFilesButton({ pick }: { pick: () => void }) {
  const tr = useTr()
  return (
    <button className="press composer-add" aria-label={tr('Add files')} title={tr('Add files')} onClick={pick}>
      <Icon name="plus" size={13} weight="medium" color="var(--text)" />
    </button>
  )
}

/** Keep the outgoing row until its height/fade transition finishes. */
export function ComposerReveal({ open, children }: { open: boolean; children: ReactNode }) {
  const { mounted, shown } = usePresence(open)
  const last = useRef(children)
  if (open) last.current = children
  return <div className={`composer-reveal ${shown ? 'shown' : ''}`} inert={!open}>
    <div>{mounted ? (open ? children : last.current) : null}</div>
  </div>
}

/** The box's outline flashes once when a queued message just came back to it (`recallQueued`). */
function RecallFlash({ draftKey }: { draftKey: string }) {
  const store = useStore()
  const recall = store.lastRecall
  // Only a fresh one: a box that mounts later doesn't flash for an old recall.
  if (recall?.draftKey !== draftKey || Date.now() - recall.at > 1000) return null
  return <span key={recall.at} className="composer-recall-flash" aria-hidden />
}
