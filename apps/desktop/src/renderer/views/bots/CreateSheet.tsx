import { useState, type ReactNode } from 'react'
import { Button, ChoicePicker, Spinner } from '../../components/Controls'
import { ModalHeader, useDismiss } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import type { ComputerChoice } from '../computer-choice'
import { errorText } from './drafts'
import './bots.css'

/** Making what a form asks for: `submit` does it and closes the sheet, or leaves in `error` why it couldn't. `complete` is
 * whether the form has all it takes. */
export function useCreation(create: () => Promise<void>, complete = true) {
  const store = useStore()
  const dismiss = useDismiss()
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const ready = complete && !saving && store.connection.kind === 'online'
  const submit = () => {
    if (!ready) return
    setSaving(true)
    setError(null)
    create()
      .then(dismiss)
      .catch((e: unknown) => setError(errorText(e)))
      .finally(() => setSaving(false))
  }
  return { ready, saving, error, submit }
}

/** The sheet a bot or a group is made in: the form under its title, then the computer it is made on and Cancel / Create. */
export function CreateSheet({ title, creation, computer, className, children }: {
  title: string
  creation: ReturnType<typeof useCreation>
  computer: ComputerChoice | null
  className?: string
  children: ReactNode
}) {
  const tr = useTr()
  const dismiss = useDismiss()
  const { ready, saving, submit } = creation
  return (
    <VStack className={`create-sheet ${className ?? ''}`}>
      <ModalHeader title={tr(title)} />
      {children}
      <HStack gap={8} wrap justify="flex-end" className="create-footer">
        {computer ? (
          <HStack gap={8} grow="words">
            <Text tone="secondary">{tr(`On`)}</Text>
            <ChoicePicker selection={computer.selection} options={computer.options} onChange={computer.onChange} />
          </HStack>
        ) : null}
        <HStack gap={8}>
          <Button kind="secondary" onClick={dismiss}>Cancel</Button>
          <Button onClick={submit} disabled={!ready}>{saving ? <Spinner color="currentColor" /> : 'Create'}</Button>
        </HStack>
      </HStack>
    </VStack>
  )
}
