// Deterministic splitmix64 random stream.
//
// Splitmix64 is fast, has excellent statistical properties for Monte Carlo
// sampling, and is trivially seedable: each stream is fully determined by
// its 64-bit state, so a fixed (seed, stream index) always reproduces the
// same sequence. Streams are independent by construction — stream i starts
// from seed + golden_ratio * (i + 1) — so threads and partitions never
// reuse the same points.

#pragma once

#include <cstdint>

namespace computeforge {

class SplitMix64 {
   public:
    explicit SplitMix64(std::uint64_t state) : state_(state) {}

    // Next 64-bit output. Advances the state.
    std::uint64_t next_u64() {
        std::uint64_t z = (state_ += 0x9e3779b97f4a7c15ULL);
        z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ULL;
        z = (z ^ (z >> 27)) * 0x94d049bb133111ebULL;
        return z ^ (z >> 31);
    }

    // Next uniform double in [0, 1) with 53 bits of randomness.
    double next_double() {
        // Take the top 53 bits: exactly representable in a double.
        return static_cast<double>(next_u64() >> 11) * (1.0 / 9007199254740992.0);
    }

   private:
    std::uint64_t state_;
};

// Deterministic stream seed for stream `index` of a task seeded with `seed`.
// Different indices give different streams; the same pair always gives the
// same stream.
inline std::uint64_t stream_seed(std::uint64_t seed, std::uint64_t index) {
    return seed + 0x9e3779b97f4a7c15ULL * (index + 1);
}

}  // namespace computeforge
