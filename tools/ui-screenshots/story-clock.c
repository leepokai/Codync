// A clock that stands still at CODYNC_STORY_NOW (ms since 1970) for the app it is loaded into (DYLD_INSERT_LIBRARIES),
// so every "6m ago" and "Today" in its pictures stays what it is (docs/guides/ui-screenshots.md). `ios.mjs` builds it.
// Timers and animations run on the machine's uptime, which goes on.
#include <CoreFoundation/CoreFoundation.h>
#include <objc/message.h>
#include <objc/runtime.h>
#include <stdlib.h>
#include <sys/time.h>
#include <time.h>

static int64_t now_ms;

static int still_clock_gettime(clockid_t id, struct timespec *t) {
    if (id != CLOCK_REALTIME) return clock_gettime(id, t);
    *t = (struct timespec){ .tv_sec = now_ms / 1000, .tv_nsec = now_ms % 1000 * 1000000 };
    return 0;
}

static uint64_t still_clock_gettime_nsec_np(clockid_t id) {
    return id == CLOCK_REALTIME ? (uint64_t)now_ms * 1000000 : clock_gettime_nsec_np(id);
}

static int still_gettimeofday(struct timeval *t, void *zone) {
    if (t) *t = (struct timeval){ .tv_sec = now_ms / 1000, .tv_usec = (int)(now_ms % 1000 * 1000) };
    return 0;
}

static time_t still_time(time_t *t) {
    if (t) *t = now_ms / 1000;
    return now_ms / 1000;
}

static CFAbsoluteTime still_CFAbsoluteTimeGetCurrent(void) { return now_ms / 1000.0 - kCFAbsoluteTimeIntervalSince1970; }

/// +[NSDate timeIntervalSinceReferenceDate], which UIKit measures touches with: were it still too, every touch would
/// last no time and no long press would open its menu. (Swift's Date and the other NSDate calls don't come by here.)
static double running_timeIntervalSinceReferenceDate(id self, SEL command) {
    struct timespec t;
    clock_gettime(CLOCK_REALTIME, &t);
    return t.tv_sec + t.tv_nsec / 1e9 - kCFAbsoluteTimeIntervalSince1970;
}

__attribute__((constructor)) static void start(void) {
    const char *now = getenv("CODYNC_STORY_NOW");
    if (!now) abort();
    now_ms = strtoll(now, NULL, 10);
    Method method = class_getClassMethod(objc_getClass("NSDate"), sel_registerName("timeIntervalSinceReferenceDate"));
    method_setImplementation(method, (IMP)running_timeIntervalSinceReferenceDate);
}

/// dyld sends every other image's calls of `name` here instead.
#define INSTEAD_OF(name) \
    __attribute__((used, section("__DATA,__interpose"))) static const struct { const void *ours, *theirs; } swap_##name = { (const void *)still_##name, (const void *)name };
INSTEAD_OF(clock_gettime)
INSTEAD_OF(clock_gettime_nsec_np)
INSTEAD_OF(gettimeofday)
INSTEAD_OF(time)
INSTEAD_OF(CFAbsoluteTimeGetCurrent)
