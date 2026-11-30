import { NotificationDot } from '../../components/NotificationDot'
import type { ThreadMark } from '../../lib/notification-dot'
import { WorkDot } from './WorkDialogs'

/** A thread row's one mark (`threadMark`): a notification dot (the coral dimmed once a failure was looked at), the
 * working or waiting mark, or nothing. */
export function ThreadStatusMark({ mark }: { mark: ThreadMark }) {
  switch (mark) {
    case null:
      return null
    case 'working':
      return <WorkDot mark="live" />
    case 'waiting':
      return <WorkDot mark="waiting" />
    case 'failedSeen':
      return <NotificationDot dot="failed" dimmed />
    default:
      return <NotificationDot dot={mark} />
  }
}
