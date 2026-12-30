#include <benchmark/benchmark.h>

#include <algorithm>
#include <numeric>
#include <set>
#include <vector>

// How long does it take to find a number, by its container and the number of entries?
static void in_a_vector(benchmark::State& state) {
    std::vector<int> numbers(state.range(0));
    std::iota(numbers.begin(), numbers.end(), 0);
    for (auto _ : state) {
        benchmark::DoNotOptimize(std::find(numbers.begin(), numbers.end(), state.range(0) / 2));
    }
}
BENCHMARK(in_a_vector)->Arg(16)->Arg(4096);

static void in_a_set(benchmark::State& state) {
    std::set<int> numbers;
    for (int i = 0; i < state.range(0); i++) numbers.insert(i);
    for (auto _ : state) {
        benchmark::DoNotOptimize(numbers.find(state.range(0) / 2));
    }
}
BENCHMARK(in_a_set)->Arg(16)->Arg(4096);

BENCHMARK_MAIN();
