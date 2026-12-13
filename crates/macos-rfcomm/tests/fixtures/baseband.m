#import <Foundation/Foundation.h>
#import <IOBluetooth/IOBluetooth.h>
#import <dispatch/dispatch.h>
#import <objc/runtime.h>
#include <assert.h>
#include <string.h>

#include "../../native/discovery.h"

@interface TestDevice : NSObject
@property(nonatomic, weak) id<IOBluetoothDeviceAsyncCallbacks> delegate;
@property(nonatomic) IOReturn openStatus;
@property(nonatomic) IOReturn queryStatus;
@property(nonatomic) unsigned opens;
@property(nonatomic) unsigned queries;
@property(nonatomic, strong) NSArray<IOBluetoothSDPServiceRecord *> *services;
@end

@implementation TestDevice
- (BOOL)isPaired { return YES; }
- (BOOL)isConnected { return NO; }
- (IOReturn)openConnection:(id)delegate {
    self.delegate = delegate;
    self.opens++;
    return self.openStatus;
}
- (IOReturn)performSDPQuery:(id)delegate {
    assert(delegate == self.delegate);
    self.queries++;
    return self.queryStatus;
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
    int stage;
    IOReturn status;
    unsigned serviceReports;
    uint8_t uuid[16];
    uint8_t channel;
    unsigned pnpReports;
    uint16_t source, vendor, product;
} Result;

static void done(void *context, int stage, int32_t status) {
    Result *result = context;
    result->completions++;
    result->stage = stage;
    result->status = status;
}

static void service(void *context, const uint8_t *uuid, uint8_t channel) {
    Result *result = context;
    result->serviceReports++;
    memcpy(result->uuid, uuid, sizeof(result->uuid));
    result->channel = channel;
}

static void pnp(void *context, uint16_t source, uint16_t vendor, uint16_t product) {
    Result *result = context;
    result->pnpReports++;
    result->source = source;
    result->vendor = vendor;
    result->product = product;
}

typedef enum {
    OpenSuccess,
    Cancelled,
    BasebandStartError,
    BasebandCallbackError,
    SDPStartError,
    SDPCallbackError,
    SDPStartTimeout,
    SDPCallbackTimeout,
} Scenario;

static Result checkDiscovery(Scenario scenario, NSArray<IOBluetoothSDPServiceRecord *> *records) {
    device = [TestDevice new];
    device.services = records;
    const IOReturn failure = 0x0a;
    device.openStatus = scenario == BasebandStartError ? failure : kIOReturnSuccess;
    if (scenario == SDPStartError) device.queryStatus = failure;
    if (scenario == SDPStartTimeout) device.queryStatus = kIOReturnTimeout;
    Result result = {0};
    void *token = bb_discover("02-00-00-00-00-01", 5000, &result, service, pnp, done);
    assert(token && !device.opens && !device.queries && !result.completions);
    drainMainQueue();
    assert(device.opens == 1 && !device.queries);

    if (scenario == BasebandStartError) {
        assert(result.completions == 1 && result.stage == BBDiscoveryBaseband && result.status == failure);
        bb_discovery_release(token);
        return result;
    }
    assert(!result.completions);
    if (scenario == Cancelled) {
        bb_discovery_release(token);
        token = NULL;
    }
    assert(device.delegate);
    IOBluetoothDevice *bluetoothDevice = (IOBluetoothDevice *)device;
    IOReturn status = scenario == BasebandCallbackError ? failure : kIOReturnSuccess;
    [device.delegate connectionComplete:bluetoothDevice status:status];
    drainMainQueue();

    if (scenario == Cancelled || scenario == BasebandCallbackError) {
        assert(!device.queries);
        assert(scenario == Cancelled ? !result.completions
                                     : result.completions == 1 && result.stage == BBDiscoveryBaseband
                                                                && result.status == failure);
    } else {
        assert(device.queries == 1);
        if (scenario != SDPStartError && scenario != SDPStartTimeout) {
            assert(!result.completions);
            IOReturn queryStatus = scenario == SDPCallbackError ? failure : kIOReturnSuccess;
            if (scenario == SDPCallbackTimeout) queryStatus = kIOReturnTimeout;
            [device.delegate sdpQueryComplete:bluetoothDevice status:queryStatus];
            drainMainQueue();
        }
        BOOL usedCache = scenario == SDPStartTimeout || scenario == SDPCallbackTimeout;
        assert(result.completions == 1 && result.stage == (usedCache ? BBDiscoveryCachedSDP : BBDiscoverySDP));
        assert(result.status == (scenario == OpenSuccess || usedCache ? kIOReturnSuccess : failure));
    }
    if (token) {
        bb_discovery_release(token);
    }
    return result;
}

static void checkImmediateRetry(BOOL cancelDuringSDP) {
    const char *address = "02-00-00-00-00-01";
    device = [TestDevice new];
    IOBluetoothDevice *peer = (IOBluetoothDevice *)device;
    Result first = {0}, cancelled = {0}, retry = {0}, busy = {0};
    void *token = bb_discover(address, 5000, &first, service, pnp, done);
    drainMainQueue();
    id<IOBluetoothDeviceAsyncCallbacks> old = device.delegate;
    if (cancelDuringSDP) {
        [old connectionComplete:peer status:kIOReturnSuccess];
        drainMainQueue();
    }
    bb_discovery_release(token);

    void *superseded = bb_discover(address, 5000, &cancelled, service, pnp, done);
    drainMainQueue();
    bb_discovery_release(superseded);
    void *replacement = bb_discover(address, 5000, &retry, service, pnp, done);
    void *concurrent = bb_discover(address, 5000, &busy, service, pnp, done);
    drainMainQueue();
    assert(!retry.completions && !cancelled.completions && device.opens == 1);
    assert(busy.completions == 1 && busy.status == kIOReturnBusy);
    bb_discovery_release(concurrent);

    if (cancelDuringSDP) {
        [old sdpQueryComplete:peer status:kIOReturnOffline];
    } else {
        [old connectionComplete:peer status:kIOReturnOffline];
    }
    drainMainQueue();
    assert(device.opens == 2 && device.delegate != old && !retry.completions);
    [device.delegate connectionComplete:peer status:kIOReturnSuccess];
    drainMainQueue();
    [device.delegate sdpQueryComplete:peer status:kIOReturnSuccess];
    drainMainQueue();
    assert(retry.completions == 1 && retry.status == kIOReturnSuccess);
    assert(!first.completions && !cancelled.completions);
    bb_discovery_release(replacement);
}

static NSDictionary *numberElement(BluetoothSDPDataElementTypeDescriptor type, unsigned size,
                                   uint32_t value) {
    return @{ @"DataElementType": @(type), @"DataElementSize": @(size), @"DataElementValue": @(value) };
}

static IOBluetoothSDPServiceRecord *serviceRecord(const uint8_t *bytes, size_t length) {
    NSData *uuid = [NSData dataWithBytes:bytes length:length];
    IOBluetoothSDPUUID *rfcomm = [IOBluetoothSDPUUID uuid16:kBluetoothSDPUUID16RFCOMM];
    NSDictionary *channel = numberElement(kBluetoothSDPDataElementTypeUnsignedInt, 1, 7);
    IOBluetoothSDPDataElement *classes = [IOBluetoothSDPDataElement withElementValue:uuid];
    IOBluetoothSDPDataElement *protocols =
        [IOBluetoothSDPDataElement withElementValue:@[@[rfcomm, channel]]];
    assert([classes getArrayValue] == nil && [classes getUUIDValue].length == length);
    return [IOBluetoothSDPServiceRecord withServiceDictionary:@{
        @(kBluetoothSDPAttributeIdentifierServiceClassIDList): classes,
        @(kBluetoothSDPAttributeIdentifierProtocolDescriptorList): protocols,
    } device:nil];
}

static void checkSingletonService(const uint8_t *bytes, size_t length, const uint8_t expected[16]) {
    Result result = checkDiscovery(OpenSuccess, @[serviceRecord(bytes, length)]);
    assert(result.serviceReports == 1 && result.channel == 7);
    assert(memcmp(result.uuid, expected, sizeof(result.uuid)) == 0);
    assert(result.pnpReports == 0);
}

static void checkSDPTimeoutAndRetry(NSArray *records) {
    const char *address = "02-00-00-00-00-01";
    device = [TestDevice new];
    device.services = records;
    IOBluetoothDevice *peer = (IOBluetoothDevice *)device;
    Result first = {0}, retry = {0}, fresh = {0};
    void *token = bb_discover(address, 0, &first, service, pnp, done);
    drainMainQueue();
    assert(device.opens == 1 && !first.completions && !device.queries);
    __weak id<IOBluetoothDeviceAsyncCallbacks> old = device.delegate;
    [old connectionComplete:peer status:kIOReturnSuccess];
    drainMainQueue();
    CFAbsoluteTime deadline = CFAbsoluteTimeGetCurrent() + 2;
    while (!first.completions && CFAbsoluteTimeGetCurrent() < deadline) {
        CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.01, true);
    }
    assert(first.completions == 1 && first.stage == BBDiscoveryCachedSDP && !first.status);
    assert(first.serviceReports == 1 && first.channel == 7);
    bb_discovery_release(token);
    assert(old);

    token = bb_discover(address, 5000, &retry, service, pnp, done);
    drainMainQueue();
    assert(device.opens == 2 && !retry.completions);
    [device.delegate connectionComplete:peer status:kIOReturnSuccess];
    drainMainQueue();
    assert(device.queries == 1 && retry.completions == 1 && retry.stage == BBDiscoveryCachedSDP);
    assert(!retry.status && retry.serviceReports == 1 && retry.channel == 7);
    bb_discovery_release(token);

    token = bb_discover(address, 5000, &fresh, service, pnp, done);
    drainMainQueue();
    [old sdpQueryComplete:peer status:kIOReturnSuccess];
    drainMainQueue();
    assert(!fresh.completions && first.completions == 1 && retry.completions == 1);
    [device.delegate connectionComplete:peer status:kIOReturnSuccess];
    drainMainQueue();
    assert(device.queries == 2 && !fresh.completions);
    [device.delegate sdpQueryComplete:peer status:kIOReturnSuccess];
    drainMainQueue();
    assert(fresh.completions == 1 && fresh.stage == BBDiscoverySDP && !fresh.status);
    bb_discovery_release(token);
}

static void checkPnpRecord(BluetoothSDPDataElementTypeDescriptor vendorType, uint32_t vendorId,
                           BOOL shouldReport) {
    IOBluetoothSDPUUID *pnpClass = [IOBluetoothSDPUUID uuid16:kBluetoothSDPUUID16ServiceClassPnPInformation];
    IOBluetoothSDPDataElement *vendor =
        [IOBluetoothSDPDataElement withElementValue:numberElement(vendorType, 4, vendorId)];
    IOBluetoothSDPServiceRecord *record = [IOBluetoothSDPServiceRecord withServiceDictionary:@{
        @(kBluetoothSDPAttributeIdentifierServiceClassIDList):
            [IOBluetoothSDPDataElement withElementValue:@[pnpClass]],
        @(kBluetoothSDPAttributeDeviceIdentifierVendorIDSource):
            [IOBluetoothSDPDataElement withElementValue:@2],
        @(kBluetoothSDPAttributeDeviceIdentifierVendorID): vendor,
        @(kBluetoothSDPAttributeDeviceIdentifierProductID):
            [IOBluetoothSDPDataElement withElementValue:@0x3456],
    } device:nil];
    assert([vendor getTypeDescriptor] == vendorType && [vendor getSize] == 4);
    Result result = checkDiscovery(OpenSuccess, @[record]);
    assert(result.pnpReports == (unsigned)shouldReport);
    if (shouldReport) {
        assert(result.source == 2 && result.vendor == vendorId && result.product == 0x3456);
    }
}

int main(void) {
    @autoreleasepool {
        Method lookup = class_getClassMethod(objc_getClass("IOBluetoothDevice"),
                                            @selector(deviceWithAddress:));
        assert(lookup);
        method_setImplementation(lookup, (IMP)deviceForAddress);
        checkDiscovery(OpenSuccess, nil);
        checkDiscovery(Cancelled, nil);
        checkDiscovery(BasebandStartError, nil);
        checkDiscovery(BasebandCallbackError, nil);
        checkDiscovery(SDPStartError, nil);
        checkDiscovery(SDPCallbackError, nil);
        checkImmediateRetry(NO);
        checkImmediateRetry(YES);

        const uint8_t uuid32[] = {0x45, 0x22, 0x01, 0x11};
        const uint8_t expanded[] = {0x45, 0x22, 0x01, 0x11, 0x00, 0x00, 0x10, 0x00,
                                    0x80, 0x00, 0x00, 0x80, 0x5f, 0x9b, 0x34, 0xfb};
        const uint8_t uuid128[] = {0x21, 0xf6, 0x3c, 0x0a, 0x63, 0x3c, 0x4d, 0x15,
                                   0x86, 0x7b, 0x37, 0x69, 0x43, 0x60, 0x19, 0xc5};
        checkSingletonService(uuid32, sizeof(uuid32), expanded);
        checkSingletonService(uuid128, sizeof(uuid128), uuid128);
        NSArray *cachedRecords = @[serviceRecord(uuid128, sizeof(uuid128))];
        assert(checkDiscovery(SDPStartTimeout, cachedRecords).channel == 7);
        assert(checkDiscovery(SDPCallbackTimeout, cachedRecords).channel == 7);
        assert(!checkDiscovery(SDPCallbackError, cachedRecords).serviceReports);
        checkSDPTimeoutAndRetry(cachedRecords);
        checkPnpRecord(kBluetoothSDPDataElementTypeUnsignedInt, UINT16_MAX, YES);
        checkPnpRecord(kBluetoothSDPDataElementTypeUnsignedInt, UINT16_MAX + 1u, NO);
        checkPnpRecord(kBluetoothSDPDataElementTypeSignedInt, 0x1234, NO);
    }
}
