#pragma once
// First-party, statically linked layout boundary. No native pointers or
// browser content enter this ABI. Not a community plugin ABI.
#include <cstddef>
#include <cstdint>
#include <type_traits>

namespace bms_layout {
inline constexpr std::size_t capacity = 32;
struct Member {
    std::uint16_t preferred{}, minimum{};
    std::uint8_t row{}, primary_only{};
    std::uint16_t reserved{};
};
struct Request {
    std::uint32_t version{1}, count{};
    std::uint16_t width{}, height{};
    std::uint8_t gap{}, row_gap{}, rows{}, reserved{};
    Member items[capacity]{};
};
struct Rect {
    std::uint16_t x, y, width, height;
};
struct Response {
    std::uint32_t accepted, count;
    std::uint16_t height, primary_right;
    std::uint32_t reserved;
    Rect rects[capacity];
};
static_assert(sizeof(Member)==8 && sizeof(Rect)==8);
static_assert(sizeof(Request)==272 && offsetof(Request, items)==16);
static_assert(sizeof(Response)==272 && offsetof(Response, rects)==16);
static_assert(std::is_trivially_copyable_v<Request> && std::is_standard_layout_v<Request>);
static_assert(std::is_trivial_v<Rect> && std::is_standard_layout_v<Rect>);
static_assert(std::is_trivial_v<Response> && std::is_standard_layout_v<Response>);
extern "C" Response bms_plan_visible_rows_v1(Request request);
}
