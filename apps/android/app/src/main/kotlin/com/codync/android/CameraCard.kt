package com.codync.android

import android.Manifest
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.view.OrientationEventListener
import android.view.Surface
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageCapture
import androidx.camera.core.ImageCaptureException
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.core.graphics.createBitmap
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.codync.android.design.*
import com.kyant.shapes.Capsule
import com.kyant.shapes.RoundedRectangle
import java.io.File
import java.util.UUID
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * + → Camera (iOS `CameraCard`): the live camera in a large card in the message box's place, the chat still above it.
 * The shutter takes a photo, which [attach] adds to the box's files as an upright JPEG, and the card closes; Back
 * ([close]) closes it with none. "…" switches between the back and front camera and sets the flash. With camera access
 * refused, the card says so and opens the app's settings.
 */
@Composable internal fun CameraCard(attach: suspend (File) -> CameraFailure?, close: () -> Unit, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val standIn = CameraStandIn.current
    val hardware = remember { standIn == null && context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY) }
    // The prompt's own answer counts at once; the settings' when the app comes back.
    var granted by remember { mutableStateOf(false) }
    val permitted = rememberOnResume {
        ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
    } || granted
    var phase by remember {
        mutableStateOf(when (standIn) {
            CameraStandIn.Photo -> CameraPhase.Live
            CameraStandIn.Denied -> CameraPhase.Denied
            CameraStandIn.Unavailable -> CameraPhase.Unavailable
            null -> CameraPhase.opening(hardware, refused = false)
        })
    }
    var lens by remember { mutableStateOf(CameraLens.Back) }
    var flash by remember { mutableStateOf(CameraFlash.Auto) }
    var hasFlash by remember { mutableStateOf(false) }
    var canSwitch by remember { mutableStateOf(false) }
    var capture by remember { mutableStateOf<ImageCapture?>(null) }
    // The last shot that gave no photo, said on the card until the next one; and whether one went to the box.
    var failure by remember { mutableStateOf<CameraFailure?>(null) }
    var attached by remember { mutableStateOf(false) }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { answer ->
        granted = answer
        if (!answer && phase == CameraPhase.Starting) phase = CameraPhase.Denied
    }
    // Choosing Camera is the ask: the system's prompt comes right away, over the card.
    LaunchedEffect(Unit) {
        Analytics.capture(AnalyticsEvent.ComposerCameraOpened)
        if (standIn == null && hardware && !permitted) permission.launch(Manifest.permission.CAMERA)
    }
    // Allowed in the app's settings and back here: the camera starts.
    LaunchedEffect(permitted) { if (permitted && phase == CameraPhase.Denied && standIn == null) phase = CameraPhase.Starting }
    val ending by rememberUpdatedState(CameraEnding.of(phase, attached, failure) to lens)
    DisposableEffect(Unit) { onDispose { Analytics.capture(AnalyticsEvent.ComposerCameraClosed(ending.first, ending.second)) } }
    SideEffect { capture?.flashMode = flash.mode }

    // A card that left adds nothing; a shot saved after Back never reaches [attach] (the card's scope is gone), so
    // it is deleted here rather than left in the cache.
    fun hand(shot: File) = scope.launch {
        val reason = attach(shot)
        failure = reason
        if (reason == null) { attached = true; close() } else phase = CameraPhase.Live
    }.invokeOnCompletion { if (it != null) shot.delete() }
    fun shoot() {
        if (!phase.canShoot) return
        failure = null
        phase = CameraPhase.Capturing
        val shot = File(context.cacheDir, "camera").apply { mkdirs() }.resolve("${UUID.randomUUID()}.jpg")
        if (standIn == CameraStandIn.Photo) {
            scope.launch {
                withContext(Dispatchers.IO) { shot.outputStream().use { check(standInPicture().compress(Bitmap.CompressFormat.JPEG, 90, it)) } }
                hand(shot)
            }
            return
        }
        val active = capture ?: run { phase = CameraPhase.Live; failure = CameraFailure.Capture; return }
        // Never mirrored, also from the front camera: text in it reads the right way (the preview is a mirror).
        val options = ImageCapture.OutputFileOptions.Builder(shot)
            .setMetadata(ImageCapture.Metadata().apply { isReversedHorizontal = false }).build()
        active.takePicture(options, ContextCompat.getMainExecutor(context), object : ImageCapture.OnImageSavedCallback {
            override fun onImageSaved(output: ImageCapture.OutputFileResults) { hand(shot) }
            override fun onError(exception: ImageCaptureException) {
                shot.delete()
                failure = CameraFailure.Capture
                phase = CameraPhase.Live
            }
        })
    }

    Box(modifier.fillMaxWidth().aspectRatio(3f / 4f).clip(RoundedRectangle(24.dp)).background(Color.Black)) {
        when (val shown = phase) {
            CameraPhase.Starting, CameraPhase.Live, CameraPhase.Capturing -> {
                if (standIn == CameraStandIn.Photo) {
                    val picture = remember { standInPicture().asImageBitmap() }
                    Image(picture, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
                } else if (permitted) CameraPreview(lens, onBound = { bound, imageCapture ->
                    capture = imageCapture
                    hasFlash = bound.cameraInfo.hasFlashUnit()
                    if (phase == CameraPhase.Starting) phase = CameraPhase.Live
                }, onSwitchable = { canSwitch = it }, onFailed = { phase = CameraPhase.Failed(CameraFailure.Start) })
                AnimatedVisibility(failure != null, Modifier.align(Alignment.TopCenter).padding(top = 14.dp),
                    enter = fadeIn(Motion.fade()), exit = fadeOut(Motion.fade())) {
                    Text(tr(if (failure == CameraFailure.TooLarge) "The photo is larger than 100 MB." else "Couldn't take the photo."),
                        style = Type.footnote.medium, color = Color.White,
                        modifier = Modifier.clip(Capsule()).background(Color.Black.copy(alpha = 0.55f)).padding(horizontal = 12.dp, vertical = 6.dp))
                }
            }
            CameraPhase.Denied -> CameraNotice("camera", "Camera access is off", "Allow camera access in Settings to take a photo here.") {
                SecondaryButton("Camera settings") { openAppSettings(context) }
            }
            CameraPhase.Unavailable -> CameraNotice("camera", "No camera", "This device has no camera to take a photo with.")
            is CameraPhase.Failed -> CameraNotice("exclamationmark.triangle", "Couldn't start the camera", "Close the camera and try again.")
        }
        Row(Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
            CameraControl("Close camera", "chevron.left", action = close)
            Spacer(Modifier.weight(1f))
            if (phase.showsCamera) {
                Shutter(enabled = phase.canShoot, action = ::shoot)
                Spacer(Modifier.weight(1f))
                // The other lens only between shots (iOS `switchLens`): switching rebinds the capture a shot is using.
                val items = cameraOptions(canSwitch, lens, hasFlash, flash, { if (phase == CameraPhase.Live) lens = lens.flipped }, { flash = it })
                if (items.isEmpty()) Spacer(Modifier.size(CONTROL))
                else DropdownMenu({ items },
                    Modifier.size(CONTROL).glass(Capsule()), label = "Camera options") {
                    Symbol("ellipsis", size = 20.dp, tint = Palette.text)
                }
            }
        }
    }
}

private val CONTROL = 44.dp

/** The "…" menu: the other lens, and the flash where the lens has one. */
private fun cameraOptions(canSwitch: Boolean, lens: CameraLens, hasFlash: Boolean, flash: CameraFlash,
    switchLens: () -> Unit, setFlash: (CameraFlash) -> Unit): List<MenuItem> = buildList {
    if (canSwitch) add(MenuItem(if (lens == CameraLens.Back) "Front camera" else "Back camera", icon = "arrow.triangle.2.circlepath.camera", action = switchLens))
    if (hasFlash) add(MenuItem("Flash", icon = flash.icon, children = CameraFlash.entries.map { mode ->
        MenuItem(mode.title, icon = mode.icon, selected = flash == mode) { setFlash(mode) }
    }))
}

/** Back, as the card's other controls: a glass circle over the picture. */
@Composable private fun CameraControl(title: String, symbol: String, action: () -> Unit) {
    val (source, pressed) = rememberPress()
    val label = tr(title)
    Box(Modifier.size(CONTROL).pressScale(pressed).glass(Capsule(), pressed = pressed)
        .clickable(source, null, role = Role.Button, onClick = action).semantics { contentDescription = label },
        contentAlignment = Alignment.Center) {
        Symbol(symbol, size = 20.dp, tint = Palette.text)
    }
}

/** A white disc in a glass ring; held off until the camera runs and while a shot is on its way. */
@Composable private fun Shutter(enabled: Boolean, action: () -> Unit) {
    val (source, pressed) = rememberPress()
    val label = tr("Take photo")
    Box(Modifier.size(68.dp).pressScale(pressed).graphicsLayer { alpha = if (enabled) 1f else 0.5f }.glass(Capsule(), pressed = pressed)
        .clickable(source, null, enabled = enabled, role = Role.Button, onClick = action).semantics { contentDescription = label },
        contentAlignment = Alignment.Center) {
        Box(Modifier.size(56.dp).clip(CircleShape).background(Color.White))
    }
}

/** Why there's no picture: what happened and what to do, above the card's controls. */
@Composable private fun CameraNotice(symbol: String, title: String, message: String, action: (@Composable () -> Unit)? = null) {
    Column(Modifier.fillMaxSize().background(Palette.surface).padding(start = 28.dp, end = 28.dp, bottom = CONTROL),
        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp, Alignment.CenterVertically)) {
        Symbol(symbol, size = 32.dp, tint = Palette.secondary)
        Text(tr(title), style = Type.headline, color = Palette.text, textAlign = TextAlign.Center)
        Text(tr(message), style = Type.footnote, color = Palette.secondary, textAlign = TextAlign.Center)
        if (action != null) Box(Modifier.padding(top = 6.dp)) { action() }
    }
}

/**
 * CameraX's preview and still capture on [lens], bound to the screen's lifecycle and unbound when the card goes or the
 * lens changes. The next photo is turned for how the phone is held.
 */
@Composable private fun CameraPreview(lens: CameraLens, onBound: (Camera, ImageCapture) -> Unit, onSwitchable: (Boolean) -> Unit,
    onFailed: () -> Unit) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val bound by rememberUpdatedState(onBound)
    val switchable by rememberUpdatedState(onSwitchable)
    val failed by rememberUpdatedState(onFailed)
    val view = remember { PreviewView(context).apply { implementationMode = PreviewView.ImplementationMode.COMPATIBLE; scaleType = PreviewView.ScaleType.FILL_CENTER } }
    DisposableEffect(owner, view, lens) {
        var closed = false
        val preview = Preview.Builder().build().apply { setSurfaceProvider(view.surfaceProvider) }
        val capture = ImageCapture.Builder().setCaptureMode(ImageCapture.CAPTURE_MODE_MINIMIZE_LATENCY).build()
        val turns = object : OrientationEventListener(context) {
            override fun onOrientationChanged(degrees: Int) {
                if (degrees == ORIENTATION_UNKNOWN) return
                capture.targetRotation = when (degrees) {
                    in 45 until 135 -> Surface.ROTATION_270
                    in 135 until 225 -> Surface.ROTATION_180
                    in 225 until 315 -> Surface.ROTATION_90
                    else -> Surface.ROTATION_0
                }
            }
        }.apply { enable() }
        var provider: ProcessCameraProvider? = null
        val future = ProcessCameraProvider.getInstance(context)
        future.addListener({
            if (!closed) try {
                val resolved = future.get()
                provider = resolved
                val back = resolved.hasCamera(CameraSelector.DEFAULT_BACK_CAMERA)
                val front = resolved.hasCamera(CameraSelector.DEFAULT_FRONT_CAMERA)
                switchable(back && front)
                val selector = if (lens == CameraLens.Front && front || !back) CameraSelector.DEFAULT_FRONT_CAMERA else CameraSelector.DEFAULT_BACK_CAMERA
                bound(resolved.bindToLifecycle(owner, selector, preview, capture), capture)
            } catch (_: Exception) { failed() }
        }, ContextCompat.getMainExecutor(context))
        onDispose {
            closed = true
            turns.disable()
            provider?.unbind(preview, capture)
        }
    }
    AndroidView(factory = { view }, modifier = Modifier.fillMaxSize())
}

private val CameraFlash.mode get() = when (this) {
    CameraFlash.Auto -> ImageCapture.FLASH_MODE_AUTO
    CameraFlash.On -> ImageCapture.FLASH_MODE_ON
    CameraFlash.Off -> ImageCapture.FLASH_MODE_OFF
}

/**
 * What e2e flows put in the camera's place (`cameraStandIn` launch extra, debug builds only, iOS `-cameraStandIn`): the
 * emulator has no camera and no way to answer the prompt the same on every run.
 */
internal enum class CameraStandIn(val wire: String) {
    Photo("photo"), Denied("denied"), Unavailable("unavailable");

    companion object {
        var current: CameraStandIn? = null
            private set

        fun launch(value: String) { current = entries.firstOrNull { it.wire == value } }
    }
}

/** The stand-in's picture: an orange disc on teal, 600 × 800, as on iOS. */
private fun standInPicture(): Bitmap = createBitmap(600, 800).also { bitmap ->
    val canvas = Canvas(bitmap)
    canvas.drawColor(0xFF30B0C7.toInt())
    canvas.drawCircle(300f, 400f, 150f, Paint(Paint.ANTI_ALIAS_FLAG).apply { color = 0xFFFF9500.toInt() })
}
