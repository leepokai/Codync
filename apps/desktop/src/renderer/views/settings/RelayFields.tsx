import { IconButton } from '../../components/Controls'
import { useTr } from '../../lib/use-language'
import { openLink } from '../../store/analytics'
import { CommitField, SavedField } from './CommitField'

/** The manual's section on running a relay of your own: what it needs, its setup and what it leaves out. */
const YOUR_OWN_RELAY = 'https://codync.dev/docs/remote-access#your-own-relay'

/** The computer's relay address, with a button that opens the manual on running one. */
export function RelayAddressRow({ url, disabled, save }: { url: string | null | undefined; disabled: boolean; save: (typed: string) => Promise<boolean> }) {
  return (
    <SavedField
      label="Relay address"
      info={<IconButton title="How to run your own relay" icon="info.circle" size={22} onClick={() => openLink(YOUR_OWN_RELAY, 'docs')} />}
      placeholder="https://"
      saved={url ?? ''}
      disabled={disabled}
      save={save}
    />
  )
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
