#include <fstream>
#include <iostream>
#include <string>
#include <thread>
#include <vector>

extern "C" int square(int number);

int main() {
    std::vector<int> numbers{1, 2, 3, 4, 5};
    int total = 0;
    std::thread worker([&] {
        for (int number : numbers) {
            total += square(number);
        }
    });
    worker.join();
    std::cout << "The sum of the squares is " << total << ".\n";
    std::ofstream("result.txt") << total;
}
