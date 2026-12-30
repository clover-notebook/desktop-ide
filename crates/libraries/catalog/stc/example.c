#include <stc/cstr.h>
#include <stdio.h>

// A list of numbers, and a sorted map from a text to a number.
#define i_type Numbers, int
#include <stc/vec.h>

#define i_type Prices
#define i_keypro cstr
#define i_val double
#include <stc/smap.h>

int main(void) {
    Numbers numbers = {0};
    for (int i = 1; i <= 5; i++) Numbers_push(&numbers, i * i);
    c_foreach (it, Numbers, numbers) printf("%d ", *it.ref);
    printf("are %d numbers\n", (int)Numbers_size(&numbers));

    Prices prices = {0};
    Prices_emplace_or_assign(&prices, "pears", 2.8);
    Prices_emplace_or_assign(&prices, "apples", 1.9);
    Prices_emplace_or_assign(&prices, "cherries", 7.5);
    Prices_emplace_or_assign(&prices, "pears", 2.5);
    c_foreach (it, Prices, prices)
        printf("%-10s %.2f\n", cstr_str(&it.ref->first), it.ref->second);
    const Prices_value *found = Prices_get(&prices, "plums");
    printf("Plums: %s\n", found ? "yes" : "none today");

    cstr text = cstr_from("Hello");
    cstr_append(&text, ", wörld");
    cstr_uppercase(&text);
    printf("%s has %d letters\n", cstr_str(&text), (int)cstr_u8_size(&text));

    cstr_drop(&text);
    Prices_drop(&prices);
    Numbers_drop(&numbers);
    return 0;
}
