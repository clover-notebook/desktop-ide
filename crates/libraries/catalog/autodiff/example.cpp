#include <autodiff/forward/dual.hpp>
#include <iomanip>
#include <iostream>

using autodiff::at;
using autodiff::derivative;
using autodiff::dual;
using autodiff::wrt;

// How much metal a can for one liter needs, by its radius in centimeters
dual metal(const dual &radius) {
    const double pi = 3.14159265358979;
    dual height = 1000 / (pi * radius * radius);
    return 2 * pi * radius * radius + 2 * pi * radius * height;
}

int main() {
    // Walk downhill until it is flat: there, the can needs the least.
    dual radius = 3;
    std::cout << std::fixed << std::setprecision(3);
    for (int step = 0; step <= 40; step++) {
        double slope = derivative(metal, wrt(radius), at(radius));
        if (step % 10 == 0)
            std::cout << "radius " << radius << " cm, metal " << metal(radius) << " cm2, slope " << slope << '\n';
        radius -= 0.01 * slope;
    }
}
