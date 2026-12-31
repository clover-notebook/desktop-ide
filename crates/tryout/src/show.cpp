#include <exception>
#include <string>
#include <type_traits>
#include <vector>

template <class T>
typename std::enable_if<std::is_floating_point<T>::value>::type clover_show(const T &value) {
    printf("r%.17g", (double)value);
}
template <class T>
typename std::enable_if<std::is_integral<T>::value>::type clover_show(const T &value) {
    if (std::is_same<T, bool>::value)
        printf("b%d", (int)value);
    else if (std::is_same<T, char>::value)
        printf("c%d", (int)value);
    else if (std::is_signed<T>::value)
        printf("i%lld", (long long)value);
    else
        printf("i%llu", (unsigned long long)value);
}
template <class T>
typename std::enable_if<std::is_enum<T>::value>::type clover_show(const T &value) {
    printf("i%lld", (long long)value);
}
static void clover_show(const char *value) {
    if (value)
        clover_put_text('t', value);
    else
        clover_put("0");
}
static void clover_show(char *value) { clover_show((const char *)value); }
static void clover_show(const std::string &value) { clover_put_text('t', value.c_str()); }
template <class T>
typename std::enable_if<!std::is_arithmetic<T>::value && !std::is_enum<T>::value>::type
clover_show(const T &) {
    clover_put("?");
}
template <class T> void clover_show(const std::vector<T> &values) {
    clover_put("l");
    for (size_t i = 0; i < values.size() && i < 1000; i++) {
        T value = values[i];
        clover_show(value);
        putchar(' ');
    }
}
#define CLOVER_ELEMENT(value)                                                                  \
    clover_show(value);                                                                        \
    putchar(' ')
