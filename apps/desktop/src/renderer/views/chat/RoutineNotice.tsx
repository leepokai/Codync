import { Action } from '../../components/Primitives'
import type { Entry } from '@shared/models'
import { IconButton, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { analytics } from '../../store/analytics'
import { useStore } from '../../store/context'

/**
 * A routine's line in the chat, which opens the routine; a failed run the user can run again has a retry button.
 * `count` runs in a row share one line.
 */
export function RoutineNotice({ entry, count, open }: { entry: Entry; count: number; open: () => void }) {
  const tr = useTr()
  const store = useStore()
  const retrying = store.answering.has(entry.id)
  return (
    <HStack gap={4} justify="center">
      <Action
        className="chat-routine-notice"
        onClick={() => {
          analytics.track({ event: 'routine_notice_opened', count })
          open()
        }}
      >
        <Icon name="clock.arrow.circlepath" size={10} />
        {tr(entry.data.text ?? 'Routine')}
        {count > 1 && <Text tone="tertiary" tabular>({count})</Text>}
      </Action>
      {entry.data.retry && (retrying ? <Spinner size={10} /> : <IconButton title={tr('Try again')} icon="arrow.clockwise" size={20} onClick={() => store.retryRoutineRun(entry)} />)}
    </HStack>
  )
}
