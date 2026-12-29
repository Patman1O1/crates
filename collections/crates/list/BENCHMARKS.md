# Benchmarks of `list`

Time per operation, compared with the closest type in the standard library.
Below 1.00, `list` is faster. Ratios within 5 % count as equal, because that
much can come from where the code and data end up in memory.

Measured on an Intel Xeon at 2.1 GHz (a shared cloud machine) with
rustc 1.100.1, pinned to one core. To repeat this, run
`cargo bench -p list` in `collections/`.

| Workload | `list::List` | `std::collections::LinkedList` | Ratio | 95 % CI | Result |
|---|--:|--:|--:|--:|---|
| push_back | 7.25 ns | 7.33 ns | 0.99 | 0.99-1.00 | equal |
| push_front | 7.46 ns | 7.48 ns | 1.00 | 0.99-1.02 | equal |
| pop_front | 6.93 ns | 7.10 ns | 0.98 | 0.96-1.00 | equal |
| pop_back | 6.85 ns | 7.00 ns | 0.99 | 0.98-1.00 | equal |
| queue with 100 values | 13.00 ns | 13.06 ns | 1.00 | 0.98-1.00 | equal |
| stack with 100 values | 13.03 ns | 12.84 ns | 1.01 | 1.00-1.03 | equal |
| push_back String | 39.25 ns | 39.73 ns | 0.99 | 0.98-0.99 | equal |
| collect | 12.25 ns | 11.93 ns | 1.03 | 1.02-1.04 | equal |
| clone | 12.42 ns | 12.02 ns | 1.03 | 1.03-1.04 | equal |
| drop | 11.88 ns | 12.01 ns | 0.99 | 0.98-1.00 | equal |
| sum by reference | 2.26 ns | 2.26 ns | 1.00 | 1.00-1.01 | equal |
| add to each | 2.32 ns | 2.34 ns | 0.99 | 0.99-1.00 | equal |
| into_iter | 12.03 ns | 12.40 ns | 0.97 | 0.96-0.97 | equal |
| contains | 2.81 ns | 2.81 ns | 1.01 | 0.99-1.01 | equal |
| compare | 3.17 ns | 3.30 ns | 0.94 | 0.93-0.96 | faster |
| extract_if | 14.43 ns | 15.38 ns | 0.94 | 0.92-0.96 | faster |
| split_off and append | 1.31 ns | 1.20 ns | 1.08 | 1.06-1.10 | slower |

2 faster, 14 equal, 1 slower.
