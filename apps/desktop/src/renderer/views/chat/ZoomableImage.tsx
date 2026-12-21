import type { ReactNode } from 'react'
import { useImageZoom } from './use-image-zoom'
import './attachments.css'

/** A picture that can be zoomed and moved (see `useImageZoom`). Its first child is the picture, drawn at fit size. */
export function ZoomableImage({ children, onZoom }: { children: ReactNode; onZoom?: () => void }) {
  const { ref, zoomed, style, handlers } = useImageZoom(onZoom)
  return (
    <div ref={ref} className={`zoom-box tw:grid tw:[grid-template-columns:minmax(0,_1fr)] tw:[grid-template-rows:minmax(0,_1fr)] tw:[place-items:center] tw:min-w-0 tw:min-h-0 tw:overflow-hidden tw:touch-none tw:select-none tw:[&.zoomed]:cursor-grab tw:[&.zoomed:active]:cursor-grabbing tw:[&_>_*]:[transform:var(--zoom)] ${zoomed ? ' zoomed' : ''}`} style={style} onDragStart={(e) => e.preventDefault()} {...handlers}>
      {children}
    </div>
  )
}
