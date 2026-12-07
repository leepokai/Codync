package com.codync.android.core

/**
 * Which side must update before this app and a host can work together
 * (docs/reference/compatibility.md): each names the oldest version of the other it works with.
 */
sealed interface VersionMismatch {
    /** This app is older than the host's `minApp`. */
    data class UpdateApp(val minimum: String) : VersionMismatch
    /** The host is older than `MIN_HOST`; [version] is null when it refused the channel without saying its version. */
    data class UpdateHost(val version: String?, val minimum: String) : VersionMismatch
    /** The Codync cloud turned this app version away (`426`), saying why: an emergency floor. */
    data class AppFloor(val reason: String) : VersionMismatch

    companion object {
        /** The oldest host this app works with; raise it only when a core flow needs something older hosts lack. */
        const val MIN_HOST = "2.58.1"

        /** An unknown version is never a reason to lock someone out. */
        fun check(app: String, hostVersion: String?, minApp: String?, minHost: String = MIN_HOST): VersionMismatch? = when {
            hostVersion == null -> null
            minApp != null && AppVersion.isBelow(app, minApp) -> UpdateApp(minApp)
            AppVersion.isBelow(hostVersion, minHost) -> UpdateHost(hostVersion, minHost)
            else -> null
        }
    }
}

/**
 * A computer turned this app's channel handshake away (`reject unsupportedVersion`, or close 4400 with no reject;
 * remote-relay §6.2). Hosts from 2.58.1 say their [hostVersion] and [minApp]; an older host says neither, and can't
 * speak the X-Wing channel. The reject isn't signed: it only picks which notice shows, and nothing retries another version.
 */
data class VersionRefusal(val hostVersion: String?, val minApp: String?) {
    /** Which side updates: a host that names no version is older than [VersionMismatch.MIN_HOST], else this app is behind. */
    fun mismatch(app: String): VersionMismatch = when {
        hostVersion == null -> VersionMismatch.UpdateHost(null, VersionMismatch.MIN_HOST)
        minApp != null && AppVersion.isBelow(app, minApp) -> VersionMismatch.UpdateApp(minApp)
        else -> VersionMismatch.UpdateApp(hostVersion)
    }
}

/**
 * `Codync-App`, on every request to the Codync cloud and the relay upgrade: the cloud records it, moves a cloud
 * computer to the host this app needs, and can answer `426 appUpdateRequired`. Its versions are bare x.y.z.
 */
fun appHeader(version: String): String = "android/${version.substringBefore('-')}; minHost=${VersionMismatch.MIN_HOST}"

object AppVersion {
    /** `2.9.0` < `2.14.1`, numerically, ignoring a `-dev` style suffix; unreadable versions compare as not below. */
    fun isBelow(version: String, minimum: String): Boolean {
        val have = parse(version) ?: return false
        val need = parse(minimum) ?: return false
        for (i in 0 until maxOf(have.size, need.size)) {
            val a = have.getOrElse(i) { 0 }
            val b = need.getOrElse(i) { 0 }
            if (a != b) return a < b
        }
        return false
    }

    internal fun parse(version: String): List<Int>? = version.substringBefore('-').split('.').map { it.toIntOrNull() ?: return null }
}

/** A newer release of this app to remind about (iOS `UpdateReminder.app`): the store has one, and it wasn't dismissed. */
object UpdateReminder {
    fun app(current: String, store: String?, dismissed: String?): String? =
        store?.takeIf { AppVersion.isBelow(current, it) && it != dismissed }

    /** A Google Play version code as its version (`major * 1_000_000 + minor * 1_000 + patch`, app/build.gradle.kts). */
    fun versionOf(code: Long): String = "${code / 1_000_000}.${code / 1_000 % 1_000}.${code % 1_000}"
}
