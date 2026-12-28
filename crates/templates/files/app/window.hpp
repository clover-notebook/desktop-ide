#pragma once

#include <functional>

// Opens a window and draws what is in it for each picture, until someone closes it.
// The answer is what main returns.
int show_window(const char* title, const std::function<void()>& draw);
