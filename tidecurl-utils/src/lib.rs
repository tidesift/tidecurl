#![doc = include_str!("../README.md")]
#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![cfg_attr(docsrs, allow(unused_attributes))]

#[cfg(all(not(feature = "std"), not(test), feature = "alloc"))]
extern crate alloc as std;

#[cfg(all(not(feature = "std"), test))]
#[allow(unused_extern_crates, reason = "unit tests use std in no_std builds")]
extern crate std;

/// The version of this crate, as `Cargo.toml` declares it.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Re-exported standard allocator trait and error type from `core::alloc`.
pub use core::alloc::{AllocError, Allocator};
/// Re-exported default global allocator from `alloc` / `std`.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "alloc"))))]
pub use std::alloc::Global;

/// Compact byte and UTF-8 string handles shared across the TideSift `*curl` family.
pub use packvec::{Bytes, BytesMut, Utf8Bytes, Utf8BytesMut};

/// Converts an owned `String` into [`Utf8Bytes`], falling back to copying on targets without
/// pointer-width atomics.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "alloc"))))]
#[inline]
pub fn utf8_from_string(value: std::string::String) -> Utf8Bytes {
  #[cfg(target_has_atomic = "ptr")]
  {
    Utf8Bytes::from(value)
  }
  #[cfg(not(target_has_atomic = "ptr"))]
  {
    Utf8Bytes::copy_from_str(value.as_str())
  }
}

/// SIMD-accelerated Base64 encoding and decoding helpers.
#[cfg(feature = "base64")]
#[cfg_attr(docsrs, doc(cfg(feature = "base64")))]
pub mod base64;
/// Generic deterministic `BTreeMap`-backed L2 order book state.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "alloc"))))]
pub mod book;
/// Deterministic signed server clock-offset tracking.
pub mod clock;
/// SIMD-accelerated hexadecimal encoding and decoding helpers.
#[cfg(feature = "hex")]
#[cfg_attr(docsrs, doc(cfg(feature = "hex")))]
pub mod hex;
/// Transport-blind HTTP request/response primitives, query encoding, and pluggable JSON codec seam.
pub mod http;
/// Deterministic clock-free sliding-window weight rate-limit budget.
pub mod rate_limit;
/// Zero-allocation `no_std` serde, `strict-serde`, and optional `jiff` timestamp helpers.
#[cfg(feature = "serde")]
#[cfg_attr(docsrs, doc(cfg(feature = "serde")))]
pub mod serde_ext;
/// Strict RFC 3986 HTTP(S)/WS(S) endpoint parsing and percent-encoding seam.
#[cfg(feature = "uri")]
#[cfg_attr(docsrs, doc(cfg(feature = "uri")))]
pub mod uri;
/// Venue-agnostic Sans-I/O WebSocket heartbeat, sequence, and subscription state helpers.
pub mod ws;

#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "alloc"))))]
pub use book::L2Book;
pub use clock::ClockOffsetTracker;
pub use http::{
  BufferTooSmallError, CONTENT_TYPE_JSON, HttpMethod, ParseHttpMethodError, PercentEncodeUnreserved,
};
#[cfg(all(feature = "serde", any(feature = "std", feature = "alloc")))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "serde", any(feature = "std", feature = "alloc"))))
)]
pub use http::{DefaultJsonCodec, JsonCodec, JsonError, SerdeJson};
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "alloc"))))]
pub use http::{EncodedBody, HttpStatusError, QueryBuilder};
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "alloc"))))]
pub use rate_limit::SlidingWindowBudget;
pub use rate_limit::{SlidingWindowConfig, parse_retry_after_secs};
#[cfg(all(feature = "uri", any(feature = "std", feature = "alloc")))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "uri", any(feature = "std", feature = "alloc"))))
)]
pub use uri::ValidatedEndpoint;
#[cfg(feature = "uri")]
#[cfg_attr(docsrs, doc(cfg(feature = "uri")))]
pub use uri::{EndpointRef, EndpointScheme, EndpointUrlError};
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "alloc"))))]
pub use ws::SubscriptionSet;
pub use ws::{HeartbeatAction, HeartbeatConfig, HeartbeatTracker, SequenceGap, SequenceTracker};

#[cfg(test)]
mod tests;
