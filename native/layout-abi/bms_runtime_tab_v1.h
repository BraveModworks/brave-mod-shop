#pragma once
// Trusted, runtime-selected isolated adapter ABI. These functions are not
// author SDK APIs or proof that browser activation has been authorized.
#include "bms_row_policy_preview_v1.h"
#include <array>
#include <type_traits>

namespace bms_group {
using Word = std::uint32_t;
inline constexpr std::size_t capacity = 128;
enum Event : Word {
    cancel = 0, collapse = 1, activate = 2, appearance = 3,
    ungroup = 4, drag = 5, drop = 6, ready = 7, disable = 8
};
enum Hit : Word {
    tab_center = 1, group_center, tab_before, tab_after, group_before, group_after,
    member_before, member_after,
};
enum Effect : Word {
    stock = 0, reorder_feedback = 1, pending = 2, armed = 3,
    keep_group = 4, create = 10, move_to = 11,
    reorder = 12, remove = 13, dissolve = 14,
    set_collapsed = 15, select_member = 16, draw_header = 17,
    available = 18, restore_stock = 19
};
inline constexpr Word hold_other_tabs = 1, animate_member_reorder = 2;
struct Item { Word id{}, group{}, flags{}; };
struct Frame {
    Word version{1}, event{};
    std::uint64_t lifetime{}, revision{}, at_ms{};
    Word flags{}, count{}, group_count{}, active{}, subject{}, target{}, hit{}, remembered{};
    std::array<Item, capacity> tabs{}, groups{};
};
struct Decision { Word kind{}, subject{}, target{}, flags{}; };
static_assert(sizeof(Item) == 12 && sizeof(Frame) == 3136 && sizeof(Decision) == 16);
static_assert(offsetof(Frame, tabs) == 64 && offsetof(Frame, groups) == 1600);
static_assert(std::is_trivially_copyable_v<Frame> && std::is_standard_layout_v<Frame>);
extern "C" Decision bms_runtime_tab_group_v1(Frame frame);
}

namespace bms_layout {
// Digest is 32 readable bytes; buffers are borrowed for this call only.
extern "C" std::uint32_t bms_prepare_runtime_tab_v1(const std::uint8_t* package,
    std::uint32_t length, const std::uint8_t* digest, std::uint64_t profile,
    std::uint64_t window, std::uint64_t lifetime);
extern "C" Response bms_runtime_tab_rows_v1(std::uint64_t lifetime, PolicyObservation observation);
extern "C" void bms_retire_runtime_tab_v1();
}

#ifdef _WIN32
// Blocking worker only. Activate (1) supplies borrowed grant buffers;
// Restore (2) supplies null buffers and zero tokens. No GUI-thread waits
// on this worker; copy grant bytes before dispatching to the owner thread.
using BmsRuntimeTabNotify = std::int32_t (*)(void*, std::uint32_t,
    const std::uint8_t*, std::uint32_t, const std::uint8_t*,
    std::uint64_t, std::uint64_t, std::uint64_t);
extern "C" std::int32_t bms_supervised_runtime_tab_v1(
    const std::uint8_t* token, std::uint32_t supervisor_pid,
    const std::uint8_t* supervisor_sha256, void* context,
    BmsRuntimeTabNotify notify);
// Only present in the separately compiled regular-profile developer host.
extern "C" std::int32_t bms_supervised_regular_tab_v1(
    const std::uint8_t* token, std::uint32_t supervisor_pid,
    const std::uint8_t* supervisor_sha256, void* context,
    BmsRuntimeTabNotify notify);
#endif
