#include <minicoro.h>
#include <stdio.h>

typedef struct {
    const char *name;
    int steps;
} Cook;

// mco_yield leaves this function in the middle. The next mco_resume goes on right there.
static void cook(mco_coro *self) {
    const Cook *who = mco_get_user_data(self);
    for (int step = 1; step <= who->steps; step++) {
        printf("%s: step %d of %d\n", who->name, step, who->steps);
        mco_yield(self);
    }
    printf("%s is ready!\n", who->name);
}

int main(void) {
    Cook cooks[] = {{"Soup", 3}, {"Salad", 1}, {"Cake", 4}};
    mco_coro *tasks[3];
    for (int i = 0; i < 3; i++) {
        mco_desc description = mco_desc_init(cook, 0);
        description.user_data = &cooks[i];
        if (mco_create(&tasks[i], &description) != MCO_SUCCESS) return 1;
    }

    // Everyone gets a turn until all are done. There is only one thread.
    for (int active = 3; active > 0;) {
        active = 0;
        for (int i = 0; i < 3; i++) {
            if (mco_status(tasks[i]) != MCO_SUSPENDED) continue;
            mco_resume(tasks[i]);
            active++;
        }
    }
    for (int i = 0; i < 3; i++) mco_destroy(tasks[i]);
    return 0;
}
