//! The only native boundary in the comparison. All calls operate on borrowed
//! slices, and the owned C++ index cannot outlive its input keys.
use super::{Group, Workload, bench_batch, bench_build};
use std::{ffi::c_void, marker::PhantomData, ptr::NonNull};

#[repr(C)]
struct Checks {
    bytes: usize,
    range_errors: usize,
    standard_errors: usize,
    partition_errors: usize,
}

#[repr(u8)]
#[derive(Clone, Copy)]
enum Operation {
    Range = 0,
    Standard = 1,
    Partition = 2,
}

unsafe extern "C" {
    fn pgm_build(keys: *const u64, len: usize, epsilon: usize) -> *mut c_void;
    fn pgm_check(
        index: *const c_void,
        queries: *const u64,
        expected: *const usize,
        n: usize,
    ) -> Checks;
    fn pgm_run(index: *const c_void, queries: *const u64, n: usize, operation: u8);
    fn pgm_destroy(index: *mut c_void);
}

struct Index<'a> {
    handle: NonNull<c_void>,
    keys: PhantomData<&'a [u64]>,
}

impl<'a> Index<'a> {
    fn new(keys: &'a [u64], epsilon: usize) -> Self {
        // SAFETY: the C++ index borrows this slice read-only for 'a.
        let ptr = unsafe { pgm_build(keys.as_ptr(), keys.len(), epsilon) };
        Self {
            handle: NonNull::new(ptr).expect("C++ PGM construction failed"),
            keys: PhantomData,
        }
    }

    fn check(&self, queries: &[u64], oracle: &[usize]) -> Checks {
        assert_eq!(queries.len(), oracle.len());
        // SAFETY: both slices cover n elements and the index is live.
        unsafe {
            pgm_check(
                self.handle.as_ptr(),
                queries.as_ptr(),
                oracle.as_ptr(),
                queries.len(),
            )
        }
    }

    fn run(&self, queries: &[u64], operation: Operation) {
        // SAFETY: the live index reads exactly this batch without retaining it.
        unsafe {
            pgm_run(
                self.handle.as_ptr(),
                queries.as_ptr(),
                queries.len(),
                operation as u8,
            )
        }
    }
}

impl Drop for Index<'_> {
    fn drop(&mut self) {
        // SAFETY: this is the unique owner of the handle returned by pgm_build.
        unsafe { pgm_destroy(self.handle.as_ptr()) }
    }
}

pub(super) fn compare(group: &mut Group<'_>, data: &Workload, epsilon: usize) {
    let index = bench_build(
        group,
        "cpp-pgm",
        || data.keys.as_slice(),
        |keys| Index::new(keys, epsilon),
    );
    let checks = index.check(&data.queries, &data.oracle);
    // Construction and range prediction are shared by both final searches.
    if checks.range_errors == 0 {
        bench_batch(group, "search", "cpp-pgm", || {
            index.run(&data.queries, Operation::Range)
        });
    }
    for (name, operation, errors) in [
        ("cpp-pgm", Operation::Standard, checks.standard_errors),
        (
            "cpp-pgm-partition",
            Operation::Partition,
            checks.partition_errors,
        ),
    ] {
        data.report(
            name,
            epsilon,
            checks.bytes,
            errors,
            Some(checks.range_errors),
        );
        if errors == 0 {
            bench_batch(group, "lower_bound", name, || {
                index.run(&data.queries, operation)
            });
        }
    }
}
