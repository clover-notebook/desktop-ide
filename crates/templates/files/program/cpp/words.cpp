#include "words.hpp"

#include <cctype>

std::size_t count_words(const std::string& text) {
    std::size_t count = 0;
    bool is_in_word = false;
    for (char letter : text) {
        bool is_space = std::isspace(static_cast<unsigned char>(letter)) != 0;
        if (!is_space && !is_in_word) {
            count++;
        }
        is_in_word = !is_space;
    }
    return count;
}
