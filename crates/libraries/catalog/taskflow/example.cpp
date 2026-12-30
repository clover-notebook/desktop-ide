#include <iostream>
#include <numeric>
#include <taskflow/algorithm/for_each.hpp>
#include <taskflow/taskflow.hpp>
#include <vector>

int main() {
    tf::Executor executor;
    tf::Taskflow work;
    std::vector<long> numbers(1000);

    auto fill = work.emplace([&] {
        std::iota(numbers.begin(), numbers.end(), 1);
        std::cout << "1. The numbers are there\n";
    });
    // Many of these run at the same time.
    auto square = work.for_each(numbers.begin(), numbers.end(), [](long &number) { number *= number; });
    auto sum = work.emplace([&] {
        auto total = std::accumulate(numbers.begin(), numbers.end(), 0L);
        std::cout << "2. The sum of their squares is " << total << '\n';
    });
    fill.precede(square);
    square.precede(sum);

    executor.run(work).wait();
    std::cout << "3. Everything is done\n";
}
