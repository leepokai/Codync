import { useLayoutEffect, useRef } from 'react'
import type { Bot, Entry } from '@shared/models'
import { usePresence } from '../../components/Overlay'
import { WorkingIndicator } from './WorkingIndicator'
import { workingExitMs, workingTransition } from './working-transition'

/** Keep the activity and its space alive until the exit finishes, including a quick restart. */
export function WorkingTransition({ bot, visible, steps }: { bot: Bot; visible: boolean; steps: Entry[] }) {
  // Matches --working-duration; initial history appears without an entrance animation.
  const presence = usePresence(visible, workingExitMs, false)
  const lastActive = useRef(bot)
  const { active, indicator } = workingTransition(bot, lastActive.current, visible, presence.mounted)
  useLayoutEffect(() => { lastActive.current = active }, [active])
  return (
    <div className={`chat-working tw:grid tw:[grid-template-rows:0fr] tw:opacity-0 tw:[transition:grid-template-rows_var(--working-duration)_var(--spring),_opacity_var(--working-duration)_var(--ease-out)] tw:[&.shown]:[grid-template-rows:1fr] tw:[&.shown]:opacity-100 tw:[&.shown_.chat-working-content]:[transform:none] tw:motion-reduce:[transition:none] tw:motion-reduce:[transform:none] ${presence.shown ? 'shown' : ''}`} inert={!visible} aria-hidden={!visible}>
      <div className="chat-working-clip tw:min-h-0 tw:overflow-hidden">
        <div className="chat-working-content tw:pt-1.5 tw:[transform:translateY(6px)_scale(0.98)] tw:[transform-origin:top_left] tw:[transition:transform_var(--working-duration)_var(--spring)] tw:motion-reduce:[transition:none] tw:motion-reduce:[transform:none]">
          {/* Each turn starts folded. */}
          {indicator ? <WorkingIndicator key={indicator.startedAt ?? 0} bot={indicator} steps={steps} /> : null}
        </div>
      </div>
    </div>
  )
}
