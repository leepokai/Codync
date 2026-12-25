import { Icon } from '../../components/Icon'
import { Action } from '../../components/Primitives'
import { Text } from '../../components/Text'
import { PRIVATE_RELAY_GUIDE } from '../../lib/relay-address'
import { useTr } from '../../lib/use-language'
import { openLink } from '../../store/analytics'
import { CommitField, SavedField } from './CommitField'

export function PrivateRelayGuide({ inline = false }: { inline?: boolean }) {
  const tr = useTr()
  const label = tr('Private relay setup guide')
  const open = () => openLink(PRIVATE_RELAY_GUIDE, 'docs')
  if (inline) return <Action className="settings-link" onClick={open}><Text size="footnote">{label}</Text></Action>
  return (
    <Action className="link-row press" onClick={open}>
      <Text grow>{label}</Text>
      <Icon name="arrow.up.right.square" size={12} color="var(--tertiary)" />
    </Action>
  )
}

/** The computer's relay address. */
export function RelayAddressRow({ url, disabled, save }: { url: string | null | undefined; disabled: boolean; save: (typed: string) => Promise<boolean> }) {
  return <SavedField label="Relay address" placeholder="https://" saved={url ?? ''} disabled={disabled} save={save} />
}

/** A private relay's registration token. Write-only: the field only says whether one is saved. */
export function RelayTokenRow({ tokenSet, disabled, save }: { tokenSet: boolean; disabled: boolean; save: (token: string) => void }) {
  const tr = useTr()
  return (
    <CommitField
      label="Relay token"
      password
      placeholder={tokenSet ? tr('Saved. Type a new one to replace it.') : tr("The token from the relay's setup")}
      defaultValue=""
      disabled={disabled}
      commit={(input) => {
        const typed = input.value
        input.value = ''
        save(typed)
      }}
    />
  )
}
