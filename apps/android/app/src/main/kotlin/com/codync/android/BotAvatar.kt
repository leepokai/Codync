package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.design.*

/** A bot's character, or a group's members, each as it stands outside its chat (iOS `Bot.mood`); still (idle) unless [animated]. */
@Composable internal fun BotAvatar(bot: Bot, bots: List<Bot>, size: Dp = 44.dp, animated: Boolean = true) {
    if (bot.kind == "group" && bot.customIcon == null) GroupAvatar(bot.memberBots(bots).map { it.avatarFace(animated) }, size)
    else bot.avatarFace(animated).let { CharacterAvatar(it.shape, it.color, size, it.status, customImage = it.customImage, customTinted = it.customTinted) }
}

/** The bot as one of a group's faces. */
internal fun Bot.avatarFace(animated: Boolean = true) = AvatarFace(avatarShape, avatarColor, if (animated) outsideStatus else "idle", customIcon?.dataUrl, customIcon?.tinted == true)

/** An agent's logo for an avatar's corner: its ACP registry id, and its name for TalkBack. */
internal class AgentMark(val registry: String, val name: String)

/** What a roster avatar shows as its face (desktop `AvatarFace`): the bot's character (a group's members), that with its
 *  agent's logo in the corner, the agent's picture alone, or a group's members as their agents' pictures (registry ids). */
internal sealed interface RosterFace {
    data object Character : RosterFace
    data class Badge(val mark: AgentMark) : RosterFace
    data class Picture(val mark: AgentMark) : RosterFace
    data class GroupPictures(val registries: List<String>) : RosterFace
}

/** The roster's avatar, with its needs-you badge (iOS `AvatarWithStatus`); the row's dot says what is unread. */
@Composable internal fun AvatarWithStatus(bot: Bot, bots: List<Bot>, size: Dp = 44.dp, face: RosterFace = RosterFace.Character) {
    Box(Modifier.size(size).then(if (face is RosterFace.Picture) Modifier.semantics { contentDescription = face.mark.name } else Modifier)) {
        when (face) {
            is RosterFace.Picture -> AgentIcon(face.mark.registry, size)
            is RosterFace.GroupPictures -> GroupCluster(face.registries.size, size) { index, side -> AgentIcon(face.registries[index], side) }
            RosterFace.Character, is RosterFace.Badge -> BotAvatar(bot, bots, size)
        }
        if (face is RosterFace.Badge) Box(Modifier.size(size * .4f).align(Alignment.BottomStart).background(Palette.background, CircleShape).clip(CircleShape)
            .semantics { contentDescription = face.mark.name }, contentAlignment = Alignment.Center) {
            AgentIcon(face.mark.registry, size * .28f)
        }
        if (bot.outsideStatus == "needsYou") Box(Modifier.size(size * .36f).align(if (bot.lead) Alignment.TopEnd else Alignment.BottomEnd).ring()
            .background(Palette.warning, CircleShape), contentAlignment = Alignment.Center) {
            Symbol("exclamationmark", size = size * .24f, tint = Palette.onWarning)
        }
        if (bot.lead) Box(Modifier.align(Alignment.BottomEnd)) { LeadAgentBadge(size * .34f) }
    }
}

/** A 2 dp ring in the background color around the dot, centered on its edge as iOS strokes it. */
@Composable private fun Modifier.ring(): Modifier {
    val color = Palette.background
    return drawWithContent {
        drawContent()
        drawCircle(color, size.minDimension / 2, style = Stroke(2.dp.toPx()))
    }
}
