import { useEffect, useState } from 'react'
import { WorkflowDefaults } from './WorkflowDefaults'
import { Button, ChoicePicker } from '../../components/Controls'
import { Dialog } from '../../components/Overlay'
import { TextArea, TextInput } from '../../components/Primitives'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import type { BotStore } from '../../store/bot-store'
import { previewWorkflowRun, startReviewedWorkflowRun, type ReviewChoice, type Reviewed } from './api'
import type { RunDetail, WorkflowDetail } from './workflow'

export function reviewBots(store: BotStore, workflow: WorkflowDetail) {
  const owner = workflow.starterOwner
  if (!owner) return store.roster.filter(bot => bot.kind === 'agent')
  const bot = store.bots.get(owner)
  return bot?.kind === 'agent' ? [bot] : []
}

export function WorkflowReview({ workflow, close, started }: {
  workflow: WorkflowDetail
  close: () => void
  started: (run: RunDetail) => void
}) {
  const tr = useTr()
  const store = useStore()
  const bots = reviewBots(store, workflow)
  const choices = [{ id: '', label: 'Default' }, ...Array.from(new Set(['claude', 'codex', ...bots.map(bot => bot.backend)]), id => ({ id, label: id }))]
  const [body, setBody] = useState<ReviewChoice>(() => ({
    id: workflow.id, baseRevision: workflow.revision, starter: workflow.starterOwner ?? '', overrides: { steps: {} },
  }))
  const [review, setReview] = useState<Reviewed>()
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const [input, setInput] = useState('{}')
  const [settings, setSettings] = useState(false)
  const [script, setScript] = useState(false)
  useEffect(() => {
    if (!body.starter) return
    let gone = false
    void store.ready().then(client => previewWorkflowRun(client, body)).then(value => {
      if (!gone) setReview(value)
    }).catch(reason => { if (!gone) setError(reason instanceof Error ? reason.message : String(reason)) })
    return () => { gone = true }
  }, [store, body])
  function change(next: ReviewChoice) {
    setReview(undefined)
    setError('')
    setBody(next)
  }
  function override(label: string, id: string) {
    const steps = { ...body.overrides.steps }
    if (id) steps[label] = { id }
    else delete steps[label]
    change({ ...body, overrides: { ...body.overrides, steps } })
  }
  async function start(remember: boolean) {
    if (!review || busy) return
    setBusy(true)
    try {
      const args: unknown = JSON.parse(input)
      const { run } = await startReviewedWorkflowRun(await store.ready(), body, review.digest, args, remember)
      started(run)
      close()
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason))
    } finally { setBusy(false) }
  }
  const approvalDisabled = !review || busy || settings
  const labelCounts = new Map<string, number>()
  for (const { bot, label } of review?.steps ?? []) {
    if (!bot && !label) {
      // An unnamed agent makes step overrides ambiguous for the whole workflow.
      labelCounts.clear()
      break
    }
    if (label) labelCounts.set(label, (labelCounts.get(label) ?? 0) + 1)
  }
  return (
    <Dialog open title={workflow.title} actions={[]} cancel={null} onClose={() => { if (!busy) close() }} cardClassName="workflow-script-dialog">
      <VStack gap={12} className="workflow-review">
        <Text mono>{[review?.file ?? workflow.location?.file, review?.branch].filter(Boolean).join(' · ')}</Text>
        <Button kind="secondary" onClick={() => setScript(!script)}>Script</Button>
        {script ? <TextArea readOnly aria-label={tr('Script')} value={review?.script ?? workflow.script ?? ''} className="workflow-input workflow-script" /> : null}
        <HStack gap={8}>
          <Text grow>{tr('Bot')}</Text>
          <ChoicePicker selection={body.starter} options={bots.map(bot => ({ id: bot.id, label: bot.name }))} onChange={starter => change({ ...body, starter })} />
        </HStack>
        <HStack gap={8}>
          <Text grow>{tr('Workflow')}</Text>
          <ChoicePicker selection={body.overrides.workflow?.id ?? ''} options={choices} onChange={id => change({ ...body, overrides: { workflow: id ? { id } : undefined, steps: {} } })} />
        </HStack>
        {review?.children.map(key => <Text key={key} mono>{key}</Text>)}
        {review?.steps.map(({ label, bot, chain }, i) => (
          <HStack key={i} gap={8}>
            <Text grow>{[label, bot, chain.map(item => [item.harness, item.model].filter(Boolean).join(' · ')).join(' → ')].filter(Boolean).join(' · ')}</Text>
            {!bot && label && labelCounts.get(label) === 1
              ? <ChoicePicker selection={body.overrides.steps[label]?.id ?? ''} options={choices} onChange={id => override(label, id)} /> : null}
          </HStack>
        ))}
        {settings ? <WorkflowDefaults choices={choices.slice(1)} done={() => { setSettings(false); change({ ...body }) }} />
          : <Button kind="secondary" disabled={busy} onClick={() => setSettings(true)}>Settings</Button>}
        <Text>{tr('Input')}</Text>
        <TextInput aria-label={tr('Input')} className="workflow-input" value={input} onChange={e => setInput(e.target.value)} />
        {error ? <Text tone="danger">{tr(error)}</Text> : null}
        <HStack gap={8}>
          <Button kind="secondary" disabled={busy} onClick={close}>Cancel</Button>
          <Button kind="secondary" disabled={approvalDisabled} onClick={() => void start(false)}>Allow once</Button>
          <Button disabled={approvalDisabled} onClick={() => void start(true)}>Always allow this version</Button>
        </HStack>
      </VStack>
    </Dialog>
  )
}
