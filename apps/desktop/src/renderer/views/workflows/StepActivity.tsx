import { appFormat } from '@shared/app-format'
import { useEffect, useRef, useState } from 'react'
import { IconButton } from '../../components/Controls'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { workflowActivity } from './api'
import type { WorkflowStep } from './workflow'

export function stepDuration(step: WorkflowStep) {
  if (step.startedAt == null || step.endedAt == null) return null
  return appFormat.length(Math.max(0, (step.endedAt - step.startedAt) / 1000))
}

export function StepDuration({ step }: { step: WorkflowStep }) {
  const duration = stepDuration(step)
  return duration && <Text tone="secondary" size="caption" tabular>{duration}</Text>
}

export function StepActivity({ step }: { step: WorkflowStep }) {
  return step.supportsActivity ? <Activity step={step} /> : null
}

function Activity({ step }: { step: WorkflowStep }) {
  const [open, setOpen] = useState(false)
  return <VStack gap={4}>
    <IconButton title={open ? 'Show less' : 'Activity'} icon={open ? 'chevron.up' : 'text.bubble'} onClick={() => setOpen(!open)} />
    {open && <ActivityLog step={step} />}
  </VStack>
}

export function ActivityLog({ step, paused = false }: { step: WorkflowStep; paused?: boolean }) {
  const store = useStore()
  const tr = useTr()
  const firstRead = useRef(true)
  const [cursor, setCursor] = useState<number>()
  const [log, setLog] = useState<{ text: string; before: number | null }>()
  const [error, setError] = useState('')
  useEffect(() => {
    if (paused) return
    let cancelled = false
    let timer: ReturnType<typeof setTimeout> | undefined
    const load = async () => {
      try {
        const client = await store.ready()
        if (cancelled) return
        const opened = firstRead.current
        firstRead.current = false
        const page = await workflowActivity(client, step.id, cursor, opened)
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
  }, [store, step.id, step.status, cursor, paused])
  return (
    <VStack gap={4}>
      {error ? <Text tone="danger">{tr(error)}</Text> : null}
      {log ? <>
        {log.before !== null ? <IconButton title="Load earlier messages" icon="arrow.up" onClick={() => setCursor(log.before ?? undefined)} /> : null}
        <div className="workflow-activity"><Text>{log.text || tr('No messages yet.')}</Text></div>
      </> : null}
    </VStack>
  )
}
