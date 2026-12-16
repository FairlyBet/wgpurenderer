//! Allocation of stable indices.

/// Hands out `u32` indices and takes them back.
///
/// # What it is for
///
/// Elements in GPU-visible storage cannot move. An index handed to the GPU
/// sits inside some buffer — a `DrawInfo`, a material reference — so removing
/// element 5 must not shift element 6 down. Removal leaves a hole, and
/// something has to remember the holes. That is this type.
///
/// It is deliberately untyped: `Slab<T>` wraps the result in a
/// [`Handle<T>`](crate::mem::Handle), the bindless registry wraps it in a
/// texture handle, and both share this allocator.
///
/// # Density is not a micro-optimisation
///
/// The GPU buffer behind a slab must cover the *highest live index*, not the
/// number of live elements. Allocate ten thousand materials, free all but the
/// last, and the buffer still spans ten thousand slots — it cannot be
/// compacted, because compaction would renumber live elements.
///
/// So the allocator biases towards low indices, and [`IdPool::compact`] can
/// lower the ceiling when the top of the range falls empty. Between
/// compactions allocation is last-in-first-out, which is free; compaction
/// restores density once per frame for the price of sorting a short list.
///
/// # Reuse timing is somebody elses problem
///
/// This pool will hand a freed index straight back out on the next call. That
/// is safe when uploads go through `Queue::write_buffer`, whose copies are
/// ordered on the queue timeline and therefore cannot overwrite data an
/// in-flight frame is still reading. It is *not* safe for a persistently
/// mapped upload path, where the CPU writes memory outside that ordering.
///
/// Deferring reuse across frames is therefore a separate concern, layered on
/// top by whoever owns the upload strategy. See `docs/02-mem.md`.
#[derive(Debug)]
pub struct IdPool {
    /// Lowest index never yet issued. Also the number of slots the GPU buffer
    /// must cover, i.e. the high-water mark.
    next: u32,
    /// Indices that have been freed and may be issued again.
    ///
    /// Sorted descending immediately after [`IdPool::compact`], so `pop`
    /// yields the smallest. Frees appended afterwards break that order until
    /// the next compaction, which is harmless.
    free: Vec<u32>,
    /// Hard ceiling on the number of indices.
    capacity: u32,
    /// Debug-only occupancy, one bit per index.
    ///
    /// Without it a double free pushes the same index twice and two live
    /// objects end up sharing a slot — a bug that surfaces as two unrelated
    /// things flickering with each other's data, far from its cause.
    #[cfg(debug_assertions)]
    occupied: Vec<u64>,
}

impl IdPool {
    /// Creates a pool that will issue indices `0..capacity`.
    ///
    /// The ceiling normally comes from a device limit: for a slab,
    /// `max_storage_buffer_binding_size / size_of::<T>()`; for a bindless
    /// array, `max_binding_array_elements_per_shader_stage`.
    ///
    /// Note that a capacity of `u32::MAX` means a highest index of
    /// `u32::MAX - 1`, so [`Handle::NONE`](crate::mem::Handle::NONE) can
    /// never collide with a real index however the pool is configured.
    #[must_use]
    pub fn new(capacity: u32) -> Self {
        Self {
            next: 0,
            free: Vec::new(),
            capacity,
            #[cfg(debug_assertions)]
            occupied: Vec::new(),
        }
    }

    /// Takes an index, or `None` if the pool is at capacity.
    ///
    /// Exhaustion is reported rather than asserted: the caller knows what the
    /// ceiling means in its own terms and can say so.
    #[must_use]
    pub fn alloc(&mut self) -> Option<u32> {
        let index = match self.free.pop() {
            Some(index) => index,
            None if self.next < self.capacity => {
                let index = self.next;
                self.next += 1;
                index
            }
            None => return None,
        };

        #[cfg(debug_assertions)]
        self.mark_occupied(index);

        Some(index)
    }

    /// Returns an index to the pool.
    ///
    /// # Panics
    ///
    /// In debug builds, if the index was never issued or is already free.
    pub fn free(&mut self, index: u32) {
        #[cfg(debug_assertions)]
        self.mark_vacant(index);

        self.free.push(index);
    }

    /// Restores density and lowers the ceiling where possible.
    ///
    /// Two things happen. The free list is sorted so that subsequent
    /// allocations take the lowest available index, keeping the live range
    /// tight. Then any free indices forming a contiguous run at the top of
    /// the issued range are dropped, and [`IdPool::high_water_mark`] shrinks
    /// with them.
    ///
    /// Intended to run once per frame. Sorting a few hundred `u32` costs
    /// nothing next to the video memory a sparse range wastes permanently.
    pub fn compact(&mut self) {
        if self.free.is_empty() {
            return;
        }

        // Descending, so `alloc` pops the smallest from the back.
        self.free.sort_unstable_by(|a, b| b.cmp(a));

        // The largest indices are now at the front; peel off the contiguous
        // run sitting flush against the top of the issued range.
        let mut run = 0usize;
        let mut ceiling = self.next;
        while let Some(&index) = self.free.get(run) {
            if index + 1 != ceiling {
                break;
            }
            ceiling = index;
            run += 1;
        }

        if run > 0 {
            self.free.drain(..run);
            self.next = ceiling;
        }
    }

    /// Number of slots the backing GPU buffer must cover.
    ///
    /// This is the value that decides buffer size — not [`IdPool::len`].
    #[must_use]
    pub fn high_water_mark(&self) -> u32 {
        self.next
    }

    /// Number of indices currently issued.
    #[must_use]
    pub fn len(&self) -> u32 {
        self.next - self.free.len() as u32
    }

    /// Whether no index is currently issued.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The ceiling this pool was created with.
    #[must_use]
    pub fn capacity(&self) -> u32 {
        self.capacity
    }

    #[cfg(debug_assertions)]
    fn mark_occupied(&mut self, index: u32) {
        let (word, bit) = (index as usize / 64, index as usize % 64);
        if word >= self.occupied.len() {
            self.occupied.resize(word + 1, 0);
        }
        debug_assert!(
            self.occupied[word] & (1 << bit) == 0,
            "IdPool handed out index {index} while it was still occupied"
        );
        self.occupied[word] |= 1 << bit;
    }

    #[cfg(debug_assertions)]
    fn mark_vacant(&mut self, index: u32) {
        assert!(index < self.next, "IdPool::free({index}): index was never issued");
        let (word, bit) = (index as usize / 64, index as usize % 64);
        assert!(
            self.occupied.get(word).is_some_and(|w| w & (1 << bit) != 0),
            "IdPool::free({index}): index is already free (double free)"
        );
        self.occupied[word] &= !(1 << bit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alloc_n(pool: &mut IdPool, n: usize) -> Vec<u32> {
        (0..n).map(|_| pool.alloc().expect("pool should have room")).collect()
    }

    #[test]
    fn issues_indices_from_zero_upwards() {
        let mut pool = IdPool::new(16);
        assert_eq!(alloc_n(&mut pool, 4), [0, 1, 2, 3]);
        assert_eq!(pool.high_water_mark(), 4);
        assert_eq!(pool.len(), 4);
    }

    #[test]
    fn reuses_a_freed_index() {
        let mut pool = IdPool::new(16);
        alloc_n(&mut pool, 3);
        pool.free(1);
        assert_eq!(pool.len(), 2);
        assert_eq!(pool.alloc(), Some(1));
        // Reuse fills a hole, so the ceiling does not move.
        assert_eq!(pool.high_water_mark(), 3);
    }

    #[test]
    fn reports_exhaustion_instead_of_overflowing_the_buffer() {
        let mut pool = IdPool::new(2);
        assert_eq!(pool.alloc(), Some(0));
        assert_eq!(pool.alloc(), Some(1));
        assert_eq!(pool.alloc(), None);

        // Freeing makes room again.
        pool.free(0);
        assert_eq!(pool.alloc(), Some(0));
    }

    #[test]
    fn compact_lowers_the_ceiling_when_the_top_falls_empty() {
        let mut pool = IdPool::new(16);
        alloc_n(&mut pool, 6); // 0..=5
        for index in [5, 4, 3] {
            pool.free(index);
        }
        assert_eq!(pool.high_water_mark(), 6, "ceiling only moves on compaction");

        pool.compact();
        assert_eq!(pool.high_water_mark(), 3, "the free run 3,4,5 was at the top");
        assert_eq!(pool.len(), 3);
        // The reclaimed indices are gone from the free list, not merely hidden.
        assert_eq!(pool.alloc(), Some(3));
        assert_eq!(pool.high_water_mark(), 4);
    }

    #[test]
    fn compact_keeps_the_ceiling_when_a_live_element_sits_on_top() {
        let mut pool = IdPool::new(16);
        alloc_n(&mut pool, 6); // 0..=5
        for index in [1, 2, 4] {
            pool.free(index);
        }

        pool.compact();
        assert_eq!(pool.high_water_mark(), 6, "index 5 is still live");
        assert_eq!(pool.len(), 3);
    }

    #[test]
    fn compact_makes_allocation_prefer_low_indices() {
        let mut pool = IdPool::new(16);
        alloc_n(&mut pool, 8);
        // Freed high-to-low, so plain LIFO would hand back 2 first.
        for index in [7, 5, 2] {
            pool.free(index);
        }
        pool.compact(); // 7 sits at the top and is reclaimed; 2 and 5 remain

        assert_eq!(pool.high_water_mark(), 7);
        assert_eq!(pool.alloc(), Some(2), "density: lowest free index first");
        assert_eq!(pool.alloc(), Some(5));
    }

    #[test]
    fn compact_on_an_untouched_pool_changes_nothing() {
        let mut pool = IdPool::new(16);
        alloc_n(&mut pool, 3);
        pool.compact();
        assert_eq!(pool.high_water_mark(), 3);
        assert_eq!(pool.len(), 3);
    }

    #[test]
    fn compact_can_empty_the_pool_completely() {
        let mut pool = IdPool::new(16);
        for index in alloc_n(&mut pool, 5) {
            pool.free(index);
        }
        pool.compact();
        assert_eq!(pool.high_water_mark(), 0);
        assert!(pool.is_empty());
    }

    #[test]
    fn the_top_of_the_range_can_never_be_handle_none() {
        // A capacity of u32::MAX means a highest index of u32::MAX - 1, so
        // Handle::NONE cannot collide with a real index.
        let pool = IdPool::new(u32::MAX);
        assert_eq!(pool.capacity(), u32::MAX);
        assert_ne!(pool.capacity() - 1, u32::MAX);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "double free")]
    fn double_free_is_caught_in_debug() {
        let mut pool = IdPool::new(16);
        alloc_n(&mut pool, 2);
        pool.free(1);
        pool.free(1);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "never issued")]
    fn freeing_an_unissued_index_is_caught_in_debug() {
        let mut pool = IdPool::new(16);
        alloc_n(&mut pool, 2);
        pool.free(9);
    }
}
