import type { ReactNode } from 'react'
import { Button, CardForm, CardSection, IconButton } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useScreenViewed } from '../../store/analytics'
import { useComputerAccess } from './use-computer-access'
import { AccessSteps } from './AccessSteps'
import './computer-access.css'

/** Under Settings' title or the setup sheet's (`onContinue`), in their card form. Permission requests remain explicit and local. */
export function ComputerAccessView({ onContinue }: { onContinue?: (ready: boolean) => void }) {
  const access = useComputerAccess()
  const tr = useTr()
  useScreenViewed('computer_access')
  const { screen, step } = access
  const mac = window.codync.platform === 'darwin'
  const windows = window.codync.platform === 'win32'
  const ready = step === 'ready'
  const helperReady = screen?.enabled === true && screen.connected && step !== 'background'
  const completed = windows ? Number(ready) : Number(helperReady) + (mac
    ? Number(screen?.capture === true) + Number(screen?.input === true)
    : Number(screen?.computerUse === true) - Number(helperReady) + Number(helperReady && screen?.capture === true))
  return (
    <section className="computer-access tw:overflow-auto tw:w-full tw:[&_.computer-access-lead]:[font-size:var(--text-body)] tw:[&_.computer-access-lead]:[max-width:60ch] tw:[&_.computer-access-lead]:py-0 tw:[&_.computer-access-lead]:px-0.5 tw:[&_.computer-access-lead]:mb-4 tw:[&_p]:text-secondary tw:[&_p]:[font-size:var(--text-callout)] tw:[&_p]:[line-height:1.6] tw:[&_p]:m-0 tw:[&_p]:[text-wrap:pretty] tw:[&_h2]:[font-size:var(--text-body)] tw:[&_h2]:[line-height:28px] tw:[&_h2]:font-semibold tw:[&_h2]:m-0 tw:[&_h2]:[transition:color_var(--fade)] tw:[&_.styled-button]:min-h-7.5 tw:[&_.styled-button]:[font-size:var(--text-caption)] tw:[&_.styled-button]:py-1.5 tw:[&_.styled-button]:px-3 tw:[&_.styled-button:focus-visible]:[outline:2px_solid_var(--text)] tw:[&_.styled-button:focus-visible]:[outline-offset:3px] tw:[&_.computer-access-inline-note]:[flex-basis:100%] tw:[&_.computer-access-inline-note]:[font-size:var(--text-caption)] tw:[&_.computer-access-inline-note]:mb-0.5 tw:[&_.card-section-footer_p]:[font-size:var(--text-caption)] tw:[&_.card-section-footer_p]:[line-height:1.4]" aria-label={tr('Computer access setup')}>
      <CardForm>
        <header className="computer-access-header tw:[&_>_:last-child]:mb-0">
          <p className="computer-access-lead">{tr(windows ? 'Let a bot work in your apps. You choose which bots can use this computer.' : 'Work in your apps with a bot, or access your screen from your phone. You choose which bots can use this computer.')}</p>
          {step === 'host' ? <AccessNotice title="Waiting for your computer" icon="desktopcomputer">
            Start or restart the host from Codync’s menu to continue. We’ll check again automatically.
          </AccessNotice> : null}
          {step === 'unavailable' ? <AccessNotice title="Codync Screen is missing" icon="desktopcomputer.trianglebadge.exclamationmark">
            Install the full Codync desktop app to finish setup.
          </AccessNotice> : null}
          {access.error ? <AccessNotice title="Couldn’t finish setup" icon="exclamationmark.circle" error>{access.error}</AccessNotice> : null}
        </header>
        <CardSection
          title={windows ? 'Availability' : 'Permissions'}
          accessory={<>
            <Text size="caption" tone="secondary" tabular>{ready ? tr('All set') : tr('{done} of {total} ready').replace('{done}', String(completed)).replace('{total}', String(mac ? 3 : windows ? 1 : 2))}</Text>
            <IconButton title="Check again" icon="arrow.clockwise" size={22} onClick={() => void access.refresh()} />
          </>}
          footer={<>
            <p>{tr(onContinue ? 'Permissions stay on this computer. You can change them later in Settings → Computer access.' : 'Permissions stay on this computer. Your other computers keep their own permissions.')}</p>
            <p>{tr('On iPhone, connect with a QR code or Ask Access. No SSH setup needed.')}</p>
          </>}
        >
          <div className="computer-access-steps tw:[&_.computer-access-row]:py-3.5 tw:[&_.computer-access-row]:px-0 tw:[&_.computer-access-row:first-child]:pt-1 tw:[&_.computer-access-row:last-child]:pb-1 tw:[&_h2]:font-medium"><AccessSteps access={access} /></div>
        </CardSection>
        {onContinue ? <footer className="computer-access-footer tw:flex tw:justify-end">
          <Button kind={ready ? 'primary' : 'secondary'} onClick={() => onContinue(ready)}>{tr(ready ? 'Continue' : 'Set up later')}{ready ? <Icon name="arrow.right" size={12} /> : null}</Button>
        </footer> : null}
      </CardForm>
    </section>
  )
}

export function AccessNotice({ title, icon, error = false, children }: { title: string; icon: string; error?: boolean; children: ReactNode }) {
  const tr = useTr()
  return <div className={`computer-access-notice tw:flex tw:items-start tw:gap-3 tw:bg-surface tw:[border-radius:var(--radius-l)] tw:py-3.5 tw:px-4 tw:mb-5 tw:[&_>_:first-child]:mt-0.5 tw:[&_>_:first-child]:text-secondary tw:[&_strong]:[font-size:var(--text-callout)] tw:[&_strong]:font-medium tw:[&_p]:[font-size:var(--text-caption)] tw:[&_p]:[margin-top:3px] tw:[&.error_strong]:text-danger tw:[&.error_>_:first-child]:text-danger ${error ? 'error' : ''}`} role={error ? 'alert' : 'status'}>
    <Icon name={icon} size={16} /><div><strong>{tr(title)}</strong><p>{typeof children === 'string' ? tr(children) : children}</p></div>
  </div>
}
