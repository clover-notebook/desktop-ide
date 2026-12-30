#include <stdio.h>
#include <uv.h>

static int ticks = 0;

static void tick(uv_timer_t *timer) {
    printf("Tick %d\n", ++ticks);
    if (ticks == 3) uv_close((uv_handle_t *)timer, NULL);
}

// Runs in a thread of its own, so the loop goes on meanwhile.
static void count(uv_work_t *work) {
    long long sum = 0;
    for (int i = 1; i <= 50000000; i++) sum += i % 7;
    *(long long *)work->data = sum;
}

static void counted(uv_work_t *work, int status) {
    printf("The long calculation is done: %lld\n", *(long long *)work->data);
}

int main(void) {
    uv_loop_t *loop = uv_default_loop();
    printf("libuv %s\n", uv_version_string());

    uv_timer_t timer;
    uv_timer_init(loop, &timer);
    uv_timer_start(&timer, tick, 300, 300);

    long long sum = 0;
    uv_work_t work = {.data = &sum};
    uv_queue_work(loop, &work, count, counted);

    // Ends once nothing is left to wait for.
    uv_run(loop, UV_RUN_DEFAULT);
    uv_loop_close(loop);
    puts("Everything is done.");
    return 0;
}
