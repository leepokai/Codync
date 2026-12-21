package com.codync.android

/** What the composer's camera card shows (iOS `CameraPhase`). */
internal sealed interface CameraPhase {
    /** Waiting for the permission prompt's answer, or for the camera to start. */
    data object Starting : CameraPhase
    data object Live : CameraPhase
    /** A shot on its way: the shutter is held off. */
    data object Capturing : CameraPhase
    /** Camera access is off for Codync: the card says so and offers the app's settings. */
    data object Denied : CameraPhase
    /** This device has no camera. */
    data object Unavailable : CameraPhase
    data class Failed(val failure: CameraFailure) : CameraPhase

    val canShoot get() = this == Live
    /** The camera's picture is on the card, with the shutter and "…" under it. */
    val showsCamera get() = this == Starting || this == Live || this == Capturing

    companion object {
        /** Where the card starts: no camera, or access refused, before anything is started. */
        fun opening(hasCamera: Boolean, refused: Boolean): CameraPhase = when {
            !hasCamera -> Unavailable
            refused -> Denied
            else -> Starting
        }
    }
}

/** How a visit to the camera card ended: what `composer_camera_closed` reports (iOS `CameraOutcome`). */
internal data class CameraEnding(val outcome: CameraOutcome, val failure: CameraFailure? = null) {
    companion object {
        /**
         * The card closed: with the photo [attached]; else the last shot's [failure], or what it showed ([phase]).
         */
        fun of(phase: CameraPhase, attached: Boolean, failure: CameraFailure?): CameraEnding = when {
            attached -> CameraEnding(CameraOutcome.Attached)
            failure != null -> CameraEnding(CameraOutcome.Failed, failure)
            phase == CameraPhase.Denied -> CameraEnding(CameraOutcome.Denied)
            phase == CameraPhase.Unavailable -> CameraEnding(CameraOutcome.Unavailable)
            phase is CameraPhase.Failed -> CameraEnding(CameraOutcome.Failed, phase.failure)
            else -> CameraEnding(CameraOutcome.Cancelled)
        }
    }
}

internal val CameraLens.flipped get() = if (this == CameraLens.Back) CameraLens.Front else CameraLens.Back

/** The camera's flash for the next shot (iOS `CameraFlash`): the "…" menu's Flash choices, in order. */
internal enum class CameraFlash(val title: String, val icon: String) {
    Auto("Auto", "bolt.badge.automatic"), On("On", "bolt"), Off("Off", "bolt.slash")
}

/** A camera photo's file name, as iOS names it: `camera-<seconds>.jpg`. */
internal fun cameraPhotoName(atMillis: Long) = "camera-${atMillis / 1000}.jpg"
