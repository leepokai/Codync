import { Action, EntryForm, TextInput } from '../../components/Primitives'
import { useRef } from 'react'
import { fill } from '@shared/fill'
import { noticeReply, type IslandBot, type IslandNotice, type IslandPermission } from '@shared/island'
import { CharacterAvatar } from '../../components/Avatar'
import { Button, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { ScrollPage } from '../../components/PageFrame'
import { DictationBar } from '../../components/DictationBar'
import { Text } from '../../components/Text'
import { ThinkingOrb } from '../../components/ThinkingOrb'
import { useCompositionReset } from '../../lib/use-composition-reset'
import { useModel } from '../../lib/observable'
import { useTr } from '../../lib/use-language'
import { avatarColor, withAlpha } from '../../lib/theme'
import type { IslandModel } from './island-model'
import { useArrivals, useFlip, useSwap } from './island-motion'
import { AgentRow, AMBER, badgeOf, BigCharacter, GREEN, KeyHint, MiniColumn, moodOf, RED, StateBadge, StatusDot, stepIcon } from './island-parts'

const veil = (color: string, alpha: number) => `radial-gradient(120% 90% at 50% 130%, ${withAlpha(color, alpha)}, ${withAlpha(color, 0)} 70%)`

/**
 * Closed over the notch: the bot in focus on the left wing; the others (or its state) on the
 * right. With no notch to hide, the middle says what's going on.
 */
export function Wings({ model, peek }: { model: IslandModel; peek: boolean }) {
  const tr = useTr()
  const focus = model.focus
  const others = model.others(4)
  const swap = useSwap(focus?.ref)
  const arrivals = useArrivals(others.map((b) => b.ref))
  const cluster = useRef<HTMLSpanElement>(null)
  useFlip(cluster)
  if (!focus) return null
  const label = focus.status === 'needsYou' ? tr('Needs you') : fill(tr('{count} working'), { count: String(model.activeCount) })
  return (
    <div className={`island-wings ${peek ? 'peeking' : ''}`}>
      {model.screen.notch || peek ? null : <span className="island-wings-label">{label}</span>}
      <span className="island-wing-left">
        <span key={focus.ref} className={`island-wing-avatar ${swap}`}>
          <CharacterAvatar customIcon={focus.customIcon} shape={focus.shape} color={focus.color} size={peek ? 18 : 20} mood={moodOf(focus)} dark />
          {peek ? null : <StateBadge badge={badgeOf(focus)} small />}
        </span>
      </span>
      {peek ? null : (
        <span className="island-wing-right">
          {others.length ? (
            <span ref={cluster} className="island-cluster">
              {others.map((b) => (
                <span key={b.ref} data-flip={b.ref} className={`island-cluster-bot ${arrivals.has(b.ref) ? 'island-swap' : ''}`}>
                  <CharacterAvatar customIcon={b.customIcon} shape={b.shape} color={b.color} size={11} mood={moodOf(b)} dark />
                  {b.status === 'needsYou' ? <StatusDot bot={b} /> : null}
                </span>
              ))}
            </span>
          ) : focus.status === 'needsYou' ? (
            <span className="island-dot needs-you" />
          ) : (
            <ThinkingOrb size={14} color="#F5F6F8" />
          )}
        </span>
      )}
    </div>
  )
}

/** The bot in focus with its latest steps, and the other bots as pills. */
export function Overview({ model }: { model: IslandModel }) {
  const tr = useTr()
  const focus = model.focus
  const others = model.others(4)
  const swap = useSwap(focus?.ref)
  const arrivals = useArrivals(others.map((b) => b.ref))
  const pills = useRef<HTMLDivElement>(null)
  useFlip(pills)
  if (!focus) return null
  const steps = focus.steps.length ? focus.steps : [{ title: focus.detail, kind: 'other' }]
  return (
    <div className="island-row-cards">
      <Action className={`island-card island-focus ${others.length ? '' : 'alone'}`} onClick={() => model.openBot(focus.ref)} title={tr('Open conversation')}>
        <span key={focus.ref} className={`island-swap-slot ${swap}`}>
          <BigCharacter bot={focus} size={70} mood={moodOf(focus)} badge={badgeOf(focus)} />
          <span className="island-focus-text">
            <AgentRow color={focus.color} name={focus.name} subtitle={focus.backend} />
            {steps.map((step, i) => (
              <span key={`${i}-${step.title}`} className={`island-step ${i === steps.length - 1 ? 'current' : ''}`}>
                <Icon name={stepIcon(step.kind)} size={i === steps.length - 1 ? 13 : 12} scaled={false} />
                <span className="truncate">{step.title}</span>
              </span>
            ))}
          </span>
        </span>
      </Action>
      {others.length ? (
        <div ref={pills} className="island-card island-pills">
          {others.map((b) => (
            <Action
              key={b.ref}
              data-flip={b.ref}
              className={`island-pill ${arrivals.has(b.ref) ? 'island-swap' : ''}`}
              style={{ background: withAlpha(avatarColor(b.color), 0.16), color: `color-mix(in srgb, ${avatarColor(b.color)} 55%, white)` }}
              onClick={() => model.openBot(b.ref)}
              title={b.detail}
            >
              <span className="island-pill-bot">
                <CharacterAvatar customIcon={b.customIcon} shape={b.shape} color={b.color} size={24} mood={moodOf(b)} dark />
                <StatusDot bot={b} />
              </span>
              <span className="truncate">{b.name}</span>
            </Action>
          ))}
        </div>
      ) : null}
    </div>
  )
}

export function Empty({ model }: { model: IslandModel }) {
  const tr = useTr()
  const focus = model.focus
  return (
    <div className="island-card island-empty">
      {focus ? <BigCharacter bot={focus} size={62} mood="idle" badge={null} /> : null}
      <span className="island-empty-text">
        <span className="island-title">{tr('Nothing running right now.')}</span>
        <span className="island-subtitle">{focus ? tr('Your bots are idle. Message one from here, or open Codync.') : tr('Create a bot in Codync to get started.')}</span>
      </span>
      {focus ? <Button onClick={() => model.setTab('message')}>Message a bot</Button> : <Button onClick={() => model.newBot()}>New bot</Button>}
    </div>
  )
}

/** Deny on the left, the main allow on the right. */
const optionOrder = (kind: string) => ({ reject_always: 0, reject_once: 1, allow_always: 2, allow_conversation: 3, allow_once: 4 })[kind] ?? 1.5

export function Approval({ model, card }: { model: IslandModel; card: IslandPermission }) {
  const tr = useTr()
  const options = [...card.options].sort((a, b) => optionOrder(a.kind) - optionOrder(b.kind))
  const swap = useSwap(card.entryId)
  return (
    <div className="island-with-minis">
      <div className="island-card island-alert" style={{ background: `${veil(AMBER, 0.42)}, var(--island-card)` }}>
        <div key={card.entryId} className={`island-swap-slot ${swap}`}>
          <BigCharacter bot={card.bot} size={56} mood="needsYou" badge="needsYou" onOpen={() => model.openBot(card.ref)} />
          <ScrollPage className="island-alert-text">
            <AgentRow color={card.bot.color} name={card.bot.name} subtitle={`${card.bot.backend} ${card.headline.charAt(0).toLowerCase()}${card.headline.slice(1)}`} />
            {card.title ? <div className="island-code"><Text truncate>{card.title}</Text></div> : null}
            <div className="island-buttons">
              {card.more ? <Button kind="secondary" onClick={() => model.openBot(card.ref)}>{tr('Open conversation')}</Button> : null}
              {options.map((o) => (
                <Button key={o.id} kind={o.kind === 'allow_once' ? 'primary' : 'secondary'} disabled={card.answering !== null} onClick={() => model.respond(card, o.id)}>
                  {card.answering === o.id ? <Spinner size={12} /> : null}
                  {o.label}
                  {o.kind === 'allow_once' ? <KeyHint keys="⌥Y" /> : o.kind === 'reject_once' ? <KeyHint keys="⌥N" /> : null}
                </Button>
              ))}
            </div>
          </ScrollPage>
        </div>
      </div>
      <MiniColumn bots={model.others(3).filter((b) => b.ref !== card.ref)} onOpen={(ref) => model.openBot(ref)} />
    </div>
  )
}

/** A bot that just finished (for a moment) or failed (until dismissed). */
export function Notice({ model, bot, notice }: { model: IslandModel; bot: IslandBot; notice: IslandNotice }) {
  const tr = useTr()
  const failed = notice.kind === 'failed'
  const reply = noticeReply(notice, bot)
  const swap = useSwap(`${failed}:${bot.ref}`)
  return (
    <div className="island-with-minis">
      <div className="island-card island-alert" style={{ background: `${veil(failed ? RED : GREEN, failed ? 0.5 : 0.42)}, var(--island-card)` }}>
        <div key={`${failed}:${bot.ref}`} className={`island-swap-slot ${swap}`}>
          <BigCharacter bot={bot} size={58} mood="idle" badge={failed ? 'failed' : 'finished'} onOpen={() => model.openBot(bot.ref)} />
          <ScrollPage className="island-alert-text">
            <AgentRow color={bot.color} name={bot.name} subtitle={failed ? bot.backend : tr('{backend} is done').replaceAll('{backend}', () => bot.backend)} />
            {failed ? (
              <>
                <div className="island-title">{tr('{name} stopped.').replaceAll('{name}', () => bot.name)}</div>
                <Text as="div" lines={2} className="island-error">{bot.error ? tr(bot.error) : reply}</Text>
              </>
            ) : (
              reply !== null && <div className="island-title truncate">{reply}</div>
            )}
            <div className="island-buttons start">
              <Button onClick={() => model.openBot(bot.ref)}>Open conversation</Button>
              <Button kind="secondary" onClick={() => model.dismissNotice()}>OK</Button>
            </div>
          </ScrollPage>
        </div>
      </div>
      <MiniColumn bots={model.others(3).filter((b) => b.ref !== bot.ref)} onOpen={(ref) => model.openBot(ref)} />
    </div>
  )
}

/** Writes to a bot without opening Codync: the chip picks the bot, Enter sends, Esc closes. */
export function Message({ model }: { model: IslandModel }) {
  const dictation = useModel(model.dictation)
  const bot = model.messageBot
  /** Why dictation stopped, else how to talk from any app. */
  const tr = useTr()
  const hint = dictation.error ?? model.voiceTip
  const swap = useSwap(bot?.ref)
  const isDictating = dictation.phase !== 'idle'
  const composition = useCompositionReset(() => model.compositionReset())
  if (!bot) return null
  return (
    <div className="island-with-minis">
      <div className="island-card island-message">
        <span key={bot.ref} className={`island-message-bot ${swap}`}>
          <CharacterAvatar customIcon={bot.customIcon} shape={bot.shape} color={bot.color} size={44} mood={moodOf(bot)} dark />
        </span>
        <div className="island-message-body">
          <div className="island-agent">
            <Action
              key={bot.ref}
              className={`island-chip ${swap}`}
              style={{ background: withAlpha(avatarColor(bot.color), 0.16), color: `color-mix(in srgb, ${avatarColor(bot.color)} 55%, white)` }}
              onClick={() => model.nextMessageBot()}
              title={tr('Choose a bot')}
            >
              <CharacterAvatar customIcon={bot.customIcon} shape={bot.shape} color={bot.color} size={18} mood={moodOf(bot)} dark />
              <span className="truncate">{bot.name}</span>
              <Icon name="chevron.down" size={8} weight="bold" scaled={false} />
            </Action>
            <span className="truncate truncate-first island-agent-subtitle">{`${bot.backend} · ${bot.folder}`}</span>
          </div>
          <EntryForm
            className={`island-field${isDictating ? ' dictating' : ''}${isDictating && !model.draft ? ' bar-alone' : ''}`}
            onSubmit={(e) => {
              e.preventDefault()
              model.send()
            }}
          >
            <TextInput
              autoFocus
              aria-label={tr('Message {name}').replaceAll('{name}', () => bot.name)}
              placeholder={tr('Message {name}…').replaceAll('{name}', () => bot.name)}
              value={model.draft}
              onChange={(e) => model.setDraft(e.target.value)}
              {...composition}
              onKeyDown={(e) => {
                if (e.key === 'Escape') model.close()
              }}
            />
            {isDictating ? (
              <DictationBar dictation={dictation} />
            ) : dictation.available ? (
              <Action type="button" className="island-mic" aria-label={tr('Dictate')} title={tr('Dictate')}
                // The focus stays in the field, where typing goes on.
                onMouseDown={(e) => e.preventDefault()} onClick={() => dictation.start(model.draft)}>
                <Icon name="mic" size={12} weight="medium" scaled={false} />
              </Action>
            ) : null}
            <Action type="submit" className="island-send" aria-label={tr('Send')} title={tr('Send')} disabled={!model.draft.trim() && !dictation.hasWordsToCome}>
              <Icon name="arrow.up" size={12} weight="bold" scaled={false} />
            </Action>
          </EntryForm>
          {hint ? <span className="island-hint">{tr(hint)}</span> : null}
        </div>
      </div>
      <MiniColumn bots={model.others(3).filter((b) => b.ref !== bot.ref)} onOpen={(ref) => model.openBot(ref)} />
    </div>
  )
}
