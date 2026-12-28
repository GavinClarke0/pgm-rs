// Criterion times a whole batch per call. The Rust runner owns the inputs.
#ifdef _OPENMP
#error "Build this comparison without OpenMP"
#endif

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <pgm/pgm_index.hpp>

using Key = std::uint64_t;
using std::size_t;

struct Checks {
    size_t bytes, range_errors, standard_errors, partition_errors;
};

struct Reference {
    virtual ~Reference() = default;
    virtual Checks check(const Key *queries, const size_t *expected, size_t n) const = 0;
    virtual void run(const Key *queries, size_t n, std::uint8_t operation) const = 0;
};

template <class Lookup>
static void batch(const Key *queries, size_t count, Lookup lookup) {
    for (size_t i = 0; i < count; ++i) {
        auto key = queries[i];
        asm volatile("" : "+r"(key) : : "memory");
        auto result = lookup(key);
        asm volatile("" : : "m"(result) : "memory");
    }
}

template <size_t Epsilon>
struct Model final : Reference {
    const Key *keys;
    const size_t len;
    const pgm::PGMIndex<Key, Epsilon, 4> index;

    Model(const Key *keys, size_t len) : keys(keys), len(len), index(keys, keys + len) {}

    size_t standard(Key key, pgm::ApproxPos bounds) const {
        return std::lower_bound(keys + bounds.lo, keys + bounds.hi, key) - keys;
    }

    size_t partition(Key key, pgm::ApproxPos bounds) const {
        auto base = bounds.lo;
        auto count = bounds.hi - bounds.lo;
        if (count == 0)
            return base;
        while (count > 1) {
            const auto half = count / 2;
            const auto mid = base + half;
            base = keys[mid] < key ? mid : base;
            count -= half;
        }
        return base + (keys[base] < key);
    }

    Checks check(const Key *queries, const size_t *expected, size_t n) const override {
        Checks result{index.size_in_bytes(), 0, 0, 0};
        for (size_t i = 0; i < n; ++i) {
            const auto bounds = index.search(queries[i]);
            if (bounds.lo > bounds.hi || bounds.hi > len) {
                ++result.range_errors;
                ++result.standard_errors;
                ++result.partition_errors;
                continue;
            }
            const bool hit = expected[i] < len && keys[expected[i]] == queries[i];
            if (bounds.lo > expected[i] || expected[i] > bounds.hi || (hit && expected[i] == bounds.hi))
                ++result.range_errors;
            if (standard(queries[i], bounds) != expected[i])
                ++result.standard_errors;
            if (partition(queries[i], bounds) != expected[i])
                ++result.partition_errors;
        }
        return result;
    }

    void run(const Key *queries, size_t n, std::uint8_t operation) const override {
        switch (operation) {
        case 0:
            return batch(queries, n, [&](Key key) { return index.search(key); });
        case 1:
            return batch(queries, n, [&](Key key) { return standard(key, index.search(key)); });
        case 2:
            return batch(queries, n, [&](Key key) { return partition(key, index.search(key)); });
        }
    }
};

extern "C" Reference *pgm_build(const Key *keys, size_t len, size_t epsilon) noexcept {
    // Upstream requires a positive compile-time epsilon.
    try {
        switch (epsilon) {
#define PGM_CASE(E) case E: return new Model<E>(keys, len)
            PGM_CASE(1);  PGM_CASE(2);  PGM_CASE(3);  PGM_CASE(4);
            PGM_CASE(5);  PGM_CASE(6);  PGM_CASE(7);  PGM_CASE(8);
            PGM_CASE(9);  PGM_CASE(10); PGM_CASE(11); PGM_CASE(12);
            PGM_CASE(13); PGM_CASE(14); PGM_CASE(15); PGM_CASE(16);
            PGM_CASE(24); PGM_CASE(31); PGM_CASE(32); PGM_CASE(48);
            PGM_CASE(63); PGM_CASE(64); PGM_CASE(128); PGM_CASE(256);
            PGM_CASE(512); PGM_CASE(1024);
#undef PGM_CASE
        }
    } catch (...) {
        // Construction failures must not unwind across the C ABI.
    }
    return nullptr;
}

extern "C" Checks pgm_check(const Reference *index, const Key *queries,
                            const size_t *expected, size_t n) noexcept {
    return index->check(queries, expected, n);
}

extern "C" void pgm_run(const Reference *index, const Key *queries, size_t n,
                        std::uint8_t operation) noexcept {
    index->run(queries, n, operation);
}

extern "C" void pgm_destroy(Reference *index) noexcept {
    delete index;
}
