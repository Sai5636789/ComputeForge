# Quant engine (C++20)

Black-Scholes European pricing with delta/gamma/vega/theta/rho, antithetic
Monte Carlo (seeded, deterministic), and a price-time-priority limit order
book with partial fills, cancels, and market orders.

```bash
g++ -std=c++20 -O2 -I quant-engine/include quant-engine/src/*.cpp \
  quant-engine/tests/quant_tests.cpp -o /tmp/quant_tests && /tmp/quant_tests
g++ -std=c++20 -O2 -I quant-engine/include quant-engine/src/*.cpp \
  quant-engine/benchmarks/quant_benchmark.cpp -o /tmp/quant_bench && /tmp/quant_bench
# or: cmake -S quant-engine -B /tmp/quant-build && cmake --build /tmp/quant-build && ctest --test-dir /tmp/quant-build
```

Tests check the textbook S=K=100 case (call 10.4506 / put 5.5735), put-call
parity, finite-difference Greeks, Monte Carlo vs closed form within 4 SE,
and order-book matching semantics. Benchmark numbers are host-local; see
`docs/dec22-platform-upgrade.md` for the recorded run. This is a pricing
library, not a trading system: no market data, no broker/exchange connection.
