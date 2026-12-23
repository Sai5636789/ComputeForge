#include <cmath>
#include <cstdio>
#include <stdexcept>

#include "quant/black_scholes.hpp"
#include "quant/order_book.hpp"

static int failures = 0;
#define CHECK(cond)                                                     \
  do {                                                                  \
    if (!(cond)) {                                                      \
      std::printf("FAIL %s:%d %s\n", __FILE__, __LINE__, #cond);        \
      ++failures;                                                       \
    }                                                                   \
  } while (0)
#define NEAR(a, b, tol) CHECK(std::fabs((a) - (b)) < (tol))

int main() {
  using namespace quant;
  // Textbook case: S=K=100, r=5%, sigma=20%, T=1 -> call 10.4506, put 5.5735.
  OptionInputs in{100, 100, 0.05, 0.20, 1.0, true};
  auto call = black_scholes(in);
  NEAR(call.price, 10.4506, 1e-3);
  NEAR(call.delta, 0.6368, 1e-3);
  NEAR(call.gamma, 0.01876, 1e-4);
  NEAR(call.vega, 37.524, 1e-2);
  in.is_call = false;
  auto put = black_scholes(in);
  NEAR(put.price, 5.5735, 1e-3);
  NEAR(put.delta, -0.3632, 1e-3);
  // Put-call parity: C - P = S - K e^{-rT}
  NEAR(call.price - put.price, 100 - 100 * std::exp(-0.05), 1e-9);
  // Greeks via finite differences
  in.is_call = true;
  const double h = 1e-4;
  auto bumped = in; bumped.spot += h;
  NEAR((black_scholes(bumped).price - call.price) / h, call.delta, 1e-3);
  bumped = in; bumped.volatility += h;
  NEAR((black_scholes(bumped).price - call.price) / h, call.vega, 1e-2);
  // Invalid inputs throw
  bool threw = false;
  try { black_scholes({-1, 100, 0.05, 0.2, 1.0, true}); }
  catch (const std::invalid_argument&) { threw = true; }
  CHECK(threw);

  // Monte Carlo agrees with closed form within 4 standard errors, seeded.
  auto mc = monte_carlo_european(in, 200000, 42);
  CHECK(std::fabs(mc.price - call.price) < 4 * mc.std_error);
  auto mc2 = monte_carlo_european(in, 200000, 42);
  CHECK(mc.price == mc2.price);  // deterministic per seed

  // Order book: price-time priority, partial fills, cancel, market order.
  OrderBook book;
  CHECK(book.add({1, Side::Sell, 101.0, 10}).empty());
  CHECK(book.add({2, Side::Sell, 100.0, 5}).empty());
  CHECK(book.add({3, Side::Sell, 100.0, 5}).empty());
  CHECK(book.best_ask() == 100.0);
  auto trades = book.add({4, Side::Buy, 100.0, 7});
  CHECK(trades.size() == 2);
  CHECK(trades[0].maker_id == 2 && trades[0].qty == 5);   // time priority
  CHECK(trades[1].maker_id == 3 && trades[1].qty == 2);   // partial
  CHECK(book.resting_qty(Side::Sell) == 13);
  CHECK(book.cancel(1));
  CHECK(!book.cancel(999));
  CHECK(book.best_ask() == 100.0);
  auto sweep = book.add({5, Side::Buy, 0, 3, true});      // market
  CHECK(sweep.size() == 1 && sweep[0].qty == 3 && sweep[0].price == 100.0);
  CHECK(!book.best_ask().has_value());
  CHECK(book.add({6, Side::Buy, 99.0, 4}).empty());
  CHECK(book.best_bid() == 99.0);

  if (failures == 0) std::printf("quant_tests: all passed\n");
  return failures == 0 ? 0 : 1;
}
