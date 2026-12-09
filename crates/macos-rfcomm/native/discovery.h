#pragma once

#include <stdint.h>

enum {
    BBDiscoveryDeviceLookup = 0,
    BBDiscoveryBaseband = 1,
    BBDiscoverySDP = 2,
};

typedef void (*BBService)(void *, const uint8_t *, uint8_t);
typedef void (*BBPnP)(void *, uint16_t, uint16_t, uint16_t);
typedef void (*BBDiscoveryDone)(void *, int, int32_t);

void *bb_discover(const char *address, void *context, BBService service, BBPnP pnp, BBDiscoveryDone done);
void bb_discovery_release(void *token);
