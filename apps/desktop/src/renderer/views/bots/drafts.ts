import { useCallback, useEffect, useRef, useState } from 'react'
import { AutosavedDraft } from '@shared/autosaved-draft'
import { rebase } from '@shared/draft-rebase'
import { AUTO_MODE } from '@shared/agent-mode'
import { agentEnabled, draftOf, type Bot, type BotDraft } from '@shared/models'
import { AVATAR_COLORS, AVATAR_SHAPES } from '../../lib/theme'
import type { BotStore } from '../../store/bot-store'
import { analytics } from '../../store/analytics'

/** An installed connector (host `connectors`). */
export interface InstalledConnector {
  id: string
  name: string
  description: string
  kind: string
  command?: string | null
  url?: string | null
}

/** An installed skill (host `skills`). */
export interface InstalledSkill {
  id: string
  name: string
  description: string
}

export interface Plugins {
  connectors: InstalledConnector[]
  skills: InstalledSkill[]
}

const pick = <T>(list: T[]) => list[Math.floor(Math.random() * list.length)]!

/** A fresh draft: a random look, Claude, its own folder, the agent's Auto mode asking about the rest. */
export function newDraft(): BotDraft {
  return { name: '', description: '', avatarColor: pick(AVATAR_COLORS).id, avatarShape: pick(AVATAR_SHAPES), backend: 'claude', cwd: '', mode: AUTO_MODE }
}

/** A saved bot keeps a name; only a new one may go without (the host names it after its first conversations). */
export const isValid = (d: BotDraft) => d.name.trim() !== ''

/**
 * What the host should get: the typed command only on a custom agent; on the built-in agent the bot already runs
 * (`saved`), the bot's own command (#786); any other agent, none.
 */
export const normalized = (d: BotDraft, saved: Pick<Bot, 'backend' | 'command'> | undefined): BotDraft =>
  d.backend === 'custom' ? d : { ...d, command: d.backend === saved?.backend ? (saved.command ?? null) : null }

/**
 * Picks an installed agent we know (a registry agent nobody chose is never the default);
 * empty cwd requests the bot's own folder from the host. Connectors and skills stay unset:
 * the host turns on every one it can run.
 */
export function fillDefaults(store: BotStore, draft: BotDraft): BotDraft {
  const next = { ...draft }
  const backends = store.hello?.backends ?? []
  const first = backends.find((b) => b.available && b.curated === true && agentEnabled(b))
  const current = backends.find((b) => b.id === next.backend)
  if (current?.available !== true || (current && !agentEnabled(current))) next.backend = first?.id ?? ''
  return next
}

/** The connectors and skills installed on the computer (kit `refreshPlugins`). */
async function loadPlugins(store: BotStore): Promise<Plugins> {
  const client = store.client
  if (!client) return { connectors: [], skills: [] }
  const [c, s] = await Promise.allSettled([
    client.call<{ items: InstalledConnector[] }>('connectors'),
    client.call<{ items: InstalledSkill[] }>('skills'),
  ])
  return { connectors: c.status === 'fulfilled' ? c.value.items : [], skills: s.status === 'fulfilled' ? s.value.items : [] }
}

export function usePlugins(store: BotStore): Plugins | null {
  const [plugins, setPlugins] = useState<Plugins | null>(null)
  const online = store.connection.kind === 'online'
  useEffect(() => {
    let live = true
    void loadPlugins(store).then((p) => live && setPlugins(p))
    return () => {
      live = false
    }
  }, [store, online])
  return plugins
}

/**
 * Keeps an open settings form on the host's copy of its bot: a change made elsewhere (a bot that manages the team,
 * another device) replaces each field the user hasn't edited here, so saving the form never puts back the old value.
 */
export function useFollowSaved(bot: Bot | undefined, change: (update: (d: BotDraft) => BotDraft) => void) {
  const saved = bot ? JSON.stringify(draftOf(bot)) : null
  const last = useRef(saved)
  useEffect(() => {
    const old = last.current
    last.current = saved
    if (!old || !saved || old === saved) return
    const [base, fresh] = [JSON.parse(old) as BotDraft, JSON.parse(saved) as BotDraft]
    if (base.id === fresh.id) change((d) => rebase(d, base, fresh))
  }, [saved])
}

/** A bot's draft in a form that saves it a moment after each change, and what the last save said. */
export function useAutosavedDraft(store: BotStore, botId: string) {
  const form = useRef<AutosavedDraft | null>(null)
  const saving = useRef<Promise<void> | null>(null)
  const [draft, setDraft] = useState<BotDraft | null>(null)
  const [error, setError] = useState<string | null>(null)
  const show = useCallback(() => setDraft(form.current?.draft ?? null), [])
  const change = useCallback((update: (d: BotDraft) => BotDraft) => {
    if (!form.current) return
    form.current.draft = update(form.current.draft)
    show()
  }, [show])

  // Only a different bot reloads the form; a change made elsewhere moves the fields not edited here.
  useEffect(() => {
    const bot = store.bots.get(botId)
    form.current = bot ? new AutosavedDraft(draftOf(bot), () => analytics.track({ event: 'settings_undo_preserved' })) : null
    show()
  }, [botId])
  const bot = store.bots.get(botId)
  const saved = bot ? JSON.stringify(draftOf(bot)) : null
  useEffect(() => {
    if (!saved || !form.current) return
    form.current.follow(JSON.parse(saved) as BotDraft)
    show()
  }, [saved])

  useEffect(() => {
    const edited = form.current
    if (!edited) return
    const save = async () => {
      // One at a time, each weighed against what the last one left: an edit undone while its save was out goes out next.
      while (saving.current) await saving.current
      const bot = store.bots.get(botId)
      const next = bot && isValid(edited.draft) ? edited.send(draftOf(bot)) : null
      if (!bot || !next) return
      saving.current = store
        .save(normalized(next, bot))
        .then((b) => {
          edited.landed(draftOf(b))
          setError(null)
        })
        .catch((e: unknown) => {
          edited.landed(null)
          setError(errorText(e))
        })
        .finally(() => {
          saving.current = null
          if (form.current === edited) show()
        })
    }
    const timer = setTimeout(() => void save(), 600)
    return () => clearTimeout(timer)
  }, [draft])

  return { draft, change, error }
}

export const lastPathComponent = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path

export const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e))
