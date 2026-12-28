//! Criterion benchmarks for construction, archive access and lookup.
use criterion::{BatchSize, Criterion, Throughput, criterion_group, criterion_main};
use pgm_rs::{ModelMode, PgmIndex};
use std::hint::black_box;
use std::time::Duration;

const SIZE: usize = 1 << 18;
const QUERIES: usize = 1 << 14;

fn random() -> impl FnMut() -> u64 {
    let mut state = 42u64;
    move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    }
}

fn query_batch<T>(queries: &[u64], lookup: impl Fn(u64) -> T) {
    for &key in queries {
        black_box(lookup(black_box(key)));
    }
}

fn benchmark(c: &mut Criterion, name: &str, keys: &[u64], epsilons: &[usize]) {
    // Even keys give equal numbers of hits and misses.
    let mut rng = random();
    let queries: Vec<_> = (0..QUERIES)
        .map(|i| keys[rng() as usize % keys.len()] + (i % 2) as u64)
        .collect();
    let mut baseline = c.benchmark_group(format!("{name}/slice"));
    baseline.throughput(Throughput::Elements(QUERIES as u64));
    baseline.bench_function("lower_bound", |b| {
        b.iter(|| query_batch(&queries, |q| keys.partition_point(|&k| k < q)));
    });
    baseline.finish();

    for &epsilon in epsilons {
        for (route, top) in [("direct", None), ("route4", Some(4))] {
            for (label, mode, checksum) in [
                ("integer", ModelMode::Integer, true),
                ("balanced", ModelMode::Balanced, true),
                ("compact", ModelMode::Compact, true),
                ("compact-no-checksum", ModelMode::Compact, false),
            ] {
                let builder = PgmIndex::builder()
                    .mode(mode)
                    .checksum(checksum)
                    .epsilon(epsilon)
                    .routing_epsilon(top);
                let index = builder.build(keys).unwrap();
                let bytes = index.as_bytes();
                let id = format!("{name}/pgm-rs-{label}/eps{epsilon}/{route}");
                if std::env::var_os("PGM_STATS").is_some() {
                    let total: usize = queries.iter().map(|&q| index.search(q).len()).sum();
                    let mean_width = total as f64 / queries.len() as f64;
                    eprintln!(
                        "{id},index_bytes={},mean_width={mean_width:.1}",
                        bytes.len()
                    );
                }
                // Exercise an odd address even if the allocator gives us an odd base.
                let mut buffer = vec![0; bytes.len() + 2];
                let offset = buffer.as_ptr().align_offset(2) + 1;
                let archive = &mut buffer[offset..offset + bytes.len()];
                archive.copy_from_slice(bytes);
                let archive: &[u8] = archive;
                let view = PgmIndex::open(archive).unwrap();

                let mut group = c.benchmark_group(id);
                group.bench_function("build", |b| {
                    b.iter_batched(
                        || keys,
                        |input| builder.build(input).unwrap(),
                        BatchSize::PerIteration,
                    );
                });
                group.bench_function("to_bytes", |b| {
                    b.iter_batched(
                        || &index,
                        |idx| idx.to_bytes().unwrap(),
                        BatchSize::PerIteration,
                    );
                });
                group.bench_function("open", |b| {
                    b.iter(|| PgmIndex::<u64>::open(black_box(archive)).unwrap());
                });
                group.bench_function("open_trusted", |b| {
                    b.iter(|| PgmIndex::<u64>::open_trusted(black_box(archive)).unwrap());
                });
                group.throughput(Throughput::Elements(QUERIES as u64));
                group.bench_function("search", |b| {
                    b.iter(|| query_batch(&queries, |q| index.search(q)));
                });
                group.bench_function("lower_bound", |b| {
                    b.iter(|| query_batch(&queries, |q| index.lower_bound(keys, q)));
                });
                group.bench_function("view_search", |b| {
                    b.iter(|| query_batch(&queries, |q| view.search(q)));
                });
                group.bench_function("view_lower_bound", |b| {
                    b.iter(|| query_batch(&queries, |q| view.lower_bound(keys, q)));
                });
                group.finish();
            }
        }
    }
}

fn indexes(c: &mut Criterion) {
    let uniform: Vec<_> = (0..SIZE as u64).map(|i| i * 10).collect();
    benchmark(c, "uniform", &uniform, &[8]);

    let mut rng = random();
    let mut key = 0;
    let clustered: Vec<_> = (0..SIZE)
        .map(|_| {
            let step = rng();
            key += if step & 63 == 0 { 100_000 } else { step & 14 };
            key
        })
        .collect();
    benchmark(c, "clustered", &clustered, &[0, 8, 64, 512]);
}

criterion_group! {
    name = benches;
    config = Criterion::default()
        .warm_up_time(Duration::from_millis(200))
        .measurement_time(Duration::from_secs(1))
        .sample_size(30)
        .nresamples(10_000);
    targets = indexes
}
criterion_main!(benches);
