#include <stdio.h>
#include "HandmadeMath.h"

int main(void) {
    // A moon goes around a planet, which goes around the sun.
    for (int month = 1; month <= 12; month += 3) {
        float year = HMM_AngleDeg(month * 30.0f);
        HMM_Mat4 planet = HMM_MulM4(HMM_Rotate_RH(year, HMM_V3(0, 1, 0)), HMM_Translate(HMM_V3(10, 0, 0)));
        HMM_Mat4 moon = HMM_MulM4(planet, HMM_Rotate_RH(year * 4, HMM_V3(0, 1, 0)));

        HMM_Vec4 place = HMM_MulM4V4(moon, HMM_V4(2, 0, 0, 1));
        printf("Month %2d: the moon is at %5.1f, %5.1f and %.1f from the sun\n", month, place.X, place.Z,
               HMM_LenV3(place.XYZ));
    }
    return 0;
}
