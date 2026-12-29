# Benchmarks of `queue`

Time per operation, compared with the closest type in the standard library.
Below 1.00, `queue` is faster. Ratios within 5 % count as equal, because that
much can come from where the code and data end up in memory.

Measured on an Intel Xeon at 2.1 GHz (a shared cloud machine) with
rustc 1.100.1, pinned to one core. To repeat this, run
`cargo bench -p queue` in `collections/`.

| Workload | `queue::Queue` | `std::collections::VecDeque` | Ratio | 95 % CI | Result |
|---|--:|--:|--:|--:|---|
| push | 0.70 ns | 1.01 ns | 0.69 | 0.68-0.71 | faster |
| push String | 6.95 ns | 6.60 ns | 1.05 | 1.02-1.07 | equal |
| pop until empty | 0.71 ns | 1.54 ns | 0.46 | 0.46-0.46 | faster |
| push and pop with 10 values | 1.51 ns | 3.70 ns | 0.41 | 0.40-0.42 | faster |
| push and pop with 1000 values | 1.53 ns | 3.75 ns | 0.40 | 0.40-0.41 | faster |
| push and pop String | 0.90 ns | 7.82 ns | 0.12 | 0.11-0.12 | faster |
| bursts of random length | 2.93 ns | 3.18 ns | 0.92 | 0.92-0.92 | faster |
| peek and pop | 0.44 ns | 1.66 ns | 0.27 | 0.27-0.27 | faster |
| collect a range | 0.29 ns | 0.23 ns | 1.25 | 1.03-1.27 | slower |
| iterate | 0.19 ns | 0.19 ns | 1.00 | 1.00-1.02 | equal |
| append | 0.27 ns | 0.26 ns | 1.01 | 1.00-1.02 | equal |
| clone | 0.25 ns | 0.25 ns | 1.00 | 1.00-1.01 | equal |

7 faster, 4 equal, 1 slower.
