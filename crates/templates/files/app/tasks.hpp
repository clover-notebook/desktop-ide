#pragma once

#include <cstddef>
#include <string>
#include <vector>

struct Task {
    std::string name;
    bool is_done = false;
};

class Tasks {
public:
    // Leaves out a name with only spaces.
    void add(const std::string& name);
    void remove_done();
    std::size_t left() const;
    std::vector<Task>& all() { return tasks; }

private:
    std::vector<Task> tasks;
};
