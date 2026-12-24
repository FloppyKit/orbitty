// Read-only local Calendar bridge. Never saveEvent / removeEvent.
// Runtime dispatch only: @available emits ___isPlatformVersionAtLeast.

#import <Foundation/Foundation.h>
#include <math.h>
#include <stdlib.h>
#include <string.h>

@interface NSObject (OrbittyEK)
+ (NSInteger)authorizationStatusForEntityType:(NSUInteger)entityType;
- (void)requestAccessToEntityType:(NSUInteger)entityType
                       completion:(void (^)(BOOL granted, NSError *error))completion;
- (void)requestFullAccessToEventsWithCompletion:(void (^)(BOOL granted, NSError *error))completion;
- (id)predicateForEventsWithStartDate:(NSDate *)start
                              endDate:(NSDate *)end
                            calendars:(NSArray *)calendars;
- (NSArray *)eventsMatchingPredicate:(id)predicate;
- (NSArray *)calendarsForEntityType:(NSUInteger)entityType;
- (NSArray *)sources;
- (void)reset;
- (void)refreshSourcesIfNecessary;
- (NSString *)title;
- (NSDate *)startDate;
- (NSDate *)endDate;
- (BOOL)isAllDay;
- (id)calendar;
- (id)source;
@end

static Class orbitty_ek_store_class(void) {
    return NSClassFromString(@"EKEventStore");
}

static const char *orbitty_cal_status_cstr(NSInteger st) {
    switch (st) {
        case 0: return "not_determined";
        case 1: return "restricted";
        case 2: return "denied";
        case 3: return "authorized";
        default: return "denied";
    }
}

static NSInteger orbitty_cal_auth_status(Class cls) {
    if (!cls) return -1;
    SEL sel = NSSelectorFromString(@"authorizationStatusForEntityType:");
    if (![cls respondsToSelector:sel]) return -1;
    return [cls authorizationStatusForEntityType:0];
}

const char *orbitty_cal_status(void) {
    Class cls = orbitty_ek_store_class();
    if (!cls) return "unavailable";
    NSInteger st = orbitty_cal_auth_status(cls);
    if (st < 0) return "unavailable";
    return orbitty_cal_status_cstr(st);
}

static void orbitty_cal_pump(NSTimeInterval seconds) {
    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:seconds];
    while ([deadline timeIntervalSinceNow] > 0) {
        [[NSRunLoop currentRunLoop] runMode:NSDefaultRunLoopMode
                                 beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.05]];
    }
}

static id g_store;

static id orbitty_cal_store(void) {
    Class cls = orbitty_ek_store_class();
    if (!cls) return nil;
    if (orbitty_cal_auth_status(cls) != 3) return nil;
    id store = nil;
    @synchronized(cls) {
        if (!g_store) {
            g_store = [[cls alloc] init];
        }
        store = g_store;
    }
    return store;
}

void orbitty_cal_refresh(void) {
    id store = orbitty_cal_store();
    if (!store) return;
    SEL resetSel = NSSelectorFromString(@"reset");
    if ([store respondsToSelector:resetSel]) {
        [store reset];
    }
    SEL refSel = NSSelectorFromString(@"refreshSourcesIfNecessary");
    if ([store respondsToSelector:refSel]) {
        [store refreshSourcesIfNecessary];
    }
    orbitty_cal_pump(0.15);
}

int orbitty_cal_request_access(void) {
    Class cls = orbitty_ek_store_class();
    if (!cls) return 0;
    NSInteger st = orbitty_cal_auth_status(cls);
    if (st == 3) {
        (void)orbitty_cal_store();
        orbitty_cal_refresh();
        return 1;
    }
    id store = [[cls alloc] init];
    if (!store) return 0;
    __block BOOL done = NO;
    __block BOOL granted = NO;
    void (^finish)(BOOL, NSError *) = ^(BOOL ok, NSError *error) {
        (void)error;
        granted = ok;
        done = YES;
    };
    SEL full = NSSelectorFromString(@"requestFullAccessToEventsWithCompletion:");
    SEL old = NSSelectorFromString(@"requestAccessToEntityType:completion:");
    if ([store respondsToSelector:full]) {
        [store requestFullAccessToEventsWithCompletion:finish];
    } else if ([store respondsToSelector:old]) {
        [store requestAccessToEntityType:0 completion:finish];
    } else {
        return 0;
    }
    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:12.0];
    while (!done && [deadline timeIntervalSinceNow] > 0) {
        [[NSRunLoop currentRunLoop] runMode:NSDefaultRunLoopMode
                                 beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.05]];
    }
    if (!done) orbitty_cal_pump(0.01);
    if (orbitty_cal_auth_status(cls) == 3 || granted) {
        (void)orbitty_cal_store();
        orbitty_cal_refresh();
        return 1;
    }
    return 0;
}

static char *orbitty_cal_strdup(const char *s) {
    if (!s) s = "{}";
    size_t n = strlen(s);
    char *out = (char *)malloc(n + 1);
    if (!out) return NULL;
    memcpy(out, s, n + 1);
    return out;
}

static NSArray *orbitty_cal_calendars(id store) {
    SEL sel = NSSelectorFromString(@"calendarsForEntityType:");
    if (![store respondsToSelector:sel]) return nil;
    NSArray *cals = [store calendarsForEntityType:0];
    if (cals && cals.count > 0) return cals;
    SEL refSel = NSSelectorFromString(@"refreshSourcesIfNecessary");
    if ([store respondsToSelector:refSel]) {
        [store refreshSourcesIfNecessary];
        orbitty_cal_pump(0.15);
        cals = [store calendarsForEntityType:0];
    }
    return cals;
}

static NSUInteger orbitty_cal_source_count(id store) {
    SEL sel = NSSelectorFromString(@"sources");
    if (![store respondsToSelector:sel]) return 0;
    NSArray *sources = [store sources];
    return sources ? sources.count : 0;
}

static NSArray *orbitty_cal_list(NSArray *cals) {
    NSMutableArray *calList = [NSMutableArray array];
    if (!cals) return calList;
    NSInteger n = 0;
    for (id cal in cals) {
        if (n >= 50) break;
        @try {
            if (![cal respondsToSelector:@selector(title)]) continue;
            NSString *title = [cal title];
            NSString *source = @"";
            if ([cal respondsToSelector:@selector(source)]) {
                id src = [cal source];
                if (src && [src respondsToSelector:@selector(title)]) {
                    NSString *nm = [src title];
                    if (nm) source = nm;
                }
            }
            [calList addObject:@{
                @"title": title ?: @"",
                @"source": source ?: @"",
            }];
            n++;
        } @catch (NSException *ex) {
            (void)ex;
            continue;
        }
    }
    return calList;
}

static NSDictionary *orbitty_cal_empty_snap(void) {
    return @{
        @"calendarCount": @0,
        @"sourceCount": @0,
        @"calendars": @[],
        @"events": @[],
    };
}

static NSDictionary *orbitty_cal_snapshot(int days_ahead) {
    if (days_ahead < 1) days_ahead = 1;
    if (days_ahead > 7) days_ahead = 7;
    if (strcmp(orbitty_cal_status(), "authorized") != 0) {
        return orbitty_cal_empty_snap();
    }
    id store = orbitty_cal_store();
    if (!store) return orbitty_cal_empty_snap();
    NSArray *cals = orbitty_cal_calendars(store);
    NSUInteger calendarCount = cals ? cals.count : 0;
    NSUInteger sourceCount = orbitty_cal_source_count(store);
    NSArray *calList = orbitty_cal_list(cals);
    NSDate *now = [NSDate date];
    NSDate *start = [[NSCalendar currentCalendar] startOfDayForDate:now];
    if (!start) start = now;
    NSDate *end = [start dateByAddingTimeInterval:(NSTimeInterval)days_ahead * 86400.0];
    SEL predSel = NSSelectorFromString(@"predicateForEventsWithStartDate:endDate:calendars:");
    SEL matchSel = NSSelectorFromString(@"eventsMatchingPredicate:");
    if (![store respondsToSelector:predSel] || ![store respondsToSelector:matchSel]) {
        return @{
            @"calendarCount": @(calendarCount),
            @"sourceCount": @(sourceCount),
            @"calendars": calList,
            @"events": @[],
        };
    }
    NSArray *predCals = (cals && cals.count > 0) ? cals : nil;
    id pred = [store predicateForEventsWithStartDate:start endDate:end calendars:predCals];
    if (!pred) {
        return @{
            @"calendarCount": @(calendarCount),
            @"sourceCount": @(sourceCount),
            @"calendars": calList,
            @"events": @[],
        };
    }
    NSArray *events = [store eventsMatchingPredicate:pred];
    NSMutableArray *out = [NSMutableArray array];
    NSInteger n = 0;
    for (id ev in events) {
        if (n >= 40) break;
        @try {
            if (![ev respondsToSelector:@selector(title)]
                || ![ev respondsToSelector:@selector(startDate)]
                || ![ev respondsToSelector:@selector(endDate)]
                || ![ev respondsToSelector:@selector(isAllDay)]) {
                continue;
            }
            NSString *title = [ev title];
            NSDate *s = [ev startDate];
            NSDate *e = [ev endDate];
            BOOL allDay = [ev isAllDay];
            NSString *calName = @"";
            if ([ev respondsToSelector:@selector(calendar)]) {
                id cal = [ev calendar];
                if (cal && [cal respondsToSelector:@selector(title)]) {
                    NSString *nm = [cal title];
                    if (nm) calName = nm;
                }
            }
            double startTs = s ? [s timeIntervalSince1970] : 0.0;
            double endTs = e ? [e timeIntervalSince1970] : 0.0;
            if (!isfinite(startTs) || !isfinite(endTs)) continue;
            NSMutableDictionary *row = [NSMutableDictionary dictionary];
            row[@"title"] = title ?: @"";
            row[@"startTs"] = @(startTs);
            row[@"endTs"] = @(endTs);
            row[@"allDay"] = @(allDay);
            row[@"calendar"] = calName ?: @"";
            [out addObject:row];
            n++;
        } @catch (NSException *ex) {
            (void)ex;
            continue;
        }
    }
    return @{
        @"calendarCount": @(calendarCount),
        @"sourceCount": @(sourceCount),
        @"calendars": calList,
        @"events": out,
    };
}

static char *orbitty_cal_serialize(id obj) {
    if (!obj) return orbitty_cal_strdup("{\"calendarCount\":0,\"sourceCount\":0,\"calendars\":[],\"events\":[]}");
    NSData *data = [NSJSONSerialization dataWithJSONObject:obj options:0 error:nil];
    if (!data) return orbitty_cal_strdup("{\"calendarCount\":0,\"sourceCount\":0,\"calendars\":[],\"events\":[]}");
    NSString *txt = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
    return orbitty_cal_strdup(txt.UTF8String);
}

char *orbitty_cal_snapshot_json(int days_ahead) {
    return orbitty_cal_serialize(orbitty_cal_snapshot(days_ahead));
}

char *orbitty_cal_events_json(int days_ahead) {
    NSDictionary *snap = orbitty_cal_snapshot(days_ahead);
    NSArray *events = snap[@"events"];
    if (![events isKindOfClass:[NSArray class]]) events = @[];
    NSData *data = [NSJSONSerialization dataWithJSONObject:events options:0 error:nil];
    if (!data) return orbitty_cal_strdup("[]");
    NSString *txt = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
    return orbitty_cal_strdup(txt.UTF8String);
}

void orbitty_cal_free(char *ptr) {
    if (ptr) free(ptr);
}
