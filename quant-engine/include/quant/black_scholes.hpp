#pragma once
#include <cstdint>

namespace quant {

struct OptionInputs {
  double spot;        // S
  double strike;      // K
  double rate;        // risk-free, continuously compounded
  double volatility;  // sigma, annualized
  double maturity;    // T, years
  bool is_call = true;
};

struct PriceAndGreeks {
  double price, delta, gamma, vega, theta, rho;
};

// European option, Black-Scholes closed form with all first/second Greeks.
// Vega per 1.00 vol move, theta per year, rho per 1.00 rate move.
PriceAndGreeks black_scholes(const OptionInputs& in);

struct MonteCarloResult {
  double price;
  double std_error;
  std::uint64_t paths;
};

// Risk-neutral GBM Monte Carlo with antithetic variates; deterministic
// for a given seed (splitmix64 + Box-Muller).
MonteCarloResult monte_carlo_european(const OptionInputs& in,
                                      std::uint64_t paths,
                                      std::uint64_t seed);

}  // namespace quant
