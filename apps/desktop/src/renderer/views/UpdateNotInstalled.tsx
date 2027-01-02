import { useState } from 'react'
import { fill } from '@shared/fill'
import type { UpdateState } from '@shared/ipc'
import { problemText } from '@shared/update-action'
import { Dialog } from '../components/Overlay'
import { useTr } from '../lib/use-language'

/** Answers the person whose update didn't install (docs/guides/updates/desktop-install.md); one nobody chose is only on the Update badge and in Settings. */
export function UpdateNotInstalled({ updates }: { updates: UpdateState | null }) {
  const tr = useTr()
  const [closed, setClosed] = useState(false)
  const error = updates?.error
  const told = error && error.kind !== 'failed' && error.chosen ? error : null
  // The next try may fail too.
  if (closed && !told) setClosed(false)
  const again = told?.kind !== 'mustMove'
  return (
    <Dialog
      open={told !== null && !closed}
      title={fill(tr('Codync is still on version {version}'), { version: window.codync.appVersion })}
      message={told && tr(problemText(told))}
      cancel={again ? 'Not now' : 'OK'}
      actions={again ? [{ title: 'Try again', action: () => window.codync.updates.install() }] : []}
      onClose={() => setClosed(true)}
    />
  )
}
