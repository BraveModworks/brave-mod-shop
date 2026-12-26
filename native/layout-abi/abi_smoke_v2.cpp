#include "bms_runtime_tab_v2.h"

int main() {
    bms_layout::PolicyObservationV2 obs{};
    bms_layout::ResponseV2 resp{};
    bms_group::FrameV2 frame{};
    return (obs.version == 2 && resp.accepted == 0 && frame.version == 2) ? 0 : 1;
}
