/** Whether the keyboard is on a tab: what the tab shows then leaves the focus there, so the next arrow key moves on. */
export const keyboardOnTab = () => document.activeElement?.matches('[role="tab"]:focus-visible') ?? false
