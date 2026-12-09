#import <Foundation/Foundation.h>
#import <IOBluetooth/IOBluetooth.h>
#import <dispatch/dispatch.h>
#import <objc/runtime.h>
#include <stdint.h>

typedef void (*BBChannelEvent)(void *, int, const uint8_t *, size_t, int32_t);

enum {
    BBChannelOpened = 1,
    BBChannelData = 2,
    BBChannelWriteComplete = 3,
    BBChannelClosed = 4,
};

typedef NS_ENUM(NSUInteger, BBChannelState) {
    BBChannelOpening,
    BBChannelOpen,
    BBChannelFinished,
};

@class BBRFCOMMSession;

@interface BBRFCOMMDelegate : NSObject <IOBluetoothRFCOMMChannelDelegate>
@property(nonatomic) BOOL closed;
@property(nonatomic, weak) BBRFCOMMSession *session;
@property(nonatomic, strong) BBRFCOMMDelegate *previousDelegate;
@property(nonatomic, strong) NSMutableData *pendingWrite;
@property(nonatomic) uintptr_t pendingRefcon;
@end

@interface BBRFCOMMSession : NSObject
@property(nonatomic) BBChannelEvent event;
@property(nonatomic) void *context;
@property(nonatomic) BBChannelState state;
@property(nonatomic, strong) NSArray *reservation;
@property(nonatomic, strong) IOBluetoothRFCOMMChannel *channel;
@property(nonatomic, strong) BBRFCOMMDelegate *delegate;
@property(nonatomic) BOOL remoteClosed;
- (void)beginWithAddress:(NSString *)address channelID:(uint8_t)channelID;
- (void)completeOpen:(IOReturn)status;
- (void)emit:(int)kind data:(NSData *)data status:(IOReturn)status;
- (void)retire;
@end

// Framework callbacks can arrive on other threads. Copy borrowed data before enqueueing
// and access the session and its Rust context only on the main queue.
@implementation BBRFCOMMDelegate

- (void)rfcommChannelOpenComplete:(IOBluetoothRFCOMMChannel *)channel status:(IOReturn)status {
    dispatch_async(dispatch_get_main_queue(), ^{
        BBRFCOMMSession *session = self.session;
        if (session && session.channel == channel) {
            [session completeOpen:status];
        }
    });
}

- (void)rfcommChannelData:(IOBluetoothRFCOMMChannel *)channel
                    data:(void *)bytes
                  length:(size_t)length {
    if (!bytes || length == 0) {
        return;
    }
    NSData *data = [[NSData alloc] initWithBytes:bytes length:length];
    dispatch_async(dispatch_get_main_queue(), ^{
        BBRFCOMMSession *session = self.session;
        if (!session || session.channel != channel) {
            return;
        }
        // An initial read can reach the main queue before the open callback.
        if (session.state == BBChannelOpening) {
            [session completeOpen:kIOReturnSuccess];
        }
        if (session.state == BBChannelOpen) {
            [session emit:BBChannelData data:data status:kIOReturnSuccess];
        }
    });
}

- (void)rfcommChannelClosed:(IOBluetoothRFCOMMChannel *)channel {
    dispatch_async(dispatch_get_main_queue(), ^{
        self.closed = YES;
        BBRFCOMMSession *session = self.session;
        if (!session || session.channel != channel) {
            if ([channel delegate] == self) {
                [channel setDelegate:nil];
            }
            return;
        }
        session.remoteClosed = YES;
        if (session.state != BBChannelFinished) {
            session.state = BBChannelFinished;
            [session emit:BBChannelClosed data:nil status:kIOReturnSuccess];
        }
    });
}

- (void)enqueueWriteCompletionOnChannel:(IOBluetoothRFCOMMChannel *)channel
                                 refcon:(void *)refcon
                                 status:(IOReturn)status
                           bytesWritten:(size_t)length
                              hasLength:(BOOL)hasLength {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!self.pendingWrite || self.pendingRefcon != (uintptr_t)refcon) {
            return;
        }
        IOReturn result = status;
        if (result == kIOReturnSuccess && hasLength && length != self.pendingWrite.length) {
            result = kIOReturnUnderrun;
        }
        self.pendingWrite = nil;
        self.pendingRefcon = 0;
        BBRFCOMMSession *session = self.session;
        if (session && session.channel == channel && session.state == BBChannelOpen) {
            if (result != kIOReturnSuccess) {
                session.state = BBChannelFinished;
            }
            [session emit:BBChannelWriteComplete data:nil status:result];
        }
    });
}

- (void)rfcommChannelWriteComplete:(IOBluetoothRFCOMMChannel *)channel
                           refcon:(void *)refcon
                           status:(IOReturn)status {
    [self enqueueWriteCompletionOnChannel:channel refcon:refcon status:status
                             bytesWritten:0 hasLength:NO];
}

- (void)rfcommChannelWriteComplete:(IOBluetoothRFCOMMChannel *)channel
                           refcon:(void *)refcon
                           status:(IOReturn)status
                     bytesWritten:(size_t)length {
    [self enqueueWriteCompletionOnChannel:channel refcon:refcon status:status
                             bytesWritten:length hasLength:YES];
}

@end

static NSMutableSet<NSArray *> *activeChannels;
static char channelDelegateKey;
static uintptr_t nextWriteRefcon;

static NSString *normalizedAddress(NSString *address) {
    return [[address stringByReplacingOccurrencesOfString:@":" withString:@"-"] uppercaseString];
}

static IOBluetoothDevice *pairedDeviceForAddress(NSString *address) {
    for (id candidate in [IOBluetoothDevice pairedDevices]) {
        if (![candidate isKindOfClass:[IOBluetoothDevice class]]) {
            continue;
        }
        IOBluetoothDevice *device = candidate;
        if ([device isPaired] && [normalizedAddress(device.addressString) isEqualToString:address]) {
            return device;
        }
    }
    return nil;
}

@implementation BBRFCOMMSession

- (void)beginWithAddress:(NSString *)address channelID:(uint8_t)channelID {
    if (!self.event) {
        return;
    }
    IOBluetoothDevice *device = pairedDeviceForAddress(address);
    if (!device) {
        [self completeOpen:kIOReturnNotFound];
        return;
    }

    NSArray *key = @[address, @(channelID)];
    if ([activeChannels containsObject:key]) {
        [self completeOpen:kIOReturnBusy];
        return;
    }
    if (!activeChannels) {
        activeChannels = [NSMutableSet set];
    }
    [activeChannels addObject:key];
    self.reservation = key;

    IOBluetoothRFCOMMChannel *channel = nil;
    IOReturn status = [device openRFCOMMChannelAsync:&channel withChannelID:channelID delegate:nil];
    if (status != kIOReturnSuccess || !channel) {
        [self completeOpen:(status == kIOReturnSuccess ? kIOReturnError : status)];
        return;
    }

    // Opening waits for an incoming data listener. Passing nil lets us check whether
    // the framework returned an existing channel before installing our delegate.
    BBRFCOMMDelegate *previous = objc_getAssociatedObject(channel, &channelDelegateKey);
    if ([channel delegate] || [channel isOpen] || [channel isIncoming] || (previous && !previous.closed)) {
        [self completeOpen:kIOReturnBusy];
        return;
    }

    BBRFCOMMDelegate *delegate = [BBRFCOMMDelegate new];
    delegate.session = self;
    self.delegate = delegate;
    self.channel = channel;
    // The framework does not retain the delegate and may still have a callback in flight
    // when the session retires. Pending write storage also follows the channel lifetime.
    delegate.previousDelegate = previous;
    objc_setAssociatedObject(channel, &channelDelegateKey, delegate, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    status = [channel setDelegate:delegate];
    if (status != kIOReturnSuccess) {
        [self completeOpen:status];
    } else if ([channel isOpen]) {
        [self completeOpen:kIOReturnSuccess];
    }
}

- (void)completeOpen:(IOReturn)status {
    if (self.state == BBChannelOpening) {
        self.state = status == kIOReturnSuccess ? BBChannelOpen : BBChannelFinished;
        [self emit:BBChannelOpened data:nil status:status];
    }
}

- (void)emit:(int)kind data:(NSData *)data status:(IOReturn)status {
    BBChannelEvent event = self.event;
    if (event) {
        event(self.context, kind, data.bytes, data.length, status);
    }
}

- (void)retire {
    self.event = NULL;
    self.context = NULL;
    self.state = BBChannelFinished;
    self.delegate.session = nil;

    IOBluetoothRFCOMMChannel *channel = self.channel;
    id channelDelegate = [channel delegate];
    if (channel && (!channelDelegate || channelDelegate == self.delegate)) {
        if (!self.remoteClosed) {
            // A closing channel can be returned by another open. Keep its delegate
            // until the close callback so the next generation cannot adopt it.
            [channel closeChannel];
        } else if (channelDelegate) {
            [channel setDelegate:nil];
        }
    }
    self.channel = nil;
    self.delegate = nil;
    if (self.reservation) {
        [activeChannels removeObject:self.reservation];
        self.reservation = nil;
    }
}

@end

// A nonnull handle belongs to the main thread until bb_channel_release consumes it.
void *bb_channel_open(const char *address, uint8_t channel, void *context, BBChannelEvent event) {
    if (![NSThread isMainThread] || !address || !event || channel < 1 || channel > 30) {
        return NULL;
    }
    NSString *selectedAddress = normalizedAddress([NSString stringWithUTF8String:address]);
    if (selectedAddress.length == 0) {
        return NULL;
    }

    BBRFCOMMSession *session = [BBRFCOMMSession new];
    session.context = context;
    session.event = event;
    dispatch_async(dispatch_get_main_queue(), ^{
        [session beginWithAddress:selectedAddress channelID:channel];
    });
    return (__bridge_retained void *)session;
}

int32_t bb_channel_write(void *token, const uint8_t *bytes, size_t length) {
    if (![NSThread isMainThread] || !token || !bytes || length == 0) {
        return kIOReturnBadArgument;
    }
    BBRFCOMMSession *session = (__bridge BBRFCOMMSession *)token;
    if (session.state != BBChannelOpen) {
        return kIOReturnNotOpen;
    }
    if (length > [session.channel getMTU] || length > UINT16_MAX) {
        return kIOReturnMessageTooLarge;
    }
    BBRFCOMMDelegate *delegate = session.delegate;
    if (delegate.pendingWrite) {
        return kIOReturnBusy;
    }

    NSMutableData *buffer = [NSMutableData dataWithBytes:bytes length:length];
    delegate.pendingWrite = buffer;
    delegate.pendingRefcon = ++nextWriteRefcon;
    IOReturn status = [session.channel writeAsync:buffer.mutableBytes
                                            length:(uint16_t)length
                                            refcon:(void *)delegate.pendingRefcon];
    if (status != kIOReturnSuccess) {
        delegate.pendingWrite = nil;
        delegate.pendingRefcon = 0;
    }
    return status;
}

size_t bb_channel_mtu(void *token) {
    if (![NSThread isMainThread] || !token) {
        return 0;
    }
    BBRFCOMMSession *session = (__bridge BBRFCOMMSession *)token;
    return session.state == BBChannelOpen ? [session.channel getMTU] : 0;
}

void bb_channel_release(void *token) {
    if (token) {
        BBRFCOMMSession *session = (__bridge_transfer BBRFCOMMSession *)token;
        [session retire];
    }
}
