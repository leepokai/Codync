import { useEffect, useState } from 'react'
import { parseVersion } from '../../../shared/compat'
import { Button, CardSection, Reveal, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import { latestAvailable, RELEASES_PAGE, type ReleaseEntry } from '../../lib/release-history'
import { useIntlLocale, useTr } from '../../lib/use-language'
import { analytics, openLink } from '../../store/analytics'
import { releaseHistory } from '../../store/release-history'
import { MarkdownText } from '../chat/Markdown'
import './settings.css'

/** The app's public releases, newest first, under the update controls: the installed one and any newer one are
 * marked, and selecting a version shows the notes GitHub published for it (docs/features/release-history.md). */
export function ReleaseHistory({ installedVersion, availableVersion }: { installedVersion: string; availableVersion: string | null }) {
  const tr = useTr()
  const intl = useIntlLocale()
  const store = useModel(releaseHistory)
  const [selected, setSelected] = useState<string | null | undefined>(undefined)
  useEffect(() => releaseHistory.open(), [])

  const releases = store.releases
  const newest = releases?.[0]?.version ?? null
  // The updater's answer when it has one, else the newest published release above the one installed: the list says
  // what is new even before the daily check asks.
  const available = latestAvailable(installedVersion, newest, availableVersion)
  const installed = parseVersion(installedVersion)?.join('.') ?? null

  useEffect(() => {
    if (!releases) return
    setSelected((current) => current !== null && releases.some((release) => release.version === current) ? current : releases[0]?.version ?? null)
  }, [releases])

  useEffect(() => {
    if (selected) analytics.track({ event: 'release_notes_opened' })
  }, [selected])

  const date = new Intl.DateTimeFormat(intl, { dateStyle: 'medium' })

  return (
    <CardSection
      title="Release history"
      footer={(
        <button className="settings-link" onClick={() => openLink(RELEASES_PAGE, 'github')}>
          {tr('All releases on GitHub')}
        </button>
      )}
    >
      <div className="release-history">
        {releases === null ? (
          store.failed ? <ReleaseFailure /> : <LoadingReleaseHistory />
        ) : (
          <>
            {releases.length === 0
              ? <Text tone="secondary">{tr('No releases have been published yet.')}</Text>
              : (
                  <div className="release-list">
                    {releases.map((release) => {
                      const open = release.version === selected
                      const badge = release.version === installed ? 'installed' : release.version === available ? 'available' : null
                      return (
                        <div key={release.version} className="release-entry">
                          <button
                            className="release-summary"
                            aria-expanded={open}
                            onClick={() => setSelected(open ? null : release.version)}
                          >
                            <Text className="release-version" weight="semibold" tone="text">{release.version}</Text>
                            {badge ? (
                              <span className={`release-badge ${badge}`}>
                                {tr(badge === 'installed' ? 'Installed' : 'Available')}
                              </span>
                            ) : null}
                            <span className="release-spacer" />
                            <ReleaseDate release={release} format={date} />
                            <Icon name="chevron.down" size={9} weight="semibold" color="var(--tertiary)" className={`release-chevron${open ? ' open' : ''}`} />
                          </button>
                          <Reveal show={open} animateOnMount={false}>
                            <div className="release-notes">
                              {release.notes.trim()
                                ? <MarkdownText text={release.notes} />
                                : <Text tone="secondary">{tr('This release has no notes yet.')}</Text>}
                            </div>
                          </Reveal>
                        </div>
                      )
                    })}
                  </div>
                )}
            {store.failed ? <ReleaseFailure afterList /> : null}
          </>
        )}
      </div>
    </CardSection>
  )
}

function LoadingReleaseHistory() {
  const tr = useTr()
  return (
    <div className="release-state">
      <Spinner />
      <Text tone="secondary">{tr('Loading release history…')}</Text>
    </div>
  )
}

/** The feed failed; `afterList` when it does so with a kept list above it. The update controls stay as they are. */
function ReleaseFailure({ afterList = false }: { afterList?: boolean }) {
  const tr = useTr()
  return (
    <div className={`release-state${afterList ? ' release-error' : ''}`}>
      <Text tone="attention" grow>{tr("Couldn't load release history.")}</Text>
      <Button kind="secondary" onClick={() => void releaseHistory.refresh()} disabled={releaseHistory.loading}>
        Retry
      </Button>
    </div>
  )
}

function ReleaseDate({ release, format }: { release: ReleaseEntry; format: Intl.DateTimeFormat }) {
  if (!release.date) return null
  return <time className="release-date" dateTime={release.date}>{format.format(new Date(release.date))}</time>
}
