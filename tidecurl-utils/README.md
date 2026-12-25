<div align="center">

<h1>tidecurl-utils</h1>

[![GitHub][github-badge]][github-url]
[![Crates.io][crates-badge]][crates-url]
[![Docs.rs][docs-badge]][docs-url]
[![CI][ci-badge]][ci-url]
[![Coverage][codecov-badge]][codecov-url]
[![License][license-badge]](#license)

**Shared `#![no_std]` Sans-I/O protocol utilities for the TideSift `*curl` client family.**

</div>

---

## Overview

`tidecurl-utils` provides pure, transport-blind, zero-crypto building blocks shared across the TideSift `*curl` SDKs:

- `http` — `HttpMethod`, `EncodedBody<A>`, `HttpStatusError<A>`, wire-order `QueryBuilder<A>`, RFC 3986 uppercase percent-encoding, and the pluggable `JsonCodec` / `SerdeJson` seam.
- `uri` *(feature `uri`)* — strict RFC 3986 HTTP(S)/WS(S) endpoint parsing (`ValidatedEndpoint<A>`) and percent-encoding with redacted `Debug` output.
- `rate_limit` — deterministic, clock-free sliding-window weight budget (`SlidingWindowBudget<A>`).
- `clock` — deterministic signed server clock-offset tracking (`ClockOffsetTracker`).
- `ws` — transport-blind `HeartbeatTracker`, `SequenceTracker`, and `SubscriptionSet<T, A>`.
- `book` — deterministic `BTreeMap`-backed `L2Book<P, S>` with allocator-aware depth queries.
- `serde_ext` *(feature `serde`)* — `StackStr`, `strict-serde`-aware integer string codecs, order-preserving `BufferedValue`, and optional `jiff` timestamp codecs *(feature `jiff`)*.
- `hex` *(feature `hex`)* — SIMD-accelerated hex encoding and decoding (`const-hex`), including `*_in` allocator-aware helpers.
- `base64` *(feature `base64`)* — SIMD-accelerated Base64 encoding and decoding (`base64-simd`), including `*_in` allocator-aware helpers.

## Feature Tiers

- `default = ["std"]`
- `alloc` and `std` are independent tiers; compiling with `--no-default-features` yields bare `no_std` without allocation.
- Optional features (`serde`, `strict-serde`, `jiff`, `uri`, `hex`, `base64`) never implicitly enable `alloc` or `std`.
- Requires Rust **1.100+** for `core::alloc::Allocator` and `packvec` 0.2.

## License

Dual-licensed under `MIT OR Apache-2.0`.

[github-badge]: https://img.shields.io/badge/github-tidesift%2Ftidecurl-164E63?style=flat-square&logo=github&logoColor=67E8F9&labelColor=09121F
[crates-badge]: https://img.shields.io/crates/v/tidecurl-utils?style=flat-square&logo=rust&logoColor=67E8F9&label=crates.io&labelColor=09121F&color=0891B2
[docs-badge]: https://img.shields.io/docsrs/tidecurl-utils?style=flat-square&logo=docsdotrs&logoColor=67E8F9&label=docs.rs&labelColor=09121F&color=0E7490
[ci-badge]: https://img.shields.io/github/actions/workflow/status/tidesift/tidecurl/ci.yml?branch=main&style=flat-square&logo=githubactions&logoColor=67E8F9&label=ci&labelColor=09121F
[codecov-badge]: https://img.shields.io/codecov/c/github/tidesift/tidecurl?style=flat-square&logo=codecov&logoColor=22D3EE&label=coverage&labelColor=09121F
[license-badge]: https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-1E3548?style=flat-square&labelColor=09121F

[github-url]: https://github.com/tidesift/tidecurl
[crates-url]: https://crates.io/crates/tidecurl-utils
[docs-url]: https://docs.rs/tidecurl-utils
[ci-url]: https://github.com/tidesift/tidecurl/actions/workflows/ci.yml
[codecov-url]: https://app.codecov.io/gh/tidesift/tidecurl
