package com.codync.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.codync.android.core.Bot
import com.codync.android.design.*

/** A bot's character, or a group's members, each as it stands outside its chat (iOS `Bot.mood`); still (idle) unless [animated]. */
@Composable internal fun BotAvatar(bot: Bot, bots: List<Bot>, size: Dp = 44.dp, animated: Boolean = true) {
    fun status(of: Bot) = if (animated) of.outsideStatus else "idle"
    if (bot.kind == "group" && bot.customIcon == null) GroupAvatar(bot.memberBots(bots).map { AvatarFace(it.avatarShape, it.avatarColor, status(it), it.customIcon?.dataUrl, it.customIcon?.tinted == true) }, size)
    else CharacterAvatar(bot.avatarShape, bot.avatarColor, size, status(bot), customImage = bot.customIcon?.dataUrl, customTinted = bot.customIcon?.tinted == true)
}

/** An agent's logo for an avatar's corner: its ACP registry id, and its name for TalkBack. */
internal class AgentMark(val registry: String, val name: String)

/** A group's members as their agents' pictures, in the same cluster as `GroupAvatar`. */
@Composable private fun GroupAgentFaces(registries: List<String>, size: Dp) {
    Box(Modifier.size(size).clearAndSetSemantics { }) {
        @Composable fun place(index: Int, fraction: Float, align: Alignment) {
            Box(Modifier.align(align)) { AgentIcon(registries[index], size * fraction) }
        }
        when (registries.size) {
            0 -> Symbol("person.2", Modifier.align(Alignment.Center), size = size * 0.4f, tint = Palette.secondary)
            1 -> AgentIcon(registries[0], size)
            2 -> { place(1, .66f, Alignment.TopEnd); place(0, .66f, Alignment.BottomStart) }
            3 -> { place(0, .55f, Alignment.TopCenter); place(1, .55f, Alignment.BottomStart); place(2, .55f, Alignment.BottomEnd) }
            else -> {
                place(0, .5f, Alignment.TopStart); place(1, .5f, Alignment.TopEnd); place(2, .5f, Alignment.BottomStart)
                if (registries.size == 4) place(3, .5f, Alignment.BottomEnd)
                else Box(Modifier.size(size * .5f).align(Alignment.BottomEnd), contentAlignment = Alignment.Center) {
                    Text("+${registries.size - 3}", style = Type.system(size.value * 0.24f, FontWeight.Bold), color = Palette.secondary)
                }
            }
        }
    }
}

/** The roster's avatar, with its needs-you badge (iOS `AvatarWithStatus`); the row's dot says what is unread.
 *  [agent] puts the agent's logo in the bottom-start corner. [original] shows only each agent's picture. */
@Composable internal fun AvatarWithStatus(bot: Bot, bots: List<Bot>, size: Dp = 44.dp, agent: AgentMark? = null, original: Boolean = false, memberRegistries: List<String> = emptyList()) {
    val picture = agent?.takeIf { original }
    val badge = if (picture == null && !original) agent else null
    Box(Modifier.size(size).then(if (picture != null) Modifier.semantics { contentDescription = picture.name } else Modifier)) {
        when {
            original && bot.kind == "group" -> GroupAgentFaces(memberRegistries, size)
            picture != null -> AgentIcon(picture.registry, size)
            else -> BotAvatar(bot, bots, size)
        }
        if (badge != null) Box(Modifier.size(size * .4f).align(Alignment.BottomStart).background(Palette.background, CircleShape).clip(CircleShape)
            .semantics { contentDescription = badge.name }, contentAlignment = Alignment.Center) {
            AgentIcon(badge.registry, size * .28f)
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
