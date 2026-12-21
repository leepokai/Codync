import { Button, IconButton, SegmentedChoice } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Text } from '../../components/Text'
import { accessPages, accessPageReady } from '../../lib/access-onboarding'
import { useStarAsk } from '../../lib/use-star-ask'
import { useTr } from '../../lib/use-language'
import { useScreenViewed } from '../../store/analytics'
import { AccessNotice } from './ComputerAccessView'
import { AccessSteps } from './AccessSteps'
import { useAccessPage } from './use-access-page'
import { useComputerAccess } from './use-computer-access'
import appIcon from '../../../../resources/icon.png'
import './access-onboarding.css'

/** `onBack`: back to the way of signing in, from the first page. */
export function AccessOnboarding({ onContinue, onBack }: { onContinue: (ready: boolean) => void; onBack?: () => void }) {
  const access = useComputerAccess()
  const tr = useTr()
  const star = useStarAsk()
  const pages = accessPages(window.codync.platform)
  const { selection, setSelection, clear } = useAccessPage(pages.map((page) => page.id), access.step, access.screen)
  const index = pages.findIndex((page) => page.id === selection)
  const ready = access.step === 'ready'
  useScreenViewed('computer_access')

  const finish = () => {
    star.answer(false)
    clear()
    onContinue(ready)
  }
  const back = index > 0 ? () => setSelection(pages[index - 1]!.id) : onBack && (() => {
    clear()
    onBack()
  })

  return <section className="computer-access tw:overflow-auto tw:w-full tw:[&_.computer-access-lead]:[font-size:var(--text-body)] tw:[&_.computer-access-lead]:[max-width:60ch] tw:[&_.computer-access-lead]:py-0 tw:[&_.computer-access-lead]:px-0.5 tw:[&_.computer-access-lead]:mb-4 tw:[&_p]:text-secondary tw:[&_p]:[font-size:var(--text-callout)] tw:[&_p]:[line-height:1.6] tw:[&_p]:m-0 tw:[&_p]:[text-wrap:pretty] tw:[&_h2]:[font-size:var(--text-body)] tw:[&_h2]:[line-height:28px] tw:[&_h2]:font-semibold tw:[&_h2]:m-0 tw:[&_h2]:[transition:color_var(--fade)] tw:[&_.styled-button]:min-h-7.5 tw:[&_.styled-button]:[font-size:var(--text-caption)] tw:[&_.styled-button]:py-1.5 tw:[&_.styled-button]:px-3 tw:[&_.styled-button:focus-visible]:[outline:2px_solid_var(--text)] tw:[&_.styled-button:focus-visible]:[outline-offset:3px] tw:[&_.computer-access-inline-note]:[flex-basis:100%] tw:[&_.computer-access-inline-note]:[font-size:var(--text-caption)] tw:[&_.computer-access-inline-note]:mb-0.5 tw:[&_.card-section-footer_p]:[font-size:var(--text-caption)] tw:[&_.card-section-footer_p]:[line-height:1.4] access-onboarding tw:h-full tw:[padding:clamp(36px,_6vh,_60px)_24px_24px] tw:[&_.computer-access-row]:flex-col tw:[&_.computer-access-row]:items-center tw:[&_.computer-access-row]:text-center tw:[&_.computer-access-row]:[padding:0_16px_24px] tw:[&_.computer-access-badge]:w-16 tw:[&_.computer-access-badge]:h-16 tw:[&_.computer-access-badge]:[border-radius:var(--radius-xl)] tw:[&_.computer-access-badge]:[margin:0_auto_8px] tw:[&_.computer-access-row_h2]:[font-size:var(--text-title)] tw:[&_.computer-access-row_h2]:[line-height:1.3] tw:[&_.computer-access-row_h2]:[letter-spacing:-.5px] tw:[&_.computer-access-row_h2]:[margin:0_0_12px] tw:[&_.computer-access-row_h2]:text-text tw:[&_.computer-access-row_p]:max-w-95 tw:[&_.computer-access-row_p]:ml-auto tw:[&_.computer-access-row_p]:mr-auto tw:[&_.computer-access-row_p]:text-secondary tw:[&_.computer-access-actions]:justify-center tw:[&_.computer-access-actions]:mt-6 tw:[&_.styled-button]:min-h-9 tw:[&_.styled-button]:py-2 tw:[&_.styled-button]:px-4 tw:[&_.access-onboarding-note]:text-center tw:[&_.access-onboarding-note]:[font-size:var(--text-caption)] tw:[&_.access-onboarding-note]:mt-6" aria-label={tr('Computer access setup')}>
    <div className="access-onboarding-content tw:max-w-140 tw:m-auto">
      <header className="access-onboarding-header tw:flex tw:flex-col tw:items-center tw:gap-2 tw:mb-6 tw:text-center tw:[&_img]:mb-2">
        <img src={appIcon} width={80} height={80} alt="Codync" draggable={false} />
        <Text as="div" size="body" tone="secondary">{tr('Computer access')}</Text>
        <Text as="div" size="caption" tone="secondary">{access.computerName}</Text>
      </header>
      <div className="access-onboarding-picker tw:[&_.segmented]:rounded-full tw:[&_.segmented]:[padding:3px] tw:[&_.segmented-thumb]:rounded-full tw:[&_.segmented-thumb]:[transition:transform_460ms_var(--spring)] tw:[&_.segmented-option]:rounded-full tw:[&_.segmented-option]:min-w-0 tw:[&_.segmented-option]:py-3 tw:[&_.segmented-option]:px-1 tw:[&_.segmented-option]:[white-space:normal] tw:[&_.segmented-option]:wrap-anywhere tw:motion-reduce:[&_.segmented-thumb]:[transition:none]" role="group" aria-label={tr('Computer access setup')}>
        <SegmentedChoice selection={selection} options={pages} onChange={setSelection} />
      </div>
      <div className="access-onboarding-stage tw:grid tw:items-start tw:mt-8">
        {pages.map((page, i) => <div key={page.id}
          className={`access-onboarding-panel tw:[grid-area:1_/_1] tw:min-w-0 tw:[visibility:hidden] tw:opacity-0 tw:[transition:opacity_220ms_var(--ease-out),_transform_420ms_var(--ease-out),_visibility_420ms] tw:[&.before]:[transform:translateX(-24px)_scale(.98)] tw:[&.after]:[transform:translateX(24px)_scale(.98)] tw:[&.selected]:[visibility:visible] tw:[&.selected]:opacity-100 tw:[&.selected]:[transform:translateX(0)_scale(1)] tw:[&.selected]:[transition-delay:80ms] tw:motion-reduce:[transition:none] tw:motion-reduce:[transform:none] ${selection === page.id ? 'selected' : i < index ? 'before' : 'after'}`}
          inert={selection !== page.id} aria-hidden={selection !== page.id}>
          {page.id === 'star' ? <div className="access-onboarding-star tw:[&_h2]:[font-size:var(--text-title)] tw:[&_h2]:[line-height:1.3] tw:[&_h2]:[letter-spacing:-.5px] tw:[&_h2]:[margin:0_0_12px] tw:[&_h2]:text-text tw:[&_>_p]:max-w-95 tw:[&_>_p]:ml-auto tw:[&_>_p]:mr-auto tw:[&_>_p]:text-secondary tw:text-center tw:[padding:0_16px_24px] tw:[&_.styled-button]:[margin:24px_0_14px]">
            <div className="access-onboarding-star-icon tw:w-16 tw:h-16 tw:[border-radius:var(--radius-xl)] tw:[margin:0_auto_8px] tw:flex tw:items-center tw:justify-center tw:[background:var(--chrome-fill)] tw:mb-5.5"><Icon name="star" size={28} /></div>
            <h2>{tr('Star Codync on GitHub')}</h2>
            <p>{tr('Codync is free and open source. A star on GitHub is how other people find it.')}</p>
            <Button onClick={() => star.answer(true)}><Icon name="star" size={14} />{tr('Star on GitHub')}<Icon name="arrow.up.right.square" size={12} /></Button>
            <Text as="div" size="caption" tone="secondary">{tr(' (optional)').trim()}</Text>
          </div> : <>
            <AccessSteps access={access} selection={page.id} />
            {access.step === 'host' ? <AccessNotice title="Waiting for your computer" icon="desktopcomputer">Start or restart the host from Codync’s menu to continue. We’ll check again automatically.</AccessNotice> : null}
            {access.step === 'unavailable' ? <AccessNotice title="Codync Screen is missing" icon="desktopcomputer.trianglebadge.exclamationmark">Install the full Codync desktop app to finish setup.</AccessNotice> : null}
            {access.error ? <AccessNotice title="Couldn’t finish setup" icon="exclamationmark.circle" error>{access.error}</AccessNotice> : null}
            {['capture', 'input', 'portal'].includes(page.id) && ['enable', 'helper', 'background'].includes(access.step)
              && !accessPageReady(page.id, access.step, access.screen)
              ? <div className="access-onboarding-prerequisite tw:text-center"><Button kind="secondary" onClick={() => setSelection('helper')}>{tr('Enable Codync Screen')}</Button></div> : null}
          </>}
        </div>)}
      </div>
      <footer className="access-onboarding-footer tw:flex tw:items-center tw:gap-3 tw:justify-between tw:mt-6">
        <Text size="caption" tone="secondary" tabular>{index + 1} / {pages.length}</Text>
        <div className="access-onboarding-navigation tw:flex tw:items-center tw:gap-3">
          {back ? <IconButton title="Back" icon="chevron.left" onClick={back} /> : null}
          {selection !== 'star' ? <IconButton title="Check again" icon="arrow.clockwise" onClick={() => void access.refresh()} /> : null}
          <Button kind="secondary" onClick={() => selection === 'star' ? finish() : setSelection(pages[index + 1]!.id)}>
            {tr(selection === 'star' ? 'Get started' : accessPageReady(selection, access.step, access.screen) ? 'Continue' : 'Set up later')}<Icon name="arrow.right" size={12} />
          </Button>
        </div>
      </footer>
      <p className="access-onboarding-note">{tr('Permissions stay on this computer. You can change them later in Settings → Computer access.')}</p>
    </div>
  </section>
}
