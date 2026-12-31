#include <iostream>
#include <units.h>

using namespace units::literals;
using units::length::kilometer_t;
using units::length::meter_t;
using units::time::hour_t;
using units::time::minute_t;
using units::velocity::kilometers_per_hour_t;
using units::velocity::meters_per_second_t;

int main() {
    kilometer_t way = 42.195_km;
    hour_t time = 3_hr + 30_min;

    kilometers_per_hour_t speed = way / time;
    meters_per_second_t same = speed;
    std::cout << "A marathon in 3.5 hours: " << speed.value() << " km/h or " << same.value() << " m/s\n";

    minute_t each = 1_km / speed;
    std::cout << "Each kilometer takes " << each.value() << " minutes\n";

    meter_t rest = way - 26_mi;
    std::cout << "After 26 miles, " << rest.value() << " meters are left\n";

    // This would be a mistake, which the compiler finds:
    // meter_t wrong = way + time;
}
