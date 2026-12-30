#include <blockingconcurrentqueue.h>

#include <atomic>
#include <iostream>
#include <thread>
#include <vector>

int main() {
    moodycamel::BlockingConcurrentQueue<int> orders;
    std::atomic<long long> sum = 0;
    std::atomic<int> done = 0;
    const int each = 100000;

    std::vector<std::thread> threads;
    for (int i = 0; i < 4; i++) {
        threads.emplace_back([&] {
            for (int number = 1; number <= each; number++) orders.enqueue(number);
        });
        threads.emplace_back([&] {
            int number;
            // Sleeps for up to a millisecond when there is nothing to do.
            while (done < 4 * each) {
                if (!orders.wait_dequeue_timed(number, 1000)) continue;
                sum += number;
                done++;
            }
        });
    }
    for (auto& thread : threads) thread.join();

    std::cout << "4 threads sent and 4 received " << done << " numbers.\n";
    std::cout << "Their sum is " << sum << ", and it should be " << 4LL * each * (each + 1) / 2 << ".\n";
}
