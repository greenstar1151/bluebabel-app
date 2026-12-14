# Session contract

A generation is the lifetime of one open connection. The host owns transport, scheduling and the user-visible state. The engine owns framing, the device handshake, capability discovery and interpretation of replies. The interface below names logical operations. A binding may use equivalent language-native types.

## Running an engine

The host constructs the engine with the selected model ID and delivers `Opened` first. Each input runs to completion and returns a finite, ordered list of effects. The host applies that list in order before delivering another input. User callbacks cannot re-enter the engine while a step or its effects are being processed. Engine execution must depend only on the model ID, prior engine state and ordered inputs. Time, transport and user actions enter through inputs. This makes the same session replayable without a device.

| Host input | Meaning |
| --- | --- |
| `Opened` | Start the handshake for this connection. |
| `Received(bytes)` | Next nonempty run of bytes from the RFCOMM stream. A frame can span reads, and a read can contain several frames. |
| `TimerFired(key)` | The current one-shot timer for this key fired. |
| `SetMode(request, option, timeout_ms)` | The host accepted a request for an eligible option. The host measures the positive deadline interval from dispatch with a monotonic clock. |
| `Expired(request)` | The host's deadline elapsed while this request was pending. Cancel its retry timers and retire the write. The engine must issue no further settings writes for this request. |
| `Closed(reason)` | Final input. The host has already stopped I/O and settled pending work. Its reason is `disconnected`, `io_error`, `engine_end`, `ready_timeout` or `host_stop`. |

| Engine effect | Host action |
| --- | --- |
| `Send(bytes)` | Queue nonempty bytes in effect order. Drain the stream in order, handling partial writes. An I/O failure ends the generation. |
| `Arm(key, delay_ms)`, `Cancel(key)` | Set or replace a one-shot timer, or remove it. An absent key can be cancelled. A replaced or cancelled arm must never fire, including a callback already queued for dispatch. |
| `Ready` | Mark the handshake complete and disarm the ready deadline. Further `Ready` effects have no effect. The host may now accept requests for available features. |
| `Publish(section, value)` | Replace the complete identity, battery, noise or placement section as defined below. Observations apply both before and after `Ready`. |
| `Finish(request, outcome)` | Settle a pending request according to the confirmation rules below. |
| `End(reason)` | Close the generation with `engine_end` and keep the reason, `unresponsive` or `unsupported`, for the host's report of the close. End must be the final effect of the step. |

Request IDs are opaque host-issued values unique within a generation. Timer keys are engine-local nonempty strings. An engine timer runs from the moment the host applies `Arm`, on the same monotonic clock used for request deadlines. Both timer intervals and request budgets are positive integer milliseconds up to 4,294,967,295. The host serializes device inputs, timer callbacks, request deadlines and the ready deadline in dispatch order. If a report and a deadline race, the first dispatched input governs the outcome. A cancelled timer's callback must be checked again at dispatch.

On close the host cancels timers, discards queued sends, completes any pending request as `interrupted`, and marks the last published readings stale. The engine returns no effects from `Closed` and the host destroys it. Later callbacks from that generation have no effect. A reconnect creates a fresh engine with unknown capabilities. The UI may retain the previous readings as stale history until each section is replaced. A stale reading cannot authorize a write.

## Leaving the handshake

A generation must not stay in its handshake indefinitely. The engine and the host each bound it.

The engine must reach `Ready` or `End` within a bounded time after `Opened`, whatever the device sends, including nothing. An engine that waits for the device to speak first arms a timer for that wait.

The host sets a ready deadline of at least 10,000 ms, measured from the delivery of `Opened`. If the deadline is dispatched before a `Ready` has been applied, the host closes the generation with `ready_timeout`. An engine that plans its handshake within 10,000 ms can therefore end with its own, more specific reason.

| End reason | Meaning |
| --- | --- |
| `unresponsive` | The device never answered or stopped answering. A handshake step, an acknowledgement or a reply the engine depends on did not arrive within the engine's budget. A later attempt can succeed. |
| `unsupported` | The device's answers show that this engine cannot operate it, for example a protocol version or message layout the engine does not implement. Another attempt with the same plugin release ends the same way. |

The host uses the end reason to explain the close and to decide whether to suggest another attempt. Whether and when to reconnect is host policy.

## Published state

Each section starts unknown. An omitted optional value means unknown. Each publication replaces the whole section, including its lists. A plugin reporting one changed earbud must include the other readings it still knows. The host can then distinguish a component the device no longer reports from one whose battery happens to be empty.

| Section | Fields and rules |
| --- | --- |
| `identity` | Optional nonempty text fields `model_name` and `firmware` as identified by the engine. An OS display name can be presented separately. |
| `battery` | `availability` and a list of readings. Each reading has a unique component ID (`headset`, `left`, `right` or `case`), optional integer `percent` from 0 to 100 inclusive, and optional boolean `charging`. Zero and false are valid observations. |
| `noise` | `availability`, an ordered list of options, and an optional `current` option ID. Each option has a unique `id`, a nonempty display `label`, a `write` level (`none`, `experimental` or `verified`), an optional semantic `tag` (`off`, `cancelling`, `ambient` or `adaptive`), and an optional `restriction` (`needs_both_worn` or `needs_worn`). |
| `placement` | `availability` and a list of readings. Each reading has a unique component ID (`headset`, `left` or `right`) and a `state`: `worn`, `removed` for a component that is neither worn nor in its case, or `in_case`. A component whose state the engine does not know has no reading. |

Availability is `unknown` before discovery, `unsupported` when the engine establishes that the device lacks the feature, or `available` when support is known. An unknown or unsupported feature has an empty list and no current value. An available feature may still be waiting for its first reading.

The noise option ID follows the model ID syntax and is stable for the same setting within a model profile. Two options can share a tag or label. A known `current` must name a reported option, whatever its write level. A mode command always addresses the option ID. The engine derives the observed mode from device evidence. A pending intent cannot supply the observed mode.

The write level states how far the plugin vouches for changing to that option on the selected model.

| Write level | Meaning |
| --- | --- |
| `verified` | The plugin's evidence for this model shows the command taking effect and the device reporting the result. |
| `experimental` | The engine can build the command from this generation's device reports and can recognize the device's answer, but the plugin has no such evidence for this model. |
| `none` | The engine does not write this option. |

An engine must report `none` when it cannot interpret the device reports it would need to build the command safely. A later publication can change an option's level as the engine learns more about the device.

A restriction is a condition the device sets on changing to an option. It differs from the write level, which states what the plugin can do. A device can turn down a mode because of how it is being worn, and a restriction tells the user what would make the option available.

| Restriction | Meaning |
| --- | --- |
| `needs_both_worn` | The device accepts the option only while both earbuds are worn. |
| `needs_worn` | The device accepts the option only while it is worn. |

An engine reports a restriction only when the plugin's evidence for the model shows the device turning the option down in the state its reports describe. Without that evidence, or while a report the rule depends on is missing, the option carries no restriction and the device's answer to a request decides the outcome. The engine publishes the noise section again when a restriction appears or lifts. The `current` option can carry a restriction.

## Changing a noise mode

An option is eligible when it carries no restriction and its write level permits the request. A `verified` level permits it. An `experimental` level permits it only when the user has opted in to experimental writes in the host. The opt-in is host state. The engine receives no input for it and reports the same levels either way, so a recorded session replays identically under either setting.

The host checks each request in order. A closed or unready session returns `not_ready`. An unavailable noise feature or an absent or ineligible option returns `unavailable`. Otherwise, an outstanding request returns `busy`. These are immediate results to the caller. The host delivers no input to the engine for them. For an accepted request it assigns an ID, marks it pending, starts the deadline and dispatches `SetMode`. The last reported `current` remains visible separately from the pending target. An eligible request for the observed mode still goes to the engine for fresh evidence. A `Publish` that removes the pending option updates the observation. Only `Finish`, expiry or close settles the request.

An expired request can still change the device. While the stream remains open, any bytes already queued by `Send` drain in order, even if the host has since settled the request. Dropping part of a frame would corrupt subsequent traffic.

When a protocol writes several settings in one message, the engine must merge the requested change into a valid device report from this generation and preserve the other fields. If the engine cannot obtain a valid base, it must withhold the settings write. A successful send or a delivery acknowledgment alone cannot confirm a mode change.

| Terminal result | Who produces it and when |
| --- | --- |
| `confirmed` | Engine. A device report attributable to this request shows the target. Publish the observed noise state before finishing. A reported mode can arrive before a delivery acknowledgment. |
| `different` | Engine. An attributable final response or readback establishes another mode. Publish that value before finishing. |
| `refused` | Engine. The device explicitly rejected the change. |
| `unavailable` | Engine. The option became unusable, or the engine cannot safely construct the command. |
| `unconfirmed` | Host. The deadline elapsed with the request pending. Mark it settled, dispatch `Expired` and apply its effects, then notify the caller and allow another request. |
| `interrupted` | Host. The connection ended with the request still pending. |

An attributable report is a protocol-defined response to the change, or a fresh device observation the engine can associate with the change by sequence or protocol ordering. If the device can report its mode but leaves that association ambiguous, the engine may query the mode again. Without attributable evidence the request remains unconfirmed at its deadline.

Settling a request releases its slot and disarms its deadline. The host emits one terminal result per accepted request and ignores `Finish` or a queued deadline callback for a settled ID or an earlier generation. Later device reports still update observations in an open session, including changes made using physical controls. A late reply to an expired request cannot confirm a subsequent request solely because the target value matches.
