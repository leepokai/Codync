import { useEffect } from 'react'
import { Button, IconButton } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { HStack, IconSlot, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { thisMac } from './parts'
import { useSSH } from './ssh-model'

/**
 * Under Over SSH: asks whether Codync may read `~/.ssh/config`, then lists the hosts in it that
 * aren't SSH computers yet, each with Add (`add` opens the editor with that host).
 */
export function SSHConfigSuggestions({ add }: { add: (host: string) => void }) {
  const tr = useTr()
  const ssh = useSSH()
  useEffect(() => void ssh.loadConfig(), [ssh])

  if (ssh.config?.access === 'ask') {
    return (
      // The buttons line up under the text, the icon with its first line.
      <div className="settings-card tw:p-4 tw:w-full tw:bg-surface tw:[border-radius:var(--radius-l)] tw:mb-2 tw:flex tw:flex-col tw:gap-2 settings-appear">
        <HStack align="flex-start" gap={10}>
          <IconSlot width={22} tone="secondary" className="ssh-config-icon tw:h-5 tw:items-center">
            <Icon name="magnifyingglass" size={13} />
          </IconSlot>
          <VStack grow gap={12}>
            <VStack className="settings-stack tw:flex tw:flex-col tw:[gap:1px] tw:min-w-0">
              <Text size="callout" weight="medium">{tr('Find computers in your SSH config?')}</Text>
              <Text size="caption" tone="secondary">
                {tr('Codync reads ~/.ssh/config on {name} to list its hosts. Nothing is sent anywhere, and nothing connects until you add one.').replaceAll('{name}', tr(thisMac))}
              </Text>
            </VStack>
            <HStack gap={8}>
              <Button onClick={() => void ssh.answerConfig('allowed')}>Allow</Button>
              <Button kind="secondary" onClick={() => void ssh.answerConfig('denied')}>Not now</Button>
            </HStack>
          </VStack>
        </HStack>
      </div>
    )
  }
  return (
    <>
      {ssh.newConfigHosts.map((h) => (
        <div key={h.alias} className="settings-card tw:p-4 tw:w-full tw:bg-surface tw:[border-radius:var(--radius-l)] tw:mb-2 tw:flex tw:flex-col tw:gap-2 settings-appear">
          <div className="settings-row tw:flex tw:items-center tw:gap-2.5 tw:w-full">
            <IconSlot width={22} tone="secondary">
              <Icon name="terminal" size={13} />
            </IconSlot>
            <VStack grow className="settings-stack tw:flex tw:flex-col tw:[gap:1px] tw:min-w-0">
              <Text size="callout" weight="medium">{h.alias}</Text>
              <Text size="caption" tone="secondary">
                {[h.hostname && `${h.user ? `${h.user}@` : ''}${h.hostname}`, tr('In your SSH config')].filter(Boolean).join(' · ')}
              </Text>
            </VStack>
            <IconButton title="Add" icon="plus" onClick={() => add(h.alias)} />
          </div>
        </div>
      ))}
    </>
  )
}
