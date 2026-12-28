#include "tasks.hpp"

#include <algorithm>

void Tasks::add(const std::string& name) {
    if (name.find_first_not_of(' ') != std::string::npos) {
        tasks.push_back({name});
    }
}

void Tasks::remove_done() {
    auto is_done = [](const Task& task) { return task.is_done; };
    tasks.erase(std::remove_if(tasks.begin(), tasks.end(), is_done), tasks.end());
}

std::size_t Tasks::left() const {
    std::size_t count = 0;
    for (const Task& task : tasks) {
        if (!task.is_done) {
            count++;
        }
    }
    return count;
}
