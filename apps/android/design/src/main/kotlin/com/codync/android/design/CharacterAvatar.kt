package com.codync.android.design

import android.animation.ValueAnimator
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Region
import androidx.compose.animation.core.*
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlin.math.*

object AvatarPalette {
    val colors = linkedMapOf("black" to 0xFF2B2B2B, "brown" to 0xFF936439, "red" to 0xFFFF263C,
        "orange" to 0xFFFF6700, "yellow" to 0xFFFF9800, "green" to 0xFF00C972, "cyan" to 0xFF00BCA6,
        "blue" to 0xFF1084FE, "violet" to 0xFF9159FE, "magenta" to 0xFFFF309B, "gray" to 0xFF777777)
    val shapes = listOf("blob", "pebble", "squircle", "tablet", "wedge", "hex", "cloud", "teardrop",
        "diamond", "shield", "arch", "bell", "crown", "kite", "heart", "star")
    fun tint(id: String): Color = Color(colors[id] ?: colors.getValue("blue"))
}

data class AvatarFace(val shape: String, val color: String, val status: String = "idle", val customImage: String? = null, val customTinted: Boolean = false)

/** Static system-widget drawing uses the same mask, palette, eyes and 9 × 9 grid as the app. */
fun characterAvatarBitmap(shape: String, color: String, pixels: Int, ink: Int, highlight: Int? = null): android.graphics.Bitmap {
    require(pixels in 1..256)
    val cells = 9
    val bitmap = android.graphics.Bitmap.createBitmap(pixels, pixels, android.graphics.Bitmap.Config.ARGB_8888)
    val canvas = android.graphics.Canvas(bitmap)
    val paint = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG)
    val step = pixels / cells.toFloat()
    val half = pixels / 2.0
    val lx = sin(-.7) * .8; val ly = .55; val lz = cos(-.7) * .5 + .6
    val ll = sqrt(lx * lx + ly * ly + lz * lz)
    for ((row, col) in avatarDots(shape, cells)) {
        if (col in eyeColumns(cells) && row in eyeRows(cells)) continue
        val x = (col + .5f) * step; val y = (row + .5f) * step
        val u = (x - half) / half; val v = (half - y) / half
        val z = sqrt(max(.2, 1.0 - u * u - v * v))
        val shade = .3 + .7 * max(0.0, (u * lx + v * ly + z * lz) / (sqrt(u * u + v * v + z * z) * ll))
        val radius = dotRadius(step, shade)
        paint.color = ink; paint.alpha = (dotInk(shade) * 255).roundToInt().coerceIn(0, 255)
        canvas.drawCircle(x, y, radius, paint)
        if (shade > .6) {
            paint.color = highlight ?: (AvatarPalette.colors[color] ?: AvatarPalette.colors.getValue("blue")).toInt()
            paint.alpha = (((shade - .6) / .4) * 255).roundToInt().coerceIn(0, 255)
            canvas.drawCircle(x, y, radius, paint)
        }
    }
    return bitmap
}

/** Port of CodyncKit's dotted character; the accompanying name/status supplies accessibility text. */
@Composable fun CharacterAvatar(shape: String, color: String, size: Dp = 40.dp, status: String = "idle", monochrome: Color? = null,
    highlight: Color? = null, customImage: String? = null, customTinted: Boolean = false) {
    if (StaticCustomIcon(customImage, customTinted, size, monochrome ?: AvatarPalette.tint(color))) return
    val owner = LocalLifecycleOwner.current
    var active by remember(owner) { mutableStateOf(owner.lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)) }
    DisposableEffect(owner) {
        val observer = LifecycleEventObserver { _, _ -> active = owner.lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED) }
        owner.lifecycle.addObserver(observer)
        onDispose { owner.lifecycle.removeObserver(observer) }
    }
    val time = if (customImage == null && active && status in listOf("working", "needsYou") && ValueAnimator.areAnimatorsEnabled()) {
        val transition = rememberInfiniteTransition(label = "Character activity")
        val seconds by transition.animateFloat(0f, 3600f, infiniteRepeatable(tween(3_600_000, easing = LinearEasing)), label = "Character light and eyes")
        seconds.toDouble()
    } else 0.0
    // 9 × 9 large dots from 18 dp up; tiny icons use 7 × 7 so the gaps and hollow eyes survive.
    val cells = if (size < 18.dp) 7 else 9
    val dots = remember(shape, cells) { avatarDots(shape, cells) }
    val ink = monochrome ?: Palette.text
    val tint = monochrome ?: highlight ?: AvatarPalette.tint(color)
    Canvas(Modifier.size(size).clearAndSetSemantics { }) {
        val step = this.size.width / cells
        val half = this.size.width / 2
        val glance = if (status == "working" && time > 0) (sin(time * 2 * PI / 3.2) * 1.4).roundToInt() else 0
        val eyes = eyeColumns(cells).map { it + glance }
        val eyeRows = eyeRows(cells)
        val blinking = time > 0 && (time / 4.7) % 1 < 0.035
        val yaw = if (status == "working" && time > 0) time * 1.4 else -0.7
        val lx = sin(yaw) * .8; val ly = .55; val lz = cos(yaw) * .5 + .6
        val ll = sqrt(lx * lx + ly * ly + lz * lz)
        for ((row, col) in dots) {
            if (col in eyes && row in if (blinking) eyeRows.takeLast(1) else eyeRows) continue
            val center = Offset((col + .5f) * step, (row + .5f) * step)
            val u = (center.x - half) / half; val v = (half - center.y) / half
            val z = sqrt(max(.2, 1.0 - u * u - v * v))
            val nl = sqrt(u * u + v * v + z * z)
            var shade = .3 + .7 * max(0.0, (u * lx + v * ly + z * lz) / (nl * ll))
            if (status == "needsYou") shade *= .6 + .4 * (.5 + .5 * sin(sqrt((u * u + v * v).toDouble()) * 9 - time * 5))
            val radius = dotRadius(step, shade)
            drawCircle(ink.copy(alpha = dotInk(shade).toFloat()), radius, center)
            if (shade > .6) drawCircle(tint.copy(alpha = ((shade - .6) / .4).toFloat().coerceIn(0f, 1f)), radius, center)
        }
    }
}

@Composable fun GroupAvatar(faces: List<AvatarFace>, size: Dp = 40.dp) {
    GroupCluster(faces.size, size) { index, side ->
        val face = faces[index]
        CharacterAvatar(face.shape, face.color, side, face.status, customImage = face.customImage, customTinted = face.customTinted)
    }
}

/** [count] faces clustered like iMessage: two tucked diagonally, three in a triangle, four in a 2×2 grid; past four the
 *  last cell counts the rest. [cell] draws face `index` at a side length. */
@Composable fun GroupCluster(count: Int, size: Dp, cell: @Composable (index: Int, side: Dp) -> Unit) {
    Box(Modifier.size(size).clearAndSetSemantics { }) {
        @Composable fun place(index: Int, fraction: Float, align: Alignment) {
            Box(Modifier.align(align)) { cell(index, size * fraction) }
        }
        when (count) {
            0 -> Symbol("person.2", Modifier.align(Alignment.Center), size = size * 0.4f, tint = Palette.secondary)
            1 -> place(0, 1f, Alignment.Center)
            2 -> { place(1, .66f, Alignment.TopEnd); place(0, .66f, Alignment.BottomStart) }
            3 -> { place(0, .55f, Alignment.TopCenter); place(1, .55f, Alignment.BottomStart); place(2, .55f, Alignment.BottomEnd) }
            else -> {
                place(0, .5f, Alignment.TopStart); place(1, .5f, Alignment.TopEnd); place(2, .5f, Alignment.BottomStart)
                if (count == 4) place(3, .5f, Alignment.BottomEnd)
                else Box(Modifier.size(size * .5f).align(Alignment.BottomEnd), contentAlignment = Alignment.Center) {
                    Text("+${count - 3}", style = Type.system(size.value * 0.24f, FontWeight.Bold), color = Palette.secondary)
                }
            }
        }
    }
}

private fun eyeColumns(cells: Int) = if (cells == 7) listOf(2, 4) else listOf(3, 6)
private fun eyeRows(cells: Int) = if (cells == 7) listOf(2, 3) else listOf(3, 4)
/** A dot's ink opacity for its shade. */
private fun dotInk(shade: Double) = .4 + .4 * shade
/** A dot's radius for its shade: large dots with a clear gap between them. */
private fun dotRadius(step: Float, shade: Double) = (step * .4 * (.7 + .3 * shade)).toFloat()

/** Integer mask is computed once per shape/grid, never in the animation loop. */
private fun avatarDots(shape: String, cells: Int): List<Pair<Int, Int>> {
    val path = avatarPath(shape)
    val region = Region().apply { setPath(path, Region(-100, -100, 1100, 1100)) }
    return buildList { for (row in 0 until cells) for (col in 0 until cells)
        if (region.contains(((col + .5) * 1000 / cells).toInt(), ((row + .5) * 1000 / cells).toInt())) add(row to col) }
}

private fun avatarPath(shape: String): Path = Path().apply {
    fillType = Path.FillType.WINDING
    when (shape) {
        "pebble" -> addOval(RectF(0f, 100f, 1000f, 900f), Path.Direction.CW)
        "squircle" -> addRoundRect(RectF(40f, 40f, 960f, 960f), 300f, 300f, Path.Direction.CW)
        "tablet" -> addRoundRect(RectF(140f, 0f, 860f, 1000f), 220f, 220f, Path.Direction.CW)
        "wedge" -> { moveTo(500f, 40f); quadTo(900f, 400f, 980f, 860f); quadTo(500f, 1040f, 20f, 860f); quadTo(100f, 400f, 500f, 40f); close() }
        "hex" -> {
            for (i in 0 until 6) {
                val angle = i * PI / 3 - PI / 2
                val x = (500 + cos(angle) * 490).toFloat(); val y = (500 + sin(angle) * 490).toFloat()
                if (i == 0) moveTo(x, y) else lineTo(x, y)
            }
            close()
            val stroke = Path()
            android.graphics.Paint().apply { style = android.graphics.Paint.Style.STROKE; strokeWidth = 80f; strokeJoin = android.graphics.Paint.Join.ROUND }.getFillPath(this, stroke)
            op(stroke, Path.Op.UNION)
        }
        "cloud" -> {
            addOval(RectF(0f, 300f, 550f, 850f), Path.Direction.CW)
            addOval(RectF(450f, 300f, 1000f, 850f), Path.Direction.CW)
            addOval(RectF(180f, 80f, 820f, 720f), Path.Direction.CW)
            addRoundRect(RectF(100f, 500f, 900f, 850f), 150f, 150f, Path.Direction.CW)
        }
        "teardrop" -> { moveTo(500f, 0f); cubicTo(620f, 200f, 940f, 380f, 940f, 620f)
            arcTo(RectF(60f, 180f, 940f, 1060f), 0f, 180f); cubicTo(60f, 380f, 380f, 200f, 500f, 0f); close() }
        "diamond" -> {
            moveTo(500f, 20f); lineTo(980f, 500f); lineTo(500f, 980f); lineTo(20f, 500f); close()
            val stroke = Path()
            android.graphics.Paint().apply { style = android.graphics.Paint.Style.STROKE; strokeWidth = 70f; strokeJoin = android.graphics.Paint.Join.ROUND }.getFillPath(this, stroke)
            op(stroke, Path.Op.UNION)
        }
        "shield" -> { moveTo(500f, 20f); cubicTo(730f, 20f, 920f, 80f, 950f, 220f)
            cubicTo(970f, 500f, 830f, 780f, 500f, 980f); cubicTo(170f, 780f, 30f, 500f, 50f, 220f)
            cubicTo(80f, 80f, 270f, 20f, 500f, 20f); close() }
        "arch" -> { moveTo(80f, 980f); lineTo(80f, 480f); cubicTo(80f, 180f, 280f, 40f, 500f, 40f)
            cubicTo(720f, 40f, 920f, 180f, 920f, 480f); lineTo(920f, 980f); close() }
        "bell" -> { moveTo(500f, 40f); cubicTo(800f, 40f, 880f, 280f, 880f, 550f)
            cubicTo(880f, 700f, 940f, 800f, 980f, 920f); quadTo(500f, 1020f, 20f, 920f)
            cubicTo(60f, 800f, 120f, 700f, 120f, 550f); cubicTo(120f, 280f, 200f, 40f, 500f, 40f); close() }
        "crown" -> {
            moveTo(80f, 880f); lineTo(80f, 300f); lineTo(220f, 120f); lineTo(360f, 300f)
            lineTo(500f, 60f); lineTo(640f, 300f); lineTo(780f, 120f); lineTo(920f, 300f); lineTo(920f, 880f); close()
            val stroke = Path()
            android.graphics.Paint().apply { style = android.graphics.Paint.Style.STROKE; strokeWidth = 60f; strokeJoin = android.graphics.Paint.Join.ROUND }.getFillPath(this, stroke)
            op(stroke, Path.Op.UNION)
        }
        "kite" -> {
            moveTo(500f, 20f); lineTo(940f, 340f); lineTo(500f, 980f); lineTo(60f, 340f); close()
            val stroke = Path()
            android.graphics.Paint().apply { style = android.graphics.Paint.Style.STROKE; strokeWidth = 60f; strokeJoin = android.graphics.Paint.Join.ROUND }.getFillPath(this, stroke)
            op(stroke, Path.Op.UNION)
        }
        "heart" -> { moveTo(500f, 320f); cubicTo(420f, 120f, 200f, 80f, 100f, 240f)
            cubicTo(0f, 400f, 80f, 660f, 500f, 960f); cubicTo(920f, 660f, 1000f, 400f, 900f, 240f)
            cubicTo(800f, 80f, 580f, 120f, 500f, 320f); close() }
        "star" -> {
            for (i in 0 until 10) {
                val angle = -PI / 2 + i * PI / 5; val radius = if (i % 2 == 0) .49 else .25
                val x = (500 + cos(angle) * 1000 * radius).toFloat(); val y = (500 + sin(angle) * 1000 * radius).toFloat()
                if (i == 0) moveTo(x, y) else lineTo(x, y)
            }
            close()
            val stroke = Path()
            android.graphics.Paint().apply { style = android.graphics.Paint.Style.STROKE; strokeWidth = 60f; strokeJoin = android.graphics.Paint.Join.ROUND }.getFillPath(this, stroke)
            op(stroke, Path.Op.UNION)
        }
        else -> { for (i in 0..64) {
            val angle = i / 64.0 * 2 * PI; val radius = .46 + .035 * sin(angle * 3 + .6)
            val x = (500 + cos(angle) * 1000 * radius).toFloat(); val y = (500 + sin(angle) * 1000 * radius).toFloat()
            if (i == 0) moveTo(x, y) else lineTo(x, y)
        }; close() }
    }
}
