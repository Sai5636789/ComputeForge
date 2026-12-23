#include "quant/order_book.hpp"

#include <algorithm>
#include <functional>

namespace quant {

std::vector<Trade> OrderBook::add(Order order) {
  std::vector<Trade> trades;
  auto match = [&](auto& opposite, auto crosses) {
    while (order.qty > 0 && !opposite.empty()) {
      auto level = opposite.begin();
      if (!crosses(level->first)) break;
      auto& queue = level->second;
      while (order.qty > 0 && !queue.empty()) {
        Order& maker = queue.front();
        const std::uint64_t fill = std::min(order.qty, maker.qty);
        trades.push_back({order.id, maker.id, maker.price, fill});
        order.qty -= fill;
        maker.qty -= fill;
        if (maker.qty == 0) queue.pop_front();
      }
      if (queue.empty()) opposite.erase(level);
    }
  };
  if (order.side == Side::Buy) {
    match(asks_, [&](double ask) { return order.market || order.price >= ask; });
    if (order.qty > 0 && !order.market) bids_[order.price].push_back(order);
  } else {
    match(bids_, [&](double bid) { return order.market || order.price <= bid; });
    if (order.qty > 0 && !order.market) asks_[order.price].push_back(order);
  }
  return trades;
}

bool OrderBook::cancel(std::uint64_t id) {
  auto erase_from = [&](auto& book) {
    for (auto level = book.begin(); level != book.end(); ++level) {
      auto& q = level->second;
      for (auto it = q.begin(); it != q.end(); ++it) {
        if (it->id == id) {
          q.erase(it);
          if (q.empty()) book.erase(level);
          return true;
        }
      }
    }
    return false;
  };
  return erase_from(bids_) || erase_from(asks_);
}

std::optional<double> OrderBook::best_bid() const {
  if (bids_.empty()) return std::nullopt;
  return bids_.begin()->first;
}
std::optional<double> OrderBook::best_ask() const {
  if (asks_.empty()) return std::nullopt;
  return asks_.begin()->first;
}
std::uint64_t OrderBook::resting_qty(Side side) const {
  std::uint64_t total = 0;
  auto sum = [&](const auto& book) {
    for (const auto& [price, q] : book)
      for (const auto& o : q) total += o.qty;
  };
  if (side == Side::Buy) sum(bids_); else sum(asks_);
  return total;
}

}  // namespace quant
