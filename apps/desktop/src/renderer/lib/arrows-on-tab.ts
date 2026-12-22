/** Whether the arrow keys (Home and End too) are moving along a `TabStrip`: what a tab shows then leaves the focus on
 * the tab, so the next arrow goes on. Opened any other way, by a view's key or Enter on its tab, it takes the focus. */
export const arrowsOnTab = () => document.activeElement?.matches('[data-arrows] [role="tab"]:focus-visible') ?? false
