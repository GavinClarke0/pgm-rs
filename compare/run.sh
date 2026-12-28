#!/usr/bin/env bash
# Use the pinned C++ headers and pass other options to Criterion.
set -euo pipefail
args=()
for arg in "$@"; do
    case "$arg" in
        --sweep) export PGM_SWEEP=1 ;;
        --spread) export PGM_SPREAD=1 ;;
        *) args+=("$arg") ;;
    esac
done
cd "$(dirname "$0")"
cpu=${CPU:-$(awk '/^Cpus_allowed_list:/ {split($2,a,/[-,]/); print a[1]}' /proc/self/status)}
[[ $cpu =~ ^[0-9]+$ ]] || { echo "Set CPU to one allowed CPU number" >&2; exit 1; }

revision=c6fcf3d34e55eb0061b01e2f49dfcbdb711f1407
include="target/$revision/include"
mkdir -p "$include/pgm"
for file in pgm_index.hpp piecewise_linear_model.hpp; do
    if [[ ! -f "$include/pgm/$file" ]]; then
        curl -fsSL --retry 3 "https://raw.githubusercontent.com/gvinciguerra/PGM-index/$revision/include/pgm/$file" \
            -o "$include/pgm/$file.tmp"
        mv "$include/pgm/$file.tmp" "$include/pgm/$file"
    fi
done
(cd "$include" && sha256sum -c - >&2 <<'SUMS'
d2dc04727114fe7f869fa3fbdd628cfbad93297ad398fb14967ccf1cc6446b13  pgm/pgm_index.hpp
69ba5108e70ea46b8c631afaaa8cde6da925d3053f710320eaa67e9d527ce5aa  pgm/piecewise_linear_model.hpp
SUMS
)
export PGM_CPP_INCLUDE="$PWD/$include"
export RUSTFLAGS='-C target-cpu=native' OMP_NUM_THREADS=1 RAYON_NUM_THREADS=1
# Compile in parallel before pinning the actual benchmarks to one logical CPU.
cargo bench --bench libraries --locked --no-run
echo "Timing on CPU $cpu" >&2
taskset -c "$cpu" cargo bench --bench libraries --locked -- "${args[@]}"
