#include "bms_toolbar_padding.h"
using namespace bms_toolbar_preview;
constexpr Insets stock{4, 6, 4, 6};
static_assert(same(padding_for({1, 2, 16}, stock, true), {4, 16, 4, 16}));
static_assert(same(padding_for({1, 2, 4}, {2, 6, 2, 6}, true), {2, 4, 2, 4}));
static_assert(same(padding_for({1, 2, 16}, stock, false), stock));
static_assert(same(padding_for({1, 8, 16}, stock, true), {4, 16, 4, 16}));
static_assert(same(padding_for({1, 9, 16}, stock, true), stock));
static_assert(same(padding_for({2, 2, 16}, stock, true), stock));
static_assert(same(padding_for({1, 2, 3}, stock, true), stock));
static_assert(same(padding_for({1, 2, 17}, stock, true), stock));
static_assert(same(padding_for({1, 2, 16}, {4, 0, 4, 6}, true), {4, 0, 4, 6}));
static_assert(same(padding_for({1, 2, 16}, {0, 0, 0, 0}, true), {0, 0, 0, 0}));
static_assert(same(padding_for({1, 2, 16}, {4, 6, 2, 6}, true), {4, 6, 2, 6}));
constexpr Insets nav{0, 2, 0, 2};
static_assert(same(navigation_margin_for({1, 8, 16}, nav, true, false, true), {0, 2, 0, 8}));
static_assert(same(navigation_margin_for({1, 8, 16}, nav, true, true, true), {0, 8, 0, 8}));
static_assert(same(navigation_margin_for({1, 0, 4}, nav, true, true, false), {0, 0, 0, 2}));
static_assert(same(navigation_margin_for({1, 0, 4}, nav, false, true, true), nav));
static_assert(same(navigation_margin_for({1, 9, 4}, nav, true, true, true), nav));
static_assert(same(navigation_margin_for({1, 8, 16}, {1, 3, 1, 3}, true, true, true), {1, 3, 1, 3}));
constexpr bool all_navigation_margins() {
    for (std::uint32_t gap = 0; gap <= 8; ++gap) {
        for (std::uint32_t padding = 4; padding <= 16; ++padding) {
            for (unsigned adjacent = 0; adjacent < 4; ++adjacent) {
                const bool previous = (adjacent & 1) != 0;
                const bool next = (adjacent & 2) != 0;
                const auto value = static_cast<std::int32_t>(gap);
                const Policy policy{1, gap, padding};
                if (!same(navigation_margin_for(policy, nav, true, previous, next),
                          {0, previous ? value : 2, 0, next ? value : 2}) ||
                    !same(navigation_margin_for(policy, nav, false, previous, next), nav))
                    return false;
            }
        }
    }
    return true;
}
static_assert(all_navigation_margins());
int main() {}
