import { readArtifactHTML, type Artifact, type ArtifactCard, type LibraryItem } from '@shared/artifacts'
import type { Entry } from '@shared/models'
import { FILE_CHUNK_SIZE } from '../../shared/files.ts'
import type { HostClient } from '../client/host-client'
import { trNow } from '../lib/tr-now.ts'
import { analytics } from './analytics'

/** An artifact's HTML as last read; `updatedAt` and `sha256` name the version it is. */
export interface ArtifactHTML { updatedAt: number; sha256: string; bytes: Uint8Array }

const cardObservation = (entry: Entry) => `${entry.id}:${entry.rev}`

function reportRegression() {
  analytics.track({ event: 'library_title_revision_regressed' })
}

/**
 * One computer's artifacts (`host/src/chat/artifacts.rs`): their details by id, from `library`, `readArtifact` and the `artifact`
 * events, and the HTML of each one shown, read again once a newer version is published.
 */
export class Artifacts {
  readonly byId = new Map<string, Artifact>()
  readonly html = new Map<string, ArtifactHTML>()
  readonly failed = new Map<string, string>()
  private reading = new Map<string, Promise<ArtifactHTML>>()
  private readonly seenCards = new Set<string>()
  private readonly pendingCardTimes = new Map<string, Map<number, number>>()
  private readonly metadataEpochs = new Map<string, number>()
  private reportedCatchUp = false
  private client: HostClient | null = null
  private epoch = 0
  private changed: () => void
  constructor(changed: () => void) { this.changed = changed }

  get connection() { return this.client ? this.epoch : null }

  connect(client: HostClient | null) {
    this.client = client
  }

  disconnect(retained: Iterable<Entry[]> = []) {
    if (this.client) {
      // A retained card may not have scrolled into view before this connection ended.
      for (const entries of retained) {
        for (const entry of entries) {
          const card = entry.data.artifact
          if (card) this.noteCard(entry, card)
        }
      }
    }
    this.client = null
    this.epoch++
    this.reportedCatchUp = false
    this.failed.clear()
    this.reading.clear()
  }

  reset() {
    this.disconnect()
    this.byId.clear()
    this.html.clear()
    this.seenCards.clear()
    this.pendingCardTimes.clear()
    this.metadataEpochs.clear()
  }

  private checkEpoch(epoch: number) {
    if (epoch !== this.epoch) throw new Error(trNow('Try again'))
  }

  private matchesNewest(artifact: Artifact, html: ArtifactHTML) {
    if (html.updatedAt < artifact.updatedAt || html.sha256 !== artifact.sha256) return false
    // Only a fresh metadata row can supersede card hints carried over from an earlier connection.
    const confirmed = this.metadataEpochs.get(artifact.id) ?? -1
    for (const [updatedAt, seen] of this.pendingCardTimes.get(artifact.id) ?? []) {
      if (seen >= confirmed && updatedAt > html.updatedAt) return false
    }
    return true
  }

  private canExport(artifact: Artifact, html: ArtifactHTML) {
    const known = this.byId.get(artifact.id)
    return known?.botId === artifact.botId && this.matchesNewest(known, html)
      && (!this.client || this.metadataEpochs.get(artifact.id) === this.epoch)
  }

  private checkExport(artifact: Artifact, html: ArtifactHTML, epoch: number) {
    this.checkEpoch(epoch)
    if (!this.canExport(artifact, html)) throw new Error(trNow('Try again'))
  }

  applyEvent(artifact: Artifact) {
    if (this.remember(artifact).regressed && !this.reportedCatchUp) {
      this.reportedCatchUp = true
      reportRegression()
    }
  }

  private remember(artifact: Artifact): { row: Artifact; regressed: boolean } {
    const known = this.byId.get(artifact.id)
    const earlierConnection = this.metadataEpochs.get(artifact.id) !== this.epoch
    const rev = artifact.rev ?? 0
    const knownRev = known?.rev ?? 0
    if (known && !earlierConnection && (knownRev > 0 && rev > 0 ? knownRev > rev : known.updatedAt > artifact.updatedAt)) {
      return { row: known, regressed: false }
    }
    const regressed = earlierConnection && known != null && rev > 0 && knownRev > rev && known.title !== artifact.title
    this.metadataEpochs.set(artifact.id, this.epoch)
    this.byId.set(artifact.id, artifact)
    if (earlierConnection) {
      const html = this.html.get(artifact.id)
      if (html && (html.updatedAt > artifact.updatedAt || html.sha256 !== artifact.sha256)) this.html.delete(artifact.id)
    }
    const cards = this.pendingCardTimes.get(artifact.id)
    if (cards) {
      for (const [time, seen] of cards) if (time <= artifact.updatedAt || seen < this.epoch) cards.delete(time)
      if (!cards.size) this.pendingCardTimes.delete(artifact.id)
    }
    this.changed()
    return { row: artifact, regressed }
  }

  /** The chat's Library (`library`); its artifacts join the ones known here. */
  async library(client: HostClient | null, botId: string): Promise<LibraryItem[]> {
    if (!client || client !== this.client) throw new Error(trNow('Connect to this computer to see its library'))
    const epoch = this.epoch
    const { items } = await client.library(botId)
    this.checkEpoch(epoch)
    let regressed = false
    const rows = items.map((item) => {
      if (item.kind !== 'artifact') return item
      const result = this.remember(item.artifact)
      regressed ||= result.regressed
      return result.row === item.artifact ? item : { ...item, at: result.row.updatedAt, artifact: result.row }
    })
    if (regressed) reportRegression()
    return rows.sort((a, b) => b.at - a.at)
  }

  private noteCard(entry: Entry, { id, updatedAt }: ArtifactCard) {
    if (entry.data.removed) return
    const observation = cardObservation(entry)
    if (this.seenCards.has(observation)) return
    // A matching metadata row clears the hint, not the identity of the card that supplied it.
    this.seenCards.add(observation)
    const known = this.byId.get(id)
    if (this.metadataEpochs.get(id) === this.epoch && known && updatedAt <= known.updatedAt) return
    let cards = this.pendingCardTimes.get(id)
    if (!cards) this.pendingCardTimes.set(id, cards = new Map())
    cards.set(updatedAt, this.client ? this.epoch : this.epoch - 1)
  }

  loadCard(client: HostClient | null, entry: Entry) {
    const card = entry.data.artifact
    if (!card || (this.client && client !== this.client)) return
    this.noteCard(entry, card)
    this.load(client, entry.botId, card.id)
  }

  /** Reads the artifact's HTML in the background unless the newest version known is already here; a failure shows. */
  load(client: HostClient | null, botId: string, id: string) {
    if (!client || client !== this.client || this.current(id) || this.reading.has(id)) return
    const epoch = this.epoch
    this.failed.delete(id)
    this.fetch(client, botId, id).catch((error: unknown) => {
      if (epoch !== this.epoch) return
      this.failed.set(id, error instanceof Error ? error.message : String(error))
      this.changed()
    })
  }

  async rename(client: HostClient | null, botId: string, id: string, title: string) {
    if (!client || client !== this.client) throw new Error(trNow('Connect to this computer to rename the artifact'))
    const epoch = this.epoch
    const { artifact } = await client.renameArtifact(botId, id, title)
    this.checkEpoch(epoch)
    this.remember(artifact)
  }

  /** Saves the artifact's newest HTML where the user picks (the native Save dialog). */
  async save(client: HostClient | null, artifact: Artifact) {
    const epoch = this.epoch
    const { html, offline } = await this.newest(client, artifact)
    this.checkExport(artifact, html, epoch)
    const title = this.byId.get(artifact.id)?.title ?? artifact.title
    const name = `${title.replace(/[/\\\x00-\x1f\x7f]/g, '-').slice(0, 190)}.html`
    const handle = await window.codync.files.begin({ id: artifact.id, name, size: html.bytes.length, sha256: html.sha256 })
    if (!handle) return
    try {
      this.checkExport(artifact, html, epoch)
      for (let offset = 0; offset < html.bytes.length; offset += FILE_CHUNK_SIZE) {
        await window.codync.files.write(handle, offset, html.bytes.subarray(offset, offset + FILE_CHUNK_SIZE))
      }
      this.checkExport(artifact, html, epoch)
      await window.codync.files.finish(handle)
      if (offline) analytics.track({ event: 'artifact_offline_export_used' })
    } finally {
      await window.codync.files.cancel(handle).catch(console.error)
    }
  }

  /** Opens the artifact's newest HTML in this computer's browser. */
  async openInBrowser(client: HostClient | null, artifact: Artifact) {
    const epoch = this.epoch
    const { html, offline } = await this.newest(client, artifact)
    this.checkExport(artifact, html, epoch)
    await window.codync.artifacts.openInBrowser(artifact.id, html.bytes)
    if (offline) analytics.track({ event: 'artifact_offline_export_used' })
  }

  /** The artifact's newest HTML, read when it isn't here yet. */
  private async newest(client: HostClient | null, artifact: Artifact): Promise<{ html: ArtifactHTML; offline: boolean }> {
    const cached = this.html.get(artifact.id)
    if (cached && this.canExport(artifact, cached)) return { html: cached, offline: this.client === null }
    if (!client || client !== this.client) throw new Error(trNow('Connect to this computer to open the artifact'))
    return { html: await this.fetch(client, artifact.botId, artifact.id), offline: false }
  }

  private current(id: string) {
    const html = this.html.get(id)
    const artifact = this.byId.get(id)
    return this.metadataEpochs.get(id) === this.epoch && !!artifact && !!html && this.matchesNewest(artifact, html)
  }

  /** One read of an artifact at a time; callers share it. */
  private fetch(client: HostClient, botId: string, id: string): Promise<ArtifactHTML> {
    const running = this.reading.get(id)
    if (running) return running
    const epoch = this.epoch
    const read = this.read(client, botId, id, epoch).finally(() => {
      if (epoch !== this.epoch) return
      this.reading.delete(id)
      this.changed()
    })
    this.reading.set(id, read)
    return read
  }

  private async read(client: HostClient, botId: string, id: string, epoch: number): Promise<ArtifactHTML> {
    let owner = this.byId.get(id)?.botId
    const { artifact, bytes } = await readArtifactHTML(async (offset) => {
      this.checkEpoch(epoch)
      const chunk = await client.readArtifact(botId, id, offset)
      this.checkEpoch(epoch)
      if (chunk.artifact.id !== id || (owner !== undefined && owner !== chunk.artifact.botId)) throw new Error(trNow('Try again'))
      owner = chunk.artifact.botId
      return chunk
    })
    this.checkEpoch(epoch)
    const read = { updatedAt: artifact.updatedAt, sha256: artifact.sha256, bytes }
    if (this.remember(artifact).regressed) reportRegression()
    if (this.byId.get(id)?.sha256 === read.sha256) {
      this.html.set(id, read)
      this.failed.delete(id)
    } else {
      // A newer version published while this one was read is read next.
      setTimeout(() => {
        if (epoch === this.epoch) this.load(client, botId, id)
      })
    }
    return read
  }
}
