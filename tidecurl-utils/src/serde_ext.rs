//! Zero-allocation `no_std` serde, `strict-serde`, and optional `jiff` timestamp helpers shared
//! across the TideSift `*curl` family.

use core::fmt::{self, Write as _};
#[cfg(any(feature = "std", feature = "alloc"))]
use core::marker::PhantomData;
#[cfg(any(feature = "std", feature = "alloc"))]
use std::{string::String, vec::Vec};

#[cfg(any(feature = "std", feature = "alloc"))]
use serde::{
  Deserialize,
  de::{
    DeserializeOwned, IntoDeserializer, MapAccess, SeqAccess,
    value::{MapAccessDeserializer, MapDeserializer, SeqDeserializer, StringDeserializer},
  },
};
use serde::{
  Deserializer, Serializer,
  de::{Error, Visitor},
};

/// Stack-allocated UTF-8 formatting buffer for zero-allocation `no_std` string serialization.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub struct StackStr<const N: usize> {
  buf: [u8; N],
  len: usize,
}

impl<const N: usize> Default for StackStr<N> {
  #[inline]
  fn default() -> Self {
    Self::new()
  }
}

impl<const N: usize> StackStr<N> {
  /// Creates an empty [`StackStr`] buffer of capacity `N` bytes.
  #[inline]
  pub const fn new() -> Self {
    Self {
      buf: [0; N],
      len: 0,
    }
  }

  /// Returns the number of UTF-8 bytes currently written into the buffer.
  #[inline]
  pub const fn len(&self) -> usize {
    self.len
  }

  /// Returns `true` if no bytes have been written into the buffer.
  #[inline]
  pub const fn is_empty(&self) -> bool {
    self.len == 0
  }

  /// Returns the formatted UTF-8 string slice.
  #[inline]
  pub fn as_str(&self) -> &str {
    core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
  }
}

impl<const N: usize> fmt::Write for StackStr<N> {
  fn write_str(&mut self, s: &str) -> fmt::Result {
    let bytes = s.as_bytes();
    let Some(next) = self.len.checked_add(bytes.len()) else {
      return Err(fmt::Error);
    };
    if next > N {
      return Err(fmt::Error);
    }
    self.buf[self.len..next].copy_from_slice(bytes);
    self.len = next;
    Ok(())
  }
}

/// Serializes any [`fmt::Display`] value as a JSON string using an `N`-byte stack buffer (falling
/// back to `serializer.collect_str` if `value` exceeds `N` bytes).
#[inline]
pub fn serialize_display_str<const N: usize, T: fmt::Display, S: Serializer>(
  value: &T,
  serializer: S,
) -> Result<S::Ok, S::Error> {
  let mut buf = StackStr::<N>::new();
  if write!(buf, "{value}").is_err() {
    return serializer.collect_str(value);
  }
  serializer.serialize_str(buf.as_str())
}

struct StrU64Visitor;

impl Visitor<'_> for StrU64Visitor {
  type Value = u64;

  fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    formatter.write_str("a quoted base-10 u64 string")
  }

  fn visit_str<E: Error>(self, value: &str) -> Result<Self::Value, E> {
    value
      .parse::<u64>()
      .map_err(|_| E::custom(format_args!("invalid u64 string `{value}`")))
  }

  #[cfg(not(feature = "strict-serde"))]
  fn visit_u64<E: Error>(self, value: u64) -> Result<Self::Value, E> {
    Ok(value)
  }
}

struct StrI64Visitor;

impl Visitor<'_> for StrI64Visitor {
  type Value = i64;

  fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    formatter.write_str("a quoted base-10 i64 string")
  }

  fn visit_str<E: Error>(self, value: &str) -> Result<Self::Value, E> {
    value
      .parse::<i64>()
      .map_err(|_| E::custom(format_args!("invalid i64 string `{value}`")))
  }

  #[cfg(not(feature = "strict-serde"))]
  fn visit_i64<E: Error>(self, value: i64) -> Result<Self::Value, E> {
    Ok(value)
  }

  #[cfg(not(feature = "strict-serde"))]
  fn visit_u64<E: Error>(self, value: u64) -> Result<Self::Value, E> {
    i64::try_from(value).map_err(|_| E::custom(format_args!("i64 out of range: {value}")))
  }
}

struct U128StrOrNumVisitor;

impl Visitor<'_> for U128StrOrNumVisitor {
  type Value = u128;

  fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    formatter.write_str("a u128 integer or base-10 decimal string")
  }

  fn visit_u64<E: Error>(self, value: u64) -> Result<Self::Value, E> {
    Ok(u128::from(value))
  }

  fn visit_u128<E: Error>(self, value: u128) -> Result<Self::Value, E> {
    Ok(value)
  }

  fn visit_i64<E: Error>(self, value: i64) -> Result<Self::Value, E> {
    u128::try_from(value).map_err(|_| E::custom(format_args!("u128 out of range: {value}")))
  }

  fn visit_str<E: Error>(self, value: &str) -> Result<Self::Value, E> {
    value
      .parse::<u128>()
      .map_err(|_| E::custom(format_args!("invalid u128 string `{value}`")))
  }
}

/// Serializes `u64` as a quoted base-10 string; deserializes a quoted string (and accepts raw JSON
/// integers when `strict-serde` is disabled).
pub mod u64_as_str {
  use super::*;

  /// Serializes `value` as a base-10 decimal string.
  #[inline]
  pub fn serialize<S: Serializer>(value: &u64, serializer: S) -> Result<S::Ok, S::Error> {
    serialize_display_str::<24, _, _>(value, serializer)
  }

  /// Deserializes a `u64` from a string (or integer outside `strict-serde`).
  #[inline]
  pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    #[cfg(feature = "strict-serde")]
    {
      deserializer.deserialize_str(StrU64Visitor)
    }
    #[cfg(not(feature = "strict-serde"))]
    {
      deserializer.deserialize_any(StrU64Visitor)
    }
  }
}

/// Serializes `i64` as a quoted base-10 string; deserializes a quoted string (and accepts raw JSON
/// integers when `strict-serde` is disabled).
pub mod i64_as_str {
  use super::*;

  /// Serializes `value` as a base-10 decimal string.
  #[inline]
  pub fn serialize<S: Serializer>(value: &i64, serializer: S) -> Result<S::Ok, S::Error> {
    serialize_display_str::<24, _, _>(value, serializer)
  }

  /// Deserializes an `i64` from a string (or integer outside `strict-serde`).
  #[inline]
  pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    #[cfg(feature = "strict-serde")]
    {
      deserializer.deserialize_str(StrI64Visitor)
    }
    #[cfg(not(feature = "strict-serde"))]
    {
      deserializer.deserialize_any(StrI64Visitor)
    }
  }
}

/// Serializes `u128` as a quoted base-10 string and deserializes either a quoted string or integer.
pub mod u128_str_or_num {
  use super::*;

  /// Serializes `value` as a base-10 decimal string.
  #[inline]
  pub fn serialize<S: Serializer>(value: &u128, serializer: S) -> Result<S::Ok, S::Error> {
    serialize_display_str::<44, _, _>(value, serializer)
  }

  /// Deserializes a `u128` from either a string or integer.
  #[inline]
  pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u128, D::Error> {
    deserializer.deserialize_any(U128StrOrNumVisitor)
  }
}

/// Owned value buffer used when a JSON object places discriminator-dependent fields before its tag
/// (such as `channel`, `type`, or `messageType`).
///
/// Preserves exact entry order and duplicate map keys via `Vec<(Self, Self)>` so inner
/// `Deserialize` implementations enforce `strict-serde` duplicate/unknown-field rules identically
/// to a streaming single-pass deserializer.
///
/// Remains backed by the global allocator because `serde::Deserialize` and `serde::de::Visitor`
/// (`visit_string`, `visit_byte_buf`) are fixed to `Global`.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "serde", any(feature = "std", feature = "alloc"))))
)]
#[derive(Debug, Clone, PartialEq)]
pub enum BufferedValue {
  /// JSON `null` or unit value.
  Null,
  /// Boolean value.
  Bool(bool),
  /// Signed 64-bit integer.
  I64(i64),
  /// Unsigned 64-bit integer.
  U64(u64),
  /// Signed 128-bit integer.
  I128(i128),
  /// Unsigned 128-bit integer.
  U128(u128),
  /// 64-bit floating-point number.
  F64(f64),
  /// Single Unicode scalar value.
  Char(char),
  /// Owned UTF-8 string.
  Str(String),
  /// Owned raw byte buffer.
  Bytes(Vec<u8>),
  /// Sequence of buffered values.
  Seq(Vec<Self>),
  /// Ordered key-value map preserving duplicate keys.
  Map(Vec<(Self, Self)>),
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl BufferedValue {
  /// Replays this buffered value into any [`DeserializeOwned`] target type `T`.
  #[inline]
  pub fn deserialize_into<T, E>(self) -> Result<T, E>
  where
    T: DeserializeOwned,
    E: Error,
  {
    T::deserialize(BufferedDeserializer::<E>::new(self))
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<'de> Deserialize<'de> for BufferedValue {
  fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
    struct BufferedValueVisitor;

    impl<'de> Visitor<'de> for BufferedValueVisitor {
      type Value = BufferedValue;

      fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("any valid value")
      }

      fn visit_bool<E: Error>(self, v: bool) -> Result<Self::Value, E> {
        Ok(BufferedValue::Bool(v))
      }

      fn visit_i64<E: Error>(self, v: i64) -> Result<Self::Value, E> {
        Ok(BufferedValue::I64(v))
      }

      fn visit_u64<E: Error>(self, v: u64) -> Result<Self::Value, E> {
        Ok(BufferedValue::U64(v))
      }

      fn visit_i128<E: Error>(self, v: i128) -> Result<Self::Value, E> {
        Ok(BufferedValue::I128(v))
      }

      fn visit_u128<E: Error>(self, v: u128) -> Result<Self::Value, E> {
        Ok(BufferedValue::U128(v))
      }

      fn visit_f64<E: Error>(self, v: f64) -> Result<Self::Value, E> {
        Ok(BufferedValue::F64(v))
      }

      fn visit_char<E: Error>(self, v: char) -> Result<Self::Value, E> {
        Ok(BufferedValue::Char(v))
      }

      fn visit_str<E: Error>(self, v: &str) -> Result<Self::Value, E> {
        Ok(BufferedValue::Str(String::from(v)))
      }

      fn visit_string<E: Error>(self, v: String) -> Result<Self::Value, E> {
        Ok(BufferedValue::Str(v))
      }

      fn visit_bytes<E: Error>(self, v: &[u8]) -> Result<Self::Value, E> {
        Ok(BufferedValue::Bytes(Vec::from(v)))
      }

      fn visit_byte_buf<E: Error>(self, v: Vec<u8>) -> Result<Self::Value, E> {
        Ok(BufferedValue::Bytes(v))
      }

      fn visit_none<E: Error>(self) -> Result<Self::Value, E> {
        Ok(BufferedValue::Null)
      }

      fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        BufferedValue::deserialize(deserializer)
      }

      fn visit_unit<E: Error>(self) -> Result<Self::Value, E> {
        Ok(BufferedValue::Null)
      }

      fn visit_newtype_struct<D: Deserializer<'de>>(
        self,
        deserializer: D,
      ) -> Result<Self::Value, D::Error> {
        BufferedValue::deserialize(deserializer)
      }

      fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut items = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(1024));
        while let Some(elem) = seq.next_element()? {
          items.push(elem);
        }
        Ok(BufferedValue::Seq(items))
      }

      fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut entries = Vec::with_capacity(map.size_hint().unwrap_or(0).min(1024));
        while let Some(entry) = map.next_entry()? {
          entries.push(entry);
        }
        Ok(BufferedValue::Map(entries))
      }
    }

    deserializer.deserialize_any(BufferedValueVisitor)
  }
}

/// Serde [`Deserializer`] replaying a [`BufferedValue`].
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "serde", any(feature = "std", feature = "alloc"))))
)]
pub struct BufferedDeserializer<E> {
  value: BufferedValue,
  _error: PhantomData<fn() -> E>,
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<E> BufferedDeserializer<E> {
  /// Wraps `value` in a [`BufferedDeserializer`].
  #[inline]
  pub fn new(value: BufferedValue) -> Self {
    Self {
      value,
      _error: PhantomData,
    }
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<E: Error> IntoDeserializer<'_, E> for BufferedValue {
  type Deserializer = BufferedDeserializer<E>;

  #[inline]
  fn into_deserializer(self) -> Self::Deserializer {
    BufferedDeserializer::new(self)
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<'de, E: Error> Deserializer<'de> for BufferedDeserializer<E> {
  type Error = E;

  fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
    match self.value {
      BufferedValue::Null => visitor.visit_unit(),
      BufferedValue::Bool(v) => visitor.visit_bool(v),
      BufferedValue::I64(v) => visitor.visit_i64(v),
      BufferedValue::U64(v) => visitor.visit_u64(v),
      BufferedValue::I128(v) => visitor.visit_i128(v),
      BufferedValue::U128(v) => visitor.visit_u128(v),
      BufferedValue::F64(v) => visitor.visit_f64(v),
      BufferedValue::Char(v) => visitor.visit_char(v),
      BufferedValue::Str(v) => visitor.visit_string(v),
      BufferedValue::Bytes(v) => visitor.visit_byte_buf(v),
      BufferedValue::Seq(items) => visitor.visit_seq(SeqDeserializer::new(items.into_iter())),
      BufferedValue::Map(entries) => visitor.visit_map(MapDeserializer::new(entries.into_iter())),
    }
  }

  fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
    match self.value {
      BufferedValue::Null => visitor.visit_none(),
      other => visitor.visit_some(Self::new(other)),
    }
  }

  fn deserialize_newtype_struct<V: Visitor<'de>>(
    self,
    _name: &'static str,
    visitor: V,
  ) -> Result<V::Value, Self::Error> {
    visitor.visit_newtype_struct(self)
  }

  fn deserialize_enum<V: Visitor<'de>>(
    self,
    _name: &'static str,
    _variants: &'static [&'static str],
    visitor: V,
  ) -> Result<V::Value, Self::Error> {
    match self.value {
      BufferedValue::Str(s) => visitor.visit_enum(StringDeserializer::new(s)),
      BufferedValue::Map(entries) => visitor.visit_enum(MapAccessDeserializer::new(
        MapDeserializer::new(entries.into_iter()),
      )),
      other => Self::new(other).deserialize_any(visitor),
    }
  }

  fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
    drop(self.value);
    visitor.visit_unit()
  }

  serde::forward_to_deserialize_any! {
    bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
    bytes byte_buf unit unit_struct seq tuple tuple_struct map struct identifier
  }
}

/// Optional `jiff::Timestamp` serde helpers (Unix seconds, Unix milliseconds, and UTC civil
/// datetime).
#[cfg(feature = "jiff")]
#[cfg_attr(docsrs, doc(cfg(all(feature = "serde", feature = "jiff"))))]
pub mod jiff_serde {
  /// Serializes and deserializes `jiff::Timestamp` as signed Unix seconds (`i64`).
  pub mod timestamp_seconds {
    use jiff::Timestamp;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    /// Serializes `value` as signed Unix epoch seconds.
    pub fn serialize<S: Serializer>(value: &Timestamp, serializer: S) -> Result<S::Ok, S::Error> {
      serializer.serialize_i64(value.as_second())
    }

    /// Deserializes a [`Timestamp`] from signed Unix epoch seconds.
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Timestamp, D::Error> {
      let secs = i64::deserialize(deserializer)?;
      Timestamp::from_second(secs).map_err(Error::custom)
    }
  }

  /// Serializes and deserializes `Option<jiff::Timestamp>` as optional signed Unix seconds.
  pub mod optional_timestamp_seconds {
    use jiff::Timestamp;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    /// Serializes `value` as optional signed Unix epoch seconds.
    pub fn serialize<S: Serializer>(
      value: &Option<Timestamp>,
      serializer: S,
    ) -> Result<S::Ok, S::Error> {
      match value {
        Some(ts) => serializer.serialize_i64(ts.as_second()),
        None => serializer.serialize_none(),
      }
    }

    /// Deserializes an optional [`Timestamp`] from signed Unix epoch seconds.
    pub fn deserialize<'de, D: Deserializer<'de>>(
      deserializer: D,
    ) -> Result<Option<Timestamp>, D::Error> {
      match Option::<i64>::deserialize(deserializer)? {
        Some(secs) => Timestamp::from_second(secs)
          .map(Some)
          .map_err(Error::custom),
        None => Ok(None),
      }
    }
  }

  /// Serializes and deserializes `jiff::Timestamp` as signed Unix milliseconds (`i64`).
  pub mod timestamp_millis {
    use jiff::Timestamp;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    /// Serializes `value` as signed Unix epoch milliseconds.
    pub fn serialize<S: Serializer>(value: &Timestamp, serializer: S) -> Result<S::Ok, S::Error> {
      serializer.serialize_i64(value.as_millisecond())
    }

    /// Deserializes a [`Timestamp`] from signed Unix epoch milliseconds.
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Timestamp, D::Error> {
      let millis = i64::deserialize(deserializer)?;
      Timestamp::from_millisecond(millis).map_err(Error::custom)
    }
  }

  /// Serializes and deserializes `Option<jiff::Timestamp>` as optional signed Unix milliseconds.
  pub mod optional_timestamp_millis {
    use jiff::Timestamp;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    /// Serializes `value` as optional signed Unix epoch milliseconds.
    pub fn serialize<S: Serializer>(
      value: &Option<Timestamp>,
      serializer: S,
    ) -> Result<S::Ok, S::Error> {
      match value {
        Some(ts) => serializer.serialize_i64(ts.as_millisecond()),
        None => serializer.serialize_none(),
      }
    }

    /// Deserializes an optional [`Timestamp`] from signed Unix epoch milliseconds.
    pub fn deserialize<'de, D: Deserializer<'de>>(
      deserializer: D,
    ) -> Result<Option<Timestamp>, D::Error> {
      match Option::<i64>::deserialize(deserializer)? {
        Some(millis) => Timestamp::from_millisecond(millis)
          .map(Some)
          .map_err(Error::custom),
        None => Ok(None),
      }
    }
  }

  /// Serializes and deserializes `Option<jiff::Timestamp>` as an optional UTC `jiff::civil::DateTime`.
  pub mod optional_utc_timestamp {
    use jiff::{Timestamp, civil::DateTime, tz::Offset};
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

    /// Serializes `value` as an optional UTC civil datetime.
    pub fn serialize<S: Serializer>(
      value: &Option<Timestamp>,
      serializer: S,
    ) -> Result<S::Ok, S::Error> {
      match value {
        Some(ts) => Offset::UTC.to_datetime(*ts).serialize(serializer),
        None => serializer.serialize_none(),
      }
    }

    /// Deserializes an optional [`Timestamp`] from a UTC civil datetime.
    pub fn deserialize<'de, D: Deserializer<'de>>(
      deserializer: D,
    ) -> Result<Option<Timestamp>, D::Error> {
      match Option::<DateTime>::deserialize(deserializer)? {
        Some(dt) => Offset::UTC
          .to_timestamp(dt)
          .map(Some)
          .map_err(Error::custom),
        None => Ok(None),
      }
    }
  }
}
