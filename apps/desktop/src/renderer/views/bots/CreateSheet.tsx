import { useState, type ReactNode } from 'react'
import { Button, Spinner } from '../../components/Controls'
import { ModalHeader, useDismiss } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { errorText } from './drafts'
import './bots.css'

/** Making what a form asks for: `submit` does it and closes the sheet, or leaves in `error` why it couldn't. `able` is
 * whether it can be made now. */
export function useCreation(create: () => Promise<void>, able: boolean) {
  const dismiss = useDismiss()
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const ready = able && !saving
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

/** "On MacBook Pro" around what names the computer, in the order the language has it. */
export function OnComputer({ children }: { children: ReactNode }) {
  const [before, after] = useTr()('On {computer}').split('{computer}').map((words) => words.trim())
  return (
    <>
      {before ? <Text tone="secondary">{before}</Text> : null}
      {children}
      {after ? <Text tone="secondary">{after}</Text> : null}
    </>
  )
}

/** The sheet a bot or a group is made in: the form under its title, then the computer it is made on and Cancel / Create. */
export function CreateSheet({ title, creation, on, footnote, className, children }: {
  title: string
  creation: ReturnType<typeof useCreation>
  /** Says or picks the computer; none where there is only one. */
  on?: ReactNode
  /** What there is to say of that computer, over it. */
  footnote?: ReactNode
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
      <VStack gap={8} className="create-footer">
        {footnote}
        <HStack gap={8} wrap justify="flex-end">
          {on ? <HStack gap={8} grow="words" className="create-home">{on}</HStack> : null}
          <HStack gap={8}>
            <Button kind="secondary" onClick={dismiss}>Cancel</Button>
            <Button onClick={submit} disabled={!ready}>{saving ? <Spinner color="currentColor" /> : 'Create'}</Button>
          </HStack>
        </HStack>
      </VStack>
    </VStack>
  )
}
