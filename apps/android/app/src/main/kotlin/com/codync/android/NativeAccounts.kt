package com.codync.android

import android.app.Activity
import android.content.Context
import androidx.compose.runtime.Composable
import com.clerk.api.Clerk
import com.clerk.api.ClerkConfigurationOptions
import com.clerk.api.hostedauth.HostedAuthCancellationException
import com.clerk.api.network.serialization.ClerkResult
import com.clerk.api.network.serialization.errorMessage
import com.clerk.api.session.Session
import com.clerk.api.sso.OAuthProvider
import com.clerk.api.sso.SSOCancellationException
import com.clerk.api.user.delete
import com.codync.android.design.tr
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException

/** A sign-in that ended without an account, and why. */
internal class SignInError(val reason: SignInFailure, message: String, cause: Throwable? = null, val kind: SignInCause? = null) :
    IOException(message, cause)

data class SavedAccount(val userId: String, val sessionId: String, val address: String?, val avatar: String?) {
    /** What the account goes by: its address, or a name of ours for one without. */
    val title: String @Composable get() = address ?: tr("Codync account")
}
data class AccountState(val ready: Boolean = false, val configured: Boolean = NativeAccounts.configured,
    val userId: String? = null, val accounts: List<SavedAccount> = emptyList(),
    val multiple: Boolean = false, val error: String? = null) {
    /** Clerk is still restoring the saved sign-in: the launch layer and the root wait, rather than show the welcome. */
    val restoring: Boolean get() = configured && !ready && error == null
    /** The signed-in account. */
    val current: SavedAccount? get() = accounts.firstOrNull { it.userId == userId }
}

/** Clerk owns browser authentication, encrypted credentials and session restoration. */
object NativeAccounts {
    val configured = BuildConfig.CLERK_PUBLISHABLE_KEY.startsWith("pk_test_") || BuildConfig.CLERK_PUBLISHABLE_KEY.startsWith("pk_live_")

    fun initialize(activity: Activity) {
        if (configured) Clerk.initialize(activity, BuildConfig.CLERK_PUBLISHABLE_KEY,
            ClerkConfigurationOptions(enableDebugMode = false, telemetryEnabled = false))
    }

    fun observe(scope: CoroutineScope, update: suspend (AccountState) -> Unit) = scope.launch {
        if (!configured) { update(AccountState(ready = true)); return@launch }
        combine(Clerk.isInitialized, Clerk.sessionFlow, Clerk.sessionsFlow,
            Clerk.multiSessionModeIsEnabledFlow, Clerk.initializationError) { ready, selected, sessions, multiple, error ->
            val accounts = sessions.filter { it.status == Session.SessionStatus.ACTIVE && it.expireAt > System.currentTimeMillis() }
                .mapNotNull { session -> session.user?.let { user -> SavedAccount(user.id, session.id,
                    user.primaryEmailAddress?.emailAddress, user.imageUrl.takeIf { it.startsWith("https://") }) } }
                .distinctBy(SavedAccount::userId)
            AccountState(ready, true, selected?.usableUserId(), accounts, multiple,
                if (error != null && !ready) "Couldn't restore sign-in. Check your connection and retry." else null)
        }.collect { update(it) }
    }

    /** The signed-in account right now; `observe` reports the same once its flows catch up. */
    fun activeUserId(): String? = if (configured) Clerk.activeSession?.usableUserId() else null

    private fun Session.usableUserId(): String? = takeIf { it.status == Session.SessionStatus.ACTIVE && it.expireAt > System.currentTimeMillis() }?.user?.id

    internal suspend fun signIn(provider: SignInProvider) = when (provider) {
        SignInProvider.Apple -> oauthSignIn(OAuthProvider.APPLE, "Apple")
        SignInProvider.Google -> oauthSignIn(OAuthProvider.GOOGLE, "Google")
        SignInProvider.GitHub -> oauthSignIn(OAuthProvider.GITHUB, "GitHub")
        SignInProvider.Hosted -> hostedSignIn()
    }

    /** [name] words the messages as the iPhone does (`AccountSession.signIn`), so they share its translations. */
    private suspend fun oauthSignIn(provider: OAuthProvider, name: String) {
        if (!Clerk.isInitialized.value) {
            throw SignInError(SignInFailure.Error, "Wait for sign-in to finish loading.", kind = if (configured) SignInCause.NotReady else SignInCause.NotConfigured)
        }
        when (val result = Clerk.auth.signInWithOAuth(provider)) {
            is ClerkResult.Failure -> throw signInError(result)
            is ClerkResult.Success -> {
                val (signIn, signUp) = result.value
                val sessionId = signIn?.createdSessionId ?: signUp?.createdSessionId ?: throw SignInError(SignInFailure.Verification,
                    if (signUp != null) "$name sign-up needs additional account information. Your account is not signed in yet."
                    else "$name sign-in needs additional verification. Your account is not signed in yet.")
                val activated = Clerk.auth.setActive(sessionId)
                if (activated is ClerkResult.Failure) throw signInError(activated)
            }
        }
    }

    /**
     * A worktree's emulator signs into its sandbox's Clerk test account with a one-time token that
     * `npm run phone-account` leaves through adb's run-as, as the desktop sandbox does: debug builds against Clerk's
     * development instance only, and only while signed out.
     */
    suspend fun signInForDevelopment(context: Context) {
        if (!BuildConfig.DEBUG || !BuildConfig.CLERK_PUBLISHABLE_KEY.startsWith("pk_test_")) return
        val file = File(context.filesDir, "dev-sign-in-ticket")
        val ticket = withContext(Dispatchers.IO) { file.takeIf(File::exists)?.readText()?.trim().also { file.delete() } }
        if (ticket.isNullOrEmpty()) return
        val traded = runCatching { tradeTicket(ticket) }
        // `phone-account` returns on this: a restart before it would lose the token.
        // interface-text-ok: a script reads it
        val outcome = traded.exceptionOrNull()?.message ?: Clerk.activeUser?.primaryEmailAddress?.emailAddress ?: "Nobody is signed in."
        withContext(Dispatchers.IO) { File(context.filesDir, "dev-sign-in-outcome").writeText(outcome) }
        traded.getOrThrow()
    }

    private suspend fun tradeTicket(ticket: String) {
        Clerk.isInitialized.first { it }
        if (activeUserId() != null) return
        when (val result = Clerk.auth.signInWithTicket(ticket)) {
            // Clerk's own text, which names what went wrong with the ticket.
            is ClerkResult.Failure -> requireSuccess(result)
            is ClerkResult.Success -> result.value.createdSessionId?.let { requireSuccess(Clerk.auth.setActive(it)) }
        }
    }

    private suspend fun hostedSignIn() {
        val result = Clerk.auth.startHostedAuth()
        if (result is ClerkResult.Failure) throw signInError(result)
    }

    /**
     * Clerk's own text for a closed browser or an unreachable server is "Error occurred with unknown message.", so a
     * sign-in that fails reads as on the iPhone; the browser closed ([SignInFailure.Cancelled]) shows nothing at all.
     * Clerk also reports a refusal on the redirect (`error`, `__clerk_error_code`) as an [SSOCancellationException], with
     * that text in place of its own "Authentication cancelled" (Clerk 1.4.1 `SSOService.cancellation`): a failure.
     */
    private fun signInError(failure: ClerkResult.Failure<com.clerk.api.network.model.error.ClerkErrorResponse>): SignInError {
        val cause = failure.throwable
        val reason = when {
            cause is HostedAuthCancellationException -> SignInFailure.Cancelled
            cause is SSOCancellationException && cause.message == "Authentication cancelled" -> SignInFailure.Cancelled
            cause?.isTimeout == true -> SignInFailure.Timeout
            else -> SignInFailure.Error
        }
        val kind = if (reason != SignInFailure.Error) null
            else SignInCause.of(cause, provider = cause is SSOCancellationException, answered = failure.error != null || failure.code != null)
        return SignInError(reason, "Couldn't sign in. Check your connection and try again.", cause, kind)
    }

    suspend fun switch(account: SavedAccount) {
        val result = Clerk.auth.setActive(account.sessionId)
        requireSuccess(result)
    }

    suspend fun signOut(sessionId: String) {
        // An explicit session keeps local credentials intact if the server rejects logout.
        val result = Clerk.auth.signOut(sessionId)
        requireSuccess(result)
    }

    /** Deletes the signed-in user; Clerk's `user.deleted` then takes the account's computers and devices off the cloud. */
    suspend fun deleteUser() {
        val user = requireNotNull(Clerk.activeUser) { "Sign in again to delete your account." }
        requireSuccess(user.delete())
    }

    suspend fun reset() {
        if (!configured) return
        // The all-session API clears the SDK's local credentials even when the network is down.
        val result = Clerk.auth.signOut()
        if (result is ClerkResult.Failure) {
            val error = result.throwable
            if (error is CancellationException) throw error
        }
    }

    fun retry() { if (configured) Clerk.reinitialize() }

    suspend fun token(expectedUser: String): String {
        require(Clerk.activeSession?.user?.id == expectedUser) { "Sign in again to reach your account." }
        val result = Clerk.auth.getToken()
        require(Clerk.activeSession?.user?.id == expectedUser) { "The active account changed." }
        return when (result) {
            is ClerkResult.Success -> result.value
            is ClerkResult.Failure -> throw IOException("Couldn't refresh sign-in. Check your connection and try again.")
        }
    }

    private fun requireSuccess(result: ClerkResult<*, com.clerk.api.network.model.error.ClerkErrorResponse>) {
        if (result is ClerkResult.Failure) throw IOException(result.errorMessage)
    }
}
