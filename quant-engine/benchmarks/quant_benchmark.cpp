#include <chrono>
#include <cstdio>

#include "quant/black_scholes.hpp"
#include "quant/order_book.hpp"

int main() {
  using namespace quant;
  using Clock = std::chrono::steady_clock;
  OptionInputs in{100, 100, 0.05, 0.20, 1.0, true};

  auto t0 = Clock::now();
  double sink = 0;
  const int n = 1000000;
  for (int i = 0; i < n; ++i) { in.spot = 90 + (i % 200) * 0.1; sink += black_scholes(in).price; }
  double bs_ms = std::chrono::duration<double, std::milli>(Clock::now() - t0).count();
  std::printf("black_scholes: %d pricings in %.1f ms (%.0f/sec) sink=%.2f\n",
              n, bs_ms, n / (bs_ms / 1000.0), sink);

  t0 = Clock::now();
  auto mc = monte_carlo_european({100, 100, 0.05, 0.20, 1.0, true}, 1000000, 7);
  double mc_ms = std::chrono::duration<double, std::milli>(Clock::now() - t0).count();
  std::printf("monte_carlo: %llu paths in %.1f ms price=%.4f se=%.4f\n",
              (unsigned long long)mc.paths, mc_ms, mc.price, mc.std_error);

  OrderBook book;
  t0 = Clock::now();
  std::uint64_t trades = 0;
  for (std::uint64_t i = 0; i < 200000; ++i) {
    trades += book.add({i, Side::Sell, 100.0 + (i % 50) * 0.01, 1}).size();
    trades += book.add({1000000 + i, Side::Buy, 101.0, 1}).size();
  }
  double ob_ms = std::chrono::duration<double, std::milli>(Clock::now() - t0).count();
  std::printf("order_book: 400000 orders in %.1f ms, %llu trades\n",
              ob_ms, (unsigned long long)trades);
  return 0;
}
