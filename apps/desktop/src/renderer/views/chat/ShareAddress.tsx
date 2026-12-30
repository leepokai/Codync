import { useState } from 'react'
import { Action } from '../../components/Primitives'
import { Button } from '../../components/Controls'
import { Text } from '../../components/Text'
import { recipients, shareAddress } from '../../lib/browser-share'
import { useModels } from '../../lib/observable'
import { useTr } from '../../lib/use-language'
import { useApp } from '../../store/context'

export function ShareAddress({ address, close }: { address: string; close: () => void }) {
  const app = useApp()
  const tr = useTr()
  const stores = [...app.stores.values()]
  useModels(stores)
  const choices = recipients(stores)
  const url = shareAddress(address)
  const [choice, select] = useState<typeof choices[number]>()
  const [state, setState] = useState<'ready' | 'sending' | 'failed' | 'done'>('ready')
  const current = choices.find((it) => it.store === choice?.store && it.id === choice.id && it.name === choice.name)
  const send = async () => {
    if (!url || !current || state !== 'ready') return
    setState('sending')
    setState(await current.store.shareBrowserAddress(current.id, url) ? 'done' : 'failed')
  }
  return (
    <section className="share-address" aria-label={tr('Share address')}>
      <Text weight="medium">{tr('Share address')}</Text>
      {url ? <>
        <Text className="selectable" dir="ltr">{url}</Text>
        <Text size="caption" tone="secondary">{tr('Only this address is shared. Links can grant access. Localhost opens on the chosen computer.')}</Text>
        {!choice && choices.map((it) => (
          <Action key={JSON.stringify([it.store.computer.id, it.id])} className="panel-choice press" onClick={() => select(it)}>
            <Text>{it.name}</Text>
          </Action>
        ))}
        {choice && <Text weight="medium">{choice.name}</Text>}
        <Text role="status">{state === 'done' ? tr('Opened in a new tab') : state === 'sending' ? tr('Loading…')
          : state === 'failed' || (choice && !current) ? tr('Unavailable') : !choices.length ? tr('No available browsers') : ''}</Text>
      </> : <Text role="alert">{tr('That is not a web address')}</Text>}
      <div className="share-buttons">
        <Button kind="secondary" onClick={close} disabled={state === 'sending'}>{state === 'ready' ? 'Cancel' : 'Close'}</Button>
        {url && current && state === 'ready' && <Button onClick={() => void send()}>Open in new tab</Button>}
      </div>
    </section>
  )
}
