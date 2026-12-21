import { Action } from '../../components/Primitives'
import { Fragment, useEffect, useState } from 'react'
import type { Screen } from '@shared/analytics'
import { APPEARANCES, type Appearance } from '@shared/appearance'
import { DEVICE_LEVELS, type DeviceLevel } from '@shared/alerts'
import { islandLabel } from '@shared/island'
import { VOICE_SHORTCUTS, VOICE_TAPS, type VoiceShortcut } from '@shared/voice-shortcut'
import { Button, CardForm, CardSection, ChoicePicker, IconButton, ProgressBar, Switch, ValueRow } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { HStack, IconSlot, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import { appLanguages, languageTitle } from '../../../shared/l10n'
import { useTr } from '../../lib/use-language'
import { DEFAULT_TEXT_SIZE, prefs, TEXT_SIZES, usePref } from '../../lib/prefs'
import { useAccount } from '../../store/account'
import { analytics, openLink, useScreenViewed } from '../../store/analytics'
import { StoreContext, useApp } from '../../store/context'
import { SwitchRow } from '../bots/parts'
import { ComputerBadge } from '../ComputerBadge'
import { UpdateButton, useUpdates } from '../UpdateButton'
import { appUpdateDetail } from '../../lib/host-update'
import { ComputersView } from './ComputersView'
import { NetworkView } from './NetworkView'
import { errorText, isMac, thisMac } from './parts'
import { UsageSection } from './UsageLimits'
import { VoiceChatSettingsView } from './VoiceChatSettingsView'
import { ComputerAccessView } from '../computer-access/ComputerAccessView'
import { FormSheet } from '../marketplace/pieces'
import { AnalyticsSheet } from './AnalyticsSheet'
import { BotTransferSection } from './BotTransferSection'

/** The chat window's settings pages. Computers, Network and Usage are each an entry of the window's rail; the rest
 * are the Settings entry's, listed in its sidebar (ChatGPT's settings layout). */
export type SettingsPage = 'general' | 'computers' | 'network' | 'access' | 'voice' | 'usage' | 'updates'

const thisComputer = isMac ? 'This Mac' : 'This computer'
const pages: { id: SettingsPage; title: string; group: string; icon: string }[] = [
  { id: 'general', title: 'General', group: 'Personal', icon: 'gearshape' },
  { id: 'computers', title: 'Computers & devices', group: thisComputer, icon: 'desktopcomputer' },
  { id: 'network', title: 'Network', group: thisComputer, icon: 'codync.network' },
  { id: 'access', title: 'Computer access', group: thisComputer, icon: 'hand.raised' },
  { id: 'voice', title: 'Voice chat', group: 'Personal', icon: 'waveform' },
  { id: 'usage', title: 'Usage', group: 'Personal', icon: 'gauge.with.dots.needle.33percent' },
  { id: 'updates', title: 'Updates', group: thisComputer, icon: 'arrow.down.circle' },
]

/** Each page as `screen_viewed` names it; Computer access and Voice chat report themselves. */
const pageScreens: Record<SettingsPage, Screen | null> = { general: 'settings', updates: 'settings', computers: 'computers', network: 'settings', usage: 'usage', access: null, voice: null }

/** The pages with an entry of their own in the window's rail: each shows alone, without the sidebar. */
const OWN_ENTRY: readonly SettingsPage[] = ['computers', 'network', 'usage']

/** One settings page under its title; `setPage` turns the Settings entry's sidebar to another of its pages. */
export function SettingsView({ page, setPage }: { page: SettingsPage; setPage: (page: SettingsPage) => void }) {
  const tr = useTr()
  const current = pages.find((p) => p.id === page)!
  const listed = pages.filter((p) => !OWN_ENTRY.includes(p.id))
  useScreenViewed(pageScreens[page])
  return (
    <div className="settings tw:flex tw:h-full tw:bg-background tw:relative">
      {OWN_ENTRY.includes(page) ? null : (
        <nav className="settings-sidebar tw:w-50 tw:flex-none tw:flex tw:flex-col tw:gap-0.5 tw:[padding:30px_10px_10px] tw:bg-surface">
          {['Personal', thisComputer].map((group) => (
            <Fragment key={group}>
              <div className="settings-group tw:[font-size:var(--text-callout)] tw:font-medium tw:text-tertiary tw:[padding:0_10px_4px] tw:[&:not(:first-child)]:pt-4">{tr(group)}</div>
              {listed.filter((p) => p.group === group).map((item) => (
                <Action key={item.id} className={`settings-item tw:flex tw:items-center tw:gap-2.5 tw:h-8 tw:py-0 tw:px-2.5 tw:[border-radius:var(--radius-s)] tw:[font-size:var(--text-body)] tw:text-text tw:[transition:background-color_var(--hover)] tw:[&.selected]:[background:rgba(var(--text-rgb),_0.08)] ${item.id === page ? 'selected' : ''}`} aria-current={item.id === page ? 'page' : undefined} onClick={() => setPage(item.id)}>
                  <IconSlot width={18} tone="secondary">
                    <Icon name={item.icon} size={13} />
                  </IconSlot>
                  <Text truncate grow>{tr(item.title)}</Text>
                </Action>
              ))}
            </Fragment>
          ))}
        </nav>
      )}
      <div className="settings-main tw:flex-1 tw:min-w-0 tw:flex tw:flex-col">
        <HStack gap={12} className="settings-title tw:[padding:30px_56px_12px_32px]">
          <Icon name={current.icon} size={30} weight="medium" />
          <Text as="h2" size={24} weight="semibold" tone="text">{tr(current.title)}</Text>
        </HStack>
        <div key={page} className="settings-page tw:[&_>_.computer-access]:h-full tw:flex-1 tw:min-h-0 tw:py-0 tw:px-4.5">
          <PageContent page={page} />
        </div>
      </div>
    </div>
  )
}

function PageContent({ page }: { page: SettingsPage }) {
  const tr = useTr()
  const app = useApp()
  switch (page) {
    case 'access':
      return <ComputerAccessView />
    case 'general':
      return <GeneralSettings />
    case 'computers':
      return <ComputersView />
    case 'network':
      return <NetworkView />
    case 'voice':
      return app.local ? (
        <StoreContext.Provider value={app.local}>
          <VoiceChatSettingsView showsHeader={false} />
        </StoreContext.Provider>
      ) : (
        <CardForm>
          <Text tone="secondary">{tr(isMac ? "Voice keys are kept by This Mac's host, which isn't running." : "Voice keys are kept by {computer}'s host, which isn't running.").replaceAll('{computer}', () => thisMac)}</Text>
        </CardForm>
      )
    case 'usage':
      return (
        <CardForm>
          <UsageLimitsList />
        </CardForm>
      )
    case 'updates':
      return <UpdateSettings />
  }
}

/** Account, window and app preferences. */
function GeneralSettings() {
  const account = useAccount()
  const [appearance, setAppearance] = useState<Appearance>('system')
  useEffect(() => void window.codync.app.appearance().then(setAppearance), [])
  const [textSize, setTextSize] = usePref(prefs.textSize)
  const [language, setLanguage] = usePref(prefs.appLanguage)
  const systemLanguage = typeof navigator === 'undefined' ? 'en' : navigator.language
  const [usageIconStyle, setUsageIconStyle] = usePref(prefs.usageIconStyle)
  const [agentLogos, setAgentLogos] = usePref(prefs.agentLogos)
  const [agentPortrait, setAgentPortrait] = usePref(prefs.agentPortrait)
  const [thinkingDetails, setThinkingDetails] = usePref(prefs.thinkingDetails)
  const [routineRuns, setRoutineRuns] = usePref(prefs.routineRuns)
  const [voiceTap, setVoiceTap] = usePref(prefs.voiceShortcutTap)
  const [showInDock, setShowInDock] = useState(true)
  useEffect(() => void window.codync.app.showInDock().then(setShowInDock), [])
  const [launchAtLogin, setLaunchAtLogin] = useState(false)
  useEffect(() => void window.codync.app.launchAtLogin().then(setLaunchAtLogin), [])
  const [level, setLevel] = useState<DeviceLevel>('off')
  useEffect(() => void window.codync.notifications.level().then(setLevel), [])
  const [notificationsBlocked, setNotificationsBlocked] = useState(false)
  useEffect(() => {
    // Read again on coming back from Windows Settings, as the phones do with their permission.
    const read = () => void window.codync.notifications.blocked().then(setNotificationsBlocked)
    read()
    window.addEventListener('focus', read)
    return () => window.removeEventListener('focus', read)
  }, [])
  const showBlocked = notificationsBlocked && level !== 'off'
  const [island, setIsland] = useState(false)
  useEffect(() => void window.codync.island.enabled().then(setIsland), [])
  const [voiceShortcut, setVoiceShortcut] = useState<VoiceShortcut>('off')
  useEffect(() => void window.codync.speech.shortcut().then(setVoiceShortcut), [])
  const tr = useTr()

  return (
    <CardForm>
      <CardSection title="Account" footer={account.errorMessage}>
        <div className="settings-row tw:flex tw:items-center tw:gap-2.5 tw:w-full">
          <Icon name="person.crop.circle" size={26} color="var(--secondary)" />
          <VStack grow className="settings-stack tw:flex tw:flex-col tw:[gap:1px] tw:min-w-0">
            <Text truncate>
              {account.isSignedIn ? (account.user?.email ?? tr(`Signed in`)) : tr(`Not signed in`)}
            </Text>
            <Text size="caption" tone="secondary">
              {account.isSignedIn ? tr(`Reach your computers from anywhere`) : tr(`Sign in to reach your computers from anywhere`)}
            </Text>
          </VStack>
          {account.isSignedIn ? (
            <Button kind="secondary" onClick={() => void account.signOut()} disabled={account.isBusy}>
              {account.isBusy ? 'Please wait…' : 'Sign out'}
            </Button>
          ) : (
            <>
              <Button kind="secondary" onClick={() => void account.signIn('apple')} disabled={account.isBusy}>
                Apple
              </Button>
              <Button kind="secondary" onClick={() => void account.signIn('google')} disabled={account.isBusy}>
                Google
              </Button>
              <Button kind="secondary" onClick={() => void account.signIn('github')} disabled={account.isBusy}>
                GitHub
              </Button>
            </>
          )}
        </div>
      </CardSection>
      <CardSection title="Appearance">
        <ValueRow label="Theme">
          <ChoicePicker selection={appearance} options={[...APPEARANCES]} onChange={(value) => void window.codync.app.setAppearance(value).then(setAppearance)} />
        </ValueRow>
        <ValueRow label="Text size">
          <ChoicePicker
            selection={textSize}
            options={TEXT_SIZES.map((s) => ({ id: s, label: s === DEFAULT_TEXT_SIZE ? tr('{size} pt (Default)').replace('{size}', String(s)) : `${s} pt` }))}
            onChange={setTextSize}
          />
        </ValueRow>
        <ValueRow label="Usage icons">
          <ChoicePicker selection={usageIconStyle} options={[{ id: 'character', label: 'Character' }, { id: 'original', label: 'Original' }]} onChange={setUsageIconStyle} />
        </ValueRow>
        <SwitchRow title="Show agent logos" detail="Marks each bot with its agent's logo when your bots use more than one agent." on={agentLogos} onChange={setAgentLogos} />
        <ValueRow label="Agent portrait" detail="Show each bot's agent picture, or keep your icon large with the agent's logo in the corner.">
          <ChoicePicker
            selection={agentPortrait}
            options={[{ id: 'original', label: 'Original picture' }, { id: 'icon', label: 'Icon with badge' }]}
            onChange={setAgentPortrait}
          />
        </ValueRow>
      </CardSection>
      <CardSection
        title="Language"
        footer="Choose the language for this device. Unsupported system languages use English."
      >
        <ValueRow label="App language">
          <ChoicePicker
            selection={language}
            options={appLanguages.map((id) => ({
              id,
              label: languageTitle(id, language, systemLanguage),
            }))}
            onChange={setLanguage}
          />
        </ValueRow>
      </CardSection>
      <CardSection title="Chat" footer="Show thinking details lets you unfold a working bot's thinking and steps from its status in the chat. Turning off Show routine runs hides the line each routine run leaves in the chat; its reply and a failure that needs you still show. Only changes this device.">
        <Switch on={thinkingDetails} onChange={setThinkingDetails}>
          Show thinking details
        </Switch>
        <Switch
          on={routineRuns}
          onChange={(on) => {
            setRoutineRuns(on)
            analytics.track({ event: 'routine_runs_shown', on })
          }}
        >
          Show routine runs
        </Switch>
      </CardSection>
      <CardSection title="System">
        {window.codync.platform === 'darwin' ? <Switch on={showInDock} onChange={(on) => void window.codync.app.setShowInDock(on).then(setShowInDock)}>Show in Dock</Switch> : null}
        {window.codync.notifications.supported ? (
          <ValueRow
            label="Notifications"
            detail={showBlocked ? 'Windows notifications are off for Codync, so none pop up. Turn them on in Windows Settings.' : 'A phone with Codync gets the same alerts, so this starts off. Nothing pops up while the chat is open.'}
          >
            {showBlocked ? <IconButton title="Open Windows Settings" icon="gearshape" onClick={() => void window.codync.notifications.openSettings()} /> : null}
            <ChoicePicker
              selection={level}
              options={DEVICE_LEVELS}
              onChange={(next) => {
                analytics.track({ event: 'notification_level_set', level: next })
                void window.codync.notifications.setLevel(next).then(setLevel)
              }}
            />
          </ValueRow>
        ) : null}
        {window.codync.island.supported ? (
          <Switch on={island} onChange={(on) => void window.codync.island.setEnabled(on).then(setIsland)}>
            {islandLabel(window.codync.platform)}
          </Switch>
        ) : null}
        {/* On-device speech, so macOS only. */}
        {window.codync.speech.available ? (
          <>
            <ValueRow
              label="Voice input shortcut"
              detail={voiceTap === 'stop' ? 'Talk to a bot from any app, then tap the key once more to stop without sending.' : 'Talk to a bot from any app, then tap the key once more to send.'}
            >
              <ChoicePicker selection={voiceShortcut} options={VOICE_SHORTCUTS} onChange={(s) => void window.codync.speech.setShortcut(s).then(setVoiceShortcut)} />
            </ValueRow>
            {voiceShortcut !== 'off' ? (
              <ValueRow label="Tap again to">
                <ChoicePicker selection={voiceTap} options={VOICE_TAPS} onChange={setVoiceTap} />
              </ValueRow>
            ) : null}
          </>
        ) : null}
        <Switch on={launchAtLogin} onChange={(on) => void window.codync.app.setLaunchAtLogin(on).then(setLaunchAtLogin)}>
          Open at login
        </Switch>
      </CardSection>
      <PrivacySettings />
      <BotTransferSection />
      {/* One row a link, as the card's other rows: the card is their fill, so they need none of their own. */}
      <CardSection title="Support">
        {([
          ['Help & documentation', 'https://github.com/leepokai/codync#readme', 'docs'],
          ['Report an issue', 'https://github.com/leepokai/codync/issues', 'issues'],
          ['Get Codync for mobile', 'https://apps.apple.com/app/id6760984418', 'app_store'],
        ] as const).map(([label, url, kind]) => (
          <Action key={kind} className="link-row tw:flex tw:items-center tw:gap-2 tw:[margin:-12px_-16px] tw:py-3 tw:px-4 tw:min-h-13 tw:text-left press" onClick={() => openLink(url, kind)}>
            <Text grow>{tr(label)}</Text>
            <Icon name="arrow.up.right.square" size={12} color="var(--tertiary)" />
          </Action>
        ))}
      </CardSection>
    </CardForm>
  )
}

/** Product analytics on this computer's host; only the computer itself may change it. */
function PrivacySettings() {
  const app = useApp()
  const local = useModel(app.local)
  const running = local !== null && local.connection.kind === 'online'
  const [about, setAbout] = useState(false)
  const tr = useTr()
  const setShared = (on: boolean) => void local?.setAnalytics(on).catch((e: unknown) => app.setError(errorText(e)))
  return (
    <>
      <CardSection title="Privacy" footer="Which features you use, never your messages, code or files. Helps us spot bugs sooner and make Codync better for you.">
        <HStack gap={4}>
          <span className={running ? undefined : 'settings-off tw:opacity-40'}>{tr('Share usage analytics')}</span>
          <IconButton title="About usage analytics" icon="info.circle" onClick={() => setAbout(true)} />
          <Switch on={local?.analytics === true} onChange={setShared} disabled={!running} label="Share usage analytics" className="settings-privacy-switch" />
        </HStack>
      </CardSection>
      <FormSheet open={about} onClose={() => setAbout(false)}>
        <AnalyticsSheet />
      </FormSheet>
    </>
  )
}

/** Every computer's usage limits, grouped by computer when there's more than one. */
function UsageLimitsList() {
  const tr = useTr()
  const app = useApp()
  const stores = app.computers.flatMap((c) => app.store(c.id) ?? [])
  const withUsage = stores.filter((s) => s.usage.providers.length > 0 || s.usage.services?.length)
  if (withUsage.length === 0) return <Text tone="secondary">{tr(`No usage information yet.`)}</Text>
  return (
    <>
      {withUsage.map((store) => (
        <UsageSection
          key={store.computer.id}
          title={<>
            <ComputerBadge computer={store.computer} size={16} />
            {store.hostName}
          </>}
          usage={store.usage}
          onShown={(id, shown) => void store.setUsageShown(id, shown).catch((e: unknown) => app.setError(errorText(e)))}
          onOrder={(ids) => store.setUsageOrder(ids).catch((e: unknown) => app.setError(errorText(e)))}
        />
      ))}
    </>
  )
}

/** The app's update check and preferences, the same as the menu bar's Updates menu. */
function UpdateSettings() {
  const tr = useTr()
  const app = useApp()
  const updates = useUpdates()
  if (!updates) return null
  const footer = updates.supported ? null : 'Updates are available in release builds.'
  const lastChecked = updates.lastCheck
    ? `Last checked ${new Date(updates.lastCheck).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })}`
    : null
  return (
    <CardForm>
      <CardSection title="Codync" footer={footer}>
        {[
          <ValueRow key="version" label="Version" detail={appUpdateDetail(updates.availableVersion, app.local?.hello?.keepsWork === true, lastChecked)}>
            <HStack as="span" gap={10}>
              <span>{window.codync.appVersion}</span>
              <UpdateButton updates={updates} />
            </HStack>
          </ValueRow>,
          ...(updates.downloadPercent !== null
            ? [
                <div key="progress" className="settings-row tw:flex tw:items-center tw:gap-2.5 tw:w-full settings-appear">
                  <ProgressBar value={updates.downloadPercent / 100} label={tr('Downloading Codync {version}').replaceAll('{version}', () => updates.availableVersion ?? '')} />
                </div>,
              ]
            : []),
          <Switch key="check" on={updates.autoCheck} onChange={(on) => window.codync.updates.setAutoCheck(on)} disabled={!updates.supported}>
            Automatically check for updates
          </Switch>,
          <Switch key="download" on={updates.autoDownload} onChange={(on) => window.codync.updates.setAutoDownload(on)} disabled={!updates.supported}>
            Automatically download and install
          </Switch>,
          ...(updates.error
            ? [
                <div key="error" className="settings-row tw:flex tw:items-center tw:gap-2.5 tw:w-full settings-appear">
                  <Text tone="attention" grow>{updates.error}</Text>
                  <Button kind="secondary" onClick={() => window.codync.updates.check()} disabled={updates.checking}>
                    Retry
                  </Button>
                </div>,
              ]
            : []),
        ]}
      </CardSection>
    </CardForm>
  )
}
