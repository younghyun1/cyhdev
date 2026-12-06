# HTTP and database runtime bounds

The backend serves HTTPS directly with axum-server and a single PostgreSQL pool. This document records the limits that keep slow or abusive clients from holding workers, sockets, or database connections, and how a restart drains. Code is authoritative; constants live next to their owners in `rust-be-template/src/init/` and `src/routers/middleware/`.

## Listener protocol bounds

`init/http_server.rs` installs a Tokio timer on hyper's HTTP/1 and HTTP/2 builders for both the HTTPS listener and the port-80 redirect listener. Without a timer hyper silently disables these limits. HTTP/1 request heads must arrive within 20 seconds; hyper arms the same timer while waiting for the next request on a keep-alive connection, so idle HTTP/1 connections also close after 20 seconds. HTTP/2 connections ping every 30 seconds and close after 20 seconds without an acknowledgement, allow 128 concurrent streams and 64 KiB of request headers, and keep hyper's 20 pending reset streams. TLS handshakes keep axum-server's 10-second deadline, and `TCP_NODELAY` remains as described in [HTTPS transport latency](https-transport.md).

Hyper has no idle timer for an HTTP/2 connection without streams, and a client that completes TLS but sends nothing is not covered by the header timer. Those connections are bounded by admission instead: `init/connection_acceptor.rs` admits each TCP connection before TLS through a limiter shared by both listeners, 4,096 open connections in total and 64 per IPv4 address or IPv6 /64 by default. A refused socket is closed without a handshake. The permit lives inside the stream, so upgraded WebSockets stay counted. `HTTP_MAX_CONNECTIONS` and `HTTP_MAX_CONNECTIONS_PER_IP` override the defaults; invalid values abort startup, and the total should stay below the process descriptor limit.

## Request rate limits

`util/request_rate_limit.rs` restores the historical budget: each client may burst 1,024 requests, then replenish one request every 63 ms (about 15.87 requests/second). One process-local limiter covers the HTTPS API, Swagger, static assets, unknown paths, unsupported methods, and port-80 redirects. Admission precedes body reading and feature work. Rejection returns HTTP 429 with the normal JSON error shape, `Retry-After` rounded up to whole seconds, and `Cache-Control: no-store`. Browser security headers still cover HTTPS rejections. This is a replenishing request budget, not a persistent ban.

Minecraft namespaces `/api/minecraft`, `/api/admin/minecraft`, and `/minecraft`, including their segment-delimited descendants, bypass only this request budget. Prefix collisions such as `/minecraftish` remain limited. Minecraft authorization, origin checks, body limits, worker admission, connection limits, and deadlines still apply. Each exempt route that does work has an admission bound of its own: seed tiles admit 64 requests and four PNG encodes, world queries share one nonwaiting slot, and the public waypoint list, the only exempt route that reads PostgreSQL without a login, admits four concurrent reads and answers the rest with HTTP 429 and a one-second `Retry-After`.

Client addresses use the existing trusted-proxy resolver; forwarding headers from an untrusted peer cannot select a different bucket. IPv4-mapped addresses are canonicalized and IPv6 addresses aggregate by /64. A concurrent table admits at most 16,384 networks, including in-flight reservations. Each entry retains one IP key and one replenishment timestamp, allowing 1 MiB for raw entries at a conservative 64 bytes per entry, plus bounded hash-bucket overhead. At capacity, novel clients receive HTTP 429 with a one-second retry hint. Existing clients retain their budgets. Cleanup removes only fully replenished entries, at most one table scan per second under capacity pressure; traffic cannot evict an active budget to reset it. An exhausted burst fully replenishes after 64.512 seconds without further admitted requests. Restart clears request budgets, as with the previous process-local limiter.

## Request deadlines

`routers/middleware/request_deadline.rs` wraps the whole router, including static assets and the squaremap files. The deadline covers the handler future and therefore body reading; an expired request returns 503 with `no-store`. Separately, a request body that produces no frame for the idle limit fails, so a stalled upload ends long before a large upload deadline.

| Routes | Deadline | Body idle limit |
| --- | --- | --- |
| Ordinary API, static, map, and WebSocket handshake requests | 30 s | 30 s |
| `/api/admin/*` | 120 s | 30 s |
| `POST` photograph, profile-picture, WASM module, and WASM asset uploads | 15 min | 60 s |
| `POST /api/photographs/batch-upload` (1 GiB limit) | 60 min | 60 s |

Upload deadlines assume roughly 1.4 to 2.4 Mbit/s for a full-size body. Client-supplied `Upgrade` headers never disable these limits. WebSocket handshakes use the ordinary deadline; sessions run after the 101 response and carry their own limits. Response streaming after the head is not timed; HTTP/2 pings and the connection caps bound clients that stop reading.

## WebSocket limits

The host-stats socket (`features/server_status/api/host_stats.rs`) admits 256 sockets and four per client network, limits inbound frames and messages to 1 KiB with a 4 KiB read buffer, writes each 20-byte sample with a five-second deadline, pings every 30 seconds, and closes a socket that sends nothing, including pongs, for 75 seconds. Live-chat socket limits belong to that feature.

## Graceful shutdown

SIGTERM or Ctrl-C stops both listeners from accepting and gives in-flight requests 10 seconds before axum-server closes the remaining connections. Upgraded WebSockets are not part of that drain and end when the process exits. After the listeners stop, `init/shutdown.rs` runs an ordered list of hooks with a shared 10-second budget and at most five seconds each; a hook that fails or overruns is logged and the next one still runs while budget remains. The current hooks close open calls, flush visitor logs, flush photograph view counts, and flush blog view counts, in that order. Add further hooks to `server_shutdown_hooks` with a name and an async closure in the required order.

The process then stops its runtime through `init/runtime.rs`, which waits at most three seconds (`BLOCKING_EXIT_GRACE`) for running `spawn_blocking` closures instead of Tokio's unbounded wait on drop. An image encode, log compression, or index task still running after that is abandoned: its request was already cut by the drain, batch staging directories are swept at the next start, and a partly compressed log is redone by the next daily run. Exit therefore normally takes at most the 10-second drain, the 10-second hook budget, and the 3-second grace; a listener task that does not report after its connections were closed is abandoned 15 seconds after its wait began. Give the service supervisor a stop timeout of 30 seconds or more. The log writer is flushed after the runtime stops, so the final shutdown lines reach the file.

## Scheduled jobs and object storage

`jobs/job_funcs/periodic.rs` runs every maintenance job from one loop. Each mark is derived from the wall clock and the previous mark, so a slow run or a forward clock step skips marks and logs one warning instead of leaving the schedule behind, a wall clock that trails the monotonic sleep cannot run a mark twice, and a clock set back by a period or more is followed instead of waited out. Jobs that wait on a remote peer other than the database are cancelled at a limit and resume at the next mark: media cleanup retries after 6 minutes, the OIDC key refresh after 2 minutes, and retention notifications after 10 minutes, the length of their delivery claim. Jobs that touch only memory, local files, or PostgreSQL are never cancelled, because several settle a buffer or counter after an await and dropping them midway would lose or double count work; the pool and statement timeouts below bound their database waits, and a run still in flight after one minute (30 minutes for log compression) is reported at doubling intervals. A scheduler that fails is restarted after a delay that doubles to 60 seconds and starts over once it has run for more than a minute.

The media S3 client carries a 3.1-second connect timeout and a 15-minute attempt and read timeout. The SDK starts both when the request is sent, so they must cover the upload of a full-size body on the slow link the upload deadline assumes. A delete has no body and is additionally cut at 30 seconds, reported as a retryable failure so the cleanup ledger tries it again.

## Database pool

Each accepted `/api/healthcheck/state` request performs a fresh version/latency query and returns `no-store`; neither measurements nor failures are cached. The query timer still excludes pool checkout. Health probes admit at most four database operations, reject saturation without queueing, and stop the caller waiting after two seconds. The spawned operation retains its permit until completion even when the HTTP caller times out or disconnects, so cancellation cannot admit additional unfinished queries. The pool checkout and PostgreSQL statement timeouts below bound the remaining work.

`init/db_pool.rs` builds the request and job pool with `DB_POOL_MAX_SIZE` connections (default 24, valid 1 to 256), a minimum of four idle connections, and a two-second checkout timeout. Pooled sessions receive `statement_timeout=30s`, `lock_timeout=5s`, and `idle_in_transaction_session_timeout=60s` through the libpq `options` startup parameter, so no extra round trip is needed. The migration runner uses the plain URL and keeps PostgreSQL's unbounded defaults, which covers migration backfills such as the visitor-board projection. A `DB_URL` that already sets `options` is rejected.

No current request or job path needs a longer per-transaction `SET LOCAL statement_timeout`. The longest statements are startup reads (live-chat history is capped at 50,000 rows, the blog cache is one query, and the visitor board now reads a small projection table) and the i18n source synchronization, which upserts at most 1,000 rows per statement in one transaction and skips unchanged values. A future bulk path that needs more time should set `SET LOCAL statement_timeout` inside its own transaction rather than raising the pool default.

bb8 still validates each checkout, but with diesel-async's local broken-connection check (transaction manager state and the tokio-postgres client's closed flag) instead of a `SELECT 1` round trip. A connection whose server went away while idle is discarded at checkout. Database URL components are percent-decoded when parsed from `DB_URL` and percent-encoded when built, so reserved characters in credentials and names reach libpq and tokio-postgres intact; Unix socket directories travel as the `host` query parameter.

## Verification

Unit tests cover the exact request burst/refill boundaries, sustained ten-click/second refreshes, concurrent tracking capacity, IPv6 grouping, shared HTTP surfaces, Minecraft exemptions, header spoofing, rejection before body reading, and fresh probe timeout/cancellation bounds. They also cover header-read and idle keep-alive timeouts, connection refusal and slot release over real sockets, request classification, deadline and stalled-body behavior, host-stats socket idle and size limits, shutdown hook ordering and budgets, exit within the blocking-work grace, scheduler marks across overruns and lagging clocks, run limits, S3 timeouts, pool settings, and URL encoding. `tests/integration/postgres/runtime_bounds.rs` checks the pooled session settings against PostgreSQL 18 and that the migration connection stays unbounded.
