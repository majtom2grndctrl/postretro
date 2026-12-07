// Counting global allocator support for zero-allocation and peak-byte assertions.
// See: context/lib/development_guide.md §3.5 (No `unsafe` — the System
//      delegation below is one of its two approved exceptions; the other is
//      the macOS `dev-tools` read of the Metal device's allocated size) and
//      §1.4 (performance).
#![allow(unsafe_code)]

// The IR eval pass must perform ZERO heap allocation per tick (scripting.md
// §11). To prove it, this module provides a global allocator that delegates
// verbatim to `std::alloc::System` and bumps a *per-thread* counter on every
// allocation. A test arms the probe *after* bind, snapshots its own thread's
// counter, runs `eval_value`, and asserts the alloc delta is zero. Bind and the
// write path are excluded from the assertion window. Counting per thread (not a
// process-global atomic) keeps the assertion stable under `cargo test`'s
// parallel pool — concurrent test threads cannot inflate the measured window.
//
// The same allocator also keeps process-wide byte counters — live, peak live
// and largest single allocation — for peak-byte assertions ([`PeakWindow`]).
// Those see every thread, so a peak test runs alone in its process
// ([`run_alone_in_process`]).
//
// Each crate whose tests arm the probe installs [`CountingAllocator`] as a
// `#[cfg(test)]` `#[global_allocator]` at its own root, because the attribute
// must sit on a crate-root static. See: context/lib/testing_guide.md
// §Resource bounds.

mod isolated;
mod peak;

pub use isolated::run_alone_in_process;
pub use peak::{PeakWindow, ProcessCounters};

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    /// Per-thread allocation count. The probe measures the delta on the
    /// measuring thread alone, which keeps the *global* counting allocator
    /// robust under `cargo test`'s parallel thread pool: allocations on other
    /// test threads land in *their* thread-local and never pollute the window.
    ///
    /// `const`-initialized so the first access on a thread performs no lazy heap
    /// init — a plain TLS read that cannot re-enter the allocator. `Cell<usize>`
    /// has no destructor, so writes during thread teardown stay valid too.
    static THREAD_ALLOC_COUNT: Cell<usize> = const { Cell::new(0) };

    /// Set once [`AllocSnapshot::arm`] has verified the allocator on this
    /// thread. The canary runs only on a thread's first `arm`, which cannot sit
    /// inside another open window on the same thread, so nested windows (an
    /// outer measure around inner exclusions) never see the canary allocation.
    static ALLOCATOR_VERIFIED: Cell<bool> = const { Cell::new(false) };
}

/// Increment the current thread's allocation counter. Allocation-free: `with`
/// over a `const`-initialized `Cell` is a plain thread-local read/write.
fn bump_thread_alloc_count() {
    THREAD_ALLOC_COUNT.with(|count| count.set(count.get().wrapping_add(1)));
}

/// A global allocator that forwards every request verbatim to the system
/// allocator and only adds bookkeeping: a per-thread allocation count and the
/// process-wide byte counters. Installing it lets a test count allocations
/// across a precise window.
pub struct CountingAllocator;

// SAFETY: every method forwards the *identical* `ptr`/`layout` to the
// corresponding `std::alloc::System` method — the System allocator already
// upholds the `GlobalAlloc` contract, and we add nothing but a `const`-init
// thread-local counter increment and process-wide atomic counter updates
// around the verbatim call. Neither performs an allocation (so neither can
// re-enter the allocator). The only use of a returned pointer is a null check
// on its value. No pointer is fabricated, reinterpreted, dereferenced or freed
// by us; the layout passed to `dealloc`/`realloc` is the one the caller paired
// with the original allocation. The bookkeeping cannot violate any safety
// invariant the System allocator relies on.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        bump_thread_alloc_count();
        let grant = peak::Grant::reserve(layout.size());
        // SAFETY: forwards the caller's layout unchanged to the system allocator.
        let ptr = unsafe { System.alloc(layout) };
        grant.settle(!ptr.is_null());
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr`/`layout` are the verbatim pair the caller received from
        // a prior `alloc`/`realloc` on this same allocator (which forwarded to
        // System), so this is a valid System deallocation.
        unsafe { System.dealloc(ptr, layout) };
        peak::release(layout.size());
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        bump_thread_alloc_count();
        let grant = peak::Grant::reserve(layout.size());
        // SAFETY: forwards the caller's layout unchanged to the system allocator.
        let ptr = unsafe { System.alloc_zeroed(layout) };
        grant.settle(!ptr.is_null());
        ptr
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        bump_thread_alloc_count();
        // Counted as the new block granted before the old one is returned: a
        // moving realloc holds both while it copies, so peak covers that
        // transient. On failure the old block stays allocated and counted.
        let grant = peak::Grant::reserve(new_size);
        // SAFETY: `ptr`/`layout` are the verbatim pair from a prior allocation
        // and `new_size` is the caller's; all forwarded unchanged to System.
        let new_ptr = unsafe { System.realloc(ptr, layout, new_size) };
        let granted = !new_ptr.is_null();
        grant.settle(granted);
        if granted {
            peak::release(layout.size());
        }
        new_ptr
    }
}

/// A snapshot of the allocation counters, used to measure a delta across a
/// precise window.
#[derive(Clone, Copy, Debug)]
pub struct AllocSnapshot {
    allocs: usize,
}

impl AllocSnapshot {
    /// Capture the current thread's allocation count. Call this AFTER bind,
    /// immediately before the work whose allocations must be zero, and read it
    /// back via [`AllocSnapshot::allocs_since`] on the *same* thread.
    ///
    /// Panics if [`CountingAllocator`] is not this binary's global allocator:
    /// without it the counter never moves and every zero-allocation assertion
    /// passes vacuously. See [`counting_allocator_is_installed`].
    pub fn arm() -> Self {
        if !ALLOCATOR_VERIFIED.with(Cell::get) {
            assert!(
                counting_allocator_is_installed(),
                "alloc_probe: CountingAllocator is not the global allocator in this \
                 test binary, so allocs_since() would always read 0. Add \
                 `#[cfg(test)] #[global_allocator] static ALLOCATOR: \
                 postretro_sim::alloc_probe::CountingAllocator = \
                 postretro_sim::alloc_probe::CountingAllocator;` at the crate root."
            );
            ALLOCATOR_VERIFIED.with(|verified| verified.set(true));
        }
        Self {
            allocs: THREAD_ALLOC_COUNT.with(Cell::get),
        }
    }

    /// Number of `alloc`-family calls on this thread since [`AllocSnapshot::arm`].
    pub fn allocs_since(self) -> usize {
        THREAD_ALLOC_COUNT.with(Cell::get).wrapping_sub(self.allocs)
    }
}

/// Canary: performs one heap allocation and reports whether this thread's
/// counter observed it. `false` means [`CountingAllocator`] is not installed as
/// the global allocator, so the probe is dead. Allocates once, so call it
/// outside any open window. [`AllocSnapshot::arm`] calls it on each thread's
/// first window, before taking its snapshot.
pub fn counting_allocator_is_installed() -> bool {
    let before = THREAD_ALLOC_COUNT.with(Cell::get);
    // `black_box` keeps the optimizer from eliding the allocation pair.
    drop(std::hint::black_box(Box::new(0u8)));
    THREAD_ALLOC_COUNT.with(Cell::get) != before
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_foundation::{
        BakedIr, BindingScope, CURRENT_IR_VERSION, IrNode, IrType, IrValue, ResolvedInput,
        ResolvedOutput, bind, eval_value,
    };

    struct StubScope;

    impl BindingScope for StubScope {
        type InputHandle = usize;
        type OutputHandle = usize;

        fn resolve_input(&self, name: &str) -> Option<ResolvedInput<usize>> {
            match name {
                "speed" => Some(ResolvedInput {
                    handle: 0,
                    ir_type: IrType::Number,
                }),
                "grounded" => Some(ResolvedInput {
                    handle: 1,
                    ir_type: IrType::Bool,
                }),
                _ => None,
            }
        }

        fn resolve_output(&self, _name: &str) -> Option<ResolvedOutput<usize>> {
            None
        }

        fn read(&self, handle: &usize) -> IrValue {
            match *handle {
                0 => IrValue::Number(4.0),
                1 => IrValue::Bool(true),
                _ => unreachable!("unknown stub input handle"),
            }
        }

        fn write(&mut self, _handle: &usize, _value: IrValue) {
            unreachable!("alloc probe stub exposes no outputs")
        }
    }

    fn num(v: f32) -> Box<IrNode> {
        Box::new(IrNode::Const {
            value: IrValue::Number(v),
        })
    }

    fn input(name: &str) -> Box<IrNode> {
        Box::new(IrNode::Input {
            name: name.to_string(),
            owner: None,
        })
    }

    #[test]
    fn probe_counts_a_real_allocation() {
        let snapshot = AllocSnapshot::arm();
        let v: Vec<u64> = std::hint::black_box(Vec::with_capacity(16));
        let allocs = snapshot.allocs_since();
        drop(v);
        assert!(allocs > 0, "probe must observe a Vec allocation");
    }

    /// Build a tree containing at least one of every opcode, nested at least two
    /// levels deep, then bind it and assert `eval_value` allocates nothing.
    #[test]
    fn eval_pass_is_zero_allocation_over_every_opcode() {
        // Numeric subtree exercising add/sub/mul/div/clamp/lerp, ≥2 deep.
        let arithmetic = IrNode::Clamp {
            x: Box::new(IrNode::Lerp {
                a: Box::new(IrNode::Add {
                    a: input("speed"),
                    b: num(1.0),
                }),
                b: Box::new(IrNode::Sub {
                    a: num(10.0),
                    b: Box::new(IrNode::Mul {
                        a: num(2.0),
                        b: Box::new(IrNode::Div {
                            a: num(8.0),
                            b: num(4.0),
                        }),
                    }),
                }),
                t: num(0.5),
            }),
            lo: num(0.0),
            hi: num(100.0),
        };

        // Boolean subtree exercising lt/le/gt/ge plus eq/ne, ≥2 deep. The four
        // ordered comparisons take number operands and yield booleans; eq/ne
        // then combine those booleans (eq/ne accept any matching operand type),
        // so the whole subtree stays well-typed down to a single boolean.
        let condition = IrNode::Ne {
            a: Box::new(IrNode::Eq {
                a: input("grounded"),
                b: Box::new(IrNode::Lt {
                    a: num(1.0),
                    b: num(2.0),
                }),
            }),
            b: Box::new(IrNode::Eq {
                a: Box::new(IrNode::Le {
                    a: num(1.0),
                    b: num(2.0),
                }),
                b: Box::new(IrNode::Ne {
                    a: Box::new(IrNode::Gt {
                        a: num(3.0),
                        b: num(2.0),
                    }),
                    b: Box::new(IrNode::Ge {
                        a: num(3.0),
                        b: num(2.0),
                    }),
                }),
            }),
        };

        // Root selects between the arithmetic value and 0 based on `condition`,
        // so every opcode is reachable in one eval.
        let root = IrNode::Select {
            cond: Box::new(condition),
            a: Box::new(arithmetic),
            b: num(0.0),
        };

        let scope = StubScope;
        let program = bind(
            &BakedIr {
                version: CURRENT_IR_VERSION,
                output: None,
                root,
            },
            &scope,
        )
        .expect("the all-opcode tree binds");

        // Warm any one-time lazy state the test framework or scope might touch
        // by evaluating once before arming, so the measured window is pure eval.
        let _ = eval_value(&program, &scope);

        let snapshot = AllocSnapshot::arm();
        let value = eval_value(&program, &scope);
        let allocs = snapshot.allocs_since();

        // The value must be well-formed (a number, since the chosen arm is
        // arithmetic) and the eval window must have allocated nothing.
        assert!(matches!(value, IrValue::Number(_)), "value: {value:?}");
        assert_eq!(allocs, 0, "eval pass must perform zero heap allocations");
    }
}
