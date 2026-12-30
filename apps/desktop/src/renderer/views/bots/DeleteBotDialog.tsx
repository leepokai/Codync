import { fill } from '@shared/fill'
import { isGroup, type Bot } from '@shared/models'
import { Dialog } from '../../components/Overlay'
import { useTr } from '../../lib/use-language'

/** The one "Delete <name>?" question, for a bot or a group chat (kit `deleteBotConfirmation`). */
export function DeleteBotDialog({ bot, onDelete, onClose }: { bot: Bot | null; onDelete: (bot: Bot) => void; onClose: () => void }) {
  const tr = useTr()
  const group = bot !== null && isGroup(bot)
  return (
    <Dialog
      open={bot !== null}
      title={fill(tr('Delete {name}?'), { name: bot?.name ?? '' })}
      message={bot?.ownedBy ? fill(tr("This computer's bots leave it. The group stays on {computer}."), { computer: bot.ownedBy.computer }) : tr(group ? 'Its bots and their own chats stay.' : 'Files it changed on your computer stay as they are.')}
      actions={bot ? [{ title: group ? 'Delete group chat' : 'Delete bot and its conversation', destructive: true, action: () => onDelete(bot) }] : []}
      onClose={onClose}
    />
  )
}
