import { useState } from 'react'
import { fill } from '@shared/fill'
import type { UpdateState } from '@shared/ipc'
import { MOVE_TO_APPLICATIONS } from '@shared/update-failure'
import { Dialog } from '../components/Overlay'
import { useTr } from '../lib/use-language'

/** Answers the person whose update didn't install (docs/guides/updates/desktop-install.md); one nobody chose is only on the Update badge and in Settings. */
export function UpdateNotInstalled({ updates }: { updates: UpdateState | null }) {
  const tr = useTr()
  const [closed, setClosed] = useState(false)
  const error = updates?.notInstalled ? updates.error : null
  // The next try may fail too.
  if (closed && error === null) setClosed(false)
  const again = error !== MOVE_TO_APPLICATIONS
  return (
    <Dialog
      open={error !== null && !closed}
      title={fill(tr('Codync is still on version {version}'), { version: window.codync.appVersion })}
      message={tr(error ?? '')}
      cancel={again ? 'Not now' : 'OK'}
      actions={again ? [{ title: 'Try again', action: () => window.codync.updates.install() }] : []}
      onClose={() => setClosed(true)}
    />
  )
}
