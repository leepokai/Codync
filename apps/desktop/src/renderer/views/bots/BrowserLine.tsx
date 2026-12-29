import { useState } from 'react'
import { fill } from '@shared/fill'
import type { Bot, BrowserState } from '@shared/models'
import { IconButton, Spinner } from '../../components/Controls'
import { Dialog } from '../../components/Overlay'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { BrowserSheet } from '../browser/BrowserCapsule'

/** Under a bot's *Browser* switch while it is on: how the browser's download goes, or opening it (`opens`, where the
 * computer offers the live view), to sign in before the bot needs it, and deleting what the bot keeps in it. */
export function BrowserLine({ bot, browser, opens = false, className }: { bot: Bot; browser: BrowserState; opens?: boolean; className?: string }) {
  const tr = useTr()
  const store = useStore()
  const [confirming, setConfirming] = useState(false)
  const [opening, setOpening] = useState(false)
  const [viewing, setViewing] = useState(false)
  const open = async () => {
    setOpening(true)
    if (await store.startBrowser(bot.id)) setViewing(true)
    setOpening(false)
  }
  const { state, percent, text } = browser.setup
  if (state === 'downloading') {
    return (
      <HStack gap={8} className={className}>
        <Text size="caption" tone="secondary" grow>{fill(tr('Downloading the browser: {percent}%'), { percent: String(percent ?? 0) })}</Text>
        <Spinner size={12} />
      </HStack>
    )
  }
  if (state === 'failed') {
    return (
      <HStack gap={8} className={className}>
        <Text size="caption" tone="danger" role="alert" grow>{tr(text ?? "The browser didn't start.")}</Text>
        <IconButton title="Try again" icon="arrow.clockwise" size={22} disabled={store.isOffline} onClick={() => store.installBrowser()} />
      </HStack>
    )
  }
  return (
    <HStack gap={8} className={className}>
      <Text size="caption" tone="secondary" grow>{tr('Browser data')}</Text>
      {opens && browser.open ? (opening ? <Spinner size={12} /> : <IconButton title="Open the browser" icon="globe" size={22} disabled={store.isOffline} onClick={() => void open()} />) : null}
      <IconButton title="Delete browser data" icon="trash" size={22} disabled={store.isOffline} onClick={() => setConfirming(true)} />
      <Dialog
        open={confirming}
        title={tr('Delete browser data?')}
        message={fill(tr("{name} is signed out of every site, and its cookies and downloads are deleted. This can't be undone."), { name: bot.name })}
        actions={[{ title: 'Delete', destructive: true, action: () => store.deleteBrowserData(bot) }]}
        onClose={() => setConfirming(false)}
      />
      <BrowserSheet id={bot.id} name={bot.name} open={viewing} onClose={() => setViewing(false)} />
    </HStack>
  )
}
