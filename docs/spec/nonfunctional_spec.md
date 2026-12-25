# Non-functional specification: gateway and engine under load, attack and shutdown (Phase 47)

Status: implemented, 2026-12-25. Scope: `nafs-gateway`, `nafs-core` (configuration only), `nafs-smiley-server`.
Reference machine: 4-core Intel i3, no GPU. The machine was under heavy load from other jobs while this was done
(load average 25 to 100), so **no speed number in this document was measured here and no kernel or default that
affects tokens per second was changed**. Speed work is listed under "Deferred" with the script to run on a quiet
machine.

## 1. What was assessed

Read, not guessed: `main.rs`, `api.rs`, `security.rs`, `rooms.rs`, `models.rs`, `fs.rs`, `kb.rs`, `learn.rs`
(gateway); `backend.rs`, `orchestrator.rs`, `config.rs`, `arc/` (core); `nafs-smiley-server/src/main.rs`; the
serve loop of axum 0.8.9 (`serve/mod.rs`, `serve/listener.rs`) and tower-http 0.7.1 `timeout`. Earlier notes:
`docs/security/security_review.json` (ST-01..26), `docs/research/parallel_inference.md`,
`docs/research/smiley_engine_perf.md`.

Practice it was compared with:

- OWASP API Security Top 10 (2023): API2 broken authentication, API4 unrestricted resource consumption, API8
  security misconfiguration.
- OWASP Top 10 for LLM Applications 2025, LLM10 Unbounded Consumption: rate limits, limits on queued and total
  actions, timeouts and throttling of expensive operations, monitoring of consumption.
- Load shedding as tower's `load_shed` + `concurrency_limit` do it: refuse at once at the door when full, rather
  than queue without bound. The token bucket as `governor` / `tower_governor` implement it.
- Graceful shutdown as services built on hyper do it: stop accepting, drain for a fixed time (30 s is the usual
  figure), then force the rest.
- llama.cpp's server: a fixed number of slots, requests deferred until one is free, cancellation when the caller
  closes the connection; Kubernetes' split of liveness from readiness.

## 2. What was already right (checked, no change)

| Area | Evidence |
| --- | --- |
| Every `/v1` and `/ws` route is behind `auth` | `api.rs` router: one `.layer(auth)` on the `/v1` group; `kb.rs` routes carry their own `auth` and `origin_guard` |
| Token comparison in constant time | `api.rs` `token_known`, now `token_index` (no early exit on a byte or on a match) |
| Same-origin, DNS-rebinding and WebSocket Origin checks; no CORS | `api.rs` `origin_guard` (ST-01..05) |
| CSP, `nosniff`, `frame-ancestors 'none'` on the Web UI | `api.rs` `serve_asset` (ST-04) |
| Body limits: 2 MiB, uploads bounded by `max_request_mb` | `api.rs` router, `kb.rs` `routes` |
| Refusal to listen on a network address without tokens | `security.rs` `check_bind` (ST-25) |
| Rooms: member cap, per-connection token bucket, queue cap, bounded private frames, tombstones swept | `rooms.rs` |
| A streamed chat stops when the client goes | `orchestrator.rs:907` (`Emitter::closed` feeds the cancel flag); confirmed by a new test |
| Model names and file names cannot leave the models directory or inject arguments | `models.rs` `safe_repo`, `safe_file`; arguments passed as an array, never through a shell |
| `nafs://` file routes address a virtual tree, not the host file system | `fs.rs` |
| Backends: connect timeout, stream idle timeout, slot semaphore, 3 s health timeout | `backend.rs:304`, `:376`, `:1049` |
| Reasoning cache and prefix store are bounded with eviction | `arc/mod.rs:883` (LFU past `max_entries` = 500); `smiley-core` prefix store budget (`--prefix-cache-mb`) |
| Poisoned locks do not take the server down | `LockExt::locked`, `unwrap_or_else(into_inner)` throughout |

## 3. Findings

Severity: high = a defect a normal operator will hit, or one an unauthenticated caller can use; medium = needs
load, an authenticated caller or an unusual event; low = hygiene. Lines are those of commit `2f9156b`.

| Id | Severity | Where | Evidence | Outcome |
| --- | --- | --- | --- | --- |
| N-01 | high | `nafs-gateway/src/main.rs:108` | `with_graceful_shutdown` waits for every open connection. A room WebSocket (heartbeat every 25 s) or a long stream never ends by itself, so SIGTERM did not stop the gateway until every browser tab was closed; `scripts/gateway.sh` and service managers then kill it hard. | fixed, NFR-473 |
| N-02 | high | `nafs-gateway/src/api.rs:554`, `nafs-core/src/backend.rs:378` | No cap on chat requests in flight. Each waits for a model slot for up to `queue_timeout_ms` (900 000 ms in the shipped configuration), holding its task, its buffers and its connection: a burst of any size is accepted and queued for 15 minutes. | fixed, NFR-471 |
| N-03 | medium | `nafs-smiley-server/src/main.rs:912` | A caller that disconnects while its prompt is waiting or being read is not noticed: the loop only learns of it when it sends a token. A long prompt is read to the end for nobody (tens of seconds on this machine), and holds a slot meanwhile. | fixed, NFR-478 |
| N-04 | medium | `nafs-smiley-server/src/main.rs:1018` | `MAX_WAITING = 8` is compared with requests served *plus* waiting, whatever `--slots` is. A server started with 8 or more slots refuses requests with 503 while slots are free. | fixed, NFR-478 |
| N-05 | medium | `nafs-gateway/src/models.rs:999` | The download `curl` has no connect timeout and no stall limit. A download that stops receiving holds the one download slot for ever ("… is still downloading"). | fixed, NFR-477 |
| N-06 | medium | `nafs-gateway/src/models.rs:537`, `:999` | `curl -L` follows redirects to whatever protocols curl allows by default, and without a bound on their number. The host is fixed (`huggingface.co`), so this needs a hostile redirect from there or from its CDN; it is closed anyway. | fixed, NFR-477 |
| N-07 | medium | `nafs-gateway/src/api.rs:509` | `/healthz` is open (no token) and makes two outbound calls per request, each with a 3 s timeout. It can be used to multiply load on the model servers, and it is the only health route, so a slow model server looks like a dead gateway to a supervisor. | fixed, NFR-474 |
| N-08 | medium | `nafs-gateway/src/api.rs:499` | Rate limit is a fixed one-minute window: 2x the rate across a window edge, and the 429 says `Retry-After: 5` whatever the real wait. The map is keyed by the token text. | fixed, NFR-472 |
| N-09 | medium | axum `serve/mod.rs:391` | No timer is set on the connection builder: no limit on the time to send headers or a body, and no limit on open connections. A client that opens connections and sends nothing holds them. | partly fixed, NFR-476 (connections capped, stalled body dropped; header time: see R-3) |
| N-10 | low | `nafs-gateway/src/api.rs` (router) | No request id: a log line cannot be tied to a response, and there is no count of responses by status. `nosniff` was only on UI assets; API answers carried no `Cache-Control`. | fixed, NFR-475 |
| N-11 | low | `nafs-gateway/src/api.rs:294` | `/metrics` is open also when tokens are configured and the bind address is a network one. | fixed as an option, NFR-475 |
| N-12 | low | `nafs-smiley-server/src/main.rs:284`, `:281` | `/health` answers "ok" also when the engine thread has died; 503 carries no `Retry-After`; no handling of SIGTERM. | fixed, NFR-478 |
| N-13 | medium | `nafs-memory/src/lib.rs:189`, gateway handlers | SQLite sits behind one `Mutex<Connection>` and is called from async handlers without `spawn_blocking`. | deferred, R-1 |
| N-14 | low | `nafs-gateway/src/api.rs:567` | The event channel of a streamed chat is unbounded. A client that stops reading without closing lets events queue; the queue is bounded by the answer's length (`max_tokens`), not by time. | accepted, R-2 |
| N-15 | low | `nafs-smiley-server/src/main.rs:865` | The prompt is tokenised on a runtime thread. Bounded by the 2 MiB body limit; milliseconds for prompts that fit the context. | accepted |
| N-16 | low | `nafs-gateway/src/models.rs` `cancel_download` | The pid of the curl child is signalled after the lock is released; if curl has just exited and the pid was reused, another process of the same user gets a SIGTERM. A window of microseconds, same user only. | accepted |
| N-17 | medium | `nafs-gateway/src/security.rs` `is_loopback` | Any host that starts with `127.` counted as loopback, so `bind = "127.evil.example:8080"` skipped the refusal to listen on a network without tokens. Needs a wrong configuration, not an attacker. | fixed, NFR-479 |
| N-18 | medium | `nafs-gateway/src/api.rs` `auth`, clients | The room WebSocket carries the access key in the URL (`?token=`), where proxies log it and browsers keep it. | fixed on the server, NFR-479; client change in section 8 |
| N-19 | low | `nafs-gateway/src/api.rs` `healthz` | No product name or version; a model that is loading, not started or failed all read "unavailable". | fixed, NFR-474 |
| N-20 | low | `nafs-gateway/src/api.rs` `serve_asset` | Reported by the UI review as missing CSP, `nosniff` and `Referrer-Policy` on the Web UI. Checked: all three are sent on every UI asset (ST-04), and `nosniff` now on every response. One gap: `img-src` did not allow `blob:` images. | `blob:` added |
| N-21 | low | list routes | `/v1/kb` and `/v1/fs/ls` return everything; `/v1/conversations` has `limit` but no cursor. | deferred, R-10 |

## 4. Requirements

All limits are configurable under `[server]` and default to values that do not change what an existing client,
script or test sees in normal use.

**NFR-471 Admission control.** Chat requests in flight (running or waiting for a model slot) are capped at
`max_inflight_requests` (default 64; 0 = no limit). A request above the cap is answered at once with 503,
`{"code":"E_OVERLOADED"}` and `Retry-After: 2`, before any model work. Validation errors still answer 400. The
slot is released when the request ends for any reason, including a client disconnect, a panic and a timeout.
Applies to `POST /v1/chat` and `POST /v1/chat/stream`; rooms keep their own queue cap per room.

**NFR-472 Rate limit.** One token bucket per bearer token: `rate_limit_per_token_rpm` a minute (default 120, as
before), `rate_limit_burst` at once (default 0 = the per-minute number, so a burst that passed before still
passes). 429 carries the real wait in `Retry-After`. The bucket is keyed by the token's position, not its text.

**NFR-473 Shutdown.** On SIGTERM or Ctrl-C: new chat requests get 503 `E_SHUTTING_DOWN`, `/readyz` answers 503,
room sockets are closed, idle connections end, the listener stops accepting. Requests in flight get
`shutdown_grace_s` (default 30) to finish; then the process exits with code 0 and what is left is cut off.

**NFR-474 Health.** `/livez`: 200 while the process runs, no backend call. `/readyz`: 200 only when both model
servers answer and the gateway is not stopping, 503 otherwise, with the number of requests in flight. `/healthz`
keeps its status code and shape and adds `name`, `version`, `uptime_s` and `models.{system1,system2}.state`
(`ready`, `loading` when the server answers 503, `unreachable` when nothing listens, `failed` otherwise, with the
error). The backend probe behind `/healthz` and `/readyz` is shared and cached for 1 s.

**NFR-475 Observability and headers.** Every response carries `X-Request-Id` (the caller's, if it is at most 64
characters of `[A-Za-z0-9._-]`, otherwise a new one) and `X-Content-Type-Options: nosniff`; `/v1/*` answers carry
`Cache-Control: no-store` unless the handler set its own. Log lines written while a request is handled carry the
id. New metrics: `nafs_http_requests_total{method,status}`, `nafs_http_inflight`, `nafs_chat_inflight`,
`nafs_admission_rejected_total{reason}`, `nafs_rate_limited_total`, `nafs_auth_failures_total`. The path is
logged without its query (which can carry a WebSocket token). `metrics_require_auth = true` puts `/metrics`
behind the bearer token.

**NFR-476 Connections and bodies.** At most `max_connections` (default 1024) connections are open; further ones
wait in the kernel's accept queue. A request body that pauses longer than `request_body_timeout_s` (default 60)
is given up on and answered with a 4xx.

**NFR-477 Outbound calls of the model manager.** Every `curl` call is held to HTTPS, also after a redirect, with
at most 5 redirects and a 20 s connect timeout. A download that receives under 1 kB/s for 120 s is ended (and
retried, resuming), and never writes more than the size Hugging Face lists.

**NFR-478 Engine server.** A caller that goes away while its request waits or its prompt is read ends that
request (shadow requests excepted, see R-5). Admission is `--slots` plus `--max-waiting` (default 4: the old
total of 8 with the default 4 slots); a refusal carries `Retry-After: 2`. `/health` answers 503 when the engine
thread has ended. SIGTERM lets requests in flight finish for up to 10 s.

**NFR-479 Bind policy and the socket token.** Loopback is decided by parsing the address (`localhost`, or an IP
address that is loopback), never by a prefix. A WebSocket handshake may carry the token in
`Sec-WebSocket-Protocol` as `nafs.token.<base64url of the token, no padding>` beside `nafs.v1`, which the server
selects; `?token=` keeps working.

## 5. Adopted

| Item | Where |
| --- | --- |
| Admission, token bucket, shutdown state, probe cache, request id layer, capped listener, `serve_until` | `rust/crates/nafs-gateway/src/limits.rs` (new) |
| Wiring: state field, `/livez`, `/readyz`, optional auth on `/metrics`, admission in `chat` and `chat_stream`, bucket in `auth` | `rust/crates/nafs-gateway/src/api.rs` |
| Bounded drain on a signal | `rust/crates/nafs-gateway/src/main.rs` |
| Room sockets end on shutdown | `rust/crates/nafs-gateway/src/rooms.rs` `room_session` |
| curl guards, stall limit, size bound | `rust/crates/nafs-gateway/src/models.rs` `CURL_GUARDS`, `CURL_STALL`, `download_args` |
| Six `[server]` keys with defaults | `rust/crates/nafs-core/src/config.rs` `ServerCfg`; `config/nafs-aql.sample.toml` |
| Disconnect during prefill, admission by slots, health, `Retry-After`, SIGTERM | `rust/crates/nafs-smiley-server/src/main.rs` |
| Checks ST-27..ST-34, findings F-06 and F-07 | `scripts/security_tests.py` |
| Load test without a model (L1..L7) | `scripts/gateway_load_test.py` |

## 6. Rejected or deferred, with reasons

- **R-1 SQLite on a blocking pool (N-13): deferred.** The store is in `nafs-memory`, outside this change, and
  the orchestrator calls it from inside the request path dozens of times; moving every call needs the store to
  own a worker thread or a small pool of read connections (WAL mode), which is a change to that crate's
  interface. Risk today: one slow query (a full-text search over a large history) stalls one of the four runtime
  threads for its length. The load test's L5 (model-free routes while every chat slot is busy) is the check to
  run after that change. Recommended next step: a `Store::read_pool` of 2 to 3 read-only connections and
  `spawn_blocking` in `search_conversations`, `get_conversation` and the export routes first.
- **R-2 Bounded event channel for a streamed chat (N-14): rejected for now.** `Emitter` is an unbounded sender
  used in more than a hundred places in the orchestrator with a non-async `send`; a bounded channel needs either
  `try_send` (events dropped) or awaiting in every place. The queue is bounded by the answer length.
- **R-3 Time limit on request headers (N-09): deferred.** `axum::serve` exposes no timer; it needs the gateway's
  own accept loop on `hyper-util` (two new direct dependencies and a copy of axum's shutdown logic). The cap on
  connections and the body timeout bound the damage; on a network the gateway is meant to sit behind the TLS
  proxy in `deploy/tls`, which has its own header timeout. Recorded as F-07 (accepted, low).
- **R-4 Lockout or per-address limit on failed tokens: rejected.** Behind the TLS proxy every client has the
  proxy's address, so one client with a wrong token would lock out everyone; tokens are at least 16 characters
  (`security.rs`), so guessing is not feasible at any rate the gateway can serve. Failures are logged and now
  counted (`nafs_auth_failures_total`) for an alert.
- **R-5 Cancelling a shadow request when its caller goes: rejected.** The gateway drops its shadow request when a
  real one starts and the real request then takes the shadow's slot over (Phase 30). Cancelling first would
  change that hand-over, and its cost cannot be measured on a loaded machine. Shadows keep the old behaviour.
- **R-6 `tower_governor`, `tower::load_shed`: not added.** Both are sound; the gateway needs the limit keyed by
  the token it has already matched, and the permit held for the life of a stream rather than until the response
  headers, which a middleware does not give. 120 lines of local code, no new dependency.
- **R-7 Per-address rate limit when auth is off: rejected.** Without tokens the gateway only listens on loopback
  (`check_bind`), where every caller has the same address and the Web UI polls freely.
- **R-8 Fair scheduling between users in the engine, priority for short requests: deferred.** It changes who
  waits for whom in the decode loop; needs the quiet-machine benchmarks below before and after.
- **R-10 Cursor pagination on `/v1/conversations`, `/v1/kb`, `/v1/fs/ls` (N-21): deferred.** A cursor needs a
  stable order and a keyed query in `nafs-memory` and `nafs-kb`, which are outside this change; a cursor faked in
  the gateway by slicing the full list would cost what the full list costs. `/v1/conversations?limit=` exists.
- **R-11 Short-lived ticket for the socket: not added.** The subprotocol carries the token out of the URL with no
  new state or endpoint; a ticket would add both for the same result.
- **R-9 Any change to decode or prefill kernels, thread counts or sampling defaults: not done.** Load average was
  25 to 100 during this work; a tokens-per-second number taken now is noise. To measure later on a quiet machine:
  `scripts/perf_100.py` (end to end), `scripts/batch_scaling.py` and `scripts/concurrency_ab.py` (slots), and
  `scripts/gateway_load_test.py --burst 500` (gateway only, no model).

## 7. Test criteria

| Requirement | Test | Passes when |
| --- | --- | --- |
| NFR-471 | `limits::tests::a_full_gateway_answers_503_and_a_finished_request_frees_its_slot`; load L1, L2 | at the cap: 503 `E_OVERLOADED` + `Retry-After`, zero calls to the model server; invalid request still 400; after a burst of 24 (cap 2) in-flight count returns to 0 |
| NFR-471 | `limits::tests::a_client_that_disconnects_frees_its_slot_and_stops_the_model_call`; load L3 | for `/v1/chat` and `/v1/chat/stream`: after the client closes, the slot is free and the mock model server sees its call dropped, long before its 120 s hold ends |
| NFR-472 | `limits::tests::a_bucket_allows_its_burst_then_its_rate`, `a_token_is_held_to_its_burst_and_told_how_long_to_wait`; load L4 | burst served, next 429 with `Retry-After: 1` at 60/min, served again after the wait; missing or wrong token 401 |
| NFR-473 | `limits::tests::shutdown_lets_a_request_in_flight_finish`, `shutdown_does_not_wait_past_its_grace`; load L6, L7 | request in flight is answered and the server stops although an idle connection is open; with a 120 s request and a 1 s grace the server stops after the grace |
| NFR-474 | `limits::tests::liveness_readiness_and_the_headers_on_every_response`; ST-27, ST-28 | `/livez` 200; `/readyz` 503 `not_ready` with dead model servers; `/healthz` 200 `degraded`; 20 health calls make at most 8 backend calls |
| NFR-475 | same test; ST-29, ST-30, ST-31 | id echoed when plain, replaced otherwise; `nosniff` everywhere; `no-store` on `/v1`; a 403 carries an id |
| NFR-476 | `limits::tests::the_listener_holds_no_more_connections_than_its_cap`, `a_body_that_stops_arriving_is_given_up_on` | second connection not accepted until the first closes; stalled body answered 4xx after the pause |
| NFR-477 | `models::tests::curl_is_held_to_https_and_cannot_stall_for_ever`; ST-32 | the arguments are present on every call |
| NFR-478 | `nafs-smiley-server` `a_caller_that_leaves_ends_the_wait_for_the_engine`, `the_waiting_room_is_on_top_of_the_slots` | the wait ends and the engine's route is closed without a token; cap = slots + waiting |

### Results (2026-12-25, debug build, machine under load)

- `cargo test -p nafs-gateway`: 45 passed, 0 failed (12 of them new in `limits::tests`, 1 new in `models::tests`, `security::tests::bind_policy` extended).
- `cargo test -p nafs-smiley-server`: 5 passed, 0 failed (2 new). `cargo test -p nafs-core`: 89 + 44 passed.
- `cargo clippy -p nafs-gateway -p nafs-core -p nafs-smiley-server --all-targets --no-deps -- -D warnings`: clean.
- `scripts/gateway_load_test.py`: 7/7. A burst of 200 chat requests against a cap of 4: 196 refused with 503, the
  slowest refusal after 50 ms, 4 admitted, no slot held afterwards. Model-free routes while every chat slot was
  busy: p50 1 ms, p95 1 ms over 150 requests. SIGTERM with a request in flight: answered, exit code 0 after 2.0 s.
  SIGTERM with a two-minute request and a 2 s grace: exit code 0 after 2.0 s.
- ST-27..ST-33 against a private gateway with no model servers: 7/7. A burst of 96 against the default cap of 64:
  32 refused at the door, 64 answered 503 by the failed backend call, in-flight count back to 0.

The load figures say the limits work and that refusing is cheap; they are not a throughput measurement.

Not verified without a live model: the engine server's behaviour end to end (a real prompt cancelled during
prefill, the 503 path under real load, SIGTERM during decoding), and any effect of these changes on latency. The
gateway tests run against a mock model server that waits and then fails, so they cover admission, cancellation and
shutdown, not answers.

## 8. Client change for the socket token (not applied here: `nafs-web` and `desktop` are outside this change)

Web (`rust/crates/nafs-web/assets/app.js`, where the room socket is opened): drop `&token=` from the URL and pass
the protocols as the second argument.

```js
const b64u = (s) => btoa(String.fromCharCode(...new TextEncoder().encode(s))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
ws = new WebSocket(`${proto}://${location.host}/ws/rooms/${id}?user=${encodeURIComponent(user)}`, tok ? ['nafs.v1', 'nafs.token.' + b64u(tok)] : ['nafs.v1']);
```

Desktop: add the request header `Sec-WebSocket-Protocol: nafs.v1, nafs.token.<base64url(token), no padding>` to
the handshake and remove `token=` from the query (a native client may also simply send
`Authorization: Bearer <token>`, which the socket route has always accepted). The server answers
`Sec-WebSocket-Protocol: nafs.v1`. Not verified in a browser.
