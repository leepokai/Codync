import { useEffect, useState } from 'react'
import { Button, ChoicePicker, Stepper } from '../../components/Controls'
import { TextInput } from '../../components/Primitives'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { saveWorkflowDefaults, workflowDefaults } from './api'

export function WorkflowDefaults({ choices, done }: {
  choices: { id: string; label: string }[]
  done: () => void
}) {
  const tr = useTr()
  const store = useStore()
  const [value, setValue] = useState<Awaited<ReturnType<typeof workflowDefaults>>>()
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  useEffect(() => {
    let gone = false
    void store.ready().then(workflowDefaults).then(result => {
      if (!gone) setValue(result)
    }).catch(reason => { if (!gone) setError(reason instanceof Error ? reason.message : String(reason)) })
    return () => { gone = true }
  }, [store])
  async function save() {
    if (!value || busy) return
    setBusy(true)
    try {
      await saveWorkflowDefaults(await store.ready(), value.modelNames, value.stepsAtOnce)
      done()
    } catch (reason) { setError(reason instanceof Error ? reason.message : String(reason)) } finally { setBusy(false) }
  }
  if (!value) return <Text>{error ? tr(error) : tr('Loading…')}</Text>
  const { modelNames, stepsAtOnce } = value
  return (
    <VStack gap={8}>
      <Text weight="semibold">{tr('This computer')}</Text>
      {Object.entries(modelNames).map(([name, pick]) => {
        const update = (next: typeof pick) => setValue({ ...value, modelNames: { ...modelNames, [name]: next } })
        const options = choices.some(item => item.id === pick.id) ? choices : [...choices, { id: pick.id, label: pick.id }]
        return (
          <HStack key={name} gap={8}>
            <Text mono>{name}</Text>
            <ChoicePicker selection={pick.id} options={options} onChange={id => update(id === 'claude' ? { id, model: name } : { id })} />
            <TextInput className="workflow-input" aria-label={name} placeholder={tr('Model')} value={pick.model ?? ''} onChange={e => update({ ...pick, model: e.target.value || null })} />
          </HStack>
        )
      })}
      <HStack gap={8}>
        <Text grow>{tr('Steps at once')}</Text>
        <Stepper min={1} max={16} label="Steps at once" value={stepsAtOnce} onChange={steps => setValue({ ...value, stepsAtOnce: steps })} />
      </HStack>
      {error ? <Text tone="danger">{tr(error)}</Text> : null}
      <HStack gap={8}>
        <Button kind="secondary" disabled={busy} onClick={done}>Cancel</Button>
        <Button disabled={busy} onClick={() => void save()}>Save</Button>
      </HStack>
    </VStack>
  )
}
