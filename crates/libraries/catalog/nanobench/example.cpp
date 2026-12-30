#include <map>
#include <nanobench.h>
#include <string>
#include <unordered_map>

int main() {
    std::map<std::string, int> sorted;
    std::unordered_map<std::string, int> hashed;
    for (int i = 0; i < 1000; i++) sorted["name " + std::to_string(i)] = hashed["name " + std::to_string(i)] = i;
    const std::string wanted = "name 567";

    ankerl::nanobench::Bench bench;
    bench.title("Find a name among 1000").relative(true).performanceCounters(false);
    // The compiler can't leave out what the results are used for.
    bench.run("std::map", [&] { ankerl::nanobench::doNotOptimizeAway(sorted.find(wanted)); });
    bench.run("std::unordered_map", [&] { ankerl::nanobench::doNotOptimizeAway(hashed.find(wanted)); });
}
