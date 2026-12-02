#pragma once
// First-party development ABI. The caller owns the actual views, window
// eligibility and restoration. No browser identity or pointers cross it.
#include "bms_layout_v1.h"

namespace bms_layout {
inline constexpr std::uint8_t primary_only = 1, active = 2,
    group_header = 4, collapsed_header = 8;
struct PolicyMember {
    std::uint16_t preferred{}, minimum{};
    std::uint8_t flags{}, group{};
    std::uint16_t reserved{};
};
struct PolicyObservation {
    std::uint32_t version{1}, count{};
    std::uint16_t width{}, height{};
    std::uint8_t gap{}, row_gap{};
    std::uint16_t reserved{};
    PolicyMember items[capacity]{};
};
static_assert(sizeof(PolicyMember) == 8);
static_assert(sizeof(PolicyObservation) == 272 && offsetof(PolicyObservation, items) == 16);
static_assert(std::is_trivially_copyable_v<PolicyObservation> &&
              std::is_standard_layout_v<PolicyObservation>);
// Present only in explicitly selected synthetic preview builds.
extern "C" Response bms_plan_preview_policy_rows_v1(PolicyObservation observation);
}
