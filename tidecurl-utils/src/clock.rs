//! Deterministic signed server clock-offset tracking for signed API timestamps.

use vitrina::View;

/// Pure deterministic tracker for the signed offset between a venue's server clock and a
/// caller-supplied local clock (`offset_ms = server_time_ms - local_time_ms`).
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Default, View)]
#[view(view = copy, get(const, attrs(inline)))]
pub struct ClockOffsetTracker {
  /// Current estimated signed offset in milliseconds (`server - local`).
  offset_ms: i64,
}

impl ClockOffsetTracker {
  /// Creates a [`ClockOffsetTracker`] initialized with zero clock skew.
  #[inline]
  pub const fn new() -> Self {
    Self { offset_ms: 0 }
  }

  /// Creates a [`ClockOffsetTracker`] seeded with an explicit signed offset in milliseconds.
  #[inline]
  pub const fn with_offset_ms(offset_ms: i64) -> Self {
    Self { offset_ms }
  }

  /// Applies the tracked offset to a caller-supplied local timestamp in Unix milliseconds.
  #[inline]
  pub const fn adjusted_timestamp_ms(self, local_now_ms: i64) -> i64 {
    local_now_ms.saturating_add(self.offset_ms)
  }

  /// Updates the tracked offset from a server reference timestamp and returns the new offset in
  /// milliseconds.
  #[inline]
  pub const fn adjust_from_server_time_ms(
    &mut self,
    local_now_ms: i64,
    server_time_ms: i64,
  ) -> i64 {
    let offset = server_time_ms.saturating_sub(local_now_ms);
    self.offset_ms = offset;
    offset
  }

  /// Resets the tracked offset back to zero.
  #[inline]
  pub const fn reset(&mut self) {
    self.offset_ms = 0;
  }

  /// Returns `true` if `timestamp_ms` falls within an asymmetric clock window around
  /// `server_time_ms`: `server_time_ms - max_behind_ms <= timestamp_ms <= server_time_ms +
  /// max_ahead_ms`.
  #[inline]
  pub const fn is_within_window(
    timestamp_ms: i64,
    server_time_ms: i64,
    max_behind_ms: i64,
    max_ahead_ms: i64,
  ) -> bool {
    let ts = timestamp_ms as i128;
    let srv = server_time_ms as i128;
    ts >= srv - (max_behind_ms as i128) && ts <= srv + (max_ahead_ms as i128)
  }
}
