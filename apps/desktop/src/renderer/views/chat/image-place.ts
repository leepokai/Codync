import type { Attachment } from '@shared/models'

/** `.attachment-image.thumbnail`'s limits (attachments.css). */
const MAX_WIDTH = 220
const MAX_HEIGHT = 280

/** How large a file's picture shows in the chat, held for it until it is read so the rows around it don't move; null when
 * the message doesn't say (an older computer's). */
export function thumbnailPlace(file: Attachment): { width: number; height: number } | null {
  const { width, height } = file
  if (!width || !height || width < 0 || height < 0) return null
  const scale = Math.min(1, MAX_WIDTH / width, MAX_HEIGHT / height)
  return { width: width * scale, height: height * scale }
}
