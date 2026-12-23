#pragma once
#include <cstdint>
#include <deque>
#include <map>
#include <optional>
#include <vector>

namespace quant {

enum class Side { Buy, Sell };

struct Order {
  std::uint64_t id;
  Side side;
  double price;        // limit price; ignored for market orders
  std::uint64_t qty;
  bool market = false;
};

struct Trade {
  std::uint64_t taker_id, maker_id;
  double price;        // resting (maker) price
  std::uint64_t qty;
};

// Price-time priority limit order book with matching.
class OrderBook {
 public:
  // Matches against the opposite side, rests any remainder (limit only).
  // Returns the trades executed, in execution order.
  std::vector<Trade> add(Order order);
  bool cancel(std::uint64_t id);
  std::optional<double> best_bid() const;
  std::optional<double> best_ask() const;
  std::uint64_t resting_qty(Side side) const;

 private:
  // bids: highest first; asks: lowest first. FIFO queue per price level.
  std::map<double, std::deque<Order>, std::greater<>> bids_;
  std::map<double, std::deque<Order>> asks_;
};

}  // namespace quant
