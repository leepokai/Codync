import type { ReactNode } from 'react'
import type { ComputerAccess } from '../../store/computer-access'
import type { AccessPage, ComputerPermission } from '../../../shared/computer-access'
import { fill } from '../../../shared/fill'
import { Button, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { capability, viewingImpossible, whySentence } from '../../lib/screen-capability'
import { useTr } from '../../lib/use-language'

export function AccessSteps({ access, selection }: { access: ComputerAccess; selection?: AccessPage }) {
  const tr = useTr()
  const { screen, step } = access
  const mac = window.codync.platform === 'darwin'
  const windows = window.codync.platform === 'win32'
  const ready = step === 'ready'
  const canRequest = ['capture', 'input', 'portal', 'ready'].includes(step)
  const helperReady = screen?.enabled === true && screen.connected && step !== 'background'
  const request = (permission: ComputerPermission, title: string) => <RequestButton access={access} permission={permission} title={title} />
  return (
    <>
      {windows ? <>
        <AccessRow large={selection !== undefined} title="Computer control" icon="cursorarrow.motionlines" detail="Bots can use this computer. Windows running as administrator are out of reach." done={ready} />
        {selection ? null : <AccessRow title="Remote screen" icon="display" detail="Not on Windows yet." done={false} status="Not available" />}
      </> : !mac ? <LinuxSteps access={access} selection={selection} /> : <>
        {(!selection || selection === 'helper') ? <AccessRow large={selection !== undefined} title="Codync Screen" icon="desktopcomputer" detail="Runs in the background to share your screen and connect your controls." done={helperReady} active={['enable', 'helper', 'background'].includes(step)} status={step === 'background' ? 'Needs approval' : undefined}>
          {['enable', 'helper'].includes(step) ? <EnableButton access={access} /> : null}
          {step === 'background' ? <><p className="computer-access-inline-note tw:[&_strong]:font-medium tw:[&_strong]:text-text">{tr('Allow Codync to run in the background in Login Items.')}</p><Button onClick={() => access.openSettings('background')}>{tr('Open Login Items')} <Icon name="arrow.up.right.square" size={10} /></Button></> : null}
        </AccessRow> : null}
          {(!selection || selection === 'capture') ? <AccessRow large={selection !== undefined} title="Screen recording" icon="record.circle" detail="Lets Codync see your screen, including anything visible in your apps." done={screen?.capture === true} active={step === 'capture'}>
            {step === 'capture' ? <SettingsHint app={access.helperName} /> : null}
            {canRequest ? request('capture', 'Allow screen recording') : null}
            {access.requested.has('capture') ? <SettingsLink action={() => access.openSettings('capture')} /> : null}
          </AccessRow> : null}
          {(!selection || selection === 'input') ? <AccessRow large={selection !== undefined} title="Control apps" icon="cursorarrow.motionlines" detail="Lets Codync click, type and interact with apps on your behalf." done={screen?.input === true} active={step === 'input'}>
            {step === 'input' ? <SettingsHint app={access.helperName} control /> : null}
            {canRequest ? request('input', 'Allow computer control') : null}
            {access.requested.has('input') ? <SettingsLink action={() => access.openSettings('input')} /> : null}
          </AccessRow> : null}
      </>}
    </>
  )
}

/** Linux: bots working here and people watching are two things, each with its own gaps. */
function LinuxSteps({ access, selection }: { access: ComputerAccess; selection?: AccessPage }) {
  const tr = useTr()
  const { screen, step } = access
  const large = selection !== undefined
  const use = screen ? capability(screen, 'computerUse') : undefined
  const remote = screen ? capability(screen, 'remoteScreen') : undefined
  const controlled = screen?.computerUse === true
  // A host from before capabilities says it only through the step.
  const viewable = remote ? screen?.enabled === true && remote.level === 'full' : step === 'ready'
  const missing = remote?.reason === 'gstreamerMissing' ? remote.detail : undefined
  const viewing = missing ? fill(tr('To view this computer from your phone, install {name}, then check again.'), { name: missing })
    : (screen && viewingImpossible(screen, tr)) ?? (step === 'portal' ? 'Ready once the screen is shared.' : 'See and control this computer from your phone.')
  const share = step === 'portal' ? <RequestButton access={access} permission="portal" title="Choose screen and allow control" /> : null
  return <>
    {!selection || selection === 'portal' ? <AccessRow large={large} title="Screen sharing & control" icon="cursorarrow.motionlines" done={controlled} active={step === 'portal'}
      detail={!controlled ? 'Choose a screen and allow mouse and keyboard access. You can stop sharing at any time.'
        : (screen && use && whySentence(screen, use, tr)) ?? 'Bots can use this computer.'}>
      {share}
    </AccessRow> : null}
    {!selection || selection === 'helper' ? <AccessRow large={large} title="Remote screen" icon="display" detail={viewing} done={viewable} active={step === 'enable' || step === 'helper' || (step === 'portal' && controlled)}>
      {/* Where bots act without sharing (X11), the row above is done and only viewing needs it. */}
      {controlled ? share : null}
      {step === 'enable' || (step === 'helper' && !missing) ? <EnableButton access={access} /> : null}
    </AccessRow> : null}
  </>
}

function RequestButton({ access, permission, title }: { access: ComputerAccess; permission: ComputerPermission; title: string }) {
  const tr = useTr()
  return <Button kind={access.step === permission ? 'primary' : 'secondary'} disabled={access.busy !== null} onClick={() => void access.request(permission)}>
    {access.busy === permission ? <><Spinner /> {tr('Waiting for permission…')}</> : title}
  </Button>
}

function EnableButton({ access }: { access: ComputerAccess }) {
  const tr = useTr()
  return <Button disabled={access.busy !== null} onClick={() => void access.enable()}>
    {access.busy === 'enable' ? <><Spinner /> {tr('Starting…')}</> : access.step === 'helper' ? 'Start again' : 'Enable Codync Screen'}
  </Button>
}

function AccessRow({ title, icon, detail, done, active = false, status, children, large = false }: {
  title: string; icon: string; detail: string; done: boolean; active?: boolean; status?: string; children?: ReactNode; large?: boolean
}) {
  const tr = useTr()
  const label = tr(done ? 'Ready' : status ?? (active ? 'Needs access' : 'Waiting'))
  return <div className={`computer-access-row tw:flex tw:items-start tw:gap-3.5 tw:[&.current_.computer-access-badge]:[background:rgba(var(--text-rgb),_.12)] tw:[&.current_.computer-access-badge]:text-text tw:[&.granted_.computer-access-badge]:bg-accent-fill tw:[&.granted_.computer-access-badge]:text-on-accent ${done ? 'granted' : active ? 'current' : 'waiting'}`}>
    <span className="computer-access-badge tw:flex tw:items-center tw:justify-center tw:w-7 tw:h-7 tw:flex-none tw:rounded-full tw:[background:rgba(var(--text-rgb),_.06)] tw:text-tertiary tw:[transition:background_var(--fade),_color_var(--fade)]" role="img" aria-label={label} title={label}>
      {done ? <Icon name="checkmark" size={large ? 26 : 12} weight="bold" /> : <Icon name={icon} size={large ? 26 : 15} />}
    </span>
    <div className="computer-access-row-body tw:flex-1 tw:min-w-0">
      <h2>{tr(title)}</h2>
      <p>{tr(detail)}</p>
      {!done ? <div className="computer-access-actions tw:flex tw:flex-wrap tw:items-center tw:gap-2 tw:[&:not(:empty)]:mt-3">{children}</div> : null}
    </div>
  </div>
}

function SettingsHint({ app, control = false }: { app: string; control?: boolean }) {
  const tr = useTr()
  return <p className="computer-access-inline-note tw:[&_strong]:font-medium tw:[&_strong]:text-text">
    {tr('In System Settings, look for')} <strong>{app}</strong>.{control ? <> {tr('It may be listed under Device Control and Data Access or Accessibility.')}</> : null} {tr('Return here after granting access; if asked, allow the helper to restart.')}
  </p>
}

function SettingsLink({ action }: { action: () => void }) {
  const tr = useTr()
  return <Button kind="secondary" onClick={action}>{tr('Open System Settings')} <Icon name="arrow.up.right.square" size={10} /></Button>
}
