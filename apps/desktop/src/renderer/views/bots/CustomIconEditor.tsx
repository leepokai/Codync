import { TextInput } from '../../components/Primitives'
import { useId, useMemo, useRef, useState } from 'react'
import { Button, IconButton, Spinner } from '../../components/Controls'
import { CustomIcon } from '../../components/CustomIcon'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import { useStore } from '../../store/context'
import { IconEditor } from '../../store/icon-editor'
import { account, useAccount } from '../../store/account'
import { Dialog, usePresence } from '../../components/Overlay'
import { useTr } from '../../lib/use-language'
import { SwitchRow } from './parts'

/** Changes are saved immediately, independently of the bot's text settings. */
export function CustomIconEditor({ target }: { target: string }) {
  const store = useStore()
  const editor = useModel(useMemo(() => new IconEditor(store, target), [store, target]))
  const session = useAccount()
  const [needsSignIn, setNeedsSignIn] = useState(false)
  const requireAccount = (action: () => void) => { if (session.isSignedIn) action(); else setNeedsSignIn(true) }
  const [url, setURL] = useState('')
  const [showURL, setShowURL] = useState(false)
  const reveal = usePresence(showURL)
  const urlId = useId()
  const tr = useTr()
  const input = useRef<HTMLInputElement>(null)
  const icon = store.icons[target]
  const disabled = editor.busy || session.isBusy || !session.isReady || store.connection.kind !== 'online'
  if (!store.hello?.icons) return null
  return <VStack gap={10} className="custom-icon-editor tw:w-full tw:text-center tw:[&_.styled-button]:whitespace-nowrap">
    <Text size="subheadline" weight="semibold">{tr('Custom icon')}</Text>
    <HStack gap={8} wrap justify="center">
      <CustomIcon icon={icon} size={40} fallback={null} />
      <Button kind="secondary" disabled={disabled} onClick={() => requireAccount(() => input.current?.click())}>Upload from desktop</Button>
      <Button kind="secondary" disabled={disabled} onClick={() => requireAccount(() => setShowURL((shown) => !shown))}>Paste URL</Button>
      {icon && <Button disabled={disabled} onClick={() => void editor.save({ remove: true })}>Use default</Button>}
      {editor.busy && <Spinner />}
    </HStack>
    <TextInput ref={input} type="file" hidden accept="image/png,image/jpeg,image/webp,image/svg+xml"
      onChange={(event) => {
        const file = event.currentTarget.files?.[0]
        event.currentTarget.value = ''
        if (file) requireAccount(() => { void editor.save({ file }) })
      }} />
    {reveal.mounted && <div className={`custom-icon-url tw:flex tw:flex-col tw:gap-1.5 tw:opacity-0 tw:[transform:translateY(-4px)] tw:[transition:opacity_160ms_ease,_transform_160ms_ease] tw:[&.shown]:opacity-100 tw:[&.shown]:[transform:translateY(0)] tw:[&_label]:text-left tw:[&_label]:[font-size:13px] tw:[&_label]:text-secondary tw:[&_.field-box]:flex-1 tw:[&_.field-box]:min-w-0 tw:[&_.field-box]:w-0 tw:[&_.icon-button]:shrink-0 tw:[&_.icon-button]:[background:var(--bubble-user)] tw:motion-reduce:[transition:none] tw:motion-reduce:[transform:none] ${reveal.shown ? 'shown' : ''}`}
      onKeyDown={(event) => { if (event.key === 'Enter' && event.target instanceof HTMLInputElement && !event.nativeEvent.isComposing) { event.preventDefault(); if (!disabled && url.trim()) void editor.save({ url: url.trim() }) } }}>
      <label htmlFor={urlId}>{tr('Image URL')}</label>
      <HStack gap={8}>
        <TextInput id={urlId} className="field-box tw:block tw:w-full tw:py-2 tw:px-2.5 tw:bg-background tw:[border-radius:var(--radius-m)] tw:text-text tw:select-text tw:[cursor:text] tw:focus:[outline:2px_solid_var(--secondary)]" type="url" placeholder="https://…" value={url} disabled={disabled}
          autoFocus onChange={(event) => setURL(event.target.value)} />
        <IconButton title="Use URL" icon="arrow.up" size={36} disabled={disabled || !url.trim()}
          onClick={() => void editor.save({ url: url.trim() })} />
      </HStack>
    </div>}
    {icon && <SwitchRow title="Tint icon" detail="Turn off to keep the image's original colors." on={icon.tinted}
      onChange={(tinted) => { if (!disabled) void editor.save({ tinted }) }} />}
    <VStack gap={2} className="custom-icon-help tw:text-center">
      <Text size="caption" tone="secondary">{tr('PNG, JPEG, WebP up to 5 MiB; SVG up to 256 KiB.')}</Text>
      <Text size="caption" tone="secondary">{tr('Saved immediately. Custom images stay still.')}</Text>
    </VStack>
    <Dialog open={needsSignIn} title="Sign in required" message="Sign in to use custom images."
      onClose={() => setNeedsSignIn(false)} actions={[
        { title: 'Continue with Apple', action: () => { setNeedsSignIn(false); void account.signIn('apple') } },
        { title: 'Continue with Google', action: () => { setNeedsSignIn(false); void account.signIn('google') } },
        { title: 'Continue with GitHub', action: () => { setNeedsSignIn(false); void account.signIn('github') } },
      ]} />
    {(editor.error || session.errorMessage) && <Text size="caption" tone="danger">{editor.error || session.errorMessage}</Text>}
  </VStack>
}
