// Repeated Tailwind classes shared across renderer components. Keep complete tokens for the scanner.
export const agentTileStyle = 'agent-tile tw:flex-none tw:grid tw:[place-items:center] tw:[background:var(--bubble-agent)] tw:text-text'

export const bubbleStyle = [
  'bubble tw:py-2.5 tw:px-4 tw:[border-radius:var(--radius-xl)] tw:max-w-full tw:min-w-0 tw:[&.user]:bg-chat-user',
  'tw:[&.user]:text-text tw:[&.user]:[font-size:var(--conversation)] tw:[&.user]:[line-height:1.5]',
  'tw:[&.user]:whitespace-pre-wrap tw:[&.user]:wrap-anywhere tw:[&.agent]:px-0 tw:[&.agent]:bg-chat-agent',
].join(' ')

export const capsuleActionStyle = [
  'capsule-action tw:[font-size:var(--text-caption)] tw:font-semibold tw:text-text tw:[padding:7px_16px]',
  'tw:[background:var(--bubble-agent)] tw:rounded-full tw:whitespace-nowrap tw:flex-none',
  'tw:[transition:transform_var(--press),_opacity_var(--press)] tw:[&:active:not(:disabled)]:[transform:scale(0.98)]',
  'tw:[&:active:not(:disabled)]:opacity-85',
].join(' ')

export const choicePickerStyle = [
  'choice-picker tw:inline-flex tw:items-center tw:gap-1.5 tw:[font-size:var(--text-callout)] tw:text-text',
  'tw:[padding:5px_9px] tw:[border-radius:var(--radius-s)] tw:max-w-full',
  'tw:[&.outlined]:[box-shadow:inset_0_0_0_1px_var(--border)] tw:[&.fits]:w-full',
].join(' ')

export const computerAccessStyle = [
  'computer-access tw:overflow-auto tw:w-full tw:[&_.computer-access-lead]:[font-size:var(--text-body)]',
  'tw:[&_.computer-access-lead]:[max-width:60ch] tw:[&_.computer-access-lead]:py-0',
  'tw:[&_.computer-access-lead]:px-0.5 tw:[&_.computer-access-lead]:mb-4 tw:[&_p]:text-secondary',
  'tw:[&_p]:[font-size:var(--text-callout)] tw:[&_p]:[line-height:1.6] tw:[&_p]:m-0 tw:[&_p]:[text-wrap:pretty]',
  'tw:[&_h2]:[font-size:var(--text-body)] tw:[&_h2]:[line-height:28px] tw:[&_h2]:font-semibold tw:[&_h2]:m-0',
  'tw:[&_h2]:[transition:color_var(--fade)] tw:[&_.styled-button]:min-h-7.5',
  'tw:[&_.styled-button]:[font-size:var(--text-caption)] tw:[&_.styled-button]:py-1.5 tw:[&_.styled-button]:px-3',
  'tw:[&_.styled-button:focus-visible]:[outline:2px_solid_var(--text)]',
  'tw:[&_.styled-button:focus-visible]:[outline-offset:3px] tw:[&_.computer-access-inline-note]:[flex-basis:100%]',
  'tw:[&_.computer-access-inline-note]:[font-size:var(--text-caption)] tw:[&_.computer-access-inline-note]:mb-0.5',
  'tw:[&_.card-section-footer_p]:[font-size:var(--text-caption)] tw:[&_.card-section-footer_p]:[line-height:1.4]',
].join(' ')

export const computerRosterChevronStyle = [
  'computer-roster-chevron tw:flex-none tw:flex tw:[transition:transform_var(--layout)]',
  'tw:[&.collapsed]:[transform:rotate(-90deg)]',
].join(' ')

export const computerRosterContentStyle = [
  'computer-roster-content tw:grid tw:[grid-template-rows:1fr] tw:opacity-100',
  'tw:[transition:grid-template-rows_var(--layout),_opacity_var(--layout)] tw:aria-hidden:[grid-template-rows:0fr]',
  'tw:aria-hidden:opacity-0 tw:[&_>_div]:min-h-0 tw:[&_>_div]:overflow-hidden',
].join(' ')

export const computerRosterSectionStyle = 'computer-roster-section tw:flex-none tw:min-w-0 tw:[transition:opacity_var(--layout)] tw:[&.lifted]:opacity-0'

export const connectorActionStyle = [
  'connector-action tw:[padding:12px_20px_20px] tw:[&_.styled-button]:min-w-40',
  'tw:[&_.styled-button]:[min-height:calc(40px_*_var(--scale))]',
].join(' ')

export const createFooterStyle = 'create-footer tw:[padding:12px_20px_20px] tw:[&_.choice-picker]:min-w-0 tw:[&_.styled-button]:shrink-0'

export const decisionOptionStyle = [
  'decision-option tw:flex tw:items-center tw:gap-2.5 tw:w-full tw:min-h-9 tw:py-1 tw:px-2',
  'tw:[border-radius:var(--radius-s)] tw:text-start tw:[transition:background_var(--hover),_opacity_var(--fade)]',
  'tw:[&.dimmed]:opacity-40',
].join(' ')

export const disclosureChevronStyle = [
  'disclosure-chevron tw:flex tw:text-secondary tw:[transition:transform_var(--layout)]',
  'tw:[&.open]:[transform:rotate(90deg)]',
].join(' ')

export const fieldBoxStyle = [
  'field-box tw:block tw:w-full tw:py-2 tw:px-2.5 tw:bg-background tw:[border-radius:var(--radius-m)] tw:text-text',
  'tw:select-text tw:[cursor:text] tw:focus:[outline:2px_solid_var(--secondary)]',
].join(' ')

export const iconButtonStyle = [
  'icon-button tw:grid tw:[place-items:center] tw:text-secondary tw:flex-none',
  'tw:[transition:background-color_var(--hover),_color_var(--hover),_transform_var(--press)]',
  'tw:[&:hover:not(:disabled)]:text-text tw:[&:hover:not(:disabled)]:[background:rgba(var(--text-rgb),_0.08)]',
  'tw:[&:active:not(:disabled)]:[background:rgba(var(--text-rgb),_0.14)]',
  'tw:[&:active:not(:disabled)]:[transform:scale(0.98)] tw:[&.selected]:bg-accent-fill',
  'tw:[&.selected]:text-on-accent tw:disabled:opacity-35',
].join(' ')

export const introCardStyle = [
  'intro-card tw:flex tw:flex-col tw:items-center tw:gap-3.5 tw:max-w-110 tw:my-0 tw:mx-auto tw:py-0 tw:px-6',
  'tw:text-center',
].join(' ')

export const islandAgentSubtitleStyle = [
  'island-agent-subtitle tw:[font-size:13px] tw:text-secondary tw:whitespace-nowrap tw:overflow-hidden',
  'tw:text-ellipsis tw:min-w-0',
].join(' ')

export const islandCardStyle = [
  'island-card tw:relative tw:h-full tw:box-border tw:[border-radius:20px] tw:[background:var(--island-card)]',
  'tw:overflow-hidden tw:text-text',
].join(' ')

export const islandEmptyStyle = 'island-empty tw:flex tw:items-center tw:gap-7 tw:[padding:0_22px_0_29px] tw:[&_.island-title]:[font-size:16px]'

export const macChatButtonStyle = [
  'mac-chat-button tw:rounded-full tw:[background:var(--chat-button)] tw:text-secondary tw:grid',
  'tw:[place-items:center] tw:flex-none tw:relative tw:overflow-hidden',
  'tw:[transition:transform_var(--morph),_color_var(--hover)] tw:[&_>_*]:[transition:translate_var(--morph)]',
  'tw:hover:text-text tw:[&:hover_>_*]:[translate:calc(var(--dx)_*_1px)_calc(var(--dy)_*_1px)]',
  'tw:active:[transform:scale(0.94)] tw:active:[transition:transform_var(--press)]',
  'tw:[&:active_>_*]:[translate:calc(var(--dx)_*_1.5px)_calc(var(--dy)_*_1.5px)] tw:[&.ringed]:bg-background',
  'tw:[&.ringed]:text-text tw:[&.ringed]:[box-shadow:0_0_0_1px_var(--chrome-stroke),_0_1px_2px_rgba(0,_0,_0,_0.04)]',
  'tw:motion-reduce:[&:hover_>_*]:[translate:none] tw:motion-reduce:[&:active_>_*]:[translate:none]',
  'tw:motion-reduce:active:[transform:none]',
].join(' ')

export const marketLogoStyle = 'market-logo tw:relative tw:flex-none tw:grid tw:[place-items:center] tw:[background:var(--bubble-agent)]'

export const memberNameStyle = 'member-name tw:flex-1 tw:min-w-0 tw:text-text tw:whitespace-nowrap tw:overflow-hidden tw:text-ellipsis'

export const memberRowStyle = [
  'member-row tw:flex tw:items-center tw:gap-3.5 tw:[width:calc(100%_+_16px)] tw:min-h-12 tw:[margin:0_-8px] tw:py-1',
  'tw:px-2 tw:[border-radius:var(--radius-m)] tw:text-left',
  'tw:[transition:background-color_var(--hover),_transform_var(--press)]',
  'tw:[&.removable:hover]:[background:var(--bubble-agent)]',
  'tw:[&.removable_>_:last-child:not(.member-open)]:opacity-0',
  'tw:[&.removable_>_:last-child:not(.member-open)]:[transition:opacity_var(--hover)]',
  'tw:[&.removable:hover_>_:last-child]:opacity-100 tw:[&.removable:focus-within_>_:last-child]:opacity-100',
].join(' ')

export const memoryContentStyle = [
  'memory-content tw:flex tw:flex-col tw:gap-1 tw:flex-1 tw:min-w-0 tw:text-left tw:[&_strong]:flex',
  'tw:[&_strong]:items-center tw:[&_strong]:gap-1.5 tw:[&_strong]:font-medium tw:[&_strong]:wrap-anywhere',
  'tw:[&_span]:whitespace-pre-wrap tw:[&_span]:wrap-anywhere tw:[&_small]:text-secondary',
].join(' ')

export const memoryEmptyStyle = [
  'memory-empty tw:flex tw:flex-col tw:items-center tw:gap-2 tw:py-4.5 tw:px-3 tw:text-center tw:text-secondary',
  'tw:[line-height:1.45]',
].join(' ')

export const memoryFileTextStyle = [
  'memory-file-text tw:m-0 tw:whitespace-pre-wrap tw:wrap-anywhere tw:select-text',
  'tw:[font:var(--text-callout)/1.6_var(--mono)] tw:[&.editable]:[cursor:text]',
].join(' ')

export const menuPanelStyle = [
  'menu-panel tw:[max-height:min(420px,_var(--available-height))] tw:p-1 tw:flex tw:flex-col tw:[gap:1px]',
  'tw:overflow-y-auto',
].join(' ')

export const menuRowStyle = [
  'menu-row tw:flex-none tw:flex tw:items-center tw:gap-1.5 tw:w-full tw:[padding:5px_8px] tw:min-h-7.5',
  'tw:[line-height:1.35] tw:[border-radius:var(--radius-l)] tw:[font-size:var(--text-callout)] tw:text-text',
  'tw:[transition:background-color_var(--hover)] tw:[&.destructive]:text-danger tw:[&[data-highlighted]]:bg-field',
  'tw:[&.highlight]:bg-field tw:[&[data-highlighted]]:outline-none tw:[&.highlight]:outline-none',
  'tw:[&.unavailable_>_*]:opacity-40 tw:[&[data-disabled]]:text-secondary tw:[&[data-disabled]]:cursor-default',
  'tw:[&[data-disabled]]:opacity-40 tw:[&[data-disabled]]:[background:none]',
].join(' ')

export const messageActionsStyle = [
  'message-actions tw:absolute tw:bottom-0 tw:flex tw:items-center tw:gap-0.5 tw:opacity-0 tw:pointer-events-none',
  'tw:[transition:opacity_var(--hover)] tw:[&.shown]:opacity-100 tw:[&.shown]:pointer-events-auto',
  'tw:[&.leading]:[right:calc(100%_+_6px)] tw:[&.trailing]:[left:calc(100%_+_6px)]',
].join(' ')

export const messageBodyStyle = [
  'message-body tw:relative tw:flex tw:flex-col tw:gap-1 tw:min-w-0 tw:max-w-full',
  'tw:[&:hover_.work-thread-mine-actions]:opacity-100 tw:[&:hover_.work-thread-mine-actions]:pointer-events-auto',
].join(' ')

export const messageStyle = [
  'message tw:flex tw:flex-col tw:w-full tw:[&.user]:items-end tw:[&.user]:pl-14 tw:[&.agent]:items-start',
  'tw:[&.user_.message-body]:items-end tw:[&.user_.message-body]:ml-22',
  'tw:[&.user_.message-body]:[max-width:calc(100%_-_88px)] tw:[&.agent_.message-body]:items-start',
  'tw:[&.agent_.message-body]:[max-width:var(--agent-bubble-max)] tw:[&.agent_.message-body]:mr-22',
  'tw:[&_>_.thread-line]:[padding:3px_2px_0]',
].join(' ')

export const networkDotStyle = [
  'network-dot tw:[width:7px] tw:[height:7px] tw:flex-none tw:rounded-full tw:bg-tertiary',
  'tw:[&.online]:[background:var(--added)] tw:[&.unknown]:[visibility:hidden]',
].join(' ')

export const nodeNoticeStyle = [
  'node-notice tw:flex tw:items-center tw:gap-3 tw:py-3 tw:px-3.5 tw:[border-radius:var(--radius-m)]',
  'tw:[background:var(--bubble-agent)]',
].join(' ')

const cardSurface = [
  'tw:[border:1px_solid_var(--border)] tw:[border-radius:var(--radius-l)]',
  'tw:[&.follow-up-card]:[padding:10px_8px_10px_14px]',
].join(' ')
export const outlinedCardStyle = `outlined-card ${cardSurface}`
export const dashedCardStyle = `outlined-card dashed ${cardSurface} tw:border-dashed!`

export const panelChoiceStyle = [
  'panel-choice tw:flex tw:items-center tw:gap-2.5 tw:[height:calc(34px_*_var(--scale))] tw:py-0 tw:px-2.5',
  'tw:[border-radius:var(--radius-s)] tw:text-left tw:[transition:background-color_var(--hover)]',
  'tw:hover:[background:rgba(var(--text-rgb),_0.06)]',
].join(' ')

export const permissionCardStyle = [
  'permission-card tw:[width:fit-content] tw:[min-width:min(100%,_300px)] tw:[max-width:min(100%,_420px)] tw:p-3.5',
  'tw:[background:var(--bubble-agent)] tw:[border-radius:var(--radius-xl)] tw:[&.decision-card]:w-full',
  'tw:[&.approval-card]:w-full',
].join(' ')

export const requestCardStyle = [
  'request-card tw:w-full tw:max-w-100 tw:box-border tw:self-start tw:py-3.5 tw:px-4',
  'tw:[border:1px_solid_var(--border)] tw:[border-radius:20px] tw:[&_.market-field]:[padding:7px_12px]',
  'tw:[&_.market-field]:[border-radius:var(--radius-s)] tw:[&_.market-field]:[background:var(--bubble-agent)]',
  'tw:[&_.market-field]:box-border',
].join(' ')

export const rosterGhostCardStyle = [
  'roster-ghost-card tw:[background:var(--roster-selected)] tw:[box-shadow:var(--shadow-l)] tw:[scale:0.94]',
  'tw:opacity-85 tw:[transition:scale_var(--morph),_opacity_var(--morph)]',
].join(' ')

export const rosterGhostStyle = [
  'roster-ghost tw:fixed tw:top-0 tw:left-0 tw:z-400 tw:pointer-events-none',
  'tw:[&.settling]:[transition:translate_var(--morph)] tw:[&.settling_.roster-ghost-card]:[scale:1]',
  'tw:[&.settling_.roster-ghost-card]:opacity-100 tw:[&.settling_.roster-ghost-card]:[box-shadow:none]',
].join(' ')

export const rosterRowStyle = [
  'roster-row tw:w-full tw:py-0 tw:px-2 tw:[border-radius:var(--radius-m)] tw:flex',
  'tw:[transition:background-color_var(--hover)] tw:flex-none tw:[&.hovered]:[background:var(--bubble-agent)]',
  'tw:[&.selected]:[background:var(--roster-selected)] tw:[&.lifted]:opacity-0',
].join(' ')

export const scheduleInputStyle = [
  'schedule-input tw:[padding:9px_12px] tw:[border:none] tw:outline-none tw:[border-radius:var(--radius-s)]',
  'tw:[background:var(--bubble-user)] tw:text-text tw:[font:inherit] tw:select-text tw:[resize:none]',
  'tw:[padding:5px_10px] tw:[border-radius:var(--radius-xs)] tw:focus:[outline:2px_solid_rgba(var(--text-rgb),_0.3)]',
].join(' ')

export const settingsCardStyle = [
  'settings-card tw:p-4 tw:w-full tw:bg-surface tw:[border-radius:var(--radius-l)] tw:mb-2 tw:flex tw:flex-col',
  'tw:gap-2',
].join(' ')

export const settingsCodeStyle = [
  'settings-code tw:[font-family:var(--mono)] tw:[font-size:var(--text-caption)] tw:p-1.5 tw:flex-1 tw:min-w-0',
  'tw:[background:var(--code-background)] tw:[border-radius:var(--radius-xs)]',
].join(' ')

export const settingsUsageCardStyle = [
  'settings-usage-card tw:bg-surface tw:[border-radius:var(--radius-l)] tw:[font-size:var(--text-callout)]',
  'tw:[&_.progress-track.usage-bar]:flex-none tw:[&_.progress-track.usage-bar]:[height:5px]',
  'tw:[&_.progress-track.usage-bar]:[background:rgba(var(--text-rgb),_0.08)]',
].join(' ')

export const skeletonTitleStyle = 'skeleton-title tw:[background:var(--bubble-agent)] tw:w-30 tw:h-3 tw:[border-radius:var(--radius-xs)]'

export const styledButtonStyle = [
  'styled-button tw:[font-size:var(--text-body)] tw:font-medium tw:[min-height:calc(32px_*_var(--scale))] tw:py-0',
  'tw:px-3.5 tw:rounded-full tw:inline-flex tw:items-center tw:justify-center tw:gap-1.5',
  'tw:[transition:transform_var(--press),_opacity_var(--press)] tw:[&.primary]:bg-accent-fill',
  'tw:[&.primary]:text-on-accent tw:[&.secondary]:bg-field tw:[&.secondary]:text-text',
  'tw:[&.destructive]:bg-danger-fill tw:[&.destructive]:text-on-danger tw:[&.link]:min-h-0 tw:[&.link]:py-0.5',
  'tw:[&.link]:px-0 tw:[&.link]:[border-radius:0] tw:[&.link]:[font-size:inherit] tw:[&.link]:font-semibold',
  'tw:[&.link]:text-accent tw:[&:active:not(:disabled)]:[transform:scale(0.98)]',
  'tw:[&:active:not(:disabled)]:opacity-85 tw:disabled:opacity-40 tw:[&.welcome-button]:w-full',
  'tw:[&.welcome-button]:min-h-12.5 tw:[&.welcome-button]:[font-size:var(--text-body)]',
  'tw:[&.welcome-button]:font-bold tw:[&.work-row-button]:flex-none',
  'tw:[&.work-row-button]:[min-height:calc(24px_*_var(--scale))] tw:[&.work-row-button]:py-0',
  'tw:[&.work-row-button]:px-2.5 tw:[&.work-row-button]:[font-size:var(--text-callout)]',
].join(' ')

export const swatchStyle = [
  'swatch tw:p-1 tw:rounded-full tw:flex-none tw:flex tw:[box-shadow:inset_0_0_0_2px_transparent]',
  'tw:[transition:box-shadow_var(--hover)] tw:[&.on]:[box-shadow:inset_0_0_0_2px_var(--accent)]',
].join(' ')

export const threadChatStyle = 'thread-chat tw:[&_.task-line]:hidden tw:[&_.work-thread-mine]:max-w-full tw:[&_.work-thread-read-only]:pt-1'

export const threadOptionStyle = [
  'thread-option tw:[flex:0_1_auto] tw:min-w-0 tw:flex tw:items-center tw:gap-1.5 tw:py-1 tw:px-2',
  'tw:[border-radius:var(--radius-s)] tw:text-secondary tw:[transition:background-color_var(--hover)]',
  'tw:[&_>_:not(.truncate)]:flex-none',
].join(' ')

export const threadRowStyle = [
  'thread-row tw:w-full tw:min-h-7.5 tw:flex tw:items-center tw:gap-2 tw:py-1 tw:px-2.5',
  'tw:[font-size:var(--text-body)] tw:text-left tw:[border-radius:var(--radius-s)]',
  'tw:[transition:background-color_var(--hover)] tw:[&:hover:not(:disabled)]:bg-field',
  'tw:[&.selected]:[background:var(--roster-selected)]',
].join(' ')

export const titlePillStyle = [
  'title-pill tw:pointer-events-auto tw:relative tw:flex tw:flex-col tw:items-center tw:gap-0.5',
  'tw:[padding:7px_13px_7px_9px] tw:[background:var(--chrome-fill)] tw:rounded-full tw:[box-shadow:var(--shadow-m)]',
  'tw:[max-width:60%] tw:[transition:opacity_var(--layout),_transform_var(--layout)]',
  'tw:[&:hover_.title-pill-chevron]:[width:calc(10px_*_var(--scale))] tw:[&:hover_.title-pill-chevron]:ml-0',
  'tw:[&:hover_.title-pill-chevron]:opacity-100 tw:[&.hidden-by-call]:opacity-0',
  'tw:[&.hidden-by-call]:[transform:translateY(-8px)]',
].join(' ')

export const topChromeStyle = [
  'top-chrome tw:absolute tw:top-0 tw:left-0 tw:right-0 tw:z-5 tw:[padding:10px_16px_14px] tw:grid',
  'tw:[place-items:center] tw:pointer-events-none tw:[&_>_*]:[grid-area:1_/_1] tw:[&_>_.thread-plan-lines]:relative',
  'tw:[&_>_.thread-plan-lines]:[grid-area:2_/_1] tw:[&_>_.thread-plan-lines]:[max-width:min(100%,_520px)]',
  'tw:[&_>_.thread-plan-lines]:pointer-events-auto',
].join(' ')

export const workCapsuleStyle = [
  'work-capsule tw:w-full tw:h-8 tw:box-border tw:[padding:0_4px_0_12px] tw:rounded-full tw:bg-surface',
  'tw:[&.plain]:pr-1.5',
].join(' ')

export const workflowEdgesStyle = [
  'workflow-edges tw:absolute tw:top-0 tw:left-0 tw:overflow-visible tw:[width:1px] tw:[height:1px]',
  'tw:pointer-events-none',
].join(' ')

export const workflowEmptyStyle = [
  'workflow-empty tw:absolute tw:inset-0 tw:flex tw:flex-col tw:items-center tw:justify-center tw:gap-3',
  'tw:pointer-events-none tw:[&_>_*]:pointer-events-auto',
].join(' ')

export const workflowInputStyle = [
  'workflow-input tw:w-full tw:min-w-0 tw:m-0 tw:p-2 tw:[border:none] tw:[border-radius:var(--radius-s)] tw:bg-field',
  'tw:text-text tw:[font:inherit] tw:[resize:vertical]',
].join(' ')

export const workflowTitleStyle = [
  'workflow-title tw:flex tw:items-center tw:gap-1.5 tw:max-w-70 tw:min-w-0 tw:py-1 tw:px-2.5 tw:rounded-full',
  'tw:bg-transparent tw:text-inherit tw:[font:inherit] tw:[transition:background-color_var(--hover)]',
  'tw:[&_.truncate]:min-w-0',
].join(' ')

export const workflowToolsSepStyle = [
  'workflow-tools-sep tw:[width:1px] tw:self-stretch tw:my-1.5 tw:mx-1',
  'tw:[background:color-mix(in_srgb,_var(--text)_16%,_transparent)]',
].join(' ')

export const workflowViewportStyle = [
  'workflow-viewport tw:relative tw:flex-1 tw:min-h-0 tw:overflow-hidden tw:bg-surface',
  'tw:[background-image:radial-gradient(circle,_rgba(var(--text-rgb),_0.16)_1px,_transparent_1px)]',
  'tw:[background-position:var(--workflow-x)_var(--workflow-y)]',
  'tw:[background-size:var(--workflow-grid)_var(--workflow-grid)] tw:outline-none',
].join(' ')

export const workflowZoomStyle = [
  'workflow-zoom tw:[&_.icon-button.selected]:[background:rgba(var(--text-rgb),_0.1)]',
  'tw:[&_.icon-button.selected]:text-text',
  'tw:[&_.icon-button.selected:hover:not(:disabled)]:[background:rgba(var(--text-rgb),_0.14)]',
  'tw:[&_.icon-button.selected:hover:not(:disabled)]:text-text tw:absolute tw:left-4 tw:bottom-4 tw:flex',
  'tw:items-center tw:gap-0.5 tw:p-1 tw:bg-panel tw:rounded-full tw:[box-shadow:var(--shadow-m)]',
].join(' ')

export const workspaceLocationStyle = [
  'workspace-location tw:flex-1 tw:min-w-0 tw:flex tw:items-center tw:overflow-auto tw:gap-1',
  'tw:[&_button]:text-secondary tw:[&_button]:whitespace-nowrap tw:[&_button]:[padding:5px]',
  'tw:[&_button]:[font-size:var(--text-caption)] tw:[&_button:last-child]:text-text',
].join(' ')

export const workspacePickerStyle = [
  'workspace-picker tw:flex tw:flex-col tw:gap-3 tw:[padding:0_22px_16px] tw:flex-1 tw:min-h-0 tw:overflow-auto',
  'tw:[&_>_*]:flex-none tw:[&_>_.workspace-list]:[flex:1_1_auto] tw:[&_>_.workspace-list]:min-h-24',
  'tw:[&_>_.workspace-list]:overflow-y-auto tw:[&_>_.workspace-list]:[overscroll-behavior:contain]',
  'tw:[&_>_.workspace-list]:p-1 tw:[&_>_.workspace-list]:[border:1px_solid_var(--border)]',
  'tw:[&_>_.workspace-list]:[border-radius:var(--radius-m)]',
].join(' ')

export const workspaceRowStyle = [
  'workspace-row tw:w-full tw:flex tw:items-center tw:gap-2.5 tw:py-2 tw:px-2.5 tw:[border-radius:var(--radius-s)]',
  'tw:text-left tw:text-text tw:[transition:background-color_var(--hover)] tw:hover:bg-field',
  'tw:[&.selected]:bg-field tw:[&.directory]:[padding-block:7px] tw:motion-reduce:[transition:none]',
].join(' ')

export const chatRowStyle = 'chat-row tw:pt-1 tw:[&.group-start]:pt-3 tw:[&.notice]:pt-2.5'

export const computerToggleStyle = 'computer-roster-toggle tw:flex tw:items-center tw:[gap:5px] tw:flex-1 tw:min-w-0 tw:[padding:5px_4px] tw:text-secondary tw:[border-radius:var(--radius-s)] tw:cursor-grab tw:hover:[background:var(--bubble-agent)]'
