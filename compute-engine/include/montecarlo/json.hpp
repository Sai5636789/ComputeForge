// Minimal JSON helpers for the worker's newline-delimited stdout records.
//
// The worker has no JSON library dependency; these helpers keep the emitted
// records valid JSON without pulling in a third-party parser.

#pragma once

#include <string>

namespace computeforge {

// Escape a string for inclusion inside double quotes in a JSON document.
std::string json_escape(const std::string& value);

// Format a finite double with enough precision to round-trip (%.15g).
std::string json_double(double value);

}  // namespace computeforge
