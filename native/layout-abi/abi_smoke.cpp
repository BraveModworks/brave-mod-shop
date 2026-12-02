#include "bms_layout_v1.h"
#include <cassert>
#include <cstdio>
int main() {
    using namespace bms_layout;
    Request r{};
    r.count=4; r.width=320; r.height=32; r.gap=2; r.row_gap=4; r.rows=2;
    r.items[0]={56,56,0,1,0};
    r.items[1]={200,64,1,0,0};
    r.items[2]={200,64,1,0,0};
    r.items[3]={140,64,0,0,0};
    const auto p=bms_plan_visible_rows_v1(r);
    assert(p.accepted==1 && p.count==4 && p.height==68 && p.primary_right==198);
    assert(p.rects[1].x==0 && p.rects[1].y==36 && p.rects[1].width==159);
    assert(p.rects[2].x==161 && p.rects[2].width==159);
    assert(p.rects[3].x==58);
    r.items[0].row=1;
    const auto invalid=bms_plan_visible_rows_v1(r);
    assert(invalid.accepted==0 && invalid.count==0 && invalid.height==0);
    for (const auto& rect:invalid.rects) assert(!rect.x && !rect.y && !rect.width && !rect.height);
    std::puts("MSVC/Rust native visible row ABI passed");
}
