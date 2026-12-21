import { Icon } from '../components/Icon'
import { usePresence } from '../components/Overlay'
import { HStack } from '../components/Stack'
import { Text } from '../components/Text'
import { useModel } from '../lib/observable'
import { DEMO_NOTICE, demoNotice } from './notice'

/** The web demo's notice for what only the installed app does: slides up at the bottom, goes by itself. English, like the demo's story. */
export function DemoNoticeView() {
  useModel(demoNotice)
  const { mounted, shown } = usePresence(demoNotice.visible, 250)
  if (!mounted) return null
  return (
    <HStack gap={8} role="status" className={`demo-notice tw:fixed tw:[left:50%] tw:bottom-7 tw:z-10000 tw:py-2.5 tw:px-4 tw:rounded-full tw:bg-sheet tw:[box-shadow:var(--shadow-l)] tw:cursor-default tw:opacity-0 tw:[transform:translate(-50%,_12px)_scale(0.97)] tw:[transition:opacity_0.22s_var(--ease-out),_transform_0.22s_var(--ease-out)] tw:[&.shown]:opacity-100 tw:[&.shown]:[transform:translate(-50%,_0)_scale(1)] ${shown ? ' shown' : ''}`} onClick={() => demoNotice.hide()}>
      <Icon name="info.circle" size={15} color="var(--secondary)" />
      <Text size="callout" tone="text">{DEMO_NOTICE}</Text>
    </HStack>
  )
}
