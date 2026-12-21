import { useContext, useState } from 'react'
import type { Bot } from '@shared/models'
import { fill } from '@shared/fill'
import { Button, IconButton, Reveal, RowLabel, Spinner, Switch } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Dialog, DialogField } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import {
  canChange, foldersChange, hasSandboxSwitch, isOn, rowState, rowStatus, sandboxChange, shownGrant, switchChange,
  toggleChange, typedFolder, type ComputerRow, type Grant,
} from '../../lib/bot-computers'
import { useTr } from '../../lib/use-language'
import type { BotComputersModel } from '../../store/bot-computers'
import { useStore } from '../../store/context'
import { useBotComputers } from '../../store/use-bot-computers'
import { ComputerBadge } from '../ComputerBadge'
import { OpenNetwork } from '../NavRail'

/** A folder being typed for a computer: added to its list, or the first one as its switch turns on. */
interface Adding {
  row: ComputerRow
  turningOn: boolean
}

/**
 * The computers this bot could use besides its own (the bot's Computer tab, and its settings): one card each with its
 * state and a switch; on, what it may do there (Files, Shell, Use the computer), in which folders, and what it runs
 * there now. The grants live on each computer: a change is asked of it, and reads "Waiting for Allow on vps" until
 * someone allows it there. Nothing shows from a host without remote computers.
 */
export function OtherComputers({ bot }: { bot: Bot }) {
  const tr = useTr()
  const store = useStore()
  const model = useBotComputers(store, bot.id)
  const [adding, setAdding] = useState<Adding | null>(null)
  const [path, setPath] = useState('')
  if (!model || model.phase === 'unsupported') return null
  const folder = typedFolder(path)
  const add = () => {
    if (!adding || !folder) return
    const change = adding.turningOn ? switchChange(adding.row, true, [folder]) : foldersChange(adding.row, folder, true)
    setAdding(null)
    void model.change(change)
  }
  const askFolder = (row: ComputerRow, turningOn: boolean) => {
    setPath('')
    setAdding({ row, turningOn })
  }
  return (
    <VStack gap={8} className="other-computers">
      <HStack gap={8} className="other-computers-title tw:[padding:6px_2px_0]">
        <Text as="h3" size="body" weight="semibold" tone="text" grow>{tr('Other computers')}</Text>
        {model.phase === 'loading' ? <Spinner size={12} /> : null}
      </HStack>
      <Body model={model} askFolder={askFolder} />
      <Dialog
        open={adding !== null}
        title={adding ? (adding.turningOn ? fill(tr('Turn on {computer}'), { computer: adding.row.computer }) : tr('Add folder')) : ''}
        message={adding ? fill(tr('The full path of a folder on {computer} the bot may work in, such as /srv/app.'), { computer: adding.row.computer }) : null}
        actions={[{ title: 'Add', disabled: !folder, action: add }]}
        onClose={() => setAdding(null)}
      >
        <DialogField value={path} onChange={setPath} onSubmit={add} placeholder={tr('Paste an absolute path')} label={tr('Folder path')} />
      </Dialog>
    </VStack>
  )
}

/** What the section holds once read: the rows, or why there are none. */
function Body({ model, askFolder }: { model: BotComputersModel; askFolder: (row: ComputerRow, turningOn: boolean) => void }) {
  const tr = useTr()
  const openNetwork = useContext(OpenNetwork)
  if (model.phase === 'failed') {
    return (
      <HStack gap={8} className="outlined-card tw:[border:1px_solid_var(--border)] tw:[border-radius:var(--radius-l)] tw:[&.dashed]:[border-style:dashed] tw:[&.follow-up-card]:[padding:10px_8px_10px_14px] other-computers-note tw:py-3 tw:px-3.5">
        <Text size="caption" tone="danger" grow role="alert">{model.error ?? ''}</Text>
        <IconButton title="Try again" icon="arrow.clockwise" onClick={() => void model.load()} />
      </HStack>
    )
  }
  const view = model.view
  if (!view) return null
  if (!view.inNetwork) {
    return (
      <VStack gap={6} className="outlined-card tw:[border:1px_solid_var(--border)] tw:[border-radius:var(--radius-l)] tw:[&.dashed]:[border-style:dashed] tw:[&.follow-up-card]:[padding:10px_8px_10px_14px] other-computers-note tw:py-3 tw:px-3.5">
        <Text size="caption" tone="secondary">{tr('Add this computer to a network to let its bots work on other computers.')}</Text>
        {openNetwork ? <Button kind="link" className="other-computers-link tw:self-start" onClick={openNetwork}>Network</Button> : null}
      </VStack>
    )
  }
  if (!view.computers.length) {
    return <Text as="div" size="caption" tone="secondary" className="outlined-card tw:[border:1px_solid_var(--border)] tw:[border-radius:var(--radius-l)] tw:[&.dashed]:[border-style:dashed] tw:[&.follow-up-card]:[padding:10px_8px_10px_14px] other-computers-note tw:py-3 tw:px-3.5">{tr("No other computers in this computer's networks yet.")}</Text>
  }
  return <>{view.computers.map((row) => <ComputerCard key={row.computerId || row.computer} model={model} row={row} askFolder={askFolder} />)}</>
}

/** One computer: its name and state with the switch, then (on) what the bot may do and run there. */
function ComputerCard({ model, row, askFolder }: { model: BotComputersModel; row: ComputerRow; askFolder: (row: ComputerRow, turningOn: boolean) => void }) {
  const tr = useTr()
  const state = rowState(row)
  const busy = model.busy.has(row.computer)
  const ready = canChange(row) && !busy
  const on = isOn(row)
  const refused = model.refused.get(row.computer)
  const toggle = (value: boolean) => (value ? askFolder(row, true) : void model.change(switchChange(row, false)))
  return (
    <VStack gap={0} className={`outlined-card tw:[border:1px_solid_var(--border)] tw:[border-radius:var(--radius-l)] tw:[&.dashed]:[border-style:dashed] tw:[&.follow-up-card]:[padding:10px_8px_10px_14px] other-computer tw:py-1 tw:px-0 tw:[font-size:var(--text-body)] tw:text-text tw:[&.unavailable]:opacity-60 tw:[&_.switch]:flex-none tw:[&_.switch]:w-auto ${state === 'tooOld' ? ' unavailable' : ''}`}>
      <HStack gap={8} className="other-computer-header tw:py-2 tw:px-3.5">
        <ComputerBadge computer={null} size={20} />
        <Text weight="medium" truncate grow>{row.computer}</Text>
        {busy ? <Spinner size={12} /> : null}
        <Text size="caption" tone={state === 'ready' || state === 'waiting' ? 'secondary' : 'attention'} truncate>{rowStatus(row, tr, Date.now())}</Text>
        <Switch label={row.computer} on={on} disabled={!ready} onChange={toggle} />
      </HStack>
      <Reveal show={on && state !== 'tooOld'}>
        <Grants model={model} row={row} ready={ready} askFolder={askFolder} />
      </Reveal>
      <Reveal show={state === 'waiting'}>
        <Text as="div" size="caption" tone="attention" className="other-computer-line tw:[padding:0_14px_8px]">{fill(tr('Waiting for Allow on {computer}'), { computer: row.computer })}</Text>
      </Reveal>
      <Reveal show={!!refused}>
        <Text as="div" size="caption" tone="danger" role="alert" className="other-computer-line tw:[padding:0_14px_8px]">{refused ?? ''}</Text>
      </Reveal>
    </VStack>
  )
}

/** The toggles, the folders and what runs there, for a computer the bot has (or asked for). */
function Grants({ model, row, ready, askFolder }: { model: BotComputersModel; row: ComputerRow; ready: boolean; askFolder: (row: ComputerRow, turningOn: boolean) => void }) {
  const tr = useTr()
  const grant = shownGrant(row)
  const name = { computer: row.computer }
  const set = (which: Grant, on: boolean) => void model.change(toggleChange(row, which, on))
  const running = row.jobs.filter((j) => j.running)
  return (
    <VStack gap={0} className="other-computer-grants">
      <GrantRow label="Files" detail={fill(tr('Reads and changes files in its folders on {computer}.'), name)} on={grant?.files ?? false} disabled={!ready} set={(on) => set('files', on)} />
      <GrantRow label="Shell" detail={fill(tr('Runs commands on {computer} as its user.'), name)} on={grant?.shell ?? false} disabled={!ready} set={(on) => set('shell', on)} />
      <SandboxRow model={model} row={row} ready={ready} />
      <GrantRow
        label="Use the computer"
        detail={row.computerUse ? fill(tr("Sees and controls {computer}'s screen, signed-in apps included."), name) : fill(tr('Set up Computer access on {computer} first.'), name)}
        on={grant?.screen ?? false}
        // Turning it off stays possible when that computer can't serve it anymore.
        disabled={!ready || (!row.computerUse && !grant?.screen)}
        set={(on) => set('screen', on)}
      />
      <VStack gap={2} className="other-computer-list tw:[padding:6px_14px_8px]">
        <HStack gap={8}>
          <Text size="caption" weight="medium" tone="secondary" grow>{tr('Folders')}</Text>
          <IconButton title="Add folder" icon="plus" size={22} disabled={!ready} onClick={() => askFolder(row, false)} />
        </HStack>
        {(grant?.folders ?? []).map((folder) => (
          <HStack key={folder} gap={6} className="other-computer-item tw:min-h-6">
            <Icon name="folder" size={11} color="var(--tertiary)" />
            <Text size="caption" mono tone="text" truncate grow title={folder}>{folder}</Text>
            <IconButton title="Remove folder" icon="minus.circle" size={22} disabled={!ready} onClick={() => void model.change(foldersChange(row, folder, false))} />
          </HStack>
        ))}
      </VStack>
      <Reveal show={running.length > 0}>
        <VStack gap={2} className="other-computer-list tw:[padding:6px_14px_8px]">
          <Text size="caption" weight="medium" tone="secondary">{tr('Now')}</Text>
          {running.map((job) => (
            <HStack key={job.job} gap={6} className="other-computer-item tw:min-h-6">
              <Icon name="terminal" size={11} color="var(--tertiary)" />
              <Text size="caption" mono tone="text" truncate grow title={job.cwd}>{job.command}</Text>
              <IconButton title="Stop" icon="stop.fill" size={22} disabled={!ready} onClick={() => void model.stop(row.computer, job.job)} />
            </HStack>
          ))}
        </VStack>
      </Reveal>
    </VStack>
  )
}

/** Under Shell: the Sandbox switch with what it keeps the commands to, or what turning it off gives up; or that the
 * computer can't run one. Nothing from an older computer, which ignores the switch. */
function SandboxRow({ model, row, ready }: { model: BotComputersModel; row: ComputerRow; ready: boolean }) {
  const tr = useTr()
  const grant = shownGrant(row)
  const name = { computer: row.computer }
  const unsupported = (grant?.shell ?? false) && row.sandboxSupport === 'unsupported'
  const on = grant?.sandbox !== 'off'
  const detail = on
    ? tr("Its commands can change only its folders on {computer}; your credentials and Codync's data stay hidden.")
    : tr("Off: its commands reach everything {computer}'s user can, Codync's data included, so its folder limits no longer hold.")
  const gaps = row.sandboxSupport === 'partial' && on && row.sandboxGaps ? fill(tr('Not held on {computer}: {reason}'), { ...name, reason: row.sandboxGaps }) : ''
  return (
    <>
      <Reveal show={hasSandboxSwitch(row)}>
        <VStack gap={0}>
          <GrantRow label="Sandbox" detail={fill(detail, name)} on={on} disabled={!ready} set={(value) => void model.change(sandboxChange(row, value))} />
          <Reveal show={gaps !== ''}>
            <Text as="div" size="caption" tone="secondary" className="other-computer-line tw:[padding:0_14px_8px]">{gaps}</Text>
          </Reveal>
        </VStack>
      </Reveal>
      <Reveal show={unsupported}>
        <Text as="div" size="caption" tone="attention" className="other-computer-line tw:[padding:0_14px_8px]">{fill(tr("{computer} can't run the sandbox: its commands run as its user, without one."), name)}</Text>
      </Reveal>
    </>
  )
}

/** One grant's switch, with what it gives in a line under it. */
function GrantRow({ label, detail, on, disabled, set }: { label: string; detail: string; on: boolean; disabled: boolean; set: (on: boolean) => void }) {
  return (
    <HStack gap={12} className="other-computer-grant tw:py-2 tw:px-3.5">
      <RowLabel grow label={label} detail={detail} />
      <Switch label={label} on={on} disabled={disabled} onChange={set} />
    </HStack>
  )
}
