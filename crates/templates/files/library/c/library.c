#include "@id@.h"

double @id@_limit(double value, double lowest, double highest) {
    if (value < lowest) {
        return lowest;
    }
    return value > highest ? highest : value;
}
