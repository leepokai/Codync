import type { Bot } from '../../shared/models.ts'
import { canCutIn, asksInChat, canRename, canRetry, isLive, waitsForUsage, whereLine, wherePath, workSections, type WorkTask } from '../../shared/work.ts'
import type { MenuItem } from '../components/Menu'

/** What a thread's menu does: the page and the bot's box do the work, the menu only offers it. */
export interface ThreadMenuActions {
  /** Shows the thread beside the list. */
  open: () => void
  /** Opens the bot's chat, at the card for one that needs the user. */
  openChat: () => void
  /** Starts another thread with the same bot. */
  startAnother: () => void
  /** Asks for a new name (`NameDialog`); undefined where the computer can't rename threads (an older host). */
  rename?: () => void
  /** Asks before stopping it (`StopWorkDialog`). */
  stop: () => void
  /** Asks which task gives way (`CutInDialog`). */
  cutIn: () => void
  /** Back to the head of its chain from the fallback it runs on (`switchBack` with `taskId`). */
  switchBack: () => void
  /** Starts one the usage guard holds, beside what runs (`workStartAnyway`). */
  startAnyway: () => void
  /** Opens the bot's settings, where the usage guard is turned off. */
  openSettings: () => void
  first: () => void
  retry: () => void
  drop: () => void
  copy: (text: string) => void
  /** Opens a link in the browser: its pull request. */
  openLink: (url: string) => void
}

/**
 * A thread's menu on the Threads page, from its `…` button or a right-click (the phones' `ThreadMenu` /
 * `threadMenuItems`): where it goes (the thread, its pull request in the browser, its bot's chat, another thread with
 * the bot) and renaming it, what its bot's box does with it (the actions its bot's Details offers on the row: Stop
 * while it runs, and Switch back while it runs on a fallback; First, Cut in and Drop while it waits, and first Start anyway and the usage guard's setting for one it
 * holds; Try again and Drop once it ended), then what can be copied: its title, and where it works (its worktree's
 * branch, else its folder, `home` as `~`) over Copy path, which copies the full path.
 * `canStart`: the bot can start another thread now; `routineRunsTalk`: the host renames a routine's run
 * (`hello.routineRunsTalk`). Only what applies is listed.
 */
export function threadMenuItems(bot: Bot, task: WorkTask, canStart: boolean, routineRunsTalk: boolean, home: string, act: ThreadMenuActions): MenuItem[] {
  const { box } = workSections(bot.work, bot.maxThreads)
  const at = box.findIndex((t) => t.id === task.id)
  const path = wherePath(task)
  const where = whereLine(task, home)
  const go: MenuItem[] = [
    ...(task.thread ? [{ title: 'Open thread', icon: 'arrow.triangle.branch', action: act.open }] : []),
    ...(act.rename && canRename(task, routineRunsTalk) ? [{ title: 'Rename', icon: 'pencil', action: act.rename }] : []),
    ...(task.pr ? [{ title: 'Open pull request', icon: 'arrow.triangle.pull', action: () => act.openLink(task.pr!.url) }] : []),
    // The box of threads without a bot has no chat of its own.
    ...(bot.plain ? [] : [{ title: asksInChat(task) ? 'Answer in chat' : 'Open chat', icon: 'bubble.left', action: act.openChat }]),
    ...(canStart ? [{ title: 'New thread', icon: 'square.and.pencil', action: act.startAnother }] : []),
  ]
  const inBox: MenuItem[] = [
    ...(waitsForUsage(bot, task)
      ? [{ title: 'Start anyway', icon: 'play.fill', action: act.startAnyway }, { title: 'Slow down near usage limit', icon: 'gearshape', action: act.openSettings }]
      : []),
    ...(task.fallback ? [{ title: 'Switch back', icon: 'arrow.uturn.backward', action: act.switchBack }] : []),
    ...(isLive(task) ? [{ title: 'Stop', icon: 'stop.circle', action: act.stop }] : []),
    ...(at > 0 ? [{ title: 'First', icon: 'arrow.up.to.line', action: act.first }] : []),
    ...(at === 0 && canCutIn(bot.work, bot.maxThreads) ? [{ title: 'Cut in', icon: 'arrow.turn.down.right', action: act.cutIn }] : []),
    ...(canRetry(task) ? [{ title: 'Try again', icon: 'arrow.clockwise', action: act.retry }] : []),
  ]
  const copy: MenuItem[] = [
    { title: 'Copy title', icon: 'doc.on.doc', action: () => act.copy(task.title) },
    ...(path && where
      ? [{
        title: where.text,
        // "Own folder" is a phrase to translate; a branch or a folder is shown as it is.
        verbatim: where.kind !== 'own',
        detail: 'Copy path',
        icon: where.kind === 'branch' ? 'arrow.triangle.branch' : 'folder',
        action: () => act.copy(path),
      }]
      : []),
  ]
  // Drop takes it out of the box for good: last, apart, in red.
  const drop: MenuItem[] = isLive(task) ? [] : [{ title: 'Drop', icon: 'xmark', destructive: true, action: act.drop }]
  return [go, inBox, copy, drop]
    .filter((part) => part.length > 0)
    .flatMap((part, i) => (i === 0 ? part : [{ ...part[0]!, divider: true }, ...part.slice(1)]))
}
