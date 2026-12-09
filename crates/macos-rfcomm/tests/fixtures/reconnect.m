#import <Foundation/Foundation.h>
#import <IOBluetooth/IOBluetooth.h>
#import <dispatch/dispatch.h>
#import <objc/runtime.h>
#include <assert.h>

extern void *bb_channel_open(const char *, uint8_t, void *,
                             void (*)(void *, int, const uint8_t *, size_t, int32_t));
extern void bb_channel_release(void *);

@interface TestChannel : NSObject
@property(nonatomic, weak) id<IOBluetoothRFCOMMChannelDelegate> owner;
@property(nonatomic) unsigned closes;
@end

@implementation TestChannel
- (BOOL)isOpen { return NO; }
- (BOOL)isIncoming { return NO; }
- (id)delegate { return self.owner; }
- (IOReturn)setDelegate:(id)owner { self.owner = owner; return kIOReturnSuccess; }
- (IOReturn)closeChannel { self.closes++; return kIOReturnSuccess; }
@end

@interface TestDevice : NSObject
@property(nonatomic) BOOL reuseChannel;
@property(nonatomic, weak) TestChannel *channel;
@property(nonatomic, copy) TestChannel *(^cachedChannel)(void);
@end

@implementation TestDevice
- (BOOL)isKindOfClass:(Class)type {
    return type == [IOBluetoothDevice class] || [super isKindOfClass:type];
}
- (BOOL)isPaired { return YES; }
- (NSString *)addressString { return @"02-00-00-00-00-01"; }
- (IOReturn)openRFCOMMChannelAsync:(IOBluetoothRFCOMMChannel * __autoreleasing *)outChannel
                    withChannelID:(BluetoothRFCOMMChannelID)channelID delegate:(id)owner {
    assert(channelID == 7 && owner == nil);
    TestChannel *channel = self.reuseChannel ? self.channel : [TestChannel new];
    // Replacing the framework's cached completion disposes its retain of the prior channel.
    self.cachedChannel = ^{ return channel; };
    self.channel = channel;
    *outChannel = (IOBluetoothRFCOMMChannel *)channel;
    return kIOReturnSuccess;
}
@end

static TestDevice *device;

static NSArray *pairedDevices(__unused id receiver, __unused SEL selector) {
    return @[device];
}

static void drainMainQueue(void) {
    @autoreleasepool {
        __block BOOL drained = NO;
        dispatch_async(dispatch_get_main_queue(), ^{ drained = YES; });
        CFAbsoluteTime deadline = CFAbsoluteTimeGetCurrent() + 2;
        while (!drained && CFAbsoluteTimeGetCurrent() < deadline) {
            CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.01, true);
        }
        assert(drained);
    }
}

static void recordOpen(void *context, int event, __unused const uint8_t *bytes,
                       __unused size_t length, int32_t status) {
    assert(event == 1 && status == kIOReturnSuccess);
    ++*(unsigned *)context;
}

static void *openChannel(unsigned *opened) {
    void *token = bb_channel_open("02-00-00-00-00-01", 7, opened, recordOpen);
    assert(token);
    return token;
}

static void recordBusy(void *context, int event, __unused const uint8_t *bytes,
                       __unused size_t length, int32_t status) {
    assert(event == 1 && status == kIOReturnBusy);
    ++*(unsigned *)context;
}

static void completeOpen(void) {
    @autoreleasepool {
        TestChannel *channel = device.channel;
        assert(channel.owner);
        [channel.owner rfcommChannelOpenComplete:(IOBluetoothRFCOMMChannel *)channel
                                          status:kIOReturnSuccess];
    }
    drainMainQueue();
}

int main(void) {
    @autoreleasepool {
        Method lookup = class_getClassMethod(objc_getClass("IOBluetoothDevice"), @selector(pairedDevices));
        assert(lookup);
        method_setImplementation(lookup, (IMP)pairedDevices);
        device = [TestDevice new];

        unsigned firstOpens = 0, secondOpens = 0;
        void *first = openChannel(&firstOpens);
        drainMainQueue();
        completeOpen();
        assert(firstOpens == 1);

        __weak TestChannel *retired;
        __weak id<IOBluetoothRFCOMMChannelDelegate> callback;
        @autoreleasepool {
            retired = device.channel;
            callback = retired.owner;
            bb_channel_release(first);
            assert(retired && callback && retired.closes == 1 && retired.owner == callback);
        }

        @autoreleasepool {
            // The framework may return a closing channel before its close notification.
            // Even if it clears its delegate early, that channel still belongs to the old open.
            device.reuseChannel = YES;
            retired.owner = nil;
            unsigned busy = 0;
            void *overlap = bb_channel_open("02-00-00-00-00-01", 7, &busy, recordBusy);
            drainMainQueue();
            assert(busy == 1 && !retired.owner);
            bb_channel_release(overlap);
            assert(retired.closes == 1);

            [callback rfcommChannelClosed:(IOBluetoothRFCOMMChannel *)retired];
            drainMainQueue();
            unsigned reusedOpens = 0;
            void *reused = openChannel(&reusedOpens);
            drainMainQueue();
            completeOpen();
            assert(reusedOpens == 1 && retired.owner != callback);
            [callback rfcommChannelClosed:(IOBluetoothRFCOMMChannel *)retired];
            drainMainQueue();
            assert(retired.owner);
            bb_channel_release(reused);
            @autoreleasepool {
                [retired.owner rfcommChannelClosed:(IOBluetoothRFCOMMChannel *)retired];
            }
            drainMainQueue();
            assert(!retired.owner);
            device.reuseChannel = NO;
        }

        void *second = openChannel(&secondOpens);
        @autoreleasepool {
            [callback rfcommChannelClosed:(IOBluetoothRFCOMMChannel *)retired];
        }
        drainMainQueue();
        assert(!retired && !callback && firstOpens == 1 && secondOpens == 0);
        completeOpen();
        assert(secondOpens == 1);

        __weak TestChannel *last;
        @autoreleasepool {
            last = device.channel;
            bb_channel_release(second);
            device.cachedChannel = nil;
        }
        assert(!last);
    }
}
