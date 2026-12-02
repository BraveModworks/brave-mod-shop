#pragma once
#include <cstdint>

namespace bms_toolbar_preview {

struct Policy {
    std::uint32_t schema_version;
    std::uint32_t button_gap_px;
    std::uint32_t horizontal_padding_px;
};

struct Insets {
    std::int32_t top, left, bottom, right;
};
static_assert(sizeof(Insets) == 16);

// The adapter may use only the SDK's bounded declarative dimensions.
constexpr bool supported(Policy p) noexcept {
    return p.schema_version == 1 && p.button_gap_px <= 8 &&
           p.horizontal_padding_px >= 4 && p.horizontal_padding_px <= 16;
}

constexpr int stock_button_gap = 2;
constexpr bool same(Insets a, Insets b) noexcept {
    return a.top == b.top && a.left == b.left &&
           a.bottom == b.bottom && a.right == b.right;
}

// Only the interior edges of consecutive ordinary navigation controls change.
// Keep the leading/trailing edges next to non-navigation controls at stock.
constexpr Insets navigation_margin_for(Policy p, Insets stock, bool eligible,
                                       bool previous, bool next) noexcept {
    if (!eligible || !supported(p) || !same(stock, {0, 2, 0, 2})) return stock;
    const auto gap = static_cast<std::int32_t>(p.button_gap_px);
    return {stock.top, previous ? gap : stock.left, stock.bottom,
            next ? gap : stock.right};
}

constexpr bool stock_margin(Insets i) noexcept {
    return i.left == 6 && i.right == 6 &&
           i.top == i.bottom && (i.top == 2 || i.top == 4);
}

// The host, never the package, establishes the eligible native layout scope.
// Preserve every nonstandard margin, including accessibility or flush layouts.
constexpr Insets padding_for(Policy p, Insets stock, bool eligible) noexcept {
    if (!eligible || !supported(p) || !stock_margin(stock)) return stock;
    const auto padding = static_cast<std::int32_t>(p.horizontal_padding_px);
    return {stock.top, padding, stock.bottom, padding};
}

} // namespace bms_toolbar_preview
