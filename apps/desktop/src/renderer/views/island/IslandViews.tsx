import { Action, EntryForm, TextInput } from '../../components/Primitives'
import { useRef } from 'react'
import type { IslandBot, IslandPermission } from '@shared/island'
import { CharacterAvatar } from '../../components/Avatar'
import { Button, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { RecordingPill } from '../../components/RecordingPill'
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
  const focus = model.focus
  const others = model.others(4)
  const swap = useSwap(focus?.ref)
  const arrivals = useArrivals(others.map((b) => b.ref))
  const cluster = useRef<HTMLSpanElement>(null)
  useFlip(cluster)
  if (!focus) return null
  const label = focus.status === 'needsYou' ? 'Needs you' : `${model.activeCount} working`
  return (
    <div className={`island-wings tw:absolute tw:inset-0 tw:flex tw:justify-between tw:items-center tw:[&.peeking_.island-wing-left]:w-8 ${peek ? 'peeking' : ''}`}>
      {model.screen.notch || peek ? null : <span className="island-wings-label tw:absolute tw:inset-0 tw:grid tw:[place-items:center] tw:[font-size:12px] tw:text-secondary">{label}</span>}
      <span className="island-wing-left tw:relative tw:w-13 tw:h-full tw:grid tw:[place-items:center]">
        <span key={focus.ref} className={`island-wing-avatar tw:relative tw:block ${swap}`}>
          <CharacterAvatar customIcon={focus.customIcon} shape={focus.shape} color={focus.color} size={peek ? 18 : 20} mood={moodOf(focus)} dark />
          {peek ? null : <StateBadge badge={badgeOf(focus)} small />}
        </span>
      </span>
      {peek ? null : (
        <span className="island-wing-right tw:relative tw:w-13 tw:h-full tw:grid tw:[place-items:center]">
          {others.length ? (
            <span ref={cluster} className="island-cluster tw:[&_.island-status-dot]:w-1 tw:[&_.island-status-dot]:h-1 tw:[&_.island-status-dot]:[left:-2px] tw:[&_.island-status-dot]:[top:-2px] tw:grid tw:[grid-template-columns:repeat(2,_11px)] tw:[gap:1px] tw:[justify-items:center]">
              {others.map((b) => (
                <span key={b.ref} data-flip={b.ref} className={`island-cluster-bot tw:relative ${arrivals.has(b.ref) ? 'island-swap' : ''}`}>
                  <CharacterAvatar customIcon={b.customIcon} shape={b.shape} color={b.color} size={11} mood={moodOf(b)} dark />
                  {b.status === 'needsYou' ? <StatusDot bot={b} /> : null}
                </span>
              ))}
            </span>
          ) : focus.status === 'needsYou' ? (
            <span className="island-dot tw:w-2 tw:h-2 tw:rounded-full tw:flex-none tw:[&.needs-you]:[background:var(--warning)] needs-you" />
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
    <div className="island-row-cards tw:flex tw:h-full tw:gap-2.5">
      <Action className={`island-card tw:relative tw:h-full tw:box-border tw:[border-radius:20px] tw:[background:var(--island-card)] tw:overflow-hidden tw:text-text island-focus tw:w-80.5 tw:flex tw:items-center tw:[gap:13px] tw:[padding:0_14px_0_19px] tw:text-left tw:[font:inherit] tw:[&.alone]:w-auto tw:[&.alone]:flex-1 ${others.length ? '' : 'alone'}`} onClick={() => model.openBot(focus.ref)} title={tr('Open conversation')}>
        <span key={focus.ref} className={`island-swap-slot tw:flex-1 tw:min-w-0 tw:h-full tw:flex tw:items-center tw:[gap:inherit] ${swap}`}>
          <BigCharacter bot={focus} size={70} mood={moodOf(focus)} badge={badgeOf(focus)} />
          <span className="island-focus-text tw:flex-1 tw:min-w-0 tw:flex tw:flex-col">
            <AgentRow color={focus.color} name={focus.name} subtitle={focus.backend} />
            {steps.map((step, i) => (
              <span key={`${i}-${step.title}`} className={`island-step tw:h-7.5 tw:flex tw:items-center tw:[gap:9px] tw:[font-size:13px] tw:text-tertiary tw:min-w-0 tw:[&.current]:[font-size:15px] tw:[&.current]:font-medium tw:[&.current]:text-text ${i === steps.length - 1 ? 'current' : ''}`}>
                <Icon name={stepIcon(step.kind)} size={i === steps.length - 1 ? 13 : 12} scaled={false} />
                <span className="truncate">{step.title}</span>
              </span>
            ))}
          </span>
        </span>
      </Action>
      {others.length ? (
        <div ref={pills} className="island-card tw:relative tw:h-full tw:box-border tw:[border-radius:20px] tw:[background:var(--island-card)] tw:overflow-hidden tw:text-text island-pills tw:flex-1 tw:min-w-0 tw:grid tw:[grid-template-columns:repeat(2,_minmax(0,_1fr))] tw:gap-2 tw:[align-content:center] tw:py-0 tw:px-2">
          {others.map((b) => (
            <Action
              key={b.ref}
              data-flip={b.ref}
              className={`island-pill tw:h-8.5 tw:[border-radius:17px] tw:[padding:0_10px_0_5px] tw:flex tw:items-center tw:[gap:7px] tw:[font:inherit] tw:[font-size:12px] tw:font-medium tw:min-w-0 tw:[transition:filter_var(--hover)] ${arrivals.has(b.ref) ? 'island-swap' : ''}`}
              style={{ background: withAlpha(avatarColor(b.color), 0.16), color: `color-mix(in srgb, ${avatarColor(b.color)} 55%, white)` }}
              onClick={() => model.openBot(b.ref)}
              title={b.detail}
            >
              <span className="island-pill-bot tw:relative tw:flex-none tw:[background:none]">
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
    <div className="island-card tw:relative tw:h-full tw:box-border tw:[border-radius:20px] tw:[background:var(--island-card)] tw:overflow-hidden tw:text-text island-empty tw:flex tw:items-center tw:gap-7 tw:[padding:0_22px_0_29px] tw:[&_.island-title]:[font-size:16px]">
      {focus ? <BigCharacter bot={focus} size={62} mood="idle" badge={null} /> : null}
      <span className="island-empty-text tw:flex-1 tw:min-w-0 tw:flex tw:flex-col tw:[gap:5px]">
        <span className="island-title tw:[font-size:17px] tw:font-bold">{tr('Nothing running right now.')}</span>
        <span className="island-subtitle tw:[font-size:13px] tw:[line-height:1.35] tw:text-secondary">{focus ? tr('Your bots are idle. Message one from here, or open Codync.') : tr('Create a bot in Codync to get started.')}</span>
      </span>
      {focus ? <Button onClick={() => model.setTab('message')}>Message a bot</Button> : <Button onClick={() => model.newBot()}>New bot</Button>}
    </div>
  )
}

/** Deny on the left, the main allow on the right. */
const optionOrder = (kind: string) => ({ reject_always: 0, reject_once: 1, allow_always: 2, allow_conversation: 3, allow_once: 4 })[kind] ?? 1.5

export function Approval({ model, card }: { model: IslandModel; card: IslandPermission }) {
  const options = [...card.options].sort((a, b) => optionOrder(a.kind) - optionOrder(b.kind))
  const swap = useSwap(card.entryId)
  return (
    <div className="island-with-minis tw:flex tw:h-full tw:gap-2.5 tw:gap-0 tw:[&_>_.island-card]:flex-1 tw:[&_>_.island-card]:min-w-0">
      <div className="island-card tw:relative tw:h-full tw:box-border tw:[border-radius:20px] tw:[background:var(--island-card)] tw:overflow-hidden tw:text-text island-alert tw:flex tw:items-center tw:gap-6 tw:[padding:0_20px_0_24px] tw:[&_.island-agent-name]:[font-size:15px] tw:[&_.island-agent-subtitle]:[font-size:14px]" style={{ background: `${veil(AMBER, 0.42)}, var(--island-card)` }}>
        <div key={card.entryId} className={`island-swap-slot tw:flex-1 tw:min-w-0 tw:h-full tw:flex tw:items-center tw:[gap:inherit] ${swap}`}>
          <BigCharacter bot={card.bot} size={56} mood="needsYou" badge="needsYou" onOpen={() => model.openBot(card.ref)} />
          <div className="island-alert-text tw:flex-1 tw:min-w-0 tw:flex tw:flex-col tw:[gap:9px]">
            <AgentRow color={card.bot.color} name={card.bot.name} subtitle={`${card.bot.backend} ${card.headline.charAt(0).toLowerCase()}${card.headline.slice(1)}`} />
            {card.title ? <div className="island-code tw:self-start tw:max-w-full tw:box-border tw:py-2 tw:px-3 tw:[border-radius:10px] tw:[background:var(--island-raised)] tw:[font-family:var(--mono)] tw:[font-size:13px] tw:text-text tw:whitespace-nowrap tw:overflow-hidden tw:text-ellipsis">{card.title}</div> : null}
            <div className="island-buttons tw:flex tw:items-center tw:gap-2 tw:flex-wrap">
              {options.map((o) => (
                <Button key={o.id} kind={o.kind === 'allow_once' ? 'primary' : 'secondary'} disabled={card.answering !== null} onClick={() => model.respond(card, o.id)}>
                  {card.answering === o.id ? <Spinner size={12} /> : null}
                  {o.label}
                  {o.kind === 'allow_once' ? <KeyHint keys="⌥Y" /> : o.kind === 'reject_once' ? <KeyHint keys="⌥N" /> : null}
                </Button>
              ))}
            </div>
          </div>
        </div>
      </div>
      <MiniColumn bots={model.others(3).filter((b) => b.ref !== card.ref)} onOpen={(ref) => model.openBot(ref)} />
    </div>
  )
}

/** A bot that just finished (for a moment) or failed (until dismissed). */
export function Notice({ model, bot, failed }: { model: IslandModel; bot: IslandBot; failed: boolean }) {
  const tr = useTr()
  const swap = useSwap(`${failed}:${bot.ref}`)
  return (
    <div className="island-with-minis tw:flex tw:h-full tw:gap-2.5 tw:gap-0 tw:[&_>_.island-card]:flex-1 tw:[&_>_.island-card]:min-w-0">
      <div className="island-card tw:relative tw:h-full tw:box-border tw:[border-radius:20px] tw:[background:var(--island-card)] tw:overflow-hidden tw:text-text island-alert tw:flex tw:items-center tw:gap-6 tw:[padding:0_20px_0_24px] tw:[&_.island-agent-name]:[font-size:15px] tw:[&_.island-agent-subtitle]:[font-size:14px]" style={{ background: `${veil(failed ? RED : GREEN, failed ? 0.5 : 0.42)}, var(--island-card)` }}>
        <div key={`${failed}:${bot.ref}`} className={`island-swap-slot tw:flex-1 tw:min-w-0 tw:h-full tw:flex tw:items-center tw:[gap:inherit] ${swap}`}>
          <BigCharacter bot={bot} size={58} mood="idle" badge={failed ? 'failed' : 'finished'} onOpen={() => model.openBot(bot.ref)} />
          <div className="island-alert-text tw:flex-1 tw:min-w-0 tw:flex tw:flex-col tw:[gap:9px]">
            <AgentRow color={bot.color} name={bot.name} subtitle={failed ? bot.backend : tr('{backend} is done').replaceAll('{backend}', () => bot.backend)} />
            {failed ? (
              <>
                <div className="island-title tw:[font-size:17px] tw:font-bold">{tr('{name} stopped.').replaceAll('{name}', () => bot.name)}</div>
                <div className="island-error tw:[font-size:13px] tw:[line-height:1.4] tw:text-danger tw:[display:-webkit-box] tw:overflow-hidden">{bot.error ?? bot.detail}</div>
              </>
            ) : (
              <div className="island-title tw:[font-size:17px] tw:font-bold truncate">{bot.detail}</div>
            )}
            <div className="island-buttons tw:flex tw:items-center tw:gap-2 tw:flex-wrap start">
              <Button onClick={() => model.openBot(bot.ref)}>Open conversation</Button>
              <Button kind="secondary" onClick={() => model.dismissNotice()}>OK</Button>
            </div>
          </div>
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
  const composition = useCompositionReset(() => model.compositionReset())
  if (!bot) return null
  return (
    <div className="island-with-minis tw:flex tw:h-full tw:gap-2.5 tw:gap-0 tw:[&_>_.island-card]:flex-1 tw:[&_>_.island-card]:min-w-0">
      <div className="island-card tw:relative tw:h-full tw:box-border tw:[border-radius:20px] tw:[background:var(--island-card)] tw:overflow-hidden tw:text-text island-message tw:flex tw:items-center tw:gap-5.5 tw:[padding:0_18px_0_20px]">
        <span key={bot.ref} className={`island-message-bot tw:block tw:flex-none ${swap}`}>
          <CharacterAvatar customIcon={bot.customIcon} shape={bot.shape} color={bot.color} size={44} mood={moodOf(bot)} dark />
        </span>
        <div className="island-message-body tw:flex-1 tw:min-w-0 tw:flex tw:flex-col tw:[gap:9px]">
          <div className="island-agent tw:flex tw:items-center tw:[gap:7px] tw:min-w-0 tw:h-6.5">
            <Action
              key={bot.ref}
              className={`island-chip tw:h-6.5 tw:[border-radius:13px] tw:[padding:0_9px_0_4px] tw:flex tw:items-center tw:gap-1.5 tw:[font:inherit] tw:[font-size:12px] tw:font-medium tw:flex-none ${swap}`}
              style={{ background: withAlpha(avatarColor(bot.color), 0.16), color: `color-mix(in srgb, ${avatarColor(bot.color)} 55%, white)` }}
              onClick={() => model.nextMessageBot()}
              title={tr('Choose a bot')}
            >
              <CharacterAvatar customIcon={bot.customIcon} shape={bot.shape} color={bot.color} size={18} mood={moodOf(bot)} dark />
              {bot.name}
              <Icon name="chevron.down" size={8} weight="bold" scaled={false} />
            </Action>
            <span className="island-agent-subtitle tw:[font-size:13px] tw:text-secondary tw:whitespace-nowrap tw:overflow-hidden tw:text-ellipsis tw:min-w-0">{`${bot.backend} · ${bot.folder}`}</span>
          </div>
          <EntryForm
            className="island-field tw:flex tw:items-center tw:gap-2 tw:h-10 tw:[border-radius:20px] tw:[background:var(--island-raised)] tw:[padding:0_5px_0_16px] tw:m-0 tw:[&_input]:flex-1 tw:[&_input]:min-w-0 tw:[&_input]:[border:0] tw:[&_input]:outline-none tw:[&_input]:bg-transparent tw:[&_input]:text-text tw:[&_input]:[font:inherit] tw:[&_input]:[font-size:14px] tw:[&_input]:select-text"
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
            {dictation.listening ? (
              <RecordingPill startedAt={dictation.startedAt} sample={() => dictation} onStop={() => dictation.finish()} color="#ffffff" />
            ) : dictation.available ? (
              <Action type="button" className="island-mic tw:w-7.5 tw:h-7.5 tw:[border-radius:15px] tw:grid tw:[place-items:center] tw:flex-none tw:[background:rgba(var(--text-rgb),_0.08)] tw:text-secondary tw:[transition:background-color_var(--morph),_color_var(--morph)] tw:hover:text-text" aria-label={tr('Dictate')} title={tr('Dictate')} onClick={() => dictation.start(model.draft)}>
                <Icon name="mic" size={12} weight="medium" scaled={false} />
              </Action>
            ) : null}
            <Action type="submit" className="island-send tw:w-7.5 tw:h-7.5 tw:[border-radius:15px] tw:grid tw:[place-items:center] tw:bg-text tw:text-on-accent tw:disabled:opacity-35" aria-label={tr('Send')} title={tr('Send')} disabled={!model.draft.trim()}>
              <Icon name="arrow.up" size={12} weight="bold" scaled={false} />
            </Action>
          </EntryForm>
          {hint ? <span className="island-hint tw:pl-4 tw:[font-size:12px] tw:[color:var(--island-quiet)]">{tr(hint)}</span> : null}
        </div>
      </div>
      <MiniColumn bots={model.others(3).filter((b) => b.ref !== bot.ref)} onOpen={(ref) => model.openBot(ref)} />
    </div>
  )
}
