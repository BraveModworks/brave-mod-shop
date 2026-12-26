#pragma once
// Expanded v2 runtime-selected adapter ABI: supports multi-window regular
// sessions, up to 512 visible items/tabs per window, and pointer-based FFI
// so large frames never consume UI-thread stack space.
#include "bms_runtime_tab_v1.h"

namespace bms_group {
inline constexpr std::size_t capacity_v2 = 512;
struct FrameV2 {
    Word version{2}, event{};
    std::uint64_t lifetime{}, revision{}, at_ms{};
    Word flags{}, count{}, group_count{}, active{}, subject{}, target{}, hit{}, remembered{};
    std::array<Item, capacity_v2> tabs{}, groups{};
};
static_assert(sizeof(FrameV2) == 12352);
static_assert(offsetof(FrameV2, tabs) == 64 && offsetof(FrameV2, groups) == 6208);
static_assert(std::is_trivially_copyable_v<FrameV2> && std::is_standard_layout_v<FrameV2>);
extern "C" Decision bms_runtime_tab_group_v2(std::uint64_t window_id, const FrameV2* frame);
} // namespace bms_group

namespace bms_layout {
inline constexpr std::size_t capacity_v2 = 512;
struct PolicyObservationV2 {
    std::uint32_t version{2}, count{};
    std::uint16_t width{}, height{};
    std::uint8_t gap{}, row_gap{};
    std::uint16_t reserved{};
    PolicyMember items[capacity_v2]{};
};
struct ResponseV2 {
    std::uint32_t accepted, count;
    std::uint16_t height, primary_right;
    std::uint32_t reserved;
    Rect rects[capacity_v2];
};
static_assert(sizeof(PolicyObservationV2) == 4112 && offsetof(PolicyObservationV2, items) == 16);
static_assert(sizeof(ResponseV2) == 4112 && offsetof(ResponseV2, rects) == 16);
static_assert(std::is_trivially_copyable_v<PolicyObservationV2> &&
              std::is_standard_layout_v<PolicyObservationV2>);
static_assert(std::is_trivially_copyable_v<ResponseV2> &&
              std::is_standard_layout_v<ResponseV2>);

extern "C" std::uint32_t bms_prepare_runtime_tab_v2(
    const std::uint8_t* package, std::uint32_t length, const std::uint8_t* digest,
    std::uint64_t profile, std::uint64_t lifetime, std::uint32_t max_stack_members);
extern "C" std::uint32_t bms_runtime_tab_rows_v2(
    std::uint64_t lifetime, std::uint64_t window_id,
    const PolicyObservationV2* observation, ResponseV2* out);
extern "C" void bms_forget_runtime_window_v2(std::uint64_t window_id);
extern "C" void bms_retire_runtime_tab_v2();
} // namespace bms_layout

#ifdef _WIN32
// Expanded regular-profile worker callback: Activate (1) passes max_stack_members
// (0 = bundle default, or 2..=512); Restore (2) passes null buffers and zeros.
using BmsRuntimeTabNotifyV2 = std::int32_t (*)(void*, std::uint32_t,
    const std::uint8_t*, std::uint32_t, const std::uint8_t*,
    std::uint64_t, std::uint64_t, std::uint64_t, std::uint32_t);
extern "C" std::int32_t bms_supervised_regular_tab_v2(
    const std::uint8_t* token, std::uint32_t supervisor_pid,
    const std::uint8_t* supervisor_sha256, void* context,
    BmsRuntimeTabNotifyV2 notify);
#endif
