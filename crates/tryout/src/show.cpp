#include <exception>
#include <memory>
#include <sstream>
#include <string>
#include <type_traits>
#include <utility>
#include <vector>

/* Pointers are followed once, because a list could lead around in a circle. */
static bool clover_followed;

template <class T> struct clover_shower;
template <class T> void clover_show(const T &value) { clover_shower<T>::show(value); }

/* The first of these that fits a type shows it. */
template <int N> struct clover_rank : clover_rank<N - 1> {};
template <> struct clover_rank<0> {};
template <class T> T &clover_a();

template <class T>
typename std::enable_if<std::is_floating_point<T>::value>::type clover_try(const T &value,
                                                                           clover_rank<9>) {
    printf("r%.17g ", (double)value);
}
template <class T>
typename std::enable_if<std::is_integral<T>::value>::type clover_try(const T &value,
                                                                     clover_rank<9>) {
    if (std::is_same<T, bool>::value)
        printf("b%d ", (int)value);
    else if (std::is_same<T, char>::value)
        printf("c%d ", (int)value);
    else if (std::is_signed<T>::value)
        printf("i%lld ", (long long)value);
    else
        printf("i%llu ", (unsigned long long)value);
}
template <class T>
typename std::enable_if<std::is_enum<T>::value>::type clover_try(const T &value, clover_rank<9>) {
    printf("i%lld ", (long long)value);
}
/* Texts, also those without a zero at their end. */
template <class T>
auto clover_try(const T &value, clover_rank<8>) ->
    typename std::enable_if<std::is_same<decltype(value.data()), const char *>::value &&
                            std::is_same<typename T::value_type, char>::value &&
                            sizeof(typename T::traits_type) != 0>::type {
    clover_put("t");
    size_t size = value.size();
    clover_put_letters(value.data(), size < 10000 ? size : 10000);
}
template <class T, class U>
typename std::enable_if<std::is_object<U>::value>::type clover_follow(const T &value, U *) {
    if (clover_followed)
        return clover_put("? ");
    clover_followed = true;
    clover_put("p ");
    clover_show(*value);
    clover_followed = false;
}
template <class T>
typename std::enable_if<!std::is_object<T>::value>::type clover_follow(T *const &, T *) {
    clover_put("? ");
}
template <class T> void clover_try(T *const &value, clover_rank<8>) {
    if (!value)
        clover_put("0 ");
    else
        clover_follow(value, value);
}
/* An optional value. */
template <class T>
auto clover_try(const T &value, clover_rank<7>)
    -> decltype((void)value.has_value(), (void)*value) {
    if (value.has_value())
        clover_show(*value);
    else
        clover_put("n ");
}
/* A pointer that frees what it has. */
template <class T>
auto clover_try(const T &value, clover_rank<6>) -> decltype((void)*value, (void)*value.get()) {
    if (!value)
        clover_put("0 ");
    else
        clover_follow(value, value.get());
}
template <class T>
auto clover_try(const T &value, clover_rank<5>)
    -> decltype((void)value.first, (void)value.second) {
    clover_put("s first ");
    clover_show(value.first);
    clover_put("second ");
    clover_show(value.second);
    clover_put("] ");
}
template <class T>
auto clover_try(const T &value, clover_rank<4>) -> decltype((void)value.real(), (void)value.imag()) {
    clover_put("s real ");
    clover_show(value.real());
    clover_put("imag ");
    clover_show(value.imag());
    clover_put("] ");
}
template <class T>
auto clover_try(const T &values, clover_rank<3>)
    -> decltype((void)*values.begin(), (void)(values.begin() != values.end())) {
    clover_put("l ");
    int count = 0;
    for (const auto &value : values) {
        if (++count > 1000) {
            clover_put("? ");
            break;
        }
        clover_show(value);
    }
    clover_put("] ");
}
template <class T>
auto clover_try(const T &value, clover_rank<2>)
    -> decltype((void)(clover_a<std::ostream>() << value)) {
    std::ostringstream words;
    words << value;
    clover_put_text('w', words.str().c_str());
}
template <class T> void clover_try(const T &, clover_rank<0>) { clover_put("? "); }

template <class T> struct clover_shower {
    static void show(const T &value) { clover_try(value, clover_rank<9>()); }
};
template <class T, size_t N> struct clover_shower<T[N]> {
    static void show(const T (&values)[N]) {
        clover_put("l ");
        for (size_t i = 0; i < N && i < 1000; i++)
            clover_show(values[i]);
        clover_put("] ");
    }
};
template <size_t N> struct clover_shower<char[N]> {
    static void show(const char (&text)[N]) {
        clover_put("t");
        clover_put_letters(text, N);
    }
};
template <> struct clover_shower<const char *> {
    static void show(const char *text) {
        if (text)
            clover_put_text('t', text);
        else
            clover_put("0 ");
    }
};
template <> struct clover_shower<char *> : clover_shower<const char *> {};
