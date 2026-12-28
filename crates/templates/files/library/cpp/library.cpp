#include "@id@.hpp"

#include <algorithm>

namespace @id@ {

double limit(double value, double lowest, double highest) {
    return std::min(std::max(value, lowest), highest);
}

}  // namespace @id@
