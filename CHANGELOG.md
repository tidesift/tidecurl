# Changelog

All notable changes to this project will be documented in this file.

## Unreleased

- Add `WsCloseFrame` and `WsEnd` plus default `handshake()` and `end()` methods on `SyncWsTransport` and `AsyncWsTransport` in `tidecurl-transport` (re-exported through `tidecurl::transport`), retaining the WebSocket upgrade response and peer close frame or EOF reason in `TungsteniteTransport` and `TokioTungsteniteTransport` without changing `read_frame()` return values, while omitting handshake headers from `Debug` output.

## 0.0.2 (2026-12-25)

- Change of behaviour: add `DEFAULT_USER_AGENT` (`tidecurl/<version>`) in `tidecurl-transport` and initialize `HttpClientOptions::new()`, `HttpClientOptions::default()`, `WsConnectOptions::new()`, `WsConnectOptions::from_endpoint()`, `UreqTransport::new()`, and `ReqwestTransport::new()` with it; calling `without_user_agent()` now sends no `User-Agent` header across all four transports (`ureq`, `reqwest`, `tungstenite`, `tokio-tungstenite`), while per-request and default `User-Agent` headers keep precedence over the option.
- Add `RawHttpResponse::decode_with` and `FailedResponse<E>` in `tidecurl-transport` so decoding preserves HTTP status, version, and headers (`http::Response<T>`) on success and retains the full boxed `RawHttpResponse` alongside the decode error on failure, while redacting response body bytes and `set-cookie` header values in `Debug` output for both `RawHttpResponse` and `FailedResponse`.
- Add `tidecurl-transport` workspace crate with shared transport-agnostic HTTP (`HttpClientOptions`, `RawHttpRequest`, `RawHttpResponse`, `SyncHttpTransport`, `AsyncHttpTransport`) and WebSocket (`WsConnectOptions`, `ReconnectPolicy`, `WsFrame`, `SyncWsTransport`, `SyncWsConnector`, `AsyncWsTransport`, `AsyncWsConnector`) primitives plus feature-gated `ureq`, `reqwest`, `tungstenite`, and `tokio-tungstenite` (`rustls` + `aws-lc-rs` + `webpki-roots`) drivers.
- Re-export `tidecurl-transport` from the `tidecurl` umbrella crate behind the `transport`, `ureq`, `reqwest`, `tungstenite`, and `tokio-tungstenite` features.

## 0.0.1 (2026-12-17)

- Initialize the `tidecurl` workspace with `tidecurl-utils` and the `tidecurl` umbrella crate.
- Add `no_std`-first shared protocol utilities in `tidecurl-utils`: HTTP method/body/status/query/JSON codec primitives, sliding-window rate-limit budgets, signed clock-offset tracking, WebSocket heartbeat/sequence/subscription helpers, generic deterministic `L2Book`, `strict-serde` and `jiff` serde helpers, strict RFC 3986 endpoint/percent-encoding helpers (`uri`), SIMD-accelerated hex (`hex`), and SIMD-accelerated Base64 (`base64`).
