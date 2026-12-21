import { Action } from '../../components/Primitives'
import { useContext, useRef, useState, type ReactNode } from 'react'
import type { Bot } from '@shared/models'
import { isOpenPlan } from '@shared/plans'
import { canCutIn, heldForUsage, groupChatLine, showsThreads, taskLine, cardAsk, waitsForUsage, whereLine, wherePath, workSections, type GroupChat, type WorkTask } from '@shared/work'
import { BotAvatar } from '../../components/Avatar'
import { Button, IconButton } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { AnchoredPanel } from '../../components/Menu'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { analytics } from '../../store/analytics'
import { useStore } from '../../store/context'
import { OpenBot } from '../NavRail'
import { OpenConversation } from './DetailsPanel'
import { threadMark } from '../../lib/notification-dot'
import { CutInDialog, StopWorkDialog } from './WorkDialogs'
import { WorkDot } from './WorkMark'
import { ThreadStatusMark } from './ThreadStatusMark'
import { Timer } from './WorkingIndicator'
import { WorkWhere } from './WorkWhere'
import './work.css'

/**
 * What a bot works on now and what waits, with their actions: its threads (tasks that need the user, then the
 * working ones; Stop) and its event box (the waiting ones, numbered in the order they will be taken; First, Cut in,
 * Drop; one held near the agent's usage limit also starts anyway, or opens the bot's Settings (`openSettings`) where
 * that slowing is turned off). A row of a task a thread has opens its thread (`openThread`), one that needs the user
 * too (the thread shows its card); one that needs the user without a thread calls `openCard`.
 *
 * On the bot's Details they are titled cards: **Threads** (`2 / 3`, the seats taken: the threads in its seats with a
 * faint row per seat not in use, then a small gap apart those that take no seat, as the host says, and its group chats,
 * a row each opening its group, each with an info button that says so) and **Event box** (how many wait). `plain` is the view of all bots: one
 * card of the task rows, no titles, no free rows.
 */
export function LiveWork({ bot, openCard, openThread, openSettings, plain = false }: { bot: Bot; openCard: (taskId: string) => void; openThread: (taskId: string) => void; openSettings: () => void; plain?: boolean }) {
  const tr = useTr()
  const store = useStore()
  const sections = workSections(bot.work, bot.maxThreads)
  const { threads, inUse, atOnce, free, box } = sections
  const cutIn = canCutIn(bot.work, bot.maxThreads)
  const offline = store.isOffline
  const [stopping, setStopping] = useState<string | null>(null)
  const [cuttingIn, setCuttingIn] = useState<WorkTask | null>(null)
  const stop = (task: WorkTask) => <IconButton title="Stop" icon="stop.fill" size={24} disabled={offline} onClick={() => setStopping(task.id)} />
  const drop = (task: WorkTask) => <IconButton title="Drop" icon="xmark" size={24} disabled={offline} onClick={() => store.dropWork(bot.id, task.id)} />
  // `outside`: a row outside the seats: its opening is counted and it carries the info button.
  const liveRow = (task: WorkTask, outside = false) => {
    const opened = (open: () => void) => () => {
      if (outside) analytics.track({ event: 'outside_thread_opened', kind: 'thread' })
      open()
    }
    // A row with a thread opens it, one that needs the user too (the thread shows the card it waits on; a usage
    // limit's resend has none in the chat); one that needs the user without a thread, the chat at its card.
    const needsYou = task.status === 'needsYou'
    // An open plan's turn has ended: nothing runs to time or stop, so it is dropped instead.
    const openPlan = isOpenPlan(task)
    const open = task.thread
      ? () => {
          if (needsYou) analytics.track({ event: 'needs_you_opened', target: 'thread' })
          openThread(task.id)
        }
      : needsYou
        ? () => openCard(task.id)
        : undefined
    return (
      <WorkRow
        key={task.id}
        task={task}
        line={(needsYou && task.card && cardAsk(task.card, tr)) || taskLine(task, tr)}
        open={open && opened(open)}
        time={needsYou || openPlan || task.startedAt === null ? null : <Timer since={task.startedAt} />}
        always={outside ? <OutsideInfo /> : null}
        onHover={openPlan ? drop(task) : stop(task)}
      />
    )
  }
  const threadRows = threads.map((task) => liveRow(task))
  const outsideRows = sections.outside.map((task) => liveRow(task, true))
  const boxRows = box.map((task, at) => (
    <WorkRow
      key={task.id}
      task={task}
      number={at + 1}
      line={taskLine(task, tr)}
      always={at === 0 && cutIn ? <Button kind="secondary" className="work-row-button" disabled={offline} onClick={() => setCuttingIn(task)}>Cut in</Button> : null}
      onHover={
        <>
          {waitsForUsage(bot, task) ? (
            <>
              <IconButton title="Start anyway" icon="play.fill" size={24} disabled={offline} onClick={() => store.workStartAnyway(bot.id, task.id)} />
              <IconButton title="Slow down near usage limit" icon="gearshape" size={24} onClick={openSettings} />
            </>
          ) : null}
          {at > 0 ? <IconButton title="First" icon="arrow.up.to.line" size={24} disabled={offline} onClick={() => store.workFirst(bot.id, task.id)} /> : null}
          {drop(task)}
        </>
      }
    />
  ))
  return (
    <>
      {plain ? (
        <VStack className="outlined-card tw:[border:1px_solid_var(--border)] tw:[border-radius:var(--radius-l)] tw:[&.dashed]:[border-style:dashed] tw:[&.follow-up-card]:[padding:10px_8px_10px_14px]">{threadRows}{outsideRows}{boxRows}</VStack>
      ) : (
        <>
          <WorkSection
            title="Threads"
            count={`${inUse} / ${atOnce ?? '∞'}`}
            shown={showsThreads(sections, bot.groupChats.length > 0)}
            apart={outsideRows.length + bot.groupChats.length > 0 ? <>{outsideRows}{bot.groupChats.map((chat) => <GroupChatRow key={chat.group} chat={chat} />)}</> : null}
          >
            {threadRows.length + free > 0 ? <>{threadRows}{Array.from({ length: free }, (_, at) => <FreeRow key={`free-${at}`} />)}</> : null}
          </WorkSection>
          <WorkSection title="Event box" count={String(box.length)} shown={box.length > 0}>{boxRows}</WorkSection>
        </>
      )}
      <StopWorkDialog botId={bot.id} taskId={stopping} onClose={() => setStopping(null)} />
      <CutInDialog bot={bot} task={cuttingIn} onClose={() => setCuttingIn(null)} />
    </>
  )
}

/** A titled card of rows, with `count` in quiet text after the title; nothing unless `shown`. `apart`: rows of the
 * same section that differ from the others (threads outside the limit), in a dashed card of their own a small gap below. */
export function WorkSection({ title, count, shown, apart, children }: { title: string; count?: string; shown: boolean; apart?: ReactNode; children: ReactNode }) {
  const tr = useTr()
  if (!shown) return null
  return (
    <section className="details-section tw:flex tw:flex-col tw:gap-2.5 tw:min-w-0">
      <HStack gap={6} align="baseline">
        <Text className="details-section-title tw:pl-0.5 tw:[font-size:var(--text-body)] tw:font-semibold tw:text-text">{tr(title)}</Text>
        {count ? <Text size="callout" tone="secondary" tabular className="work-section-count tw:flex-none">{count}</Text> : null}
      </HStack>
      {children ? <VStack className="outlined-card tw:[border:1px_solid_var(--border)] tw:[border-radius:var(--radius-l)] tw:[&.dashed]:[border-style:dashed] tw:[&.follow-up-card]:[padding:10px_8px_10px_14px]">{children}</VStack> : null}
      {apart ? <VStack className="outlined-card tw:[border:1px_solid_var(--border)] tw:[border-radius:var(--radius-l)] tw:[&.dashed]:[border-style:dashed] tw:[&.follow-up-card]:[padding:10px_8px_10px_14px] dashed">{apart}</VStack> : null}
    </section>
  )
}

/** A thread not in use: the ceiling, made visible. */
function FreeRow() {
  const tr = useTr()
  return (
    <HStack gap={10} className="work-row tw:pr-2 tw:[&.free]:min-h-12 tw:[&.free]:pl-3.5 tw:[&:hover_.work-row-actions]:opacity-100 free">
      <WorkDot mark="waiting" />
      <Text tone="tertiary">{tr('Free')}</Text>
    </HStack>
  )
}

/** At the end of a row that takes no seat: an info button whose panel says the thread runs outside the limit. */
function OutsideInfo() {
  const tr = useTr()
  const button = useRef<HTMLButtonElement>(null)
  const [open, setOpen] = useState(false)
  return (
    <>
      <IconButton title="Outside the thread limit" icon="info.circle" size={24} buttonRef={button} onClick={() => setOpen((o) => !o)} />
      <AnchoredPanel open={open} onClose={() => setOpen(false)} anchor={button} width={280} className="outside-info tw:py-3 tw:px-3.5">
        <VStack gap={4} align="flex-start">
          <Text weight="semibold">{tr('Outside the limit')}</Text>
          <Text size="callout" tone="secondary">{tr("It doesn't take one of the bot's seats under Threads at once: it runs beside the threads that do.")}</Text>
        </VStack>
      </AnchoredPanel>
    </>
  )
}

/** A group chat at work: the group's name and what it does, its time; it opens the group's chat, where its
 * words and cards are. */
function GroupChatRow({ chat }: { chat: GroupChat }) {
  const tr = useTr()
  const store = useStore()
  const openBot = useContext(OpenBot)
  const group = store.bots.get(chat.group)
  const openConversation = useContext(OpenConversation)
  const open = () => {
    analytics.track({ event: 'outside_thread_opened', kind: 'reply' })
    if (group?.conversation) {
      analytics.track({ event: 'conversation_opened', from: 'work', found: true })
      openConversation(group.id)
    } else openBot?.({ computerId: store.computer.id, botId: chat.group })
  }
  return (
    <HStack gap={4} className="work-row tw:pr-2 tw:[&.free]:min-h-12 tw:[&.free]:pl-3.5 tw:[&:hover_.work-row-actions]:opacity-100" data-work-status={chat.status}>
      <Action className="work-row-open tw:flex-1 tw:min-w-0 tw:min-h-12 tw:flex tw:items-center tw:gap-2.5 tw:[padding:6px_6px_6px_14px] tw:[font-size:var(--text-body)] tw:text-left tw:[&_.truncate]:max-w-full" onClick={open}>
        <WorkDot mark={chat.status === 'needsYou' ? 'attention' : 'live'} />
        <HStack as="span" gap={8} grow shrink className="work-row-title tw:max-w-full tw:min-w-0 tw:[&_.work-row-line]:[flex:0_0_auto] tw:[&_.work-row-line]:min-w-0 tw:[&_.work-row-line]:[max-width:60%]">
          <HStack as="span" gap={5} className="work-row-name tw:[flex:0_1_auto] tw:min-w-0">
            <Icon name="bubble.left.and.bubble.right" size={11} color="var(--secondary)" title={tr(group?.conversation ? 'Conversation' : 'Group chat')} className="work-row-source tw:flex tw:flex-none" />
            <Text tone="text" truncate>{group?.name ?? tr('Group chat')}</Text>
          </HStack>
          <Text size="caption" tone={chat.status === 'needsYou' ? 'attention' : 'secondary'} truncate className="work-row-line">
            {groupChatLine(chat, tr)}
          </Text>
        </HStack>
        {chat.startedAt !== null ? <Timer since={chat.startedAt} /> : null}
      </Action>
      <OutsideInfo />
    </HStack>
  )
}

/**
 * One task: its mark (`RowMark`), its title with `line` beside it over where its thread works, and `time`.
 * A task held near the usage limit reads its `line` (why it waits) whole: on its own line under the title, wrapping
 * instead of ending in an ellipsis. `open` makes the row a button. `always` is an action that
 * always shows (Cut in, Try again); `onHover` holds the icon actions, out of sight until the row is hovered or
 * holds the focus.
 */
export function WorkRow({ task, number, line, time, open, always, onHover }: { task: WorkTask; number?: number; line: string; time?: ReactNode; open?: () => void; always?: ReactNode; onHover?: ReactNode }) {
  const store = useStore()
  const where = whereLine(task, store.hello?.home ?? '')
  const Open = open ? 'button' : 'div'
  const whole = heldForUsage(task)
  return (
    <HStack gap={4} className="work-row tw:pr-2 tw:[&.free]:min-h-12 tw:[&.free]:pl-3.5 tw:[&:hover_.work-row-actions]:opacity-100" data-work-status={task.status}>
      <Open className="work-row-open tw:flex-1 tw:min-w-0 tw:min-h-12 tw:flex tw:items-center tw:gap-2.5 tw:[padding:6px_6px_6px_14px] tw:[font-size:var(--text-body)] tw:text-left tw:[&_.truncate]:max-w-full" onClick={open}>
        <RowMark task={task} number={number} />
        <VStack as="span" gap={2} align="flex-start" grow shrink>
          {/* The title and how it stands share the first line, a gap apart. */}
          <HStack as="span" gap={8} className="work-row-title tw:max-w-full tw:min-w-0 tw:[&_.work-row-line]:[flex:0_0_auto] tw:[&_.work-row-line]:min-w-0 tw:[&_.work-row-line]:[max-width:60%]">
            <HStack as="span" gap={5} className="work-row-name tw:[flex:0_1_auto] tw:min-w-0">
              <SourceMark task={task} />
              <Text tone="text" truncate>{task.title}</Text>
            </HStack>
            {whole ? null : <Text size="caption" tone={task.status === 'failed' || task.status === 'stopped' ? 'danger' : task.status === 'needsYou' ? 'attention' : 'secondary'} truncate className="work-row-line">{line}</Text>}
          </HStack>
          {whole ? <Text size="caption" tone="secondary" className="work-row-reason tw:max-w-full tw:wrap-anywhere">{line}</Text> : null}
          {where ? <span className="work-row-where tw:flex tw:max-w-full tw:min-w-0" title={wherePath(task) ?? undefined}><WorkWhere where={where} /></span> : null}
        </VStack>
        {time}
      </Open>
      {always}
      {onHover ? <HStack as="span" gap={2} className="work-row-actions tw:flex-none tw:opacity-0 tw:[transition:opacity_var(--hover)] tw:focus-within:opacity-100">{onHover}</HStack> : null}
    </HStack>
  )
}

/** A row's mark: `number`, its place in line; else its thread's mark as its Threads row has it, but the amber orb,
 * the phones' work mark, for one that needs you; the ring for one done and seen. */
function RowMark({ task, number }: { task: WorkTask; number?: number }) {
  if (number) return <Text size="callout" tone="tertiary" tabular className="work-row-number tw:flex-none tw:min-w-2 tw:text-center">{number}</Text>
  // The bot's own list of its work: its threads' status always shows here (only the Threads list hides it).
  const mark = threadMark({ task, shown: true })
  if (mark === 'needsYou') return <WorkDot mark="attention" />
  if (mark) return <ThreadStatusMark mark={mark} />
  return <WorkDot mark="done" />
}

/** Before a task's title, where it came from: a routine's symbol, or the face of the bot that asked. Nothing for
 * what the bot added itself, or a bot this computer doesn't have. */
export function SourceMark({ task }: { task: WorkTask }) {
  const tr = useTr()
  const store = useStore()
  if (task.source?.kind === 'routine') return <Icon name="clock.arrow.circlepath" size={11} color="var(--secondary)" title={tr('Routine')} className="work-row-source tw:flex tw:flex-none" />
  const asking = task.source?.id ? store.bots.get(task.source.id) : undefined
  return asking ? <span className="work-row-source tw:flex tw:flex-none" title={asking.name} aria-label={asking.name} role="img"><BotAvatar bot={asking} size={14} animated={false} /></span> : null
}
