import { appFormat } from '@shared/app-format'
import { useEffect, useState } from 'react'
import { Button } from '../../components/Controls'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { workflowActivity } from './api'
import type { WorkflowStep } from './workflow'

export function StepDuration({ step }: { step: WorkflowStep }) {
  if (step.startedAt == null || step.endedAt == null) return null
  return <Text tone="secondary" size="caption">{appFormat.length(Math.max(0, (step.endedAt - step.startedAt) / 1000))}</Text>
}

export function StepActivity({ step }: { step: WorkflowStep & { supportsActivity?: boolean } }) {
  return step.supportsActivity ? <Activity step={step} /> : null
}

function Activity({ step }: { step: WorkflowStep }) {
  const store = useStore()
  const tr = useTr()
  const [open, setOpen] = useState(false)
  const [cursor, setCursor] = useState<number>()
  const [log, setLog] = useState<{ text: string; before: number | null }>()
  const [error, setError] = useState('')
  useEffect(() => {
    if (!open) return
    let cancelled = false
    let timer: ReturnType<typeof setTimeout> | undefined
    const load = async () => {
      try {
        const client = await store.ready()
        if (cancelled) return
        const page = await workflowActivity(client, step.id, cursor)
        if (cancelled) return
        setLog(page)
        setError('')
        if (step.status === 'running' && cursor === undefined) timer = setTimeout(load, 3000)
      } catch (reason) {
        if (!cancelled) setError(reason instanceof Error ? reason.message : String(reason))
      }
    }
    void load()
    return () => { cancelled = true; clearTimeout(timer) }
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
