# Conformance cases

Use the [manifest](examples/plugin.toml) for discovery tests. The session examples use symbolic device messages. A driver author can substitute bytes from their protocol and compare the effects against the [session contract](session.md).

## Discovery

Facts are fresh unless a case says they are retained.

| Given | Expected result |
| --- | --- |
| The example service is advertised. PnP source is USB, vendor is `0x1234`, and product is `0x0001`. | Select `example-audio/studio`. |
| The same service and vendor are present with product `0x0002`. | Select `example-audio/series`. |
| The same service and numbers are present, but the PnP source is unknown or is Bluetooth. | Select `example-audio/family`. |
| Only the PnP ID matches. | `no_match`. |
| Retained facts hold the example service with PnP source USB, vendor `0x1234` and product `0x0002`. | Select `example-audio/series`. |
| Retained facts hold the example service and no PnP ID. | No profile is selected, although `family` would match fresh facts. The host reports that discovery did not complete. |
| Another eligible plugin matches the same service with no PnP predicate, and neither has a more specific match. | `ambiguous` in either registration order. Neither factory runs. |
| A manifest specifies numeric `format = 0.2`, adds an unknown key, repeats a model ID or a selector, gives a PnP product without a vendor, or uses a Bluetooth base UUID without a PnP product. | Reject that manifest before matching. |
| A manifest requests `"0.3"`, and the host supports only `"0.2"`. | Exclude the plugin as unsupported. |
| The only selected profile has two service records with distinct usable RFCOMM channels. | Report an open failure. No engine starts. |

## Leaving the handshake

| Case | Required observation |
| --- | --- |
| Silent device | Open a session and deliver no bytes. The engine ends with `unresponsive` after its own bounded wait. |
| Unsupported device | Answer the handshake with a protocol version the engine does not implement. The engine ends with `unsupported` and processes no later frame from the same read. |
| Engine that never finishes | Drive an engine that returns no effects. At the ready deadline the host closes the generation with `ready_timeout` and delivers `Closed`. |
| Ready before the deadline | Apply `Ready`, then deliver the queued ready deadline callback. The generation stays open. |

## A successful write

An open, ready session reports two options with write level `verified`, `quiet` and `outside`, with `quiet` current.

| Input or observation | Required behavior |
| --- | --- |
| User selects `outside`. | Accept request A. The host shows `quiet` as observed and `outside` as pending. |
| The engine emits the command and receives a delivery ACK. | A remains pending. |
| An attributable device report identifies `outside`. | The engine publishes `current = outside`, then finishes A as `confirmed`. |
| The headset later reports `quiet` after a physical button press. | Publish `quiet`. A has already finished. |

Repeat with the mode report preceding the ACK. The write still completes on the report.

## Failure and replay

| Case | Required observation |
| --- | --- |
| Delay or silence | Expire an accepted request with no attributable response. Emit `unconfirmed` once. A later report can update the observed mode. It cannot reopen the request. |
| Late reply to an expired request | Expire request A for `outside`, then accept request B for `outside`. Deliver the device's answer to A. It updates the observed mode and leaves B pending. B settles on a report attributable to B or at its own deadline. |
| Deadline during a partial send | Let the host send the first part of a settings frame, then expire the request. While the connection stays open, the host drains the remaining bytes before any later command. The engine does not retry the expired write. |
| Conflicting report | An attributable final readback yields a different mode. Publish that mode and finish `different`. An unrelated push updates observations and leaves the request pending. |
| Disconnect during a write | Close with a write pending. Emit `interrupted` once and mark observations stale. After reconnect, inject a callback from the previous connection. It changes neither state nor the outcome of any new request. |
| Already current | Request the observed, eligible option. The host dispatches the request. Cached state alone cannot produce `confirmed`. |
| Concurrent commands | With A pending, request another eligible option. Return `busy` immediately. Only A reaches the engine. |
| Read-only option | Report `quiet` as `verified` and `outside` as `none`, with `outside` current. A request for `outside` returns `unavailable` and no input reaches the engine. The host still shows `outside` as the observed mode. |
| Experimental option | Report `quiet` as `verified` and `outside` as `experimental`. Without the user's opt-in, a request for `outside` returns `unavailable` and no input reaches the engine. With the opt-in, the host dispatches the request and it settles by the same confirmation rules. For identical inputs the engine's effects do not depend on the opt-in. |
| Restricted option | Report `quiet` as `verified` with the restriction `needs_both_worn` and `outside` as `verified`, with `outside` current. A request for `quiet` returns `unavailable` with or without the opt-in for experimental writes, and no input reaches the engine. After a publication that reports `quiet` without the restriction, the host dispatches a request for it. |
| Placement | Report a left component as `worn` and a right component as `in_case`, then a replacement placement section containing only the left reading. The replacement removes the right reading, and the host shows no placement for that component. |
| Partial knowledge | Report a left component at 0% with unknown charging state, then a replacement battery section containing only a case reading. The first observation preserves 0 and unknown separately. The replacement removes the left reading. |
| Options with the same tag | Report two eligible options with the tag `ambient` and different IDs. Selecting the second delivers that exact ID to the engine. |
| Compound settings | For protocols that write a whole settings block, change the mode and verify that neighboring settings survive. In a fresh generation with no valid base, the engine must obtain one or leave the device untouched. |
| Replaced timer | Arm a key twice, deliver the first callback, then cancel the second arm and deliver its callback. Neither reaches the engine. A freshly armed key that expires normally fires once. |
| Fragmented stream | Deliver the same frames as a single read and as separate one-byte reads, with no intervening events. Compare transmitted bytes, published sections and write results. Frame boundaries must not change their meaning. |

For deterministic replay, record the selected model ID, ordered inputs (including deadline, timer and close events), and the effect lists. Replaying identical inputs must reproduce the same ordered effects. Compare observed device readings and write confirmations separately. A capture containing only reads can establish decoding behavior.
