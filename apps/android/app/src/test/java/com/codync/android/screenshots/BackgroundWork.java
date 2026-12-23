package com.codync.android.screenshots;

import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.locks.LockSupport;
import kotlinx.coroutines.AbstractTimeSource;
import kotlinx.coroutines.AbstractTimeSourceKt;

/**
 * What the libraries' coroutines still have to do on threads of their own (Codync's have none here, `OneThread`): each task
 * counts from its dispatch until it has run. Coroutines report both to their time source, which is there for tests; everything
 * else of it stays as it is. In Java because Kotlin keeps that type to the library itself.
 */
final class BackgroundWork extends AbstractTimeSource {
    /** One count for all screens: what one of them leaves behind still counts for the next. */
    private static final AtomicInteger tasks = new AtomicInteger();

    /** Counts from here on, so before the first coroutine starts. */
    static void count() { AbstractTimeSourceKt.mockTimeSource(new BackgroundWork()); }

    /** Nothing runs and nothing waits for its turn. */
    static boolean isDone() { return tasks.get() == 0; }

    @Override public void trackTask() { tasks.incrementAndGet(); }
    @Override public void unTrackTask() { tasks.decrementAndGet(); }

    @Override public Runnable wrapTask(Runnable task) {
        trackTask();
        return () -> { try { task.run(); } finally { unTrackTask(); } };
    }

    @Override public long currentTimeMillis() { return System.currentTimeMillis(); }
    @Override public long nanoTime() { return System.nanoTime(); }
    @Override public void registerTimeLoopThread() { }
    @Override public void unregisterTimeLoopThread() { }
    @Override public void parkNanos(Object blocker, long nanos) { LockSupport.parkNanos(blocker, nanos); }
    @Override public void unpark(Thread thread) { LockSupport.unpark(thread); }
}
