import { useLayoutEffect, useMemo, useRef } from 'react'
import { needsYou, type Bot, type Entry } from '@shared/models'
import { usePresence } from '../../components/Overlay'
import { AnsweringRows } from './Answering'
import { workingSteps } from './steps'
import { WorkingIndicator } from './WorkingIndicator'
import { prefs, usePref } from '../../lib/prefs'
import { workingExitMs, workingTransition } from './working-transition'

/** Keep the activity and its space alive until the exit finishes, including a quick restart. `entries`: the chat's, whose
 * steps it unfolds. */
export function WorkingTransition({ bot, visible, entries }: { bot: Bot; visible: boolean; entries: Entry[] }) {
  // Matches --working-duration; initial history appears without an entrance animation.
  const presence = usePresence(visible, workingExitMs, false)
  const lastActive = useRef(bot)
  const { active, indicator } = workingTransition(bot, lastActive.current, visible, presence.mounted)
  const [details] = usePref(prefs.thinkingDetails)
  // Unfolded only with details on, and in a group each of those that answer unfolds its own.
  const own = details && !!indicator && !indicator.answering.length
  const steps = useMemo(() => (own ? workingSteps(entries) : []), [own, entries])
  useLayoutEffect(() => { lastActive.current = active }, [active])
  return (
    <div className={`chat-working ${presence.shown ? 'shown' : ''}`} inert={!visible} aria-hidden={!visible}>
      <div className="chat-working-clip">
        <div className="chat-working-content">
          {/* Each turn starts folded. */}
          {!indicator ? null : indicator.answering.length ? <AnsweringRows chat={indicator} entries={entries} /> : (
            <div className="agent-inset">
              <WorkingIndicator key={indicator.startedAt ?? 0} now={{ activity: indicator.activity, startedAt: indicator.startedAt, needsYou: needsYou(indicator) }} steps={steps} />
            </div>
          )}
        </div>
      </div>
    </div>
  )
}
