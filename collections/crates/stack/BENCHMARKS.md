# Benchmarks of `stack`

Time per operation, compared with the closest type in the standard library.
Below 1.00, `stack` is faster. Ratios within 5 % count as equal, because that
much can come from where the code and data end up in memory.

Measured on an Intel Xeon at 2.1 GHz (a shared cloud machine) with
rustc 1.100.1, pinned to one core. To repeat this, run
`cargo bench -p stack` in `collections/`.

| Workload | `stack::Stack` | `std::vec::Vec` | Ratio | 95 % CI | Result |
|---|--:|--:|--:|--:|---|
| push | 1.07 ns | 1.29 ns | 0.83 | 0.83-0.85 | faster |
| push String | 9.41 ns | 8.85 ns | 1.05 | 1.04-1.06 | equal |
| pop until empty | 0.36 ns | 0.36 ns | 1.00 | 0.99-1.00 | equal |
| push and pop with 10 values | 1.42 ns | 1.62 ns | 0.87 | 0.87-0.89 | faster |
| push and pop with 1000 values | 1.41 ns | 1.69 ns | 0.84 | 0.83-0.84 | faster |
| push and pop String | 5.35 ns | 4.74 ns | 1.14 | 1.12-1.15 | slower |
| bursts of random length | 2.96 ns | 2.96 ns | 1.00 | 0.99-1.01 | equal |
| peek and pop | 0.36 ns | 0.36 ns | 1.00 | 0.99-1.01 | equal |
| collect a range | 0.19 ns | 0.19 ns | 1.01 | 1.00-1.01 | equal |
| iterate | 0.16 ns | 0.17 ns | 0.98 | 0.97-0.99 | equal |
| append | 0.26 ns | 0.26 ns | 1.00 | 1.00-1.00 | equal |
| clone | 0.25 ns | 0.25 ns | 0.97 | 0.97-0.98 | equal |

3 faster, 8 equal, 1 slower.
