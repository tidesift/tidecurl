//! SIMD-accelerated hexadecimal encoding and decoding helpers backed by `const-hex`.

#[cfg(any(feature = "std", feature = "alloc"))]
use core::alloc::Allocator;
#[cfg(any(feature = "std", feature = "alloc"))]
use std::{string::String, vec::Vec};

use thiserror::Error;
use vitrina::View;

#[cfg(any(feature = "std", feature = "alloc"))]
use crate::{BytesMut, Utf8Bytes};

/// Error returned when validating, encoding into a fixed buffer, or decoding hexadecimal data.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Error, View)]
#[view(view = copy, is(attrs(inline)))]
pub enum HexError {
  /// Input contained a non-hexadecimal byte at `index`.
  #[error("invalid hexadecimal character {ch:?} at index {index}")]
  InvalidChar {
    /// Offending character.
    ch: char,
    /// Byte offset in the input slice.
    index: usize,
  },
  /// Input hex string had an odd number of digits.
  #[error("hexadecimal input has odd length")]
  OddLength,
  /// Output slice or fixed array length did not match the decoded/encoded length.
  #[error("hexadecimal length does not match target buffer")]
  InvalidLength,
}

impl From<const_hex::FromHexError> for HexError {
  #[inline]
  fn from(err: const_hex::FromHexError) -> Self {
    match err {
      const_hex::FromHexError::InvalidHexCharacter { c, index } => {
        Self::InvalidChar { ch: c, index }
      }
      const_hex::FromHexError::OddLength => Self::OddLength,
      const_hex::FromHexError::InvalidStringLength => Self::InvalidLength,
    }
  }
}

/// Validates that `input` is a valid even-length hex string (accepting an optional `0x` / `0X`
/// prefix).
#[inline]
pub fn check(input: impl AsRef<[u8]>) -> Result<(), HexError> {
  const_hex::check(input).map_err(HexError::from)
}

/// Returns `true` if every byte in `input` is an ASCII hexadecimal digit (no `0x` prefix).
#[inline]
pub fn check_raw(input: impl AsRef<[u8]>) -> bool {
  const_hex::check_raw(input)
}

/// Encodes `input` into `output` as lowercase hexadecimal bytes (`output.len()` must equal
/// `input.len() * 2`).
#[inline]
pub fn encode_to_slice(input: impl AsRef<[u8]>, output: &mut [u8]) -> Result<(), HexError> {
  const_hex::encode_to_slice(input, output).map_err(HexError::from)
}

/// Encodes `input` into `output` as uppercase hexadecimal bytes (`output.len()` must equal
/// `input.len() * 2`).
#[inline]
pub fn encode_to_slice_upper(input: impl AsRef<[u8]>, output: &mut [u8]) -> Result<(), HexError> {
  const_hex::encode_to_slice_upper(input, output).map_err(HexError::from)
}

/// Encodes `input` into `output` as a lowercase hexadecimal `&mut str`.
#[inline]
pub fn encode_to_str(input: impl AsRef<[u8]>, output: &mut [u8]) -> Result<&mut str, HexError> {
  const_hex::encode_to_str(input, output).map_err(HexError::from)
}

/// Encodes `input` into `output` as an uppercase hexadecimal `&mut str`.
#[inline]
pub fn encode_to_str_upper(
  input: impl AsRef<[u8]>,
  output: &mut [u8],
) -> Result<&mut str, HexError> {
  const_hex::encode_to_str_upper(input, output).map_err(HexError::from)
}

/// Decodes a hex string (with optional `0x` / `0X` prefix) into `output`.
#[inline]
pub fn decode_to_slice(input: impl AsRef<[u8]>, output: &mut [u8]) -> Result<(), HexError> {
  const_hex::decode_to_slice(input, output).map_err(HexError::from)
}

/// Decodes a hex string (with optional `0x` / `0X` prefix) into a fixed `[u8; N]` array.
#[inline]
pub fn decode_to_array<const N: usize>(input: impl AsRef<[u8]>) -> Result<[u8; N], HexError> {
  const_hex::decode_to_array(input).map_err(HexError::from)
}

/// Compile-time hex decoder into a fixed `[u8; N]` array (strips optional `0x` / `0X` prefix).
#[inline]
pub const fn const_decode_to_array<const N: usize>(input: &[u8]) -> Result<[u8; N], HexError> {
  match const_hex::const_decode_to_array(input) {
    Ok(arr) => Ok(arr),
    Err(const_hex::FromHexError::InvalidHexCharacter { c, index }) => {
      Err(HexError::InvalidChar { ch: c, index })
    }
    Err(const_hex::FromHexError::OddLength) => Err(HexError::OddLength),
    Err(const_hex::FromHexError::InvalidStringLength) => Err(HexError::InvalidLength),
  }
}

/// Encodes `input` as a lowercase hexadecimal `String`.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "hex", any(feature = "std", feature = "alloc"))))
)]
#[inline]
pub fn encode(input: impl AsRef<[u8]>) -> String {
  const_hex::encode(input)
}

/// Encodes `input` as an uppercase hexadecimal `String`.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "hex", any(feature = "std", feature = "alloc"))))
)]
#[inline]
pub fn encode_upper(input: impl AsRef<[u8]>) -> String {
  const_hex::encode_upper(input)
}

/// Encodes `input` as a `0x`-prefixed lowercase hexadecimal `String`.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "hex", any(feature = "std", feature = "alloc"))))
)]
#[inline]
pub fn encode_prefixed(input: impl AsRef<[u8]>) -> String {
  const_hex::encode_prefixed(input)
}

/// Encodes `input` as a `0x`-prefixed uppercase hexadecimal `String`.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "hex", any(feature = "std", feature = "alloc"))))
)]
#[inline]
pub fn encode_upper_prefixed(input: impl AsRef<[u8]>) -> String {
  const_hex::encode_upper_prefixed(input)
}

/// Decodes a hex string (with optional `0x` / `0X` prefix) into an owned `Vec<u8>`.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "hex", any(feature = "std", feature = "alloc"))))
)]
#[inline]
pub fn decode(input: impl AsRef<[u8]>) -> Result<Vec<u8>, HexError> {
  const_hex::decode(input).map_err(HexError::from)
}

/// Encodes `input` as lowercase hexadecimal into [`Utf8Bytes`] backed by `alloc`.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "hex", any(feature = "std", feature = "alloc"))))
)]
pub fn encode_in<A: Allocator>(input: impl AsRef<[u8]>, alloc: A) -> Utf8Bytes<A> {
  let input = input.as_ref();
  let out_len = input
    .len()
    .checked_mul(2)
    .expect("hex output length overflow");
  let mut buf = BytesMut::zeroed_in(out_len, alloc);
  encode_to_slice(input, buf.as_mut_slice()).expect("allocated exact hex length");
  Utf8Bytes::from_utf8(buf.freeze()).expect("hex encoding is always valid ASCII UTF-8")
}

/// Encodes `input` as uppercase hexadecimal into [`Utf8Bytes`] backed by `alloc`.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "hex", any(feature = "std", feature = "alloc"))))
)]
pub fn encode_upper_in<A: Allocator>(input: impl AsRef<[u8]>, alloc: A) -> Utf8Bytes<A> {
  let input = input.as_ref();
  let out_len = input
    .len()
    .checked_mul(2)
    .expect("hex output length overflow");
  let mut buf = BytesMut::zeroed_in(out_len, alloc);
  encode_to_slice_upper(input, buf.as_mut_slice()).expect("allocated exact hex length");
  Utf8Bytes::from_utf8(buf.freeze()).expect("hex encoding is always valid ASCII UTF-8")
}

/// Encodes `input` as `0x`-prefixed lowercase hexadecimal into [`Utf8Bytes`] backed by `alloc`.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "hex", any(feature = "std", feature = "alloc"))))
)]
pub fn encode_prefixed_in<A: Allocator>(input: impl AsRef<[u8]>, alloc: A) -> Utf8Bytes<A> {
  let input = input.as_ref();
  let hex_len = input
    .len()
    .checked_mul(2)
    .expect("hex output length overflow");
  let out_len = hex_len.checked_add(2).expect("hex output length overflow");
  let mut buf = BytesMut::zeroed_in(out_len, alloc);
  let dst = buf.as_mut_slice();
  dst[0] = b'0';
  dst[1] = b'x';
  encode_to_slice(input, &mut dst[2..]).expect("allocated exact hex length");
  Utf8Bytes::from_utf8(buf.freeze()).expect("hex encoding is always valid ASCII UTF-8")
}

/// Encodes `input` as `0x`-prefixed uppercase hexadecimal into [`Utf8Bytes`] backed by `alloc`.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "hex", any(feature = "std", feature = "alloc"))))
)]
pub fn encode_upper_prefixed_in<A: Allocator>(input: impl AsRef<[u8]>, alloc: A) -> Utf8Bytes<A> {
  let input = input.as_ref();
  let hex_len = input
    .len()
    .checked_mul(2)
    .expect("hex output length overflow");
  let out_len = hex_len.checked_add(2).expect("hex output length overflow");
  let mut buf = BytesMut::zeroed_in(out_len, alloc);
  let dst = buf.as_mut_slice();
  dst[0] = b'0';
  dst[1] = b'x';
  encode_to_slice_upper(input, &mut dst[2..]).expect("allocated exact hex length");
  Utf8Bytes::from_utf8(buf.freeze()).expect("hex encoding is always valid ASCII UTF-8")
}

/// Decodes a hex string (with optional `0x` / `0X` prefix) into a `Vec<u8, A>` allocated in
/// `alloc`.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "hex", any(feature = "std", feature = "alloc"))))
)]
pub fn decode_in<A: Allocator>(input: impl AsRef<[u8]>, alloc: A) -> Result<Vec<u8, A>, HexError> {
  let bytes = input.as_ref();
  let stripped = bytes
    .strip_prefix(b"0x")
    .or_else(|| bytes.strip_prefix(b"0X"))
    .unwrap_or(bytes);
  if !stripped.len().is_multiple_of(2) {
    return Err(HexError::OddLength);
  }
  let out_len = stripped.len() / 2;
  let mut out = Vec::with_capacity_in(out_len, alloc);
  out.resize(out_len, 0);
  decode_to_slice(bytes, &mut out)?;
  Ok(out)
}
