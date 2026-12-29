# Benchmarks of `circ_vec`

Time per operation, compared with the closest type in the standard library.
Below 1.00, `circ_vec` is faster. Ratios within 5 % count as equal, because that
much can come from where the code and data end up in memory.

Measured on an Intel Xeon at 2.1 GHz (a shared cloud machine) with
rustc 1.100.1, pinned to one core. To repeat this, run
`cargo bench -p circ_vec` in `collections/`.

| Workload | `circ_vec::CircVec` | `std::collections::VecDeque` | Ratio | 95 % CI | Result |
|---|--:|--:|--:|--:|---|
| push_back | 0.52 ns | 1.00 ns | 0.52 | 0.52-0.53 | faster |
| push_front | 0.82 ns | 1.11 ns | 0.74 | 0.73-0.75 | faster |
| queue with 100 values | 1.44 ns | 3.47 ns | 0.42 | 0.41-0.42 | faster |
| stack with 100 values | 1.19 ns | 1.82 ns | 0.66 | 0.65-0.66 | faster |
| queue of String | 0.64 ns | 2.00 ns | 0.32 | 0.32-0.32 | faster |
| push and pop at both ends | 9.59 ns | 10.02 ns | 0.96 | 0.95-0.96 | equal |
| collect a range | 0.20 ns | 0.19 ns | 1.03 | 1.03-1.04 | equal |
| extend by reference | 0.21 ns | 0.21 ns | 0.99 | 0.97-1.00 | equal |
| append | 0.24 ns | 0.25 ns | 0.99 | 0.98-1.00 | equal |
| clone | 1.86 ns | 1.77 ns | 1.03 | 1.00-1.04 | equal |
| sum by reference | 0.15 ns | 0.17 ns | 0.86 | 0.83-0.89 | faster |
| for loop | 1.08 ns | 1.09 ns | 1.00 | 0.99-1.00 | equal |
| random access | 0.85 ns | 1.16 ns | 0.74 | 0.73-0.74 | faster |
| contains | 0.37 ns | 0.37 ns | 1.00 | 1.00-1.01 | equal |
| binary search | 21.57 ns | 23.19 ns | 0.93 | 0.92-0.93 | faster |
| into_iter | 0.14 ns | 0.17 ns | 0.87 | 0.85-0.88 | faster |
| insert in the middle | 25.44 ns | 24.70 ns | 1.04 | 1.03-1.04 | equal |
| remove from the middle | 20.50 ns | 19.76 ns | 1.03 | 1.03-1.04 | equal |
| retain half | 1.12 ns | 3.22 ns | 0.35 | 0.35-0.36 | faster |
| drain the middle | 0.34 ns | 1.19 ns | 0.29 | 0.28-0.34 | faster |
| rotate by a third | 0.09 ns | 0.09 ns | 1.00 | 0.99-1.07 | equal |
| make_contiguous | 0.27 ns | 0.26 ns | 1.04 | 1.02-1.07 | equal |

11 faster, 11 equal, 0 slower.
