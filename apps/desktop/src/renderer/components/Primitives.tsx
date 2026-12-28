import { createContext, useContext, type ComponentPropsWithRef } from 'react'
import { Toolbar } from '@base-ui/react/toolbar'
import { Button } from '@base-ui/react/button'
import { Input } from '@base-ui/react/input'
import { Form } from '@base-ui/react/form'
import { Fieldset } from '@base-ui/react/fieldset'
import { Toggle } from '@base-ui/react/toggle'

// Keep the DOM event and ref types at the call site. Only the design system chooses the render slot.
const InToolbar = createContext(false)

export function ToolRow({ vertical, ...props }: ComponentPropsWithRef<'div'> & { vertical?: boolean }) {
  return <InToolbar value><Toolbar.Root orientation={vertical ? 'vertical' : 'horizontal'} {...props} /></InToolbar>
}

export function Action(props: ComponentPropsWithRef<'button'>) {
  const Control = useContext(InToolbar) ? Toolbar.Button : Button
  return <Control {...props} />
}

// A single keyboard stop with pointer-only controls inside needs a non-native button root.
export function CardAction(props: Omit<Button.Props, 'render' | 'nativeButton'>) {
  return <Button nativeButton={false} render={<div />} {...props} />
}

export function ToggleAction({ pressed, ...props }: Omit<ComponentPropsWithRef<'button'>, 'value'> & { pressed: boolean }) {
  if (useContext(InToolbar)) return <Toolbar.Button render={<Toggle pressed={pressed} />} {...props} />
  return <Toggle pressed={pressed} {...props} />
}

export function TextInput(props: ComponentPropsWithRef<'input'>) {
  return <Input {...props} />
}

export function TextArea(props: ComponentPropsWithRef<'textarea'>) {
  return <Input render={<textarea {...props} />} />
}

export function EntryForm(props: ComponentPropsWithRef<'form'>) {
  return <Form {...props} />
}

export function FieldGroup(props: ComponentPropsWithRef<'fieldset'>) {
  return <Fieldset.Root {...props} />
}
