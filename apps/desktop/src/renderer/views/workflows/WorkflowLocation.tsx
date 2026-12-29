import { useState } from 'react'
import { Action } from '../../components/Primitives'
import { Dialog } from '../../components/Overlay'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { lastPathComponent } from '../bots/drafts'
import { workflowProjects } from './api'
import type { WorkflowSummary } from './workflow'

export function WorkflowLocation({ location, move, fail }: {
  location: NonNullable<WorkflowSummary['location']>
  move: (root: string | null) => Promise<void>
  fail: (error: unknown) => void
}) {
  const store = useStore()
  const tr = useTr()
  const [projects, setProjects] = useState<string[] | null>(null)
  const [target, setTarget] = useState<string | null | undefined>()
  const [busy, setBusy] = useState(false)
  if (!store.isLoopback || location.readOnly) return <Text size="caption" tone="secondary" truncate>{location.project ?? tr('This computer')}</Text>
  async function choose() {
    setBusy(true)
    try {
      setProjects(location.project ? [] : (await workflowProjects(await store.ready())).projects)
    } catch (error) { fail(error) } finally { setBusy(false) }
  }
  async function confirm(root: string | null) {
    setBusy(true)
    try { await move(root) } catch (error) { fail(error) } finally { setBusy(false) }
  }
  const file = lastPathComponent(location.file)
  // The path as its system writes it: one that doesn't start with a slash is a Windows path.
  const separator = target?.startsWith('/') ? '/' : '\\'
  // eslint-disable-next-line interface/text -- literal destination path on disk, including the workflows directory name.
  const destination = target ? [target, '.codync', 'workflows', file].join(separator) : 'workflows/' + file
  return <>
    <Action type="button" className="workflow-location" title={location.file} disabled={busy} onClick={() => void choose()}>
      <Text size="caption" tone="secondary" truncate>{location.project ?? tr('Link to project…')}</Text>
    </Action>
    <Dialog open={projects !== null} title={location.project ?? tr('Link to project…')} onClose={() => setProjects(null)}
      actions={location.project ? [{ title: 'Move back to this computer', action: () => setTarget(null) }] : []}>
      <Text tone="secondary">{location.file}</Text>
      {projects?.map(root => <Action key={root} type="button" className="workflow-location" onClick={() => { setProjects(null); setTarget(root) }}>
        <Text truncate>{root}</Text>
      </Action>)}
      {!location.project && projects?.length === 0 ? <Text tone="secondary">{tr('No projects')}</Text> : null}
    </Dialog>
    <Dialog open={target !== undefined} title={tr('Move workflow')} onClose={() => setTarget(undefined)}
      actions={[{ title: 'Move workflow', action: () => { if (target !== undefined) void confirm(target) } }]}>
      <Text>{destination}</Text>
      <Text tone="secondary">{tr('Only this file moves. Codync won’t commit it to Git.')}</Text>
      <Text tone="secondary">{tr('Schedules and webhooks will pause until you enable this workflow again.')}</Text>
    </Dialog>
  </>
}
