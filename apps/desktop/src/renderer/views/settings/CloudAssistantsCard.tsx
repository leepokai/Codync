import { useState } from 'react'
import { fill } from '@shared/fill'
import type { CloudAssistant } from '@shared/network'
import { CardSection, DropdownMenu } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Dialog } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { assistantDetail, limitAssistantName } from '../../lib/cloud-assistants'
import { useTr } from '../../lib/use-language'
import { NameDialog, type Naming } from '../NameDialog'

/**
 * The account's cloud assistant apps (ChatGPT, Claude, …), each with its name, address and domain, the same on every
 * computer, and how many letters wait for it on this computer. Renamed (a new address; what it may do doesn't change)
 * or forgotten from its `⋯` menu, by any device.
 */
export function CloudAssistantsCard({ assistants, disabled, rename, forget }: {
  assistants: CloudAssistant[]
  disabled: boolean
  rename: (a: CloudAssistant, name: string) => void
  forget: (a: CloudAssistant) => void
}) {
  const tr = useTr()
  const [naming, setNaming] = useState<Naming | null>(null)
  const [forgetting, setForgetting] = useState<CloudAssistant | null>(null)
  const ask = (a: CloudAssistant) =>
    setNaming({
      title: 'Rename assistant',
      name: a.address,
      message: "Its new address is used on every computer. What it may do doesn't change.",
      save: (name) => rename(a, name),
    })
  return (
    <>
      <CardSection title="Cloud assistants" footer="Assistant apps you connected to your Codync account, each with its own address on every computer.">
        {assistants.map((a) => (
          <HStack key={a.clientId} gap={10} className="settings-row tw:flex tw:items-center tw:gap-2.5 tw:w-full settings-appear">
            <Icon name="cloud" size={16} />
            <VStack grow className="settings-stack tw:flex tw:flex-col tw:[gap:1px] tw:min-w-0">
              <Text truncate>{a.label}</Text>
              <Text size="caption" tone="secondary" truncate>{assistantDetail(a)}</Text>
              {a.unread ? (
                <Text size="caption" tone="secondary">
                  {fill(tr(a.unread === 1 ? '{count} letter waiting' : '{count} letters waiting'), { count: String(a.unread) })}
                </Text>
              ) : null}
            </VStack>
            <DropdownMenu
              className="icon-button tw:grid tw:[place-items:center] tw:text-secondary tw:flex-none tw:[transition:background-color_var(--hover),_color_var(--hover),_transform_var(--press)] tw:[&:hover:not(:disabled)]:text-text tw:[&:hover:not(:disabled)]:[background:rgba(var(--text-rgb),_0.08)] tw:[&:active:not(:disabled)]:[background:rgba(var(--text-rgb),_0.14)] tw:[&:active:not(:disabled)]:[transform:scale(0.98)] tw:[&.selected]:bg-accent-fill tw:[&.selected]:text-on-accent tw:disabled:opacity-35"
              title={tr('More')}
              disabled={disabled}
              items={() => [
                { title: tr('Rename…'), verbatim: true, icon: 'pencil', action: () => ask(a) },
                { title: tr('Forget'), verbatim: true, icon: 'trash', destructive: true, action: () => setForgetting(a) },
              ]}
            >
              <Icon name="ellipsis" size={14} weight="medium" />
            </DropdownMenu>
          </HStack>
        ))}
      </CardSection>
      <NameDialog naming={naming} placeholder="Name" limit={limitAssistantName} clean={(typed) => typed.trim() || null} onClose={() => setNaming(null)} />
      <Dialog
        open={forgetting !== null}
        title={fill(tr('Forget {name}?'), { name: forgetting?.label ?? '' })}
        message={tr("It leaves your account on every computer, and its address is never used again. If it calls Codync again, it comes back with a new address.")}
        actions={forgetting ? [{ title: 'Forget', destructive: true, action: () => forget(forgetting) }] : []}
        onClose={() => setForgetting(null)}
      />
    </>
  )
}
