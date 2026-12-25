<div align="center">

<h1>tidecurl</h1>

[![GitHub][github-badge]][github-url]
[![Crates.io][crates-badge]][crates-url]
[![Docs.rs][docs-badge]][docs-url]
[![CI][ci-badge]][ci-url]
[![Coverage][codecov-badge]][codecov-url]
[![License][license-badge]](#license)

**The umbrella Rust SDK and shared Sans-I/O protocol utility layer for the TideSift `*curl` client family.**

Pure `no_std` protocol primitives shared across every venue SDK, plus a feature-gated facade for composing multiple venues in one binary.

</div>

---

## Introduction

`tidecurl` hosts three workspace crates:

| Crate | Role |
|---|---|
| [`tidecurl`] | Umbrella facade re-exporting `tidecurl-utils`, optional `tidecurl-transport`, and future per-venue `*curl` SDKs behind feature flags |
| [`tidecurl-utils`] | Shared `#![no_std]` (`alloc`/`std` independent), `#![forbid(unsafe_code)]`, zero-crypto Sans-I/O protocol utilities used across the `*curl` family |
| [`tidecurl-transport`] | Shared `#![forbid(unsafe_code)]` Layer 2 HTTP (`ureq`, `reqwest`) and WebSocket (`tungstenite`, `tokio-tungstenite`) transport abstractions and drivers |

### What Lives in `tidecurl-utils`

- **HTTP primitives (`http`):** `HttpMethod`, `EncodedBody<A>`, `HttpStatusError<A>`, wire-order-preserving `QueryBuilder<A>`, RFC 3986 uppercase percent-encoding, and the pluggable `JsonCodec` / `SerdeJson` seam.
- **Strict RFC 3986 URI seam (`uri`):** validated HTTP(S)/WS(S) endpoint parsing (`ValidatedEndpoint<A>`) with redacted `Debug` (interim bridge over `fluent-uri` until `slatetrade/fulmar` lands native RFC 3986 support).
- **Rate limiting & clocks (`rate_limit`, `clock`):** clock-free sliding-window weight budget (`SlidingWindowBudget<A>`) and signed clock-skew tracker (`ClockOffsetTracker`).
- **WebSocket & book state (`ws`, `book`):** `HeartbeatTracker`, `SequenceTracker`, `SubscriptionSet<T, A>`, and deterministic `BTreeMap`-backed `L2Book<P, S>`.
- **Zero-alloc serde & codecs (`serde_ext`, `hex`, `base64`):** `StackStr`, `strict-serde`-aware integer string codecs, order-preserving `BufferedValue`, `jiff` timestamp codecs, SIMD-accelerated hex (`const-hex`), and SIMD-accelerated Base64 (`base64-simd`).
- **Custom allocators (`core::alloc::Allocator`):** allocating protocol and transport types parameterize over `A: Allocator = Global` with `*_in` / `with_capacity_in` constructors while preserving default-`Global` ergonomics.

## Status

**Pre-release (`0.0.2`).** Under active development; the public API may change before `1.0`.

## MSRV

MSRV: **1.100** (Edition 2024, for `core::alloc::Allocator`). The MSRV may be raised in a minor release.

## License

`tidecurl` is under the terms of both the MIT license and the Apache License (Version 2.0).

See [LICENSE-APACHE](LICENSE-APACHE), [LICENSE-MIT](LICENSE-MIT) for details.

Copyright (c) 2026 TideSift Authors.

[`tidecurl`]: https://crates.io/crates/tidecurl
[`tidecurl-utils`]: https://crates.io/crates/tidecurl-utils
[`tidecurl-transport`]: https://crates.io/crates/tidecurl-transport
[github-badge]: https://img.shields.io/badge/github-tidesift%2Ftidecurl-164E63?style=flat-square&logo=github&logoColor=67E8F9&labelColor=09121F
[crates-badge]: https://img.shields.io/crates/v/tidecurl?style=flat-square&logo=rust&logoColor=67E8F9&label=crates.io&labelColor=09121F&color=0891B2
[docs-badge]: https://img.shields.io/docsrs/tidecurl?style=flat-square&logo=docsdotrs&logoColor=67E8F9&label=docs.rs&labelColor=09121F&color=0E7490
[ci-badge]: https://img.shields.io/github/actions/workflow/status/tidesift/tidecurl/ci.yml?branch=main&style=flat-square&logo=githubactions&logoColor=67E8F9&label=ci&labelColor=09121F
[codecov-badge]: https://img.shields.io/codecov/c/github/tidesift/tidecurl?style=flat-square&logo=codecov&logoColor=22D3EE&label=coverage&labelColor=09121F
[license-badge]: https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-1E3548?style=flat-square&labelColor=09121F

[github-url]: https://github.com/tidesift/tidecurl
[crates-url]: https://crates.io/crates/tidecurl
[docs-url]: https://docs.rs/tidecurl
[ci-url]: https://github.com/tidesift/tidecurl/actions/workflows/ci.yml
[codecov-url]: https://app.codecov.io/gh/tidesift/tidecurl
