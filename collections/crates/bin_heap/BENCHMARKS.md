# Benchmarks of `bin_heap`

Time per operation, compared with the closest type in the standard library.
Below 1.00, `bin_heap` is faster. Ratios within 5 % count as equal, because that
much can come from where the code and data end up in memory.

Measured on an Intel Xeon at 2.1 GHz (a shared cloud machine) with
rustc 1.100.1, pinned to one core. To repeat this, run
`cargo bench -p bin_heap` in `collections/`.

| Workload | `bin_heap::BinHeap` | `std::collections::BinaryHeap` | Ratio | 95 % CI | Result |
|---|--:|--:|--:|--:|---|
| push, random | 13.44 ns | 12.69 ns | 1.06 | 1.04-1.07 | slower |
| push, ascending | 9.59 ns | 9.86 ns | 0.97 | 0.97-0.98 | equal |
| pop all | 38.92 ns | 36.79 ns | 1.05 | 1.02-1.08 | equal |
| pop all, String | 195.21 ns | 209.73 ns | 0.93 | 0.93-0.93 | faster |
| pop 10000 of 300000 | 85.65 ns | 85.53 ns | 1.00 | 1.00-1.01 | equal |
| push and pop with 1000 values | 35.64 ns | 34.10 ns | 1.05 | 1.04-1.05 | equal |
| replace the top through peek_mut | 28.48 ns | 24.95 ns | 1.14 | 1.12-1.17 | slower |
| from Vec | 2.20 ns | 2.16 ns | 1.01 | 0.98-1.03 | equal |
| collect | 2.44 ns | 2.37 ns | 1.02 | 0.97-1.06 | equal |
| into_sorted_vec | 12.67 ns | 38.06 ns | 0.33 | 0.33-0.34 | faster |
| append equal sizes | 1.08 ns | 1.22 ns | 0.88 | 0.86-0.94 | faster |
| retain half | 3.36 ns | 4.39 ns | 0.74 | 0.72-0.75 | faster |
| iterate | 0.13 ns | 0.16 ns | 0.82 | 0.79-0.84 | faster |
| clone | 0.23 ns | 0.23 ns | 1.02 | 1.01-1.02 | equal |

5 faster, 7 equal, 2 slower.
