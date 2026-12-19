import type { RecalledThreadEntry } from '@shared/composer-drafts'
import type { Entry } from '@shared/models'
import type { RecallAnswer } from '@shared/recall'

export type OriginalDelivery = 'absent' | 'queued' | 'sent' | 'unconfirmed'

export function originalDelivery(rows: Entry[], origin: RecalledThreadEntry): OriginalDelivery {
  if (!Array.isArray(rows) || rows.length > 1) return 'unconfirmed'
  if (!rows.length) return 'absent'
  const row = rows[0]
  if (!row?.id || typeof row.id !== 'string' || row.botId !== origin.threadId ||
      !Number.isSafeInteger(row.seq) || row.seq <= 0 || row.seq > origin.seq ||
      !Number.isSafeInteger(row.rev) || row.rev <= 0 || !row.data || typeof row.data !== 'object' || Array.isArray(row.data)) return 'unconfirmed'
  if (row.id !== origin.entryId) return 'absent'
  if (row.seq !== origin.seq || row.kind !== 'user' || row.data.from === 'host') return 'unconfirmed'
  if (row.data.removed === true) return 'absent'
  switch (row.data.status ?? undefined) {
    case 'queued': return 'queued'
    case undefined:
    case 'sent':
    case 'completed': return 'sent'
    default: return 'unconfirmed'
  }
}

export function recalledMessage(answer: RecallAnswer) {
  return answer?.refused === undefined && typeof answer?.text === 'string' && Array.isArray(answer.attachments)
}
