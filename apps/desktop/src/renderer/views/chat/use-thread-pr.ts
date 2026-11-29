import { useEffect, useRef, useState } from 'react'
import type { PullRequest } from '@shared/pull-request'
import type { Bot } from '@shared/models'
import type { WorkTask } from '@shared/work'
import { useStore } from '../../store/context'

/** How often a shown thread's pull request is looked up again (the host keeps to once a minute). */
const PR_REFRESH_MS = 2 * 60 * 1000

/** A look's answer, with the task's own `pr` (as JSON) when it was asked. */
interface Answer {
  asked: string
  pr: PullRequest | null
}

/**
 * The pull request a shown thread is tied to: looked up again as it shows and every two minutes while it does. The
 * answer shows while the task's own `pr` (the bot's `work`) is still what it was when asked, so a late answer never
 * replaces a newer one; an older thread, past `work`, gets it only from the answer.
 */
export function useThreadPr(bot: Bot, task: WorkTask): PullRequest | null {
  const store = useStore()
  const threadId = task.thread
  const carried = JSON.stringify(task.pr)
  const current = useRef(carried)
  current.current = carried
  const [answer, setAnswer] = useState<Answer | null>(null)
  useEffect(() => {
    if (!threadId) return
    let live = true
    const refresh = () => {
      const asked = current.current
      void store.refreshThreadPr(bot.id, threadId).then((pr) => { if (live && pr !== undefined) setAnswer({ asked, pr }) })
    }
    refresh()
    const every = setInterval(refresh, PR_REFRESH_MS)
    return () => {
      live = false
      clearInterval(every)
    }
  }, [store, bot.id, threadId])
  return answer && answer.asked === carried ? answer.pr : task.pr
}
