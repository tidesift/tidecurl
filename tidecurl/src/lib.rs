#![doc = include_str!("../README.md")]
#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![cfg_attr(docsrs, allow(unused_attributes))]

/// The version of this crate, as `Cargo.toml` declares it.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Shared `#![no_std]` Sans-I/O protocol utilities for the TideSift `*curl` client family.
pub use tidecurl_utils as utils;

#[cfg(test)]
mod tests {
  #[test]
  fn reexports_utils() {
    assert_eq!(crate::VERSION, env!("CARGO_PKG_VERSION"));
    assert_eq!(crate::utils::HttpMethod::Get.as_str(), "GET");
  }
}
