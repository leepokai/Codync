import type { ReactNode } from 'react'
import { TextInput } from '../../components/Primitives'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'

/**
 * A settings row whose field saves when it loses focus; Enter blurs it. Uncontrolled, so a host
 * status event never overwrites what is being typed. `info` follows the label: a button on what goes in the field.
 */
export function CommitField(props: { label: string; info?: ReactNode; placeholder: string; defaultValue: string; password?: boolean; disabled: boolean; commit: (input: HTMLInputElement) => void }) {
  const tr = useTr()
  return (
    <div className="settings-row settings-appear">
      <HStack gap={4}>
        <Text tone="text">{tr(props.label)}</Text>
        {props.info}
      </HStack>
      <TextInput
        className="settings-field"
        aria-label={tr(props.label)}
        type={props.password ? 'password' : undefined}
        autoComplete={props.password ? 'off' : undefined}
        placeholder={props.placeholder}
        defaultValue={props.defaultValue}
        spellCheck={false}
        disabled={props.disabled}
        onBlur={(e) => props.commit(e.currentTarget)}
        onKeyDown={(e) => {
          if (e.key === 'Enter') e.currentTarget.blur()
        }}
      />
    </div>
  )
}

/**
 * A `CommitField` over a value the computer keeps (`saved`): a newly saved one resets the field, a refused one
 * (`save` answers false) puts the saved one back, and an unchanged one isn't sent.
 */
export function SavedField({ label, info, placeholder, saved, disabled, save }: { label: string; info?: ReactNode; placeholder: string; saved: string; disabled: boolean; save: (typed: string) => Promise<boolean> }) {
  return (
    <CommitField
      key={saved}
      label={label}
      info={info}
      placeholder={placeholder}
      defaultValue={saved}
      disabled={disabled}
      commit={(input) => {
        if (input.value.trim() === saved) return
        void save(input.value).then((kept) => {
          if (!kept) input.value = saved
        })
      }}
    />
  )
}
