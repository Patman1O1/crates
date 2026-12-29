# Benchmarks of `deque`

Time per operation, compared with the closest type in the standard library.
Below 1.00, `deque` is faster. Ratios within 5 % count as equal, because that
much can come from where the code and data end up in memory.

Measured on an Intel Xeon at 2.1 GHz (a shared cloud machine) with
rustc 1.100.1, pinned to one core. To repeat this, run
`cargo bench -p deque` in `collections/`.

| Workload | `deque::Deque` | `std::collections::VecDeque` | Ratio | 95 % CI | Result |
|---|--:|--:|--:|--:|---|
| push_back | 0.75 ns | 0.98 ns | 0.77 | 0.76-0.77 | faster |
| push_front | 0.86 ns | 1.08 ns | 0.79 | 0.78-0.80 | faster |
| queue with 100 values | 2.06 ns | 3.72 ns | 0.55 | 0.55-0.56 | faster |
| stack with 100 values | 1.79 ns | 1.81 ns | 0.98 | 0.98-0.99 | equal |
| queue of String | 2.03 ns | 1.99 ns | 1.02 | 1.02-1.03 | equal |
| push and pop at both ends | 9.58 ns | 9.99 ns | 0.96 | 0.95-0.96 | equal |
| collect a range | 0.20 ns | 0.19 ns | 1.04 | 1.04-1.05 | equal |
| extend by reference | 0.20 ns | 0.21 ns | 0.98 | 0.97-0.98 | equal |
| append | 0.24 ns | 0.24 ns | 0.99 | 0.99-1.00 | equal |
| clone | 0.24 ns | 0.24 ns | 1.00 | 1.00-1.00 | equal |
| sum by reference | 0.15 ns | 0.15 ns | 1.04 | 1.03-1.04 | equal |
| for loop | 1.06 ns | 1.06 ns | 1.00 | 1.00-1.01 | equal |
| random access | 0.61 ns | 0.60 ns | 1.00 | 1.00-1.01 | equal |
| contains | 0.23 ns | 0.23 ns | 1.00 | 1.00-1.00 | equal |
| binary search | 21.29 ns | 22.71 ns | 0.94 | 0.94-0.94 | faster |
| into_iter | 0.15 ns | 0.15 ns | 1.00 | 1.00-1.01 | equal |
| insert in the middle | 24.22 ns | 24.12 ns | 1.01 | 1.00-1.01 | equal |
| remove from the middle | 20.16 ns | 20.47 ns | 0.99 | 0.98-0.99 | equal |
| retain half | 1.14 ns | 3.22 ns | 0.36 | 0.35-0.36 | faster |
| drain the middle | 0.27 ns | 0.65 ns | 0.42 | 0.41-0.42 | faster |
| rotate by a third | 0.06 ns | 0.06 ns | 1.02 | 1.02-1.03 | equal |
| make_contiguous | 0.25 ns | 0.25 ns | 1.00 | 0.99-1.01 | equal |

6 faster, 16 equal, 0 slower.
