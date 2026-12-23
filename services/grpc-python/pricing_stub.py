"""Reference implementation of the PricingService contract.

Pure Python (no grpcio dependency) so the math is testable anywhere.
To serve it over gRPC: pip install grpcio grpcio-tools, generate stubs
from shared-contracts/grpc/computeforge.proto, and wrap PricingStub.
That server is not deployed anywhere; this module is the verified logic.
"""
from __future__ import annotations

import math
import random
from dataclasses import dataclass


@dataclass
class PriceRequest:
    spot: float
    strike: float
    rate: float
    volatility: float
    maturity_years: float
    is_call: bool = True


@dataclass
class PriceResponse:
    price: float
    delta: float
    gamma: float
    vega: float
    theta: float
    rho: float


def _cdf(x: float) -> float:
    return 0.5 * math.erfc(-x / math.sqrt(2.0))


def _pdf(x: float) -> float:
    return math.exp(-0.5 * x * x) / math.sqrt(2.0 * math.pi)


class PricingStub:
    """Mirrors quant-engine/src/black_scholes.cpp exactly."""

    def price_european(self, req: PriceRequest) -> PriceResponse:
        if min(req.spot, req.strike, req.volatility, req.maturity_years) <= 0:
            raise ValueError("spot/strike/volatility/maturity must be > 0")
        s, k, r, sig, t = req.spot, req.strike, req.rate, req.volatility, req.maturity_years
        sqrt_t = math.sqrt(t)
        d1 = (math.log(s / k) + (r + 0.5 * sig * sig) * t) / (sig * sqrt_t)
        d2 = d1 - sig * sqrt_t
        disc = math.exp(-r * t)
        if req.is_call:
            price = s * _cdf(d1) - k * disc * _cdf(d2)
            delta = _cdf(d1)
            theta = -(s * _pdf(d1) * sig) / (2 * sqrt_t) - r * k * disc * _cdf(d2)
            rho = k * t * disc * _cdf(d2)
        else:
            price = k * disc * _cdf(-d2) - s * _cdf(-d1)
            delta = _cdf(d1) - 1.0
            theta = -(s * _pdf(d1) * sig) / (2 * sqrt_t) + r * k * disc * _cdf(-d2)
            rho = -k * t * disc * _cdf(-d2)
        return PriceResponse(price, delta, _pdf(d1) / (s * sig * sqrt_t),
                             s * _pdf(d1) * sqrt_t, theta, rho)

    def monte_carlo_european(self, req: PriceRequest, paths: int, seed: int):
        if paths < 2:
            raise ValueError("paths must be >= 2")
        rng = random.Random(seed)
        drift = (req.rate - 0.5 * req.volatility ** 2) * req.maturity_years
        diffusion = req.volatility * math.sqrt(req.maturity_years)
        disc = math.exp(-req.rate * req.maturity_years)

        def payoff(z: float) -> float:
            st = req.spot * math.exp(drift + diffusion * z)
            intrinsic = max(st - req.strike, 0.0) if req.is_call else max(req.strike - st, 0.0)
            return disc * intrinsic

        pairs = paths // 2
        total = total_sq = 0.0
        for _ in range(pairs):
            z = rng.gauss(0.0, 1.0)
            pair_avg = 0.5 * (payoff(z) + payoff(-z))  # antithetic
            total += pair_avg
            total_sq += pair_avg * pair_avg
        mean = total / pairs
        var = max(total_sq / pairs - mean * mean, 0.0)
        return mean, math.sqrt(var / pairs), pairs * 2
