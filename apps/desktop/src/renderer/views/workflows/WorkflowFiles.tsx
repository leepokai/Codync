import { useState } from 'react'
import { Action, TextArea } from '../../components/Primitives'
import { Button } from '../../components/Controls'
import { Dialog } from '../../components/Overlay'
import { Text } from '../../components/Text'
import { VStack } from '../../components/Stack'
import { useTr } from '../../lib/use-language'
import type { BotStore } from '../../store/bot-store'
import { errorText } from '../routines/routine'
import { projectFiles, approveFile, previewFile, type WorkflowFile, type FilePreview } from './api'

export function WorkflowFiles({ store, open }: { store: BotStore; open: (id: string) => void }) {
  const tr = useTr()
  const [files, setFiles] = useState<WorkflowFile[]>()
  const [item, setItem] = useState<{ source: WorkflowFile; preview: FilePreview }>()
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  function close() { setFiles(undefined); setItem(undefined); setError('') }
  async function perform(action: () => Promise<void>) {
    if (busy) return
    setBusy(true)
    setError('')
    try { await action() } catch (reason) {
      setError(errorText(reason))
    } finally { setBusy(false) }
  }
  async function list() {
    setFiles([])
    const result = await projectFiles(await store.ready())
    const registered = store.workflows.flatMap(w => w.location ? [{ root: '', file: w.location.file, workflowId: w.id }] : [])
    setFiles([...result.files.filter(f => !f.workflowId), ...registered])
    if (result.unavailable.length) setError(result.unavailable.join(' · '))
  }
  async function approve() {
    if (!item) return
    const id = await approveFile(await store.ready(), item.source, item.preview)
    close()
    open(id)
  }
  return <>
    <Action type="button" className="workflow-location" disabled={busy} onClick={() => void perform(list)}>{tr('Files')}</Action>
    <Dialog open={files !== undefined} title={tr('Files')} cardClassName="workflow-script-dialog" actions={[]} cancel={null} onClose={() => { if (!busy) close() }}>
      <VStack gap={8} className="workflow-review">
        {item ? <>
          <Text mono>{item.source.path ?? item.source.file}</Text>
          <TextArea className="workflow-input workflow-script" readOnly aria-label={tr('Script')} value={item.preview.script} />
          {item.preview.graph ? <TextArea className="workflow-input" readOnly aria-label={tr('Workflow')} value={JSON.stringify(item.preview.graph, null, 2)} /> : null}
          {item.preview.changed === false && item.source.workflowId
            ? <Button disabled={busy} onClick={() => { close(); open(item.source.workflowId!) }}>Open</Button>
            : <Button disabled={busy} onClick={() => void perform(approve)}>Approve</Button>}
        </> : files?.map(source => (
          <Action key={source.workflowId ?? source.root + '/' + source.file} type="button" disabled={busy} className="workflow-location"
            onClick={() => void perform(async () => setItem({ source, preview: await previewFile(await store.ready(), source) }))}>
            <Text mono>{source.path ?? source.file}</Text>
          </Action>
        ))}
        {!busy && !files?.length ? <Text>{tr('No workflows yet')}</Text> : null}
        {error ? <Text tone="danger">{tr(error)}</Text> : null}
        <Button kind="secondary" disabled={busy} onClick={close}>Cancel</Button>
      </VStack>
    </Dialog>
  </>
}
