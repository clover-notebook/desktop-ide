#include <stdio.h>
#include <tinyexpr.h>

static double celsius(double fahrenheit) {
    return (fahrenheit - 32) * 5 / 9;
}

int main(void) {
    printf("2 * (3 + 4) = %g\n", te_interp("2 * (3 + 4)", 0));

    // The formula can use these. Change it to anything you like.
    const char *formula = "sqrt(x^2 + 9) + celsius(212)";
    double x;
    te_variable known[] = {{"x", &x}, {"celsius", celsius, TE_FUNCTION1}};
    int mistake;
    te_expr *ready = te_compile(formula, known, 2, &mistake);
    if (!ready) {
        printf("%s\n%*s^ this can't be read\n", formula, mistake - 1, "");
        return 1;
    }
    for (x = 0; x <= 8; x += 4) printf("x = %g: %s = %g\n", x, formula, te_eval(ready));
    te_free(ready);

    te_interp("2 * (3 +", &mistake);
    printf("2 * (3 + has a mistake at letter %d\n", mistake);
    return 0;
}
