# Synthetic T3 Orchestrator V2 protocol fixtures

Every file here is a synthetic wire frame for the pinned T3 Code Orchestrator
V2 (commit `8bbdd3366783449884645243a5b77666cb00844b`). No real account,
thread, run, message, diff or credential appears in any file. The JSON codec
is Effect RPC over WebSocket with JSON at the message boundary: Effect
`4.1.5` `src/rpc/RpcMessage.ts` defines the envelopes, `src/rpc/RpcSerialization.ts`
defines the JSON codec (one JSON document per WebSocket text frame), and
`apps/server/src/ws.ts` wires them to `orchestration.dispatchCommand`,
`orchestration.subscribeThread` and the heartbeat frame.

Derived shapes, with the pinned source that each one came from:

| Fixture | Shape and pinned source |
| --- | --- |
| `request-dispatch.json` | Client `Request` envelope; `RpcMessage.RequestEncoded` (`id`, `tag`, `payload`, `headers` as pair tuples). Payload is the client `OrchestrationV2Command` member `message.dispatch`, from `packages/contracts/src/orchestrationV2.ts:3610-3657` (`commandId`, `threadId`, `messageId`, `text`, `attachments`, `dispatchMode`, plus the `OrchestrationV2CreationFields` spread `createdBy`, `creationSource` at lines 115-118). |
| `request-subscribe.json`, `request-subscribe-no-cursor.json` | `OrchestrationV2SubscribeThreadInput`, `packages/contracts/src/orchestrationV2.ts:4340-4351` (`threadId`, exclusive `afterSequence`, `requestCompletionMarker`; Arca sends none of the compaction opt-ins). |
| `ack.json`, `interrupt.json` | `RpcMessage.AckEncoded` and `InterruptEncoded` (`requestId` only); the interrupt is the RPC control message that ends a subscription, not `run.interrupt`. |
| `exit-dispatch-receipt.json` | `OrchestrationV2DispatchCommandResult`, `packages/contracts/src/orchestrationV2.ts:4208-4211` (`sequence` only), carried as `Exit` `Success` (`RpcMessage.ExitEncoded`). |
| `exit-launch-thread.json` | `OrchestrationV2ThreadLaunchResult`, `packages/contracts/src/orchestrationV2.ts:4199-4206` (`threadId`, `projection`, `resumed`, optional `sequence`). |
| `exit-dispatch-error.json` | `OrchestrationV2DispatchCommandError`, `packages/contracts/src/orchestrationV2.ts:4479-4488`, encoded as an `Exit` `Failure` cause element `Fail`. |
| `exit-authorization-error.json` | `EnvironmentAuthorizationError`, `packages/contracts/src/auth.ts:448-455` (`message`, `requiredScope`, optional `requiredPermission`). |
| `exit-stream-end.json` | The terminal `Exit` `Success` of a streaming RPC; the success schema of a stream is `Void`, so the value is absent (`packages/contracts/src/rpc.ts:2282-2287`, Effect `Rpc.exitSchema`). |
| `chunk-snapshot.json` | Stream item `snapshot` (`kind`, `snapshotSequence`, `projection`), `OrchestrationV2ThreadStreamItem` at `packages/contracts/src/orchestrationV2.ts:4453-4467`. |
| `chunk-replay-events.json`, `chunk-live-events.json`, `chunk-initial-events-no-cursor.json`, `chunk-resume-after-7.json` | Stream item `event` (`sequence`, `event`) with domain event header fields from `OrchestrationV2EventBase` (`packages/contracts/src/orchestrationV2.ts:2182-2191`): `id`, `threadId`, optional `runId`, `nodeId`, `driver`, `providerInstanceId`, `rawEventId`, `occurredAt`, plus `type` and `payload`. Payload members are synthetic `run.updated`, `message.updated`, `runtime-request.updated`, `thread.settled` and `thread.unsettled` shapes. Event sequences skip numbers because the log sequence is shared across threads (`apps/server/src/ws.ts` snapshot/cursor rules). |
| `chunk-synchronized.json` | Stream item `synchronized` (`packages/contracts/src/orchestrationV2.ts:4456`), sent only when the subscription set `requestCompletionMarker: true` (`apps/server/src/ws.ts:1009-1012`). |
| `frame-pong.json` | The server heartbeat frame `{"_tag":"Pong"}` written every 20 seconds (`apps/server/src/socketHeartbeat.ts:17`). |
| `frame-malformed-missing-values.json` | A `Chunk` without its required `values` array; the client must fail the subscription with a Protocol error naming the tag. |
| `frame-malformed-unknown-tag.json` | An unknown `_tag`; Protocol error. |
| `frame-malformed-json.txt` | Text that is not JSON; Protocol error. |

Replay caps enforced by the server when deciding replay versus snapshot
fallback (`apps/server/src/orchestration-v2/ThreadStream.ts:17-23`): 128
events, and 1,048,576 bytes checked separately for raw stored payload bytes
and encoded replay bytes (`apps/server/src/ws.ts:1104-1109` and
`apps/server/src/ws.ts:1147-1155`). `afterSequence` is exclusive
(`apps/server/src/ws.ts:1058-1161`); a future or pruned cursor answers with a
snapshot whose `snapshotSequence` becomes the new resume cursor.
