import { useEffect } from 'react'
import type { ApprovalRow, Link, Screen, SetupTerminalFailure, TextPart } from '@shared/analytics'
import { AnalyticsQueue } from '../lib/analytics-queue'

/** This window's app-level analytics; `AppModel` connects it to this computer's host once it answers. */
export const analytics = new AnalyticsQueue()

/** A screen, sheet or tab is shown: once when it appears, and again when `key` changes. */
export function useScreenViewed(screen: Screen | null, key: unknown = null) {
  useEffect(() => {
    if (screen) analytics.track({ event: 'screen_viewed', screen })
  }, [screen, key])
}

let headingMarkReported = false

/** `threads_heading_mark`, once per app session: a folded Threads heading shows coral (`coral`: from whose thread, and
 * whether its computer shows bot threads' status; null while none does). */
export function useHeadingMarkReported(coral: { source: 'user' | 'bot'; botStatus: boolean } | null) {
  const source = coral?.source
  const botStatus = coral?.botStatus
  useEffect(() => {
    if (headingMarkReported || source === undefined || botStatus === undefined) return
    headingMarkReported = true
    analytics.track({ event: 'threads_heading_mark', source, bot_status: botStatus })
  }, [source, botStatus])
}

let markdownMarkerReported = false

/** `markdown_marker_shown`, once per app session: a reply showed a `**` as it is beside a code span. */
export function reportMarkdownMarker() {
  if (markdownMarkerReported) return
  markdownMarkerReported = true
  analytics.track({ event: 'markdown_marker_shown' })
}

let approvalOutcomeOverflowReported = false

/** Whether `approval_outcome_overflow` went out this app session, so lines stop measuring. */
export const approvalOutcomeOverflowSent = () => approvalOutcomeOverflowReported

/** `approval_outcome_overflow`, once per app session: a settled approval line's content ran past the line. */
export function reportApprovalOutcomeOverflow(row: ApprovalRow) {
  if (approvalOutcomeOverflowReported) return
  approvalOutcomeOverflowReported = true
  analytics.track({ event: 'approval_outcome_overflow', row })
}

const railMoreOutcomes = new Set<boolean>()

/** `rail_more_shown`, once per app session and outcome: the window was too short for the whole rail, so More took four of
 * its pages. `fits`: the rest has room with it. */
export function reportRailMore(fits: boolean) {
  if (railMoreOutcomes.has(fits)) return
  railMoreOutcomes.add(fits)
  analytics.track({ event: 'rail_more_shown', fits })
}

const overflowingParts = new Set<TextPart>()

/** `text_overflow`, once per app session and part: a text ran past what it stands on. */
export function reportTextOverflow(part: TextPart) {
  if (overflowingParts.has(part)) return
  overflowingParts.add(part)
  analytics.track({ event: 'text_overflow', part })
}

/** `GroupInBotSettings`, to Error tracking: a bot's settings opened for a group chat, which has an editor of its own
 * (`GroupEditorView`), as the sidebar's Edit Profile once did. */
export function useGroupInBotSettingsReported(group: boolean) {
  useEffect(() => {
    if (group) window.codync.app.reportError({ process: 'desktop-renderer', type: 'GroupInBotSettings', mechanism: 'bot-settings', frames: [] })
  }, [group])
}

/** Opens an outbound link in the browser, counted by what it leads to, and as `link_open_failed` when nothing opened it. */
export function openLink(url: string, link: Link) {
  analytics.track({ event: 'link_opened', link })
  void window.codync.app.openExternal(url).then((opened) => {
    if (!opened) analytics.track({ event: 'link_open_failed', link })
  })
}

/**
 * `composer_files_pasted`, as the phones report it: of the `read` files a paste held, `added` went in (none: unreadable,
 * or every one over 100 MB). `textKept` only for a paste with text too: whether that text reached the field.
 */
export function trackFilesPasted(read: number, added: number, textKept?: boolean) {
  const error = read === 0 ? 'unreadable' : added === 0 ? 'too_large' : undefined
  analytics.track({
    event: 'composer_files_pasted',
    from: 'field',
    files: added,
    outcome: error ? 'failed' : 'attached',
    ...(error && { error }),
    ...(textKept !== undefined && { text: textKept ? 'kept' : 'lost' }),
  })
}

/** An agent's install or sign-in terminal gave up, and why. */
export function trackSetupTerminalFailure(reason: SetupTerminalFailure) {
  analytics.track({ event: 'setup_terminal_failed', reason })
}
