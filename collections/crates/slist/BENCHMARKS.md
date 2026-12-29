# Benchmarks of `slist`

Time per operation, compared with the closest type in the standard library.
Below 1.00, `slist` is faster. Ratios within 5 % count as equal, because that
much can come from where the code and data end up in memory.

Measured on an Intel Xeon at 2.1 GHz (a shared cloud machine) with
rustc 1.100.1, pinned to one core. To repeat this, run
`cargo bench -p slist` in `collections/`.

| Workload | `slist::SList` | `std::collections::LinkedList` | Ratio | 95 % CI | Result |
|---|--:|--:|--:|--:|---|
| push_back | 12.98 ns | 13.04 ns | 0.99 | 0.99-1.00 | equal |
| push_front | 7.25 ns | 7.40 ns | 0.98 | 0.98-0.98 | equal |
| pop_front | 6.86 ns | 6.97 ns | 0.99 | 0.96-1.00 | equal |
| queue with 100 values | 12.88 ns | 13.10 ns | 0.98 | 0.98-0.99 | equal |
| stack with 100 values | 12.64 ns | 12.83 ns | 0.99 | 0.98-1.00 | equal |
| push_back String | 23.04 ns | 23.52 ns | 0.98 | 0.97-0.98 | equal |
| collect | 7.27 ns | 7.11 ns | 1.02 | 1.02-1.02 | equal |
| clone | 6.86 ns | 7.31 ns | 0.94 | 0.94-0.95 | faster |
| drop | 6.39 ns | 6.42 ns | 1.00 | 0.99-1.00 | equal |
| sum by reference | 2.18 ns | 2.21 ns | 0.98 | 0.98-0.99 | equal |
| add to each | 2.07 ns | 2.17 ns | 0.95 | 0.95-0.96 | faster |
| into_iter | 6.35 ns | 6.39 ns | 0.99 | 0.99-1.00 | equal |
| contains | 2.59 ns | 2.59 ns | 1.00 | 1.00-1.01 | equal |
| compare | 3.12 ns | 3.04 ns | 1.02 | 1.01-1.03 | equal |
| extract_if | 14.83 ns | 15.25 ns | 0.97 | 0.95-1.00 | equal |
| split_off and append | 1.36 ns | 1.15 ns | 1.19 | 1.18-1.20 | slower |

2 faster, 13 equal, 1 slower.
