# Changelog

All notable changes to this project will be documented in this file.

## Unreleased

## 0.0.1 (2026-12-17)

- Initialize the `tidecurl` workspace with `tidecurl-utils` and the `tidecurl` umbrella crate.
- Add `no_std`-first shared protocol utilities in `tidecurl-utils`: HTTP method/body/status/query/JSON codec primitives, sliding-window rate-limit budgets, signed clock-offset tracking, WebSocket heartbeat/sequence/subscription helpers, generic deterministic `L2Book`, `strict-serde` and `jiff` serde helpers, strict RFC 3986 endpoint/percent-encoding helpers (`uri`), SIMD-accelerated hex (`hex`), and SIMD-accelerated Base64 (`base64`).
