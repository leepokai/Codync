export function composerEnter(event: {
  key: string; shiftKey: boolean; altKey: boolean; repeat: boolean
  isComposing: boolean; keyCode: number
}): 'send' | 'newline' | 'ignore' {
  if (event.key !== 'Enter' || event.isComposing || event.keyCode === 229) return 'ignore'
  if (event.shiftKey || event.altKey) return 'newline'
  return event.repeat ? 'ignore' : 'send'
}

/** A PageUp in the box while the chat view around it can scroll: the view must never scroll, so
 *  this is the composer bug (#620) coming back, worth one failure event per box. */
export function pageUpFindsChatScrollable(key: string, view: { scrollHeight: number; clientHeight: number } | null): boolean {
  return key === 'PageUp' && view !== null && view.scrollHeight - view.clientHeight > 1
}
