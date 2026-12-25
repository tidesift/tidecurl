//! Venue-agnostic Sans-I/O WebSocket heartbeat, sequence-gap, and subscription tracking helpers.

#[cfg(any(feature = "std", feature = "alloc"))]
use core::{
  alloc::{AllocError, Allocator},
  fmt,
};
#[cfg(any(feature = "std", feature = "alloc"))]
use std::{alloc::Global, vec::Vec};

use vitrina::View;

/// Default client idle ping cadence in milliseconds (`20_000` ms).
pub const DEFAULT_PING_INTERVAL_MS: u64 = 20_000;

/// Default pong response timeout in milliseconds (`10_000` ms).
pub const DEFAULT_PONG_TIMEOUT_MS: u64 = 10_000;

/// Timing configuration for [`HeartbeatTracker`].
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, View)]
#[view(
  view = copy,
  new(const, attrs(inline)),
  with(attrs(inline)),
  get(const, attrs(inline))
)]
pub struct HeartbeatConfig {
  /// Idle interval in milliseconds before issuing a client ping (`0` disables idle pings).
  #[view(new(init(value = DEFAULT_PING_INTERVAL_MS)))]
  ping_interval_ms: u64,
  /// Maximum milliseconds to wait for peer activity after sending a ping before signaling
  /// reconnect.
  #[view(new(init(value = DEFAULT_PONG_TIMEOUT_MS)))]
  pong_timeout_ms: u64,
}

impl Default for HeartbeatConfig {
  #[inline]
  fn default() -> Self {
    Self::new()
  }
}

/// Action recommended by [`HeartbeatTracker::tick`].
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, View)]
#[view(view = copy, is(attrs(inline)))]
pub enum HeartbeatAction {
  /// Connection is healthy and within its idle threshold.
  None,
  /// Idle threshold elapsed; caller should send a ping frame now.
  SendPing,
  /// Pong timeout elapsed with no peer activity; caller should reconnect.
  Reconnect,
}

/// Deterministic, clock-free liveness tracker for WebSocket client sessions.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub struct HeartbeatTracker {
  config: HeartbeatConfig,
  last_activity_ms: u64,
  awaiting_pong_since_ms: Option<u64>,
}

impl HeartbeatTracker {
  /// Creates a new [`HeartbeatTracker`] with `config` initialized at `now_ms`.
  #[inline]
  pub const fn new(config: HeartbeatConfig, now_ms: u64) -> Self {
    Self {
      config,
      last_activity_ms: now_ms,
      awaiting_pong_since_ms: None,
    }
  }

  /// Returns the active [`HeartbeatConfig`].
  #[inline]
  pub const fn config(&self) -> HeartbeatConfig {
    self.config
  }

  /// Returns the timestamp in milliseconds of the last recorded peer activity.
  #[inline]
  pub const fn last_activity_ms(&self) -> u64 {
    self.last_activity_ms
  }

  /// Returns `true` if a client ping is currently awaiting peer activity or pong.
  #[inline]
  pub const fn is_awaiting_pong(&self) -> bool {
    self.awaiting_pong_since_ms.is_some()
  }

  /// Resets liveness state for a freshly established connection at `now_ms`.
  #[inline]
  pub const fn reset(&mut self, now_ms: u64) {
    self.last_activity_ms = now_ms;
    self.awaiting_pong_since_ms = None;
  }

  /// Records any inbound peer activity (data frame, ping, or pong) at `now_ms`, clearing any
  /// pending pong wait.
  #[inline]
  pub const fn on_activity(&mut self, now_ms: u64) {
    self.last_activity_ms = now_ms;
    self.awaiting_pong_since_ms = None;
  }

  /// Evaluates heartbeat timers at `now_ms` and returns the next [`HeartbeatAction`].
  #[inline]
  pub const fn tick(&mut self, now_ms: u64) -> HeartbeatAction {
    if let Some(sent_at) = self.awaiting_pong_since_ms {
      if now_ms.saturating_sub(sent_at) >= self.config.pong_timeout_ms() {
        self.awaiting_pong_since_ms = None;
        return HeartbeatAction::Reconnect;
      }
      return HeartbeatAction::None;
    }
    if self.config.ping_interval_ms() > 0
      && now_ms.saturating_sub(self.last_activity_ms) >= self.config.ping_interval_ms()
    {
      self.awaiting_pong_since_ms = Some(now_ms);
      return HeartbeatAction::SendPing;
    }
    HeartbeatAction::None
  }
}

/// Contiguous sequence-number gap detected on an incremental WebSocket stream.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, View)]
#[view(view = copy, new(const, attrs(inline)), get(const, attrs(inline)))]
pub struct SequenceGap {
  /// Next contiguous sequence number expected (`last + 1`).
  expected: u64,
  /// Out-of-sequence number actually observed.
  received: u64,
}

/// Deterministic contiguous sequence tracker for snapshot-plus-delta market data feeds.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Default)]
pub struct SequenceTracker {
  last: Option<u64>,
}

impl SequenceTracker {
  /// Creates an empty [`SequenceTracker`] with no baseline sequence.
  #[inline]
  pub const fn new() -> Self {
    Self { last: None }
  }

  /// Returns the last applied sequence number, if any.
  #[inline]
  pub const fn last(&self) -> Option<u64> {
    self.last
  }

  /// Clears the tracked sequence baseline (for example on disconnect or unsubscribe).
  #[inline]
  pub const fn reset(&mut self) {
    self.last = None;
  }

  /// Establishes a fresh baseline from a full snapshot carrying `sequence`.
  #[inline]
  pub const fn on_snapshot(&mut self, sequence: u64) {
    self.last = Some(sequence);
  }

  /// Validates an incremental delta carrying `sequence`.
  ///
  /// - If no baseline exists yet, seeds the baseline and returns `None`.
  /// - If `sequence == last + 1`, advances the baseline and returns `None`.
  /// - Otherwise resets the baseline to `None` and returns `Some(SequenceGap)`.
  #[inline]
  pub const fn on_delta(&mut self, sequence: u64) -> Option<SequenceGap> {
    let Some(prev) = self.last else {
      self.last = Some(sequence);
      return None;
    };
    let expected = prev.saturating_add(1);
    if sequence == expected {
      self.last = Some(sequence);
      None
    } else {
      self.last = None;
      Some(SequenceGap::new(expected, sequence))
    }
  }
}

/// Order-preserving desired vs. confirmed subscription registry for reconnect-safe WebSocket
/// sessions.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "alloc"))))]
pub struct SubscriptionSet<T, A: Allocator = Global> {
  desired: Vec<T, A>,
  confirmed: Vec<T, A>,
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<T: fmt::Debug, A: Allocator> fmt::Debug for SubscriptionSet<T, A> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("SubscriptionSet")
      .field("desired", &self.desired)
      .field("confirmed", &self.confirmed)
      .finish()
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<T: Clone, A: Allocator + Clone> Clone for SubscriptionSet<T, A> {
  fn clone(&self) -> Self {
    Self {
      desired: self.desired.clone(),
      confirmed: self.confirmed.clone(),
    }
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<T: PartialEq, A: Allocator> PartialEq for SubscriptionSet<T, A> {
  fn eq(&self, other: &Self) -> bool {
    self.desired == other.desired && self.confirmed == other.confirmed
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<T: Eq, A: Allocator> Eq for SubscriptionSet<T, A> {}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<T> Default for SubscriptionSet<T> {
  #[inline]
  fn default() -> Self {
    Self::new()
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<T> SubscriptionSet<T> {
  /// Creates an empty [`SubscriptionSet`].
  #[inline]
  pub const fn new() -> Self {
    Self {
      desired: Vec::new(),
      confirmed: Vec::new(),
    }
  }

  /// Creates an empty [`SubscriptionSet`] pre-allocated for `capacity` desired and confirmed
  /// subscriptions.
  #[inline]
  pub fn with_capacity(capacity: usize) -> Self {
    Self::with_capacity_in(capacity, Global)
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<T, A: Allocator> SubscriptionSet<T, A> {
  /// Creates an empty [`SubscriptionSet`] backed by `alloc` without allocating until subscriptions
  /// are registered.
  #[inline]
  pub fn new_in(alloc: A) -> Self
  where
    A: Clone,
  {
    Self {
      desired: Vec::new_in(alloc.clone()),
      confirmed: Vec::new_in(alloc),
    }
  }

  /// Creates an empty [`SubscriptionSet`] backed by `alloc`, pre-allocated for `capacity` desired
  /// and confirmed subscriptions.
  #[inline]
  pub fn with_capacity_in(capacity: usize, alloc: A) -> Self
  where
    A: Clone,
  {
    Self {
      desired: Vec::with_capacity_in(capacity, alloc.clone()),
      confirmed: Vec::with_capacity_in(capacity, alloc),
    }
  }

  /// Fallibly creates an empty [`SubscriptionSet`] backed by `alloc`, pre-allocated for `capacity`
  /// desired and confirmed subscriptions.
  ///
  /// # Errors
  ///
  /// Returns [`AllocError`] if `alloc` refuses either reservation.
  pub fn try_with_capacity_in(capacity: usize, alloc: A) -> Result<Self, AllocError>
  where
    A: Clone,
  {
    let mut desired = Vec::new_in(alloc.clone());
    desired
      .try_reserve_exact(capacity)
      .map_err(|_| AllocError)?;
    let mut confirmed = Vec::new_in(alloc);
    confirmed
      .try_reserve_exact(capacity)
      .map_err(|_| AllocError)?;
    Ok(Self { desired, confirmed })
  }

  /// Returns a shared reference to the underlying allocator.
  #[inline]
  pub fn allocator(&self) -> &A {
    self.desired.allocator()
  }

  /// Returns all desired subscriptions in registration order.
  #[inline]
  pub fn desired(&self) -> &[T] {
    self.desired.as_slice()
  }

  /// Returns all server-confirmed subscriptions on the active connection.
  #[inline]
  pub fn confirmed(&self) -> &[T] {
    self.confirmed.as_slice()
  }

  /// Clears server confirmations while preserving desired subscriptions for reconnect replay.
  #[inline]
  pub fn on_disconnected(&mut self) {
    self.confirmed.clear();
  }

  /// Clears both desired and confirmed subscriptions.
  #[inline]
  pub fn clear(&mut self) {
    self.desired.clear();
    self.confirmed.clear();
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<T: Eq, A: Allocator> SubscriptionSet<T, A> {
  /// Returns `true` if `sub` is registered as desired.
  #[inline]
  pub fn is_desired(&self, sub: &T) -> bool {
    self.desired.iter().any(|s| s == sub)
  }

  /// Returns `true` if `sub` is currently confirmed by the server.
  #[inline]
  pub fn is_confirmed(&self, sub: &T) -> bool {
    self.confirmed.iter().any(|s| s == sub)
  }

  /// Registers `sub` as desired if not already present, returning `true` if inserted.
  pub fn add_desired(&mut self, sub: T) -> bool {
    if self.is_desired(&sub) {
      return false;
    }
    self.desired.push(sub);
    true
  }

  /// Removes `sub` from desired and confirmed sets, returning the removed item if present.
  pub fn remove_desired(&mut self, sub: &T) -> Option<T> {
    let pos = self.desired.iter().position(|s| s == sub)?;
    let removed = self.desired.remove(pos);
    self.confirmed.retain(|s| s != &removed);
    Some(removed)
  }

  /// Marks `sub` as confirmed on the active connection, returning `true` if newly confirmed.
  pub fn mark_confirmed(&mut self, sub: T) -> bool {
    if self.is_confirmed(&sub) {
      return false;
    }
    self.confirmed.push(sub);
    true
  }

  /// Removes `sub` from the confirmed set, returning `true` if it was previously confirmed.
  pub fn mark_unconfirmed(&mut self, sub: &T) -> bool {
    let before = self.confirmed.len();
    self.confirmed.retain(|s| s != sub);
    self.confirmed.len() != before
  }
}
