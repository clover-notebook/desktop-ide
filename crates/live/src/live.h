/* Every source file gets this first when a program runs with live numbers. */
#ifndef CLOVER_LIVE_H
#define CLOVER_LIVE_H

#ifdef __cplusplus
extern "C" {
#endif

union clover_live_slot {
    double real;
    long long whole;
};

/* Nothing without the app, and then every number is the one in the code. */
extern const volatile union clover_live_slot *clover_live_board;

#ifdef __cplusplus
}
#endif

#define CLOVER_LIVE_READ(name, type, part)                                                         \
    static __inline__ __attribute__((__unused__)) type name(unsigned slot, type usual) {           \
        return clover_live_board ? (type)clover_live_board[slot].part : usual;                     \
    }

CLOVER_LIVE_READ(clover_live_int, int, whole)
CLOVER_LIVE_READ(clover_live_unsigned, unsigned, whole)
CLOVER_LIVE_READ(clover_live_long, long, whole)
CLOVER_LIVE_READ(clover_live_unsigned_long, unsigned long, whole)
CLOVER_LIVE_READ(clover_live_long_long, long long, whole)
CLOVER_LIVE_READ(clover_live_unsigned_long_long, unsigned long long, whole)
CLOVER_LIVE_READ(clover_live_float, float, real)
CLOVER_LIVE_READ(clover_live_double, double, real)
CLOVER_LIVE_READ(clover_live_long_double, long double, real)

#endif
