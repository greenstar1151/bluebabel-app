#import <Foundation/Foundation.h>
#import <IOBluetooth/IOBluetooth.h>
#import <dispatch/dispatch.h>
#import <objc/runtime.h>
#include <assert.h>

extern void *bb_discover(const char *, void *, void (*)(void *, const uint8_t *, uint8_t),
                         void (*)(void *, uint16_t, uint16_t, uint16_t), void (*)(void *, int32_t));
extern void bb_discovery_release(void *);

@interface TestDevice : NSObject
@property(nonatomic, weak) id<IOBluetoothDeviceAsyncCallbacks> delegate;
@property(nonatomic) IOReturn openStatus;
@property(nonatomic) unsigned opens;
@property(nonatomic) unsigned queries;
@end

@implementation TestDevice
- (BOOL)isPaired { return YES; }
- (BOOL)isConnected { return NO; }
- (NSArray *)services { return @[]; }
- (IOReturn)openConnection:(id)delegate {
    self.delegate = delegate;
    self.opens++;
    return self.openStatus;
}
- (IOReturn)performSDPQuery:(id)delegate {
    assert(delegate == self.delegate);
    self.queries++;
    return kIOReturnSuccess;
}
@end

static TestDevice *device;

static id deviceForAddress(__unused id receiver, __unused SEL selector,
                           __unused const BluetoothDeviceAddress *address) {
    return device;
}

static void drainMainQueue(void) {
    __block BOOL drained = NO;
    dispatch_async(dispatch_get_main_queue(), ^{ drained = YES; });
    CFAbsoluteTime deadline = CFAbsoluteTimeGetCurrent() + 2;
    while (!drained && CFAbsoluteTimeGetCurrent() < deadline) {
        CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.01, true);
    }
    assert(drained);
}

typedef struct {
    unsigned completions;
    IOReturn status;
} Result;

static void done(void *context, int32_t status) {
    Result *result = context;
    result->completions++;
    result->status = status;
}

typedef enum { OpenSuccess, Cancelled, ImmediateError, CallbackError } Scenario;

static void checkDiscovery(Scenario scenario) {
    device = [TestDevice new];
    device.openStatus = scenario == ImmediateError ? kIOReturnOffline : kIOReturnSuccess;
    Result result = {0};
    void *token = bb_discover("02-00-00-00-00-01", &result, NULL, NULL, done);
    assert(token && !device.opens && !device.queries && !result.completions);
    drainMainQueue();
    assert(device.opens == 1 && !device.queries);

    if (scenario == ImmediateError) {
        assert(result.completions == 1 && result.status == kIOReturnOffline);
        bb_discovery_release(token);
        return;
    }
    assert(!result.completions);
    if (scenario == Cancelled) {
        bb_discovery_release(token);
        token = NULL;
    }
    assert(device.delegate);
    IOBluetoothDevice *bluetoothDevice = (IOBluetoothDevice *)device;
    IOReturn status = scenario == CallbackError ? kIOReturnNoDevice : kIOReturnSuccess;
    [device.delegate connectionComplete:bluetoothDevice status:status];
    drainMainQueue();

    if (scenario == OpenSuccess) {
        assert(device.queries == 1 && !result.completions);
        [device.delegate sdpQueryComplete:bluetoothDevice status:kIOReturnSuccess];
        drainMainQueue();
        assert(result.completions == 1 && result.status == kIOReturnSuccess);
    } else {
        assert(!device.queries);
        assert(scenario == Cancelled ? !result.completions
                                     : result.completions == 1 && result.status == status);
    }
    if (token) {
        bb_discovery_release(token);
    }
}

int main(void) {
    @autoreleasepool {
        Method lookup = class_getClassMethod(objc_getClass("IOBluetoothDevice"),
                                            @selector(deviceWithAddress:));
        assert(lookup);
        method_setImplementation(lookup, (IMP)deviceForAddress);
        checkDiscovery(OpenSuccess);
        checkDiscovery(Cancelled);
        checkDiscovery(ImmediateError);
        checkDiscovery(CallbackError);
    }
}
