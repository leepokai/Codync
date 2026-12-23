import { useLayoutEffect, useRef, type ComponentPropsWithRef, type CSSProperties, type ReactNode } from 'react'
import { space, type Space } from '../lib/design-values'
import './page-frame.css'

// The one way to build a page whose content scrolls under a header (docs/guides/desktop-styles.md#pages): what scrolls
// blurs and fades out where it meets the chrome. The edges are placed here only; ESLint rejects their classes elsewhere.

/**
 * A page whose header and message box float over its content, which scrolls under both: a conversation, a thread, an
 * artifact. `children`: the content, filling the frame and leaving `--composer-height` under its end. `header`: what
 * floats on top, nothing when the window's bar holds it. `composerBelow`: the box has a row of its own under the
 * content, for content that can't leave room under its end. `over`: what covers the whole page.
 */
export function PageFrame({ className, header, composer, composerBelow = false, over, children, ...rest }: {
  className: string
  header?: ReactNode
  composer?: ReactNode
  composerBelow?: boolean
  over?: ReactNode
  children: ReactNode
} & Omit<ComponentPropsWithRef<'div'>, 'className' | 'children'>) {
  const dock = useRef<HTMLDivElement>(null)
  useLayoutEffect(() => {
    const el = dock.current
    if (!el) return
    const page = el.parentElement!
    const docked = new ResizeObserver(([e]) => page.style.setProperty('--composer-height', `${Math.ceil(e!.borderBoxSize[0]!.blockSize)}px`))
    docked.observe(el)
    return () => docked.disconnect()
  }, [])
  return (
    <div className={className} {...rest}>
      <div className="top-chrome">
        <div className="scroll-edge top top-fade" />
        {header}
      </div>
      {children}
      <div className={composerBelow ? 'composer-dock below' : 'composer-dock'} ref={dock}>
        <div className="scroll-edge bottom composer-fade" />
        {composer}
      </div>
      {over}
    </div>
  )
}

/** A list under its own header, which the rows scroll under: the window's sidebar. `children`: the header's menus and
 * the `.roster` that scrolls. */
export function ListFrame({ width, header, children }: { width: number; header: ReactNode; children: ReactNode }) {
  return (
    <div className="sidebar-content" style={{ width }}>
      <div className="scroll-edge top sidebar-edge" />
      <div className="sidebar-header drag">{header}</div>
      {children}
    </div>
  )
}

/** Content that scrolls under a header beside it (a sheet's title, a panel's tabs, a search field), with an edge at
 * each end while there is more past it. `className` makes it the scroller; `gap` stacks its children. */
export function ScrollPage({ as = 'div', className, gap, align, ...rest }: {
  as?: 'div' | 'pre'
  className: string
  gap?: Space
  align?: CSSProperties['alignItems']
} & Omit<ComponentPropsWithRef<'div'>, 'className' | 'style'>) {
  // The element only changes the tag; the props are a div's either way.
  const Tag = as as 'div'
  return <Tag className={`${gap === undefined ? '' : 'vstack '}${className} scroll-edges`} style={{ gap: gap && space(gap), alignItems: align }} {...rest} />
}
