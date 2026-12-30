#include <algorithm>
#include <ankerl/unordered_dense.h>
#include <iostream>
#include <sstream>
#include <string>
#include <vector>

int main() {
    std::istringstream text(
        "the fox and the hen and the fox again met the owl and the fox ran");
    ankerl::unordered_dense::map<std::string, int> count;
    for (std::string word; text >> word;) count[word]++;

    std::vector<std::pair<std::string, int>> sorted(count.begin(), count.end());
    std::sort(sorted.begin(), sorted.end(), [](const auto& a, const auto& b) {
        return a.second != b.second ? a.second > b.second : a.first < b.first;
    });
    std::cout << count.size() << " different words\n";
    for (const auto& [word, times] : sorted)
        std::cout << std::string(times, '*') << std::string(6 - times, ' ') << word << '\n';

    ankerl::unordered_dense::set<int> seen;
    long sum = 0;
    for (int i = 0; i < 1000000; i++) seen.insert(i * 7 % 500000);
    for (int number : seen) sum += number;
    std::cout << seen.size() << " numbers, together " << sum << '\n';
}
