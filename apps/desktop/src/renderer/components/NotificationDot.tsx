import type { Dot } from '@shared/dot'
import { useTr } from '../lib/use-language'
import './notification-dot.css'

const LABEL: Record<Dot, string> = { needsYou: 'Needs you', failed: 'Failed', unread: 'Unread' }
const CLASS: Record<Dot, string> = { needsYou: 'needs-you', failed: 'failed', unread: 'unread' }

/** The one notification dot (docs/design/notification-dots.md): the ink for unread, amber for needs you, coral for
 * failed; no number. `dimmed`: a failure already looked at, the coral mark kept quiet. */
export function NotificationDot({ dot, dimmed = false }: { dot: Dot; dimmed?: boolean }) {
  const tr = useTr()
  return <span role="img" aria-label={tr(LABEL[dot])} title={tr(LABEL[dot])} data-dot={dot} data-dimmed={dimmed || undefined}
    className={`notification-dot ${CLASS[dot]} ${dimmed ? 'dimmed' : ''}`} />
}
