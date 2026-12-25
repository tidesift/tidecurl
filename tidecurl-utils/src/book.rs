//! Generic deterministic L2 order book state backed by `BTreeMap`.

use core::alloc::Allocator;
use std::{alloc::Global, collections::BTreeMap, vec::Vec};

/// Deterministic in-memory L2 order book indexed by ordered price `P` and size `S`.
///
/// Uses `BTreeMap<P, S>` so bid/ask iteration order is deterministic across `no_std + alloc`,
/// `std`, and `wasm32` targets without depending on `HashMap`.
///
/// Because `alloc::collections::BTreeMap<K, V, A>` remains unstable (`allocator_ext`) on Rust
/// 1.100, internal book storage uses the global allocator while depth-snapshot queries provide
/// [`top_bids_in`](Self::top_bids_in), [`top_asks_in`](Self::top_asks_in),
/// [`top_bids_into`](Self::top_bids_into), and [`top_asks_into`](Self::top_asks_into) for
/// caller-controlled output allocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct L2Book<P, S> {
  bids: BTreeMap<P, S>,
  asks: BTreeMap<P, S>,
}

impl<P, S> Default for L2Book<P, S> {
  #[inline]
  fn default() -> Self {
    Self::new()
  }
}

impl<P, S> L2Book<P, S> {
  /// Creates an empty [`L2Book`].
  #[inline]
  pub const fn new() -> Self {
    Self {
      bids: BTreeMap::new(),
      asks: BTreeMap::new(),
    }
  }

  /// Clears all bid and ask price levels.
  #[inline]
  pub fn clear(&mut self) {
    self.bids.clear();
    self.asks.clear();
  }

  /// Returns `true` if both bid and ask sides contain zero price levels.
  #[inline]
  pub fn is_empty(&self) -> bool {
    self.bids.is_empty() && self.asks.is_empty()
  }

  /// Returns the number of active bid price levels.
  #[inline]
  pub fn bid_levels(&self) -> usize {
    self.bids.len()
  }

  /// Returns the number of active ask price levels.
  #[inline]
  pub fn ask_levels(&self) -> usize {
    self.asks.len()
  }

  /// Returns a shared reference to the underlying bid map (ascending price order).
  #[inline]
  pub const fn bids(&self) -> &BTreeMap<P, S> {
    &self.bids
  }

  /// Returns a shared reference to the underlying ask map (ascending price order).
  #[inline]
  pub const fn asks(&self) -> &BTreeMap<P, S> {
    &self.asks
  }

  /// Iterates over all bids ordered best (highest price) first.
  #[inline]
  pub fn bids_desc(&self) -> impl Iterator<Item = (&P, &S)> {
    self.bids.iter().rev()
  }

  /// Iterates over all asks ordered best (lowest price) first.
  #[inline]
  pub fn asks_asc(&self) -> impl Iterator<Item = (&P, &S)> {
    self.asks.iter()
  }

  /// Returns the best (highest-priced) bid level, if any.
  #[inline]
  pub fn best_bid(&self) -> Option<(&P, &S)> {
    self.bids.iter().next_back()
  }

  /// Returns the best (lowest-priced) ask level, if any.
  #[inline]
  pub fn best_ask(&self) -> Option<(&P, &S)> {
    self.asks.iter().next()
  }
}

impl<P: Ord, S> L2Book<P, S> {
  /// Inserts or replaces a bid level at `price`.
  #[inline]
  pub fn upsert_bid(&mut self, price: P, size: S) -> Option<S> {
    self.bids.insert(price, size)
  }

  /// Removes a bid level at `price`, returning its previous size if present.
  #[inline]
  pub fn remove_bid(&mut self, price: &P) -> Option<S> {
    self.bids.remove(price)
  }

  /// Inserts or replaces an ask level at `price`.
  #[inline]
  pub fn upsert_ask(&mut self, price: P, size: S) -> Option<S> {
    self.asks.insert(price, size)
  }

  /// Removes an ask level at `price`, returning its previous size if present.
  #[inline]
  pub fn remove_ask(&mut self, price: &P) -> Option<S> {
    self.asks.remove(price)
  }

  /// Replaces the entire book from snapshot iterators, retaining only entries for which
  /// `is_positive(&size)` returns `true`.
  pub fn replace_snapshot<B, A>(
    &mut self,
    bids: B,
    asks: A,
    mut is_positive: impl FnMut(&S) -> bool,
  ) where
    B: IntoIterator<Item = (P, S)>,
    A: IntoIterator<Item = (P, S)>,
  {
    self.bids.clear();
    self.asks.clear();
    for (price, size) in bids {
      if is_positive(&size) {
        self.bids.insert(price, size);
      }
    }
    for (price, size) in asks {
      if is_positive(&size) {
        self.asks.insert(price, size);
      }
    }
  }

  /// Applies incremental bid and ask deltas: entries where `is_positive(&size)` is `true` are
  /// upserted; all other entries remove that price level.
  pub fn apply_deltas<B, A>(&mut self, bids: B, asks: A, mut is_positive: impl FnMut(&S) -> bool)
  where
    B: IntoIterator<Item = (P, S)>,
    A: IntoIterator<Item = (P, S)>,
  {
    for (price, size) in bids {
      if is_positive(&size) {
        self.bids.insert(price, size);
      } else {
        self.bids.remove(&price);
      }
    }
    for (price, size) in asks {
      if is_positive(&size) {
        self.asks.insert(price, size);
      } else {
        self.asks.remove(&price);
      }
    }
  }
}

impl<P: Copy, S: Copy> L2Book<P, S> {
  /// Returns up to `depth` bid levels ordered best (highest price) first.
  #[inline]
  pub fn top_bids(&self, depth: usize) -> Vec<(P, S)> {
    self.top_bids_in(depth, Global)
  }

  /// Returns up to `depth` ask levels ordered best (lowest price) first.
  #[inline]
  pub fn top_asks(&self, depth: usize) -> Vec<(P, S)> {
    self.top_asks_in(depth, Global)
  }

  /// Returns up to `depth` bid levels ordered best (highest price) first, pre-allocated in
  /// `alloc`.
  pub fn top_bids_in<A: Allocator>(&self, depth: usize, alloc: A) -> Vec<(P, S), A> {
    let mut out = Vec::with_capacity_in(depth.min(self.bids.len()), alloc);
    self.top_bids_into(depth, &mut out);
    out
  }

  /// Returns up to `depth` ask levels ordered best (lowest price) first, pre-allocated in `alloc`.
  pub fn top_asks_in<A: Allocator>(&self, depth: usize, alloc: A) -> Vec<(P, S), A> {
    let mut out = Vec::with_capacity_in(depth.min(self.asks.len()), alloc);
    self.top_asks_into(depth, &mut out);
    out
  }

  /// Writes up to `depth` bid levels (best price first) into `out`, clearing any previous
  /// contents while reusing `out`'s existing capacity and allocator.
  pub fn top_bids_into<A: Allocator>(&self, depth: usize, out: &mut Vec<(P, S), A>) {
    out.clear();
    out.extend(
      self
        .bids
        .iter()
        .rev()
        .take(depth)
        .map(|(&price, &size)| (price, size)),
    );
  }

  /// Writes up to `depth` ask levels (best price first) into `out`, clearing any previous
  /// contents while reusing `out`'s existing capacity and allocator.
  pub fn top_asks_into<A: Allocator>(&self, depth: usize, out: &mut Vec<(P, S), A>) {
    out.clear();
    out.extend(
      self
        .asks
        .iter()
        .take(depth)
        .map(|(&price, &size)| (price, size)),
    );
  }
}
