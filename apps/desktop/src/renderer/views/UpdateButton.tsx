import { Action } from '../components/Primitives'
import { useEffect, useState } from 'react'
import type { UpdateState } from '@shared/ipc'
import { updateAction } from '@shared/update-action'
import { MOVE_TO_APPLICATIONS, NOT_INSTALLED } from '@shared/update-failure'
import { Button, ProgressRing, Spinner } from '../components/Controls'
import { Icon } from '../components/Icon'
import { useTr } from '../lib/use-language'

/** The app's update state, kept live. */
export function useUpdates() {
  const [updates, setUpdates] = useState<UpdateState | null>(null)
  useEffect(() => {
    void window.codync.updates.state().then(setUpdates)
    return window.codync.updates.onChange(setUpdates)
  }, [])
  return updates
}

/** Check, update, download progress, then Restart to update: whatever the update state offers. */
export function UpdateButton({ updates, kind = 'secondary' }: { updates: UpdateState; kind?: 'primary' | 'secondary' }) {
  const action = updateAction(updates)
  return (
    <Button kind={updates.staged ? 'primary' : kind} onClick={() => window.codync.updates.check()} disabled={!action.enabled}>
      {action.label}
    </Button>
  )
}

/**
 * The sidebar's Update: one tap downloads the release while Codync stays usable (a ring fills as
 * it downloads), then restarts into it. One that didn't install says so on hover.
 */
export function UpdateBadge({ size }: { size: number }) {
  const tr = useTr()
  const updates = useUpdates()
  if (!updates?.supported || !updates.availableVersion) return null
  const action = updateAction(updates)
  // A failed check's or download's error is in the system's words: only Settings shows those.
  const says = [MOVE_TO_APPLICATIONS, NOT_INSTALLED].find((text) => text === updates.error)
  return (
    <Action
      className="update-badge"
      style={{ width: size, height: size }}
      title={tr(says ?? action.label)}
      aria-label={tr(action.label)}
      aria-busy={updates.installing || updates.downloadPercent !== null}
      disabled={updates.installing}
      onClick={() => window.codync.updates.install()}
    >
      <BadgeIcon updates={updates} size={size} />
    </Action>
  )
}

function BadgeIcon({ updates, size }: { updates: UpdateState; size: number }) {
  if (updates.installing) return <Spinner size={size * 0.5} color="currentColor" />
  if (updates.downloadPercent !== null) return <ProgressRing value={updates.downloadPercent / 100} size={size * 0.5} />
  return <Icon name="arrow.down" size={size * 0.42} weight="semibold" />
}
