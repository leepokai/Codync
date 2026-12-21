import type { Dot } from '@shared/dot'
import { useTr } from '../lib/use-language'

const LABEL: Record<Dot, string> = { needsYou: 'Needs you', failed: 'Failed', unread: 'Unread' }
const CLASS: Record<Dot, string> = { needsYou: 'needs-you', failed: 'failed', unread: 'unread' }

/** The one notification dot (docs/design/notification-dots.md): the ink for unread, amber for needs you, coral for
 * failed; no number. `dimmed`: a failure already looked at, the coral mark kept quiet. */
export function NotificationDot({ dot, dimmed = false }: { dot: Dot; dimmed?: boolean }) {
  const tr = useTr()
  return <span role="img" aria-label={tr(LABEL[dot])} title={tr(LABEL[dot])} data-dot={dot} data-dimmed={dimmed || undefined}
    className={`notification-dot tw:flex-none tw:w-2 tw:h-2 tw:rounded-full tw:[transition:background-color_var(--fade),_opacity_var(--fade)] tw:[&.unread]:bg-accent-fill tw:[&.needs-you]:[background:var(--warning)] tw:[&.failed]:[background:var(--dot-failed)] tw:[&.dimmed]:opacity-45 ${CLASS[dot]} ${dimmed ? 'dimmed' : ''}`} />
}
