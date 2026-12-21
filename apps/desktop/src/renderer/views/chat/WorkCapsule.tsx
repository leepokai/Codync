import { Action } from '../../components/Primitives'
import { useState } from 'react'
import { isGroup } from '@shared/models'
import { capsuleLabel } from '@shared/work'
import { IconButton } from '../../components/Controls'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { ComposerReveal } from './Composer'
import { StopWorkDialog } from './WorkDialogs'
import { WORK_MARK, WorkDot } from './WorkMark'
import { Timer } from './WorkingIndicator'
import './work.css'

/**
 * The bot's work, in one capsule above the composer while any task is live or waiting: that one
 * needs the user, how many work and wait, or what the one working task does and for how long. Its text opens the
 * bot's Details; Stop (one task with a thread) asks once.
 */
export function WorkCapsule({ botId, open }: { botId: string; open: () => void }) {
  const tr = useTr()
  const store = useStore()
  const bot = store.bots.get(botId)
  const label = bot && !isGroup(bot) ? capsuleLabel(bot.work, tr) : null
  const [stopping, setStopping] = useState<string | null>(null)
  return (
    <>
      <ComposerReveal open={label !== null}>
        {label ? (
          <div className="work-capsule-slot tw:w-full tw:[max-width:var(--column)] tw:my-0 tw:mx-auto tw:[padding:0_14px_8px]">
            <HStack gap={2} className={label.stops ? 'work-capsule tw:w-full tw:h-8 tw:box-border tw:[padding:0_4px_0_12px] tw:rounded-full tw:bg-surface tw:[&.plain]:pr-1.5' : 'work-capsule tw:w-full tw:h-8 tw:box-border tw:[padding:0_4px_0_12px] tw:rounded-full tw:bg-surface tw:[&.plain]:pr-1.5 plain'}>
              <Action className="work-capsule-open tw:flex tw:items-center tw:gap-1.5 tw:min-w-0 tw:h-full tw:pr-1.5 tw:flex-1" onClick={open}>
                <WorkDot mark={WORK_MARK[label.mark]} />
                <Text size="callout" tone="secondary" className="work-capsule-lead tw:flex-none">{tr('Work')} ·</Text>
                <Text size="callout" tone={label.mark === 'needsYou' ? 'attention' : 'text'} truncate>{label.text}</Text>
                {label.since !== null ? <Timer since={label.since} /> : null}
              </Action>
              {label.stops ? <IconButton title="Stop" icon="stop.fill" size={24} onClick={() => setStopping(label.stops!.id)} /> : null}
            </HStack>
          </div>
        ) : null}
      </ComposerReveal>
      <StopWorkDialog botId={botId} taskId={stopping} onClose={() => setStopping(null)} />
    </>
  )
}
