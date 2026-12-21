import { Action } from '../components/Primitives'
import { BetaTag, CardForm } from '../components/Controls'
import { Icon } from '../components/Icon'
import { ModalHeader, SheetPage } from '../components/Overlay'
import { HStack, VStack } from '../components/Stack'
import { Text } from '../components/Text'
import { useReduceMotion } from '../lib/theme'
import { useTr } from '../lib/use-language'
import type { useWhatsNew } from '../lib/use-whats-new'
import type { Feature } from '../lib/whats-new'
import { clipFailed, clipUrl } from '../lib/whats-new-clips'
import { openLink } from '../store/analytics'
import { FormSheet } from './marketplace/pieces'
import './whats-new.css'

/**
 * The highlights of the releases this device hasn't seen, once, over the chat window: each one's clip over its name
 * and a sentence about it, then the smaller changes (docs/features/whats-new.md).
 */
export function WhatsNewSheet({ open, due, close }: ReturnType<typeof useWhatsNew>) {
  const tr = useTr()
  return (
    <FormSheet open={open} onClose={close}>
      <SheetPage>
        <ModalHeader icon="sparkles" title={tr("What's new")}
          trailing={<Text size="callout" tone="secondary" tabular className="whats-new-version tw:mr-1.5">{due[0]?.version}</Text>} />
        <CardForm>
          {due.map((a) => (
            <VStack key={a.version} gap={24} align="stretch">
              {a.features?.map((feature) => <FeatureStory key={feature.title} feature={feature} />)}
              {a.notes?.length ? (
                <VStack gap={4} align="stretch">
                  <Text as="h3" size="body" weight="semibold" tone="text">{tr('Also in this release')}</Text>
                  {a.notes.map((note) => <Text key={note} size="body" tone="secondary">{tr(note)}</Text>)}
                </VStack>
              ) : null}
            </VStack>
          ))}
        </CardForm>
      </SheetPage>
    </FormSheet>
  )
}

/** One highlight: its looping clip, then its name and what it does. */
function FeatureStory({ feature }: { feature: Feature }) {
  const tr = useTr()
  const still = useReduceMotion()
  const clip = clipUrl(feature.media)
  const { film } = feature
  return (
    <VStack gap={8} align="stretch">
      {clip ? (
        <div className="whats-new-clip tw:relative tw:[aspect-ratio:16_/_9] tw:overflow-hidden tw:[border-radius:var(--radius-m)] tw:[background:#000] tw:[&_video]:block tw:[&_video]:w-full tw:[&_video]:h-full tw:[&_video]:object-cover">
          {/* A new element when Reduce Motion changes: `autoPlay` alone doesn't stop a clip that's playing. */}
          <video key={still ? 'still' : 'play'} src={clip} autoPlay={!still} muted loop playsInline aria-hidden onError={clipFailed} />
          {film ? (
            <Action className="whats-new-film tw:absolute tw:right-2 tw:bottom-2 tw:grid tw:[place-items:center] tw:w-7 tw:h-7 tw:[border:0] tw:rounded-full tw:[background:rgba(0,_0,_0,_0.55)] tw:[color:#fff]" title={tr('Watch the full video')} aria-label={tr('Watch the full video')} onClick={() => openLink(film, 'whats_new_film')}>
              <Icon name="play.fill" size={11} />
            </Action>
          ) : null}
        </div>
      ) : null}
      <HStack gap={7}>
        <Text as="h3" size="title2" weight="semibold" tone="text">{tr(feature.title)}</Text>
        {feature.beta ? <BetaTag /> : null}
      </HStack>
      <Text size="body" tone="secondary">{tr(feature.body)}</Text>
    </VStack>
  )
}
