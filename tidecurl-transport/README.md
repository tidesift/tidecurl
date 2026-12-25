# tidecurl-transport

Shared HTTP and WebSocket Layer 2 transport abstractions and concrete drivers (`ureq`, `reqwest`,
`tungstenite`, `tokio-tungstenite`) for the TideSift `*curl` perpetual DEX client family.

Core message and option types (`RawHttpRequest<A>`, `RawHttpResponse<A>`, `FailedResponse<E, A>`,
`HttpClientOptions<A>`, `ResolvedHttpClientOptions<A>`, `WsConnectOptions<A>`,
`ResolvedWsConnectOptions<A>`, `WsFrame<A>`) parameterize over `core::alloc::Allocator` (defaulting
to `Global`) and require Rust **1.100+**.

## Features

All transport backends are optional and disabled by default (`default = []`), keeping core traits,
options, headers, frames, and reconnect policies lightweight:

| Feature | Enables |
|---|---|
| `ureq` | Synchronous HTTP transport (`UreqTransport`) backed by `ureq` 3 |
| `reqwest` | Asynchronous HTTP transport (`ReqwestTransport`) backed by `reqwest` 0.13 |
| `tungstenite` | Synchronous WebSocket transport (`TungsteniteTransport`, `TungsteniteConnector`) backed by `tungstenite` + `rustls` (`aws-lc-rs`, `webpki-roots`) |
| `tokio-tungstenite` | Asynchronous WebSocket transport (`TokioTungsteniteTransport`, `TokioTungsteniteConnector`) backed by `tokio-tungstenite` + `rustls` (`aws-lc-rs`, `webpki-roots`) |

## License

Dual-licensed under MIT or Apache-2.0.
