#![doc = include_str!("../README.md")]
#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![cfg_attr(docsrs, allow(unused_attributes))]

#[cfg(all(not(feature = "std"), test))]
#[allow(unused_extern_crates, reason = "unit tests use std in no_std builds")]
extern crate std;

/// The version of this crate, as `Cargo.toml` declares it.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Shared `#![no_std]` Sans-I/O protocol utilities for the TideSift `*curl` client family.
pub use tidecurl_utils as utils;

/// Shared HTTP and WebSocket Layer 2 transport adapters (`ureq`, `reqwest`, `tungstenite`,
/// `tokio-tungstenite`).
#[cfg(feature = "transport")]
#[cfg_attr(docsrs, doc(cfg(feature = "transport")))]
pub use tidecurl_transport as transport;

#[cfg(test)]
mod tests {
  #[test]
  fn reexports_utils() {
    assert_eq!(crate::VERSION, env!("CARGO_PKG_VERSION"));
    assert_eq!(crate::utils::HttpMethod::Get.as_str(), "GET");
  }

  #[cfg(feature = "transport")]
  #[test]
  fn reexports_transport() {
    assert!(!crate::transport::VERSION.is_empty());
    assert_eq!(
      crate::transport::DEFAULT_USER_AGENT,
      concat!("tidecurl/", env!("CARGO_PKG_VERSION"))
    );
    let _: fn(&crate::transport::FailedResponse<()>) -> &() =
      crate::transport::FailedResponse::error;
    let close = crate::transport::WsCloseFrame::new(1000, std::string::String::from("ok"));
    assert_eq!(close.code(), 1000);
    assert_eq!(close.reason(), "ok");
    assert!(crate::transport::WsEnd::Frame(close).is_frame());
    assert!(crate::transport::WsEnd::Eof.is_eof());
  }
}
