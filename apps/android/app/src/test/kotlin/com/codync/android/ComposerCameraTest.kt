package com.codync.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ComposerCameraTest {
    @Test fun theCardOpensOnWhatTheDeviceAndPermissionAllow() {
        assertEquals(CameraPhase.Starting, CameraPhase.opening(hasCamera = true, refused = false))
        assertEquals(CameraPhase.Denied, CameraPhase.opening(hasCamera = true, refused = true))
        // No camera says so whatever the permission: there is nothing to allow.
        assertEquals(CameraPhase.Unavailable, CameraPhase.opening(hasCamera = false, refused = true))
        assertEquals(CameraPhase.Unavailable, CameraPhase.opening(hasCamera = false, refused = false))
    }

    @Test fun onlyALiveCameraTakesAShot() {
        assertTrue(CameraPhase.Live.canShoot)
        for (phase in listOf(CameraPhase.Starting, CameraPhase.Capturing, CameraPhase.Denied, CameraPhase.Unavailable,
            CameraPhase.Failed(CameraFailure.Start))) assertFalse(phase.toString(), phase.canShoot)
    }

    @Test fun aClosedCardReportsThePhotoTheLastFailureOrWhatItShowed() {
        assertEquals(CameraEnding(CameraOutcome.Attached), CameraEnding.of(CameraPhase.Live, attached = true, failure = null))
        assertEquals(CameraEnding(CameraOutcome.Cancelled), CameraEnding.of(CameraPhase.Live, attached = false, failure = null))
        assertEquals(CameraEnding(CameraOutcome.Cancelled), CameraEnding.of(CameraPhase.Starting, attached = false, failure = null))
        assertEquals(CameraEnding(CameraOutcome.Denied), CameraEnding.of(CameraPhase.Denied, attached = false, failure = null))
        assertEquals(CameraEnding(CameraOutcome.Unavailable), CameraEnding.of(CameraPhase.Unavailable, attached = false, failure = null))
        assertEquals(CameraEnding(CameraOutcome.Failed, CameraFailure.Start),
            CameraEnding.of(CameraPhase.Failed(CameraFailure.Start), attached = false, failure = null))
        // A shot that failed, then Back: the failure is what happened.
        assertEquals(CameraEnding(CameraOutcome.Failed, CameraFailure.Encode),
            CameraEnding.of(CameraPhase.Live, attached = false, failure = CameraFailure.Encode))
    }

    @Test fun theLensSwitchGoesBothWaysAndPhotosAreNamedAsOnTheIPhone() {
        assertEquals(CameraLens.Front, CameraLens.Back.flipped)
        assertEquals(CameraLens.Back, CameraLens.Front.flipped)
        assertEquals("camera-1700000000.jpg", cameraPhotoName(1_700_000_000_999))
    }
}
