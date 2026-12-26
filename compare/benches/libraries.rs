//! Criterion owns all sampling, timing and statistical analysis.
#![deny(clippy::undocumented_unsafe_blocks)]

#[cfg(pgm_cpp)]
#[path = "support/cpp.rs"]
mod cpp;

use criterion::{
    BatchSize, BenchmarkGroup, BenchmarkId, Criterion, Throughput, criterion_group, criterion_main,
    measurement::WallTime,
};
use learned_index_lab::MultilevelPgmIndex;
use pgm_extra::Static;
use pgm_rs::{ModelMode, PgmIndex};
use std::hint::black_box;
use std::ops::Range;
use std::time::Duration;

type Group<'a> = BenchmarkGroup<'a, WallTime>;

const N: usize = 1_000_000;
const QUERIES: usize = 131_072;
const ROUTING: usize = 4;
const NO_RANGE: Option<fn(u64) -> Range<usize>> = None;

fn random(mut state: u64) -> impl FnMut() -> u64 {
    move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    }
}

// PerIteration keeps input cloning and destruction outside the timed build.
fn bench_build<I, T>(
    group: &mut Group<'_>,
    name: &str,
    prepare: impl Fn() -> I,
    build: impl Fn(I) -> T,
) -> T {
    group.throughput(Throughput::Elements(N as u64));
    group.bench_function(BenchmarkId::new("build", name), |b| {
        b.iter_batched(&prepare, &build, BatchSize::PerIteration);
    });
    build(prepare())
}

fn bench_batch(group: &mut Group<'_>, op: &str, name: &str, run: impl Fn()) {
    group.throughput(Throughput::Elements(QUERIES as u64));
    group.bench_function(BenchmarkId::new(op, name), |b| b.iter(&run));
}

struct Workload {
    dataset: &'static str,
    keys: Vec<u64>,
    queries: Vec<u64>,
    oracle: Vec<usize>,
}

impl Workload {
    fn new(dataset: &'static str, spread: bool) -> Self {
        let mut next = random(42);
        let mut value = 0;
        let keys: Vec<u64> = (0..N)
            .map(|i| {
                match dataset {
                    "uniform" => value = i as u64 * 10,
                    "clustered" => {
                        let x = next();
                        value += if x & 63 == 0 { 100_000 } else { 2 + (x & 14) };
                    }
                    "random" => value += 2 + (next() & 65_534),
                    _ => unreachable!(),
                }
                value
            })
            .collect();
        let mut next = random(991);
        let queries: Vec<_> = (0..QUERIES)
            .map(|i| {
                let draw = next();
                if spread && i % 2 == 1 {
                    keys[0] + 1 + (draw % ((keys[N - 1] - keys[0]) / 2)) * 2
                } else {
                    keys[(draw % N as u64) as usize] + (i % 2) as u64
                }
            })
            .collect();
        let oracle = queries
            .iter()
            .map(|&q| keys.partition_point(|&k| k < q))
            .collect();
        Self {
            dataset,
            keys,
            queries,
            oracle,
        }
    }

    fn batch<T>(&self, lookup: &impl Fn(u64) -> T) {
        for &key in &self.queries {
            black_box(lookup(black_box(key)));
        }
    }

    fn report(
        &self,
        name: &str,
        epsilon: usize,
        bytes: usize,
        errors: usize,
        range_errors: Option<usize>,
    ) {
        if errors != 0
            || range_errors.is_some_and(|n| n != 0)
            || std::env::var_os("PGM_STATS").is_some()
        {
            let ranges = range_errors.map_or_else(|| "NA".to_owned(), |v| v.to_string());
            eprintln!(
                "CHECK,{name},{},{epsilon},lookup_errors={errors},range_errors={ranges},index_bytes={bytes}",
                self.dataset
            );
        }
    }

    fn lookups(
        &self,
        group: &mut Group<'_>,
        library: &str,
        epsilon: usize,
        bytes: usize,
        range: Option<impl Fn(u64) -> Range<usize>>,
        lower: impl Fn(u64) -> usize,
    ) {
        let mut errors = 0;
        for (&query, &expected) in self.queries.iter().zip(&self.oracle) {
            let actual = lower(query);
            if actual != expected {
                if errors == 0 {
                    eprintln!(
                        "{library} {} epsilon={epsilon} first mismatch at key {query}, got {actual}, expected {expected}",
                        self.dataset
                    );
                }
                errors += 1;
            }
        }
        let mut range_errors = 0;
        if let Some(search) = &range {
            for (&query, &expected) in self.queries.iter().zip(&self.oracle) {
                let bounds = search(query);
                let hit = self.keys.get(expected) == Some(&query);
                if bounds.end > self.keys.len()
                    || bounds.start > expected
                    || expected > bounds.end
                    || (hit && expected == bounds.end)
                {
                    range_errors += 1;
                }
            }
        }
        self.report(
            library,
            epsilon,
            bytes,
            errors,
            range.as_ref().map(|_| range_errors),
        );
        if let Some(search) = range.filter(|_| range_errors == 0) {
            bench_batch(group, "search", library, || self.batch(&search));
        }
        if errors == 0 {
            bench_batch(group, "lower_bound", library, || self.batch(&lower));
        }
    }

    fn local(
        &self,
        group: &mut Group<'_>,
        epsilon: usize,
        name: &str,
        mode: ModelMode,
        checksum: bool,
        view: bool,
    ) {
        let keys = self.keys.as_slice();
        let builder = PgmIndex::builder()
            .mode(mode)
            .checksum(checksum)
            .epsilon(epsilon)
            .routing_epsilon(Some(ROUTING));
        let owned = bench_build(group, name, || keys, |input| builder.build(input).unwrap());
        let bytes = owned.as_bytes().len();
        self.lookups(
            group,
            name,
            epsilon,
            bytes,
            Some(|q| owned.search(q)),
            |q| owned.lower_bound(keys, q),
        );
        if !view {
            return;
        }
        let mut buffer = vec![0u8; bytes + 2];
        let offset = buffer.as_ptr().align_offset(2) + 1;
        let unaligned = &mut buffer[offset..offset + bytes];
        unaligned.copy_from_slice(owned.as_bytes());
        let view = PgmIndex::open(unaligned).unwrap();
        self.lookups(
            group,
            &format!("{name}-view"),
            epsilon,
            bytes,
            Some(|q| view.search(q)),
            |q| view.lower_bound(keys, q),
        );
    }

    fn compare(&self, group: &mut Group<'_>, epsilon: usize, sweep: bool) {
        for (name, mode) in [
            ("pgm-rs-integer", ModelMode::Integer),
            ("pgm-rs-balanced", ModelMode::Balanced),
            ("pgm-rs-compact", ModelMode::Compact),
        ] {
            self.local(
                group,
                epsilon,
                name,
                mode,
                true,
                !sweep || mode == ModelMode::Compact,
            );
        }
        if !sweep {
            self.local(
                group,
                epsilon,
                "pgm-rs-compact-no-checksum",
                ModelMode::Compact,
                false,
                false,
            );
        }
        if epsilon == 0 {
            return;
        }

        let keys = self.keys.as_slice();
        let extra = bench_build(
            group,
            "pgm-extra",
            || keys,
            |data| Static::new(data, epsilon, ROUTING).unwrap(),
        );
        self.lookups(
            group,
            "pgm-extra",
            epsilon,
            extra.size_in_bytes(),
            Some(|q| {
                let window = extra.search(&q);
                window.lo..window.hi
            }),
            |q| extra.lower_bound(keys, &q),
        );

        let lab = bench_build(
            group,
            "learned_index_lab",
            || keys.to_vec(),
            |data| MultilevelPgmIndex::build_with_epsilons(data, epsilon, ROUTING),
        );
        self.lookups(
            group,
            "learned_index_lab",
            epsilon,
            lab.index_size_in_bytes(),
            NO_RANGE,
            |q| lab.lower_bound(q),
        );

        #[cfg(pgm_cpp)]
        cpp::compare(group, self, epsilon);
    }
}

fn libraries(c: &mut Criterion) {
    let sweep = std::env::var_os("PGM_SWEEP").is_some();
    let spread = std::env::var_os("PGM_SPREAD").is_some();
    let profile = if spread { "spread" } else { "near" };
    let epsilons: &[usize] = if sweep {
        &[
            0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 24, 31, 32, 48, 63, 64, 128,
            256, 512, 1024,
        ]
    } else {
        &[8, 64]
    };
    for dataset in ["uniform", "clustered", "random"] {
        let workload = Workload::new(dataset, spread);
        let mut baseline = c.benchmark_group(format!("{profile}/{dataset}/baseline"));
        bench_batch(&mut baseline, "lower_bound", "slice", || {
            workload.batch(&|q| workload.keys.partition_point(|&k| k < q));
        });
        baseline.finish();
        for &epsilon in epsilons {
            let mut group = c.benchmark_group(format!("{profile}/{dataset}/eps{epsilon}"));
            workload.compare(&mut group, epsilon, sweep);
            group.finish();
        }
    }
}

criterion_group! {
    name = benches;
    config = Criterion::default()
        .warm_up_time(Duration::from_millis(200))
        .measurement_time(Duration::from_secs(1))
        .sample_size(20)
        .nresamples(10_000);
    targets = libraries
}
criterion_main!(benches);
