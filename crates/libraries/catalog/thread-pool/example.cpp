#include <cmath>
#include <future>
#include <iostream>
#include <vector>
#include "BS_thread_pool.hpp"

bool is_prime(int number) {
    for (int divisor = 2; divisor * divisor <= number; divisor++)
        if (number % divisor == 0) return false;
    return number > 1;
}

int main() {
    BS::thread_pool pool; // As many threads as the computer has cores.

    // Each block counts for itself, so that no thread waits for another one.
    auto blocks = pool.submit_blocks(0, 2'000'000, [](int start, int end) {
        int count = 0;
        for (int number = start; number < end; number++) count += is_prime(number);
        return count;
    });
    int primes = 0;
    for (int count : blocks.get()) primes += count;
    std::cout << primes << " prime numbers below two million\n";

    // A loop over the places of a list.
    std::vector<double> roots(1000);
    pool.submit_loop(0, 1000, [&](int i) { roots[i] = std::sqrt(i); }).wait();
    std::cout << "The root of 625 is " << roots[625] << "\n";

    // One task, whose answer comes later.
    std::future<int> answer = pool.submit_task([] { return 6 * 7; });
    std::cout << "The answer is " << answer.get() << "\n";
}
