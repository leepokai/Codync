import { Icon } from '../components/Icon'
import { usePresence } from '../components/Overlay'
import { HStack } from '../components/Stack'
import { Text } from '../components/Text'
import { useModel } from '../lib/observable'
import { demoNotice } from './notice'
import './demo-notice.css'

/** The web demo's notice for what only the installed app does: slides up at the bottom, goes by itself. English, like the demo's story. */
export function DemoNoticeView() {
  useModel(demoNotice)
  const { mounted, shown } = usePresence(demoNotice.visible, 250)
  if (!mounted) return null
  return (
    <HStack key={demoNotice.shown} gap={8} role="status" className={`demo-notice${shown ? ' shown' : ''}`} onClick={() => demoNotice.hide()}>
      <Icon name="info.circle" size={15} color="var(--secondary)" />
      <Text size="callout" tone="text">Install Codync to do this. The web demo only shows it.</Text>
    </HStack>
  )
}
