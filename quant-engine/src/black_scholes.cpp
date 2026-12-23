#include "quant/black_scholes.hpp"

#include <cmath>
#include <stdexcept>

namespace quant {
namespace {
double norm_cdf(double x) { return 0.5 * std::erfc(-x / std::sqrt(2.0)); }
double norm_pdf(double x) {
  return std::exp(-0.5 * x * x) / std::sqrt(2.0 * M_PI);
}
void validate(const OptionInputs& in) {
  if (in.spot <= 0 || in.strike <= 0 || in.volatility <= 0 || in.maturity <= 0)
    throw std::invalid_argument("spot/strike/volatility/maturity must be > 0");
}
struct SplitMix64 {
  std::uint64_t state;
  std::uint64_t next() {
    std::uint64_t z = (state += 0x9e3779b97f4a7c15ULL);
    z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ULL;
    z = (z ^ (z >> 27)) * 0x94d049bb133111ebULL;
    return z ^ (z >> 31);
  }
  double uniform() {  // (0,1)
    return (static_cast<double>(next() >> 11) + 0.5) / 9007199254740992.0;
  }
};
}  // namespace

PriceAndGreeks black_scholes(const OptionInputs& in) {
  validate(in);
  const double S = in.spot, K = in.strike, r = in.rate;
  const double sig = in.volatility, T = in.maturity;
  const double sqrtT = std::sqrt(T);
  const double d1 = (std::log(S / K) + (r + 0.5 * sig * sig) * T) / (sig * sqrtT);
  const double d2 = d1 - sig * sqrtT;
  const double disc = std::exp(-r * T);
  PriceAndGreeks g;
  if (in.is_call) {
    g.price = S * norm_cdf(d1) - K * disc * norm_cdf(d2);
    g.delta = norm_cdf(d1);
    g.theta = -(S * norm_pdf(d1) * sig) / (2 * sqrtT) - r * K * disc * norm_cdf(d2);
    g.rho = K * T * disc * norm_cdf(d2);
  } else {
    g.price = K * disc * norm_cdf(-d2) - S * norm_cdf(-d1);
    g.delta = norm_cdf(d1) - 1.0;
    g.theta = -(S * norm_pdf(d1) * sig) / (2 * sqrtT) + r * K * disc * norm_cdf(-d2);
    g.rho = -K * T * disc * norm_cdf(-d2);
  }
  g.gamma = norm_pdf(d1) / (S * sig * sqrtT);
  g.vega = S * norm_pdf(d1) * sqrtT;
  return g;
}

MonteCarloResult monte_carlo_european(const OptionInputs& in,
                                      std::uint64_t paths,
                                      std::uint64_t seed) {
  validate(in);
  if (paths < 2) throw std::invalid_argument("paths must be >= 2");
  SplitMix64 rng{seed};
  const double drift = (in.rate - 0.5 * in.volatility * in.volatility) * in.maturity;
  const double diffusion = in.volatility * std::sqrt(in.maturity);
  const double disc = std::exp(-in.rate * in.maturity);
  const std::uint64_t pairs = paths / 2;
  double sum = 0.0, sum_sq = 0.0;
  auto payoff = [&](double z) {
    const double st = in.spot * std::exp(drift + diffusion * z);
    return disc * (in.is_call ? std::max(st - in.strike, 0.0)
                              : std::max(in.strike - st, 0.0));
  };
  for (std::uint64_t i = 0; i < pairs; ++i) {
    // Box-Muller
    const double u1 = rng.uniform(), u2 = rng.uniform();
    const double z = std::sqrt(-2.0 * std::log(u1)) * std::cos(2.0 * M_PI * u2);
    const double pair_avg = 0.5 * (payoff(z) + payoff(-z));  // antithetic
    sum += pair_avg;
    sum_sq += pair_avg * pair_avg;
  }
  const double mean = sum / static_cast<double>(pairs);
  const double var =
      std::max(sum_sq / static_cast<double>(pairs) - mean * mean, 0.0);
  return {mean, std::sqrt(var / static_cast<double>(pairs)), pairs * 2};
}

}  // namespace quant
