// A probe, never merged: put into the app as it starts (DYLD_INSERT_LIBRARIES), it answers on 127.0.0.1:19399 with what
// VoiceOver finds in the app, and does what VoiceOver does with one element: its own action, or one of its named ones.
#import <UIKit/UIKit.h>
#import <arpa/inet.h>
#import <dlfcn.h>
#import <objc/message.h>
#import <sys/socket.h>

static void collect(id thing, NSMutableArray *into, NSMutableSet *seen, int depth) {
    if (!thing || depth > 90) return;
    NSValue *key = [NSValue valueWithNonretainedObject:thing];
    if ([seen containsObject:key]) return;
    [seen addObject:key];
    [into addObject:thing];
    NSArray *elements = nil;
    @try { elements = [thing accessibilityElements]; } @catch (NSException *error) {}
    if (elements) {
        for (id one in elements) collect(one, into, seen, depth + 1);
    } else {
        NSInteger count = 0;
        @try { count = [thing accessibilityElementCount]; } @catch (NSException *error) {}
        if (count != NSNotFound && count < 3000) {
            for (NSInteger i = 0; i < count; i++) collect([thing accessibilityElementAtIndex:i], into, seen, depth + 1);
        }
    }
    if ([thing isKindOfClass:UIView.class]) for (UIView *view in [(UIView *)thing subviews]) collect(view, into, seen, depth + 1);
}

static NSArray *everything(void) {
    NSMutableArray *found = [NSMutableArray array];
    NSMutableSet *seen = [NSMutableSet set];
    for (UIScene *scene in UIApplication.sharedApplication.connectedScenes) {
        if (![scene isKindOfClass:UIWindowScene.class]) continue;
        for (UIWindow *window in ((UIWindowScene *)scene).windows) collect(window, found, seen, 0);
    }
    return found;
}

static NSString *name(id thing) { return [thing accessibilityLabel] ?: @""; }

static NSString *identifier(id thing) {
    return [thing respondsToSelector:@selector(accessibilityIdentifier)] ? ([thing accessibilityIdentifier] ?: @"") : @"";
}

static NSArray *actions(id thing) { return [thing accessibilityCustomActions] ?: @[]; }

static NSNumber *whole(CGFloat number) { return @(isfinite(number) ? round(number) : -9999); }

static NSDictionary *told(id thing) {
    CGRect frame = [thing accessibilityFrame];
    return @{@"label": name(thing), @"value": [thing accessibilityValue] ?: @"", @"id": identifier(thing),
             @"y": whole(frame.origin.y), @"x": whole(frame.origin.x), @"height": whole(frame.size.height),
             @"selected": @(([thing accessibilityTraits] & UIAccessibilityTraitSelected) != 0),
             @"actions": [actions(thing) valueForKey:@"name"] ?: @[], @"class": NSStringFromClass([thing class])};
}

static BOOL perform(id thing, NSString *wanted) {
    for (UIAccessibilityCustomAction *action in actions(thing)) {
        if (![action.name isEqualToString:wanted]) continue;
        if (action.actionHandler) return action.actionHandler(action);
        return ((BOOL (*)(id, SEL, id))objc_msgSend)(action.target, action.selector, action);
    }
    return NO;
}

static NSData *answer(NSString *path) {
    NSURLComponents *asked = [NSURLComponents componentsWithString:path];
    NSMutableDictionary *query = [NSMutableDictionary dictionary];
    for (NSURLQueryItem *item in asked.queryItems) query[item.name] = item.value ?: @"";
    NSMutableDictionary *said = [NSMutableDictionary dictionary];
    if ([asked.path isEqualToString:@"/rows"]) {
        NSMutableArray *rows = [NSMutableArray array];
        for (id thing in everything()) if (actions(thing).count && name(thing).length) [rows addObject:told(thing)];
        said[@"rows"] = rows;
    } else if ([asked.path isEqualToString:@"/all"]) {
        NSMutableArray *rows = [NSMutableArray array];
        for (id thing in everything()) if (name(thing).length || identifier(thing).length) [rows addObject:told(thing)];
        said[@"rows"] = rows;
    } else if ([asked.path isEqualToString:@"/press"]) {
        for (id thing in everything()) {
            if (![identifier(thing) isEqualToString:query[@"id"]]) continue;
            said[@"found"] = @YES;
            if ([thing accessibilityActivate]) { said[@"pressed"] = @YES; break; }
        }
    } else if ([asked.path isEqualToString:@"/act"]) {
        for (id thing in everything()) {
            if (![name(thing) hasPrefix:query[@"row"]] || !actions(thing).count) continue;
            said[@"row"] = told(thing);
            said[@"done"] = @(perform(thing, query[@"name"]));
            break;
        }
    }
    return [NSJSONSerialization dataWithJSONObject:said options:0 error:nil];
}

static void serve(void) {
    int door = socket(AF_INET, SOCK_STREAM, 0), yes = 1;
    setsockopt(door, SOL_SOCKET, SO_REUSEADDR, &yes, sizeof yes);
    struct sockaddr_in place = {.sin_family = AF_INET, .sin_port = htons(19399), .sin_addr.s_addr = inet_addr("127.0.0.1")};
    if (bind(door, (struct sockaddr *)&place, sizeof place) || listen(door, 4)) { NSLog(@"PROBE no door"); return; }
    NSLog(@"PROBE answers on 19399");
    for (;;) {
        int guest = accept(door, NULL, NULL);
        if (guest < 0) continue;
        char request[4096] = {0};
        read(guest, request, sizeof request - 1);
        NSArray *words = [[NSString stringWithUTF8String:request] componentsSeparatedByString:@" "];
        __block NSData *body = nil;
        NSString *path = words.count > 1 ? words[1] : @"/";
        dispatch_sync(dispatch_get_main_queue(), ^{ body = answer(path); });
        NSString *head = [NSString stringWithFormat:@"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: %lu\r\nConnection: close\r\n\r\n", (unsigned long)body.length];
        NSMutableData *reply = [[head dataUsingEncoding:NSUTF8StringEncoding] mutableCopy];
        [reply appendData:body];
        size_t sent = 0;
        while (sent < reply.length) {
            ssize_t now = write(guest, (const char *)reply.bytes + sent, reply.length - sent);
            if (now <= 0) break;
            sent += (size_t)now;
        }
        close(guest);
    }
}

__attribute__((constructor)) static void begin(void) {
    if (![NSBundle.mainBundle.bundleIdentifier isEqualToString:@"com.pokai.Codync.ios.dev"]) return;
    // SwiftUI makes what VoiceOver reads only once somebody asks for it.
    void *library = dlopen("/usr/lib/libAccessibility.dylib", RTLD_GLOBAL | RTLD_NOW);
    void (*automation)(int) = dlsym(library, "_AXSSetAutomationEnabled");
    void (*application)(int) = dlsym(library, "_AXSApplicationAccessibilitySetEnabled");
    if (application) application(1);
    if (automation) automation(1);
    NSLog(@"PROBE accessibility: %p %p %p", library, automation, application);
    dispatch_async(dispatch_queue_create("probe", NULL), ^{ serve(); });
}
