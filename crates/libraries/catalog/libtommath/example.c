#include <stdio.h>
#include <stdlib.h>
#include <tommath.h>

static void show(const char *name, const mp_int *number) {
    int size;
    if (mp_radix_size(number, 10, &size) != MP_OKAY) return;
    char *text = malloc((size_t)size);
    if (text && mp_to_decimal(number, text, (size_t)size) == MP_OKAY) printf("%s = %s\n", name, text);
    free(text);
}

int main(void) {
    mp_int product, power;
    if (mp_init_multi(&product, &power, NULL) != MP_OKAY) return 1;

    /* 50! = 1 * 2 * 3 * ... * 50 */
    mp_set_u32(&product, 1);
    for (mp_digit factor = 2; factor <= 50; factor++)
        if (mp_mul_d(&product, factor, &product) != MP_OKAY) return 1;
    show("50!", &product);

    /* The number that Lucas showed to be prime in 1876, by hand. */
    if (mp_2expt(&power, 127) != MP_OKAY || mp_sub_d(&power, 1, &power) != MP_OKAY) return 1;
    show("2^127 - 1", &power);
    mp_bool is_prime;
    if (mp_prime_is_prime(&power, 8, &is_prime) != MP_OKAY) return 1;
    printf("It is %s.\n", is_prime ? "prime" : "not prime");

    mp_clear_multi(&product, &power, NULL);
    return 0;
}
