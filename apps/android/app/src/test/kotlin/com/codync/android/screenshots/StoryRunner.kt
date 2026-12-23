package com.codync.android.screenshots

import java.lang.invoke.MethodHandle
import java.lang.invoke.MethodHandles
import java.lang.invoke.MethodType
import java.time.Clock
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.OffsetDateTime
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.ZonedDateTime
import kotlin.random.Random
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.MainCoroutineDispatcher
import org.robolectric.DefaultTestLifecycle
import org.robolectric.RobolectricTestRunner
import org.robolectric.TestLifecycle
import org.robolectric.internal.bytecode.Interceptor
import org.robolectric.internal.bytecode.MethodRef
import org.robolectric.internal.bytecode.MethodSignature
import org.robolectric.util.Function

/**
 * Robolectric with nothing left to chance in Codync's own code (`Config.instrumentedPackages`): the time is always the
 * story's, a random pick the first one, and all work takes its turn on one thread.
 */
class StoryRunner(test: Class<*>) : RobolectricTestRunner(test) {
    override fun findInterceptors(): Collection<Interceptor> = super.findInterceptors() + StoppedClock() + FirstPick() + OneThread()
    override fun getTestLifecycleClass(): Class<out TestLifecycle> = StoryLifecycle::class.java
}

/** Robolectric makes it before the app's `Application`, so before anything could start work of its own. */
internal class StoryLifecycle : DefaultTestLifecycle() { init { BackgroundWork.count() } }

private val lookup = MethodHandles.lookup()

/** Stands in for static methods, called through [getMethodHandle]; Robolectric makes its own instance inside its sandbox. */
internal abstract class StandIn(methods: List<MethodRef>) : Interceptor(*methods.toTypedArray()) {
    override fun handle(signature: MethodSignature): Function<Any, Any> = error("Only for a JVM without invokedynamic: $signature")
}

/** `System.currentTimeMillis()` and `java.time`'s `now()`, wherever the app reads them. */
internal class StoppedClock : StandIn(DATES.map { MethodRef(it, "now") } + MethodRef(System::class.java, "currentTimeMillis")) {
    private val clock: Clock = Clock.fixed(Instant.ofEpochMilli(Story.now), ZoneOffset.UTC)

    override fun getMethodHandle(methodName: String, type: MethodType): MethodHandle {
        if (methodName == "currentTimeMillis") return MethodHandles.constant(Long::class.javaPrimitiveType, clock.millis())
        val now = lookup.findStatic(type.returnType(), "now", MethodType.methodType(type.returnType(), Clock::class.java))
        return when (type.parameterList().firstOrNull()) {
            null -> now.bindTo(clock)
            ZoneId::class.java -> MethodHandles.filterArguments(now, 0,
                lookup.findVirtual(Clock::class.java, "withZone", MethodType.methodType(Clock::class.java, ZoneId::class.java)).bindTo(clock))
            else -> now
        }
    }

    private companion object {
        val DATES = listOf(Instant::class.java, LocalDate::class.java, LocalTime::class.java, LocalDateTime::class.java,
            OffsetDateTime::class.java, ZonedDateTime::class.java)
    }
}

/** `Collection.random()`, the avatar a new bot starts with: always the first. */
internal class FirstPick : StandIn(listOf(MethodRef(COLLECTIONS, "random"))) {
    override fun getMethodHandle(methodName: String, type: MethodType): MethodHandle {
        val first = lookup.findStatic(Class.forName(COLLECTIONS), "first", MethodType.methodType(Any::class.java, Iterable::class.java))
        return MethodHandles.dropArguments(first, 1, Random::class.java).asType(type)
    }

    private companion object {
        const val COLLECTIONS = "kotlin.collections.CollectionsKt"
    }
}

/**
 * `Dispatchers.IO` and `Default`: the main thread. On threads of their own, an answer would arrive at another moment of the
 * app's time in every run, and a computer slower than this one would show another picture.
 */
internal class OneThread : StandIn(listOf("getIO", "getDefault").map { MethodRef(Dispatchers::class.java, it) }) {
    override fun getMethodHandle(methodName: String, type: MethodType): MethodHandle =
        lookup.findStatic(Dispatchers::class.java, "getMain", MethodType.methodType(MainCoroutineDispatcher::class.java)).asType(type)
}
