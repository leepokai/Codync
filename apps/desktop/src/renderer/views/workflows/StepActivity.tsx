import { useEffect, useState } from 'react'
import { Button } from '../../components/Controls'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { workflowActivity } from './api'
import type { WorkflowStep } from './workflow'

export function StepActivity({ step }: { step: WorkflowStep }) {
  const store = useStore()
  const tr = useTr()
  const [open, setOpen] = useState(false)
  const [cursor, setCursor] = useState<number>()
  const [log, setLog] = useState<{ text: string; before: number | null }>()
  const [error, setError] = useState('')
  useEffect(() => {
    if (!open) return
    let cancelled = false
    void store.ready().then(client => workflowActivity(client, step.id, cursor)).then(page => {
      if (!cancelled) { setLog(page); setError('') }
    }).catch(reason => {
      if (!cancelled) setError(reason instanceof Error ? reason.message : String(reason))
    })
    return () => { cancelled = true }
  }, [store, open, step.id, step.status, cursor])
  return (
    <VStack gap={4}>
      <Button onClick={() => { setCursor(undefined); setOpen(!open) }}>{open ? 'Show less' : 'Activity'}</Button>
      {open && error ? <Text tone="danger">{tr(error)}</Text> : null}
      {open && log ? <>
        {log.before !== null ? <Button onClick={() => setCursor(log.before ?? undefined)}>Load earlier messages</Button> : null}
        <div className="workflow-activity"><Text>{log.text || tr('No messages yet.')}</Text></div>
      </> : null}
    </VStack>
  )
}
