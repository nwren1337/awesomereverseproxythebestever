# Ferrite Proxy — Minimal Dependencies Architecture (Markdown)

A production-shaped reverse proxy in Rust with **minimal dependencies**. We rely on `tokio` + `hyper` for async I/O and HTTP codecs; **everything else (pools, routing, retries, circuit breaking, rate limiting, backpressure, metrics)** is implemented in-house to maximize learning.

---

## 0) Goals

* HTTP/1.1 + HTTP/2 (server & client) using `hyper`; optional TLS via `rustls` (manually wired).
* Hand-rolled: connection pools (H1/H2), router (host+prefix), retry policy, circuit breaker, token-bucket rate limiting, backpressure, and a tiny metrics registry.
* Clean multi-crate workspace; testable units; observable with a built-in Prometheus-style `/metrics` endpoint.

**Non-Goals (v1):** HTTP/3, Lua/WASM filters, dynamic plugin sandboxing.

---

## 1) Dependencies

* **Required:** `tokio`, `hyper`, `http`, `http-body`
* **Optional later:** `rustls` (TLS), `tokio-rustls`
* **Dev only:** `thiserror`, `anyhow` (or roll minimal error types), `tracing` (basic JSON logs)

> No `tower`, no 3rd-party metrics, no routing/pooling libraries.

---

## 2) Workspace Layout

```
ferrite-proxy/
├─ Cargo.toml                # [workspace]
├─ crates/
│  ├─ ferrite-core/          # shared types, error taxonomy, request ctx, backpressure, tiny metrics
│  ├─ ferrite-router/        # radix-trie host/prefix matcher + route policies
│  ├─ ferrite-client/        # outbound connection pools (H1/H2), load balancer, retries, circuit breaker
│  ├─ ferrite-server/        # inbound HTTP server, graceful drain, basic logging
│  ├─ ferrite-admin/         # /health, /ready, /metrics (renders from core metrics)
│  └─ ferrite-bin/           # main binary wiring
└─ README.md
```

---

## 3) Config (YAML)

```yaml
listen: "0.0.0.0:8080"
admin_listen: "127.0.0.1:9900"
http2: true

global_max_inflight: 4096

routes:
  - name: api
    match: { host: "api.example.com", prefix: "/v1" }
    upstreams:
      - "http://10.0.0.5:8081"
      - "http://10.0.0.6:8081"
    policy:
      timeout_ms: 5000
      max_retries: 1
      per_route_max_inflight: 512
      rate_limit_rps: 2000
  - name: default
    match: { prefix: "/" }
    upstreams: ["http://127.0.0.1:9000"]
    policy:
      timeout_ms: 10000
      max_retries: 0
      per_route_max_inflight: 2048
```

Validation rules: unique route names; non-overlapping ambiguous prefixes; valid URIs; sane limits.

---

## 4) Core Components & Interfaces

### 4.1 `ferrite-core`

```rust
// Request IDs, deadlines, budgets, error taxonomy, tiny metrics
use std::{sync::Arc, time::{Duration, Instant}};
use http::{Request, Response};
use http_body::Body;

#[derive(Clone, Debug)]
pub struct RequestId(pub u128);

#[derive(Clone)]
pub struct RequestCtx {
  pub id: RequestId,
  pub deadline: Option<Instant>,
  pub route: Arc<str>,
}

#[derive(Debug, thiserror::Error)]
pub enum ProxyError {
  #[error("route_not_found")] RouteNotFound,
  #[error("timeout")] Timeout,
  #[error("overloaded")] Overloaded,
  #[error("connect")] Connect,
  #[error("upstream_reset")] UpstreamReset,
  #[error("tls")] Tls,
  #[error("internal")] Internal,
}

#[derive(Clone)]
pub struct Budget(pub Arc<tokio::sync::Semaphore>);

pub trait ProxyService<B: Body> {
  type Fut: futures::Future<Output = Result<Response<B>, ProxyError>> + Send + 'static;
  fn call(&self, ctx: RequestCtx, req: Request<B>) -> Self::Fut;
}

// Tiny metrics: counters + fixed-bin histograms
pub mod metrics {
  use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
  pub struct Counter(pub AtomicU64);
  impl Counter { pub fn inc(&self, by: u64) { self.0.fetch_add(by, Relaxed); } }
  pub struct Histogram { pub bins: [AtomicU64; 20] } // pre-defined edges
  // render() → Prometheus text in admin crate
}
```

### 4.2 `ferrite-router`

* Data structure: **radix trie** keyed by `host` then longest `prefix`.
* Returns `(route_name, policy, upstream_set)`.

```rust
pub struct Policy { pub timeout: std::time::Duration, pub max_retries: u8, pub per_route_max_inflight: usize, pub rate_limit_rps: u32 }
pub trait Router: Send + Sync { fn route(&self, host: &str, path: &str) -> Option<(std::sync::Arc<str>, Policy, Upstreams)>; }
```

### 4.3 `ferrite-client` (hand-rolled algorithms)

**Connection Pool (HTTP/1.1)**

* Key = `(scheme, authority)`.
* State: `Vec<Option<Conn>>`, `idle: VecDeque<ConnId>`, `inflight: usize`, `waiters: VecDeque<oneshot::Sender<Conn>>>`.
* Acquire algorithm: reuse idle → create if below `max_conns` → else wait with timeout → else `Overloaded`.
* Release algorithm: push to idle or close if above `max_idle` or stale; background sweeper closes expired idle.

**HTTP/2 Pool**

* Maintain up to `M` h2 connections; each tracks `streams_inflight` and `max_concurrent_streams`; backpressure when saturated.

**Load Balancer**

* Implement: Round-Robin → Least-Inflight → **EWMA** latency (decay `alpha`), pick min score.

**Retry Policy**

* Retry only idempotent methods.
* Retry on `Connect`, `UpstreamReset`, and `503` (if `Retry-After` within budget).
* Backoff = `base * 2^n + jitter(0..base)`, capped.

**Circuit Breaker**

* Ring buffer of last `W` outcomes; `fail_ratio > T` → Open for `cooldown`.
* Half-open allows `k` probes; if successes dominate, close.

**Rate Limiter (Token Bucket)**

* Fields: `tokens`, `capacity`, `refill_per_sec`, `last_refill`.
* `try_take(n)` refills based on elapsed; fail if insufficient.

**Interfaces (sketch)**

```rust
pub struct PoolKey { pub authority: String, pub is_h2: bool, pub tls: bool }
pub struct ClientPool { /* maps PoolKey → H1Pool/H2Pool */ }
impl ClientPool {
  pub async fn send<B: http_body::Body + Send + 'static>(
    &self, ctx: ferrite_core::RequestCtx, upstream: &str, req: http::Request<B>
  ) -> Result<hyper::Response<hyper::Body>, ferrite_core::ProxyError> { /* … */ }
}
```

### 4.4 `ferrite-server`

* Accept TCP, enable H1/H2 via hyper server builder (no tower).
* For each request: build `RequestCtx` (id + deadline), check **global** and **per-route** budgets, check rate limiter; on success, delegate to `ferrite-client`.
* Map internal errors to HTTP: 503 overload, 504 timeout, 502 connect/reset, etc.
* Graceful drain: stop accepting, wait for in-flight with deadline.

### 4.5 `ferrite-admin`

* Endpoints: `/health`, `/ready`, `/metrics`.
* `/metrics` renders counters/histograms from `ferrite-core::metrics` into Prometheus text.

---

## 5) Backpressure & Overload

* **Global budget:** `Semaphore(N)` caps total in-flight.
* **Per-route budget:** `Semaphore(route.policy.per_route_max_inflight)`.
* **Queue discipline:** bounded waiter queues with per-request deadlines; if exceeded, `Timeout`; if queue full, `Overloaded`.

---

## 6) Error Mapping (stable ops)

* `Overloaded` → **503** (with `Retry-After: 1` hint)
* `Timeout` → **504**
* `Connect`/`UpstreamReset` → **502**
* `RouteNotFound` → **404**
* `Tls` → **502** (or 525 policy)
* `Internal` → **500**

All errors increment labeled counters and histograms.

---

## 7) Testing Plan

* **Unit:** router LPM invariants; pool acquire/release/eviction; breaker transitions; token bucket math; retry classifier.
* **Integration:** spawn upstream echos; inject slow/reset/fail; assert retries, budgets, and error codes.
* **Chaos:** kill upstream mid-stream; random timeouts; validate no leaks and correct backpressure.
* **Perf harness:** `wrk`/`h2load` scripts + p50/p95/p99; flamegraphs via `pprof-rs` (optional dev-only).

---

## 8) Milestones

**M0 (Day 1–2):** H1 end-to-end; router (host/prefix); global budget; H1 pool MVP; `/health`.

**M1 (Day 3–5):** Retries + backoff; per-route budgets; circuit breaker; `/metrics` with counters/histograms.

**M2 (Week 2):** H2 client pooling; EWMA load balancer; TLS (rustls) manually wired; graceful drain.

**M3 (Week 3):** Config hot-reload; perf pass; kernel tuning doc.

---

## 9) Build Notes

* Pin toolchain: `rustup override set stable`.
* Binaries: `cargo build --release`.
* Logging: basic JSON via `tracing` (or a tiny custom logger if you prefer zero deps for logs).

---

## 10) Implementation Tips

* Keep `unsafe` out; isolate to tiny FFI if ever needed.
* Prefer `Bytes` for body buffers; avoid unbounded channels.
* Make every background task cancellable; tie lifetimes to `Arc` owners.
* Measure before/after each feature (pool, retry, breaker) to see impact on p99.
