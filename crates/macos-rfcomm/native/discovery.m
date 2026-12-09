#import <Foundation/Foundation.h>
#import <IOBluetooth/IOBluetooth.h>
#import <dispatch/dispatch.h>
#include "discovery.h"

typedef void (*BBPairedItem)(void *, const char *, const char *);

int32_t bb_paired(void *context, BBPairedItem item) {
    if (item == NULL) {
        return kIOReturnBadArgument;
    }

    @autoreleasepool {
        NSMutableSet<NSString *> *seen = [NSMutableSet set];
        for (IOBluetoothDevice *device in [IOBluetoothDevice pairedDevices]) {
            if (![device isPaired]) {
                continue;
            }
            NSString *address = device.addressString.uppercaseString;
            if (address.length == 0 || [seen containsObject:address]) {
                continue;
            }
            [seen addObject:address];
            item(context, address.UTF8String, device.name.UTF8String);
        }
    }
    return kIOReturnSuccess;
}

static BOOL readUInt16(IOBluetoothSDPServiceRecord *record, BluetoothSDPServiceAttributeID attribute,
                       uint16_t *value) {
    IOBluetoothSDPDataElement *element = [record getAttributeDataElement:attribute];
    if ([element getTypeDescriptor] != kBluetoothSDPDataElementTypeUnsignedInt) {
        return NO;
    }
    NSNumber *number = [element getNumberValue];
    // The framework can expose a 16-bit Device ID field as a wider unsigned number.
    if (number == nil || number.unsignedLongLongValue > UINT16_MAX) {
        return NO;
    }
    *value = number.unsignedShortValue;
    return YES;
}

static BOOL basebandIsUp(IOReturn status) {
    return status == kIOReturnSuccess || status == kBluetoothHCIErrorACLConnectionAlreadyExists ||
        status == (IOReturn)kIOBluetoothConnectionAlreadyExists;
}

@interface BBDiscovery : NSObject <IOBluetoothDeviceAsyncCallbacks> {
    NSData *_queryAddress;
    BBDiscovery *_successor;
    BOOL _awaitingBaseband;
    void *_context;
    BBService _service;
    BBPnP _pnp;
    BBDiscoveryDone _done;
}

- (instancetype)initWithContext:(void *)context service:(BBService)service pnp:(BBPnP)pnp done:(BBDiscoveryDone)done;
- (void)start:(BluetoothDeviceAddress)address;
- (void)cancel;
@end

// The main queue keeps each delegate alive until IOBluetooth reports completion, even after token release.
static NSMutableDictionary<NSData *, BBDiscovery *> *pendingQueries;

@implementation BBDiscovery

- (instancetype)initWithContext:(void *)context service:(BBService)service pnp:(BBPnP)pnp done:(BBDiscoveryDone)done {
    self = [super init];
    if (self) {
        _context = context;
        _service = service;
        _pnp = pnp;
        _done = done;
    }
    return self;
}

- (void)cancel {
    @synchronized (self) {
        _context = NULL;
        _service = NULL;
        _pnp = NULL;
        _done = NULL;
    }
}

- (BOOL)isCancelled {
    @synchronized (self) {
        return _done == NULL;
    }
}

- (void)start:(BluetoothDeviceAddress)address {
    @synchronized (self) {
        if (_done == NULL) {
            return;
        }
        NSData *key = [NSData dataWithBytes:address.data length:sizeof(address.data)];
        BBDiscovery *pending = pendingQueries[key];
        if (pending != nil) {
            // IOBluetooth still owns the outstanding operation after its caller cancels.
            // Start the replacement only after the old completion releases this address.
            if ([pending isCancelled] && (!pending->_successor || [pending->_successor isCancelled])) {
                pending->_successor = self;
            } else {
                [self finish:nil stage:BBDiscoveryDeviceLookup status:kIOReturnBusy];
            }
            return;
        }
        IOBluetoothDevice *device = [IOBluetoothDevice deviceWithAddress:&address];
        if (![device isPaired]) {
            [self finish:device stage:BBDiscoveryDeviceLookup status:kIOReturnNotFound];
            return;
        }

        if (pendingQueries == nil) {
            pendingQueries = [NSMutableDictionary dictionary];
        }
        _queryAddress = key;
        pendingQueries[key] = self;
        if ([device isConnected]) {
            [self startSDP:device];
            return;
        }

        // Establish baseband separately so SDP completion does not depend on an implicit connection.
        _awaitingBaseband = YES;
        IOReturn status = [device openConnection:self];
        if (status != kIOReturnSuccess) {
            [self finishBaseband:device status:status];
        }
    }
}

- (void)startSDP:(IOBluetoothDevice *)device {
    IOReturn status = [device performSDPQuery:self];
    if (status != kIOReturnSuccess) {
        [self removePendingQuery];
        [self finish:device stage:BBDiscoverySDP status:status];
    }
}

- (void)finishBaseband:(IOBluetoothDevice *)device status:(IOReturn)status {
    @synchronized (self) {
        if (!_awaitingBaseband) {
            return;
        }
        _awaitingBaseband = NO;
        if (_done != NULL && basebandIsUp(status)) {
            [self startSDP:device];
        } else {
            [self removePendingQuery];
            [self finish:device stage:BBDiscoveryBaseband status:status];
        }
    }
}

- (void)connectionComplete:(IOBluetoothDevice *)device status:(IOReturn)status {
    dispatch_async(dispatch_get_main_queue(), ^{
        [self finishBaseband:device status:status];
    });
}

- (void)sdpQueryComplete:(IOBluetoothDevice *)device status:(IOReturn)status {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (self->_queryAddress != nil && !self->_awaitingBaseband) {
            [self removePendingQuery];
            [self finish:device stage:BBDiscoverySDP status:status];
        }
    });
}

- (void)removePendingQuery {
    NSData *key = _queryAddress;
    [pendingQueries removeObjectForKey:key];
    _queryAddress = nil;
    BBDiscovery *next = _successor;
    _successor = nil;
    if (next) {
        BluetoothDeviceAddress address;
        [key getBytes:address.data length:sizeof(address.data)];
        [next start:address];
    }
}

- (void)remoteNameRequestComplete:(IOBluetoothDevice *)device status:(IOReturn)status {}

- (void)finish:(IOBluetoothDevice *)device stage:(int)stage status:(IOReturn)status {
    @synchronized (self) {
        if (_done != NULL && status == kIOReturnSuccess) {
            [self emitRecords:device.services];
        }
        if (_done != NULL) {
            BBDiscoveryDone done = _done;
            void *context = _context;
            [self cancel];
            done(context, stage, status);
        }
    }
}

- (void)emitRecords:(NSArray<IOBluetoothSDPServiceRecord *> *)records {
    IOBluetoothSDPUUID *pnpClass = [IOBluetoothSDPUUID uuid16:kBluetoothSDPUUID16ServiceClassPnPInformation];
    uint16_t pnpSource = 0, pnpVendor = 0, pnpProduct = 0;
    BOOL pnpFound = NO;
    BOOL pnpAmbiguous = NO;

    for (IOBluetoothSDPServiceRecord *record in records) {
        IOBluetoothSDPDataElement *classes = [record getAttributeDataElement:kBluetoothSDPAttributeIdentifierServiceClassIDList];
        BluetoothRFCOMMChannelID channel = 0;
        BOOL hasChannel = [record getRFCOMMChannelID:&channel] == kIOReturnSuccess && channel >= 1 && channel <= 30;
        BOOL isPnp = NO;
        // IOBluetooth also exposes a single service class directly as a UUID.
        NSArray *entries = [classes getUUIDValue] ? @[classes] : [classes getArrayValue];
        for (IOBluetoothSDPDataElement *entry in entries) {
            IOBluetoothSDPUUID *uuid = [entry getUUIDValue];
            isPnp |= [uuid isEqualToUUID:pnpClass];
            if (_service != NULL && hasChannel) {
                IOBluetoothSDPUUID *fullUUID = [uuid getUUIDWithLength:16];
                if (fullUUID.length == 16) {
                    _service(_context, fullUUID.bytes, channel);
                }
            }
        }
        if (isPnp) {
            uint16_t source, vendor, product;
            if (!readUInt16(record, kBluetoothSDPAttributeDeviceIdentifierVendorIDSource, &source) ||
                !readUInt16(record, kBluetoothSDPAttributeDeviceIdentifierVendorID, &vendor) ||
                !readUInt16(record, kBluetoothSDPAttributeDeviceIdentifierProductID, &product) ||
                (pnpFound && (source != pnpSource || vendor != pnpVendor || product != pnpProduct))) {
                pnpAmbiguous = YES;
            } else {
                pnpFound = YES;
                pnpSource = source;
                pnpVendor = vendor;
                pnpProduct = product;
            }
        }
    }

    if (_pnp != NULL && pnpFound && !pnpAmbiguous) {
        _pnp(_context, pnpSource, pnpVendor, pnpProduct);
    }
}

@end

void *bb_discover(const char *address, void *context, BBService service, BBPnP pnp, BBDiscoveryDone done) {
    if (address == NULL || done == NULL) {
        return NULL;
    }

    @autoreleasepool {
        NSString *raw = [NSString stringWithUTF8String:address];
        NSString *normalized = [raw stringByReplacingOccurrencesOfString:@":" withString:@"-"];
        BluetoothDeviceAddress target = {0};
        if (normalized == nil || IOBluetoothNSStringToDeviceAddress(normalized, &target) != kIOReturnSuccess) {
            return NULL;
        }

        BBDiscovery *request = [[BBDiscovery alloc] initWithContext:context service:service pnp:pnp done:done];
        void *token = (__bridge_retained void *)request;
        dispatch_async(dispatch_get_main_queue(), ^{
            [request start:target];
        });
        return token;
    }
}

void bb_discovery_release(void *token) {
    BBDiscovery *request = (__bridge_transfer BBDiscovery *)token;
    [request cancel];
}
