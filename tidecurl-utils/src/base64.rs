//! SIMD-accelerated Base64 encoding and decoding helpers backed by `base64-simd`.

#[cfg(any(feature = "std", feature = "alloc"))]
use core::alloc::Allocator;
#[cfg(any(feature = "std", feature = "alloc"))]
use std::{string::String, vec::Vec};

use base64_simd::AsOut as _;
use thiserror::Error;
use vitrina::View;

#[cfg(any(feature = "std", feature = "alloc"))]
use crate::{BytesMut, Utf8Bytes};

/// Base64 alphabet and padding configuration.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Default, View)]
#[view(view = copy, is(attrs(inline)))]
pub enum Base64Alphabet {
  /// RFC 4648 §4 standard alphabet (`+`, `/`) with `=` padding.
  #[default]
  Standard,
  /// RFC 4648 §4 standard alphabet (`+`, `/`) without `=` padding.
  StandardNoPad,
  /// RFC 4648 §5 URL-safe alphabet (`-`, `_`) with `=` padding.
  UrlSafe,
  /// RFC 4648 §5 URL-safe alphabet (`-`, `_`) without `=` padding.
  UrlSafeNoPad,
}

impl Base64Alphabet {
  #[inline]
  const fn engine(self) -> &'static base64_simd::Base64 {
    match self {
      Self::Standard => &base64_simd::STANDARD,
      Self::StandardNoPad => &base64_simd::STANDARD_NO_PAD,
      Self::UrlSafe => &base64_simd::URL_SAFE,
      Self::UrlSafeNoPad => &base64_simd::URL_SAFE_NO_PAD,
    }
  }
}

/// Error returned by Base64 validation, slice encoding, or decoding.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Error, View)]
#[view(view = copy, is(attrs(inline)))]
pub enum Base64Error {
  /// Input did not match the selected Base64 alphabet or padding rules.
  #[error("invalid Base64 input")]
  InvalidEncoding,
  /// Caller-supplied output slice was smaller than `needed` bytes.
  #[error("output buffer too small: needed {needed} bytes, available {available} bytes")]
  BufferTooSmall {
    /// Required output buffer capacity in bytes.
    needed: usize,
    /// Available output buffer capacity in bytes.
    available: usize,
  },
}

/// Returns the exact Base64 encoded length in bytes for an input of `input_len` bytes, or `None`
/// if `input_len` exceeds `usize::MAX / 2`.
#[inline]
pub const fn encoded_len(alphabet: Base64Alphabet, input_len: usize) -> Option<usize> {
  if input_len > usize::MAX / 2 {
    return None;
  }
  Some(alphabet.engine().encoded_length(input_len))
}

/// Computes the exact decoded byte length for a valid Base64 slice.
#[inline]
pub fn decoded_len(alphabet: Base64Alphabet, input: &[u8]) -> Result<usize, Base64Error> {
  alphabet
    .engine()
    .decoded_length(input)
    .map_err(|_| Base64Error::InvalidEncoding)
}

/// Validates that `input` is strictly valid Base64 under `alphabet`.
#[inline]
pub fn check(alphabet: Base64Alphabet, input: &[u8]) -> Result<(), Base64Error> {
  alphabet
    .engine()
    .check(input)
    .map_err(|_| Base64Error::InvalidEncoding)
}

/// Encodes `input` into `output` without allocation, returning the written byte slice.
pub fn encode_to_slice<'d>(
  alphabet: Base64Alphabet,
  input: &[u8],
  output: &'d mut [u8],
) -> Result<&'d mut [u8], Base64Error> {
  let Some(needed) = encoded_len(alphabet, input.len()) else {
    return Err(Base64Error::BufferTooSmall {
      needed: usize::MAX,
      available: output.len(),
    });
  };
  if output.len() < needed {
    return Err(Base64Error::BufferTooSmall {
      needed,
      available: output.len(),
    });
  }
  Ok(alphabet.engine().encode(input, output.as_out()))
}

/// Encodes `input` into `output` without allocation, returning the written ASCII `&mut str`.
pub fn encode_to_str<'d>(
  alphabet: Base64Alphabet,
  input: &[u8],
  output: &'d mut [u8],
) -> Result<&'d mut str, Base64Error> {
  let Some(needed) = encoded_len(alphabet, input.len()) else {
    return Err(Base64Error::BufferTooSmall {
      needed: usize::MAX,
      available: output.len(),
    });
  };
  if output.len() < needed {
    return Err(Base64Error::BufferTooSmall {
      needed,
      available: output.len(),
    });
  }
  Ok(alphabet.engine().encode_as_str(input, output.as_out()))
}

/// Decodes `input` into `output` without allocation, returning the written byte slice.
pub fn decode_to_slice<'d>(
  alphabet: Base64Alphabet,
  input: &[u8],
  output: &'d mut [u8],
) -> Result<&'d mut [u8], Base64Error> {
  let needed = decoded_len(alphabet, input)?;
  if output.len() < needed {
    return Err(Base64Error::BufferTooSmall {
      needed,
      available: output.len(),
    });
  }
  alphabet
    .engine()
    .decode(input, output.as_out())
    .map_err(|_| Base64Error::InvalidEncoding)
}

/// Encodes `input` into an owned Base64 `String`.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "base64", any(feature = "std", feature = "alloc"))))
)]
#[inline]
pub fn encode(alphabet: Base64Alphabet, input: impl AsRef<[u8]>) -> String {
  alphabet.engine().encode_to_string(input)
}

/// Decodes a Base64 slice into an owned `Vec<u8>`.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "base64", any(feature = "std", feature = "alloc"))))
)]
#[inline]
pub fn decode(alphabet: Base64Alphabet, input: impl AsRef<[u8]>) -> Result<Vec<u8>, Base64Error> {
  alphabet
    .engine()
    .decode_to_vec(input)
    .map_err(|_| Base64Error::InvalidEncoding)
}

/// Encodes `input` into [`Utf8Bytes`] backed by `alloc`.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "base64", any(feature = "std", feature = "alloc"))))
)]
pub fn encode_in<A: Allocator>(
  alphabet: Base64Alphabet,
  input: impl AsRef<[u8]>,
  alloc: A,
) -> Utf8Bytes<A> {
  let input = input.as_ref();
  let out_len = encoded_len(alphabet, input.len()).expect("base64 output length overflow");
  let mut buf = BytesMut::zeroed_in(out_len, alloc);
  let _ =
    encode_to_slice(alphabet, input, buf.as_mut_slice()).expect("allocated exact base64 length");
  Utf8Bytes::from_utf8(buf.freeze()).expect("base64 encoding is always valid ASCII UTF-8")
}

/// Decodes a Base64 slice into a `Vec<u8, A>` allocated in `alloc`.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "base64", any(feature = "std", feature = "alloc"))))
)]
pub fn decode_in<A: Allocator>(
  alphabet: Base64Alphabet,
  input: impl AsRef<[u8]>,
  alloc: A,
) -> Result<Vec<u8, A>, Base64Error> {
  let input = input.as_ref();
  let out_len = decoded_len(alphabet, input)?;
  let mut out = Vec::with_capacity_in(out_len, alloc);
  out.resize(out_len, 0);
  let _ = decode_to_slice(alphabet, input, &mut out)?;
  Ok(out)
}
