//! Typed indices into GPU-visible storage.

use core::cmp::Ordering;
use core::fmt;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;

/// A typed index into a [`Slab`] or a bindless array.
///
/// A handle is a `u32` and nothing more. The type parameter is a compile-time
/// tag: it stops a `Handle<Material>` from being passed where a
/// `Handle<Mesh>` is expected, and costs nothing at runtime.
///
/// The representation is *identical* to the index the shader reads. A handle
/// can be embedded directly in a GPU struct and it will mean the same thing
/// on both sides of the boundary — there is no `+1` offset and no encoding.
/// That is deliberate: this whole design exists to remove invisible seams
/// between Rust and WGSL.
///
/// ```ignore
/// #[derive(GpuStruct)]
/// #[repr(C)]
/// struct DrawInfo {
///     material: Handle<PbrMaterial>,  // -> u32 in WGSL
///     instance: Handle<InstanceData>, // -> u32 in WGSL
/// }
/// ```
///
/// # Absence
///
/// WGSL has no `Option`, so absence is expressed by the [`Handle::NONE`]
/// sentinel rather than by `Option<Handle<T>>`. Note that a *zeroed* handle
/// is not `NONE` — it is a valid handle to index `0`. This is why `Handle`
/// deliberately does not implement [`Default`]: a defaulted handle silently
/// aliasing element zero is exactly the kind of bug that is unpleasant to
/// find on the GPU.
///
/// # Staleness
///
/// A handle carries no generation counter, so it cannot detect that the slot
/// it points at has been recycled. Protection comes from the allocator
/// instead: a freed index is not handed out again until the frames that could
/// still be reading it have retired. That deferral is required for GPU
/// correctness regardless — the GPU may still be reading the old contents —
/// and it happens to cover most of what a generation counter would catch.
/// See `docs/02-mem.md`.
#[repr(transparent)]
pub struct Handle<T> {
    index: u32,
    /// `fn() -> T` rather than `T`.
    ///
    /// `PhantomData<T>` would make `Handle<T>` inherit `T`'s auto traits, so a
    /// handle to a non-`Send` type would itself stop being `Send` — absurd for
    /// something that is a `u32`. `fn() -> T` is covariant in `T` and is
    /// unconditionally `Send + Sync + Copy`.
    _marker: PhantomData<fn() -> T>,
}

impl<T> Handle<T> {
    /// The sentinel meaning "no element".
    ///
    /// Shaders compare against `0xffffffffu`. Using the top of the range
    /// rather than `0` keeps index `0` usable as an ordinary element.
    pub const NONE: Self = Self::from_index(u32::MAX);

    /// Wraps a raw index.
    ///
    /// No validation happens here — a handle is only meaningful against the
    /// collection that produced it.
    #[inline]
    pub const fn from_index(index: u32) -> Self {
        Self { index, _marker: PhantomData }
    }

    /// The raw index, exactly as the shader sees it.
    #[inline]
    pub const fn index(self) -> u32 {
        self.index
    }

    /// Whether this is [`Handle::NONE`].
    #[inline]
    pub const fn is_none(self) -> bool {
        self.index == Self::NONE.index
    }

    /// Whether this refers to an element.
    #[inline]
    pub const fn is_some(self) -> bool {
        !self.is_none()
    }

    /// Reinterprets the handle as pointing into a collection of `U`.
    ///
    /// An escape hatch for code that erases the element type, such as a
    /// generic slab registry. It defeats the only guarantee this type
    /// provides, so it is spelled out rather than implicit.
    #[inline]
    pub const fn cast<U>(self) -> Handle<U> {
        Handle::from_index(self.index)
    }
}

// The impls below are written out by hand on purpose. `#[derive]` would place
// a `T: Trait` bound on every one of them, so `Handle<NotClone>` would not be
// `Clone` even though the handle is a plain `u32`. This is the standard
// `PhantomData` pitfall.

impl<T> Clone for Handle<T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Handle<T> {}

impl<T> PartialEq for Handle<T> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index
    }
}

impl<T> Eq for Handle<T> {}

impl<T> PartialOrd for Handle<T> {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Ordered by index, so handles can be sorted and binary-searched. `NONE`
/// sorts last, which is where an absent element belongs.
impl<T> Ord for Handle<T> {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        self.index.cmp(&other.index)
    }
}

impl<T> Hash for Handle<T> {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.index.hash(state);
    }
}

/// Prints the element type so log lines stay readable:
/// `Handle<PbrMaterial>(12)`, or `Handle<PbrMaterial>(NONE)`.
impl<T> fmt::Debug for Handle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = core::any::type_name::<T>();
        let short = name.rsplit("::").next().unwrap_or(name);
        if self.is_none() {
            write!(f, "Handle<{short}>(NONE)")
        } else {
            write!(f, "Handle<{short}>({})", self.index)
        }
    }
}

// SAFETY: `Handle<T>` is `#[repr(transparent)]` over a `u32` plus a
// zero-sized `PhantomData`, so it is four bytes with no padding and every bit
// pattern is a valid value. The `T: 'static` bound exists only because
// `bytemuck::Pod` requires it.
unsafe impl<T: 'static> bytemuck::Zeroable for Handle<T> {}
unsafe impl<T: 'static> bytemuck::Pod for Handle<T> {}

#[cfg(test)]
mod tests {
    use super::*;

    struct Material;
    struct Mesh;

    #[test]
    fn is_abi_identical_to_u32() {
        assert_eq!(size_of::<Handle<Material>>(), size_of::<u32>());
        assert_eq!(align_of::<Handle<Material>>(), align_of::<u32>());
    }

    #[test]
    fn round_trips_through_its_index() {
        assert_eq!(Handle::<Material>::from_index(7).index(), 7);
    }

    #[test]
    fn zeroed_is_element_zero_not_none() {
        // The distinction that motivates the absence of a `Default` impl.
        let zeroed: Handle<Material> = bytemuck::Zeroable::zeroed();
        assert_eq!(zeroed.index(), 0);
        assert!(zeroed.is_some());
        assert!(Handle::<Material>::NONE.is_none());
    }

    #[test]
    fn none_sorts_after_every_real_handle() {
        let mut v =
            vec![Handle::<Material>::NONE, Handle::from_index(5), Handle::from_index(1)];
        v.sort();
        assert_eq!(v, [Handle::from_index(1), Handle::from_index(5), Handle::NONE]);
    }

    #[test]
    fn survives_a_non_copy_non_send_element_type() {
        // `PhantomData<T>` would have made this handle neither `Copy` nor `Send`.
        struct Awkward(#[allow(dead_code)] std::rc::Rc<()>);
        fn assert_copy_send_sync<T: Copy + Send + Sync>() {}
        assert_copy_send_sync::<Handle<Awkward>>();
    }

    #[test]
    fn casting_preserves_the_index() {
        let material = Handle::<Material>::from_index(3);
        let mesh: Handle<Mesh> = material.cast();
        assert_eq!(mesh.index(), 3);
    }
}
