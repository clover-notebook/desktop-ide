#include <SDL3/SDL.h>
#include <SDL3/SDL_main.h>

#define SPARKS 400

typedef struct {
    float x, y, across, down, life;
} Spark;

int main(int count, char *arguments[]) {
    (void)count, (void)arguments;
    SDL_Window *window;
    SDL_Renderer *renderer;
    if (!SDL_Init(SDL_INIT_VIDEO) ||
        !SDL_CreateWindowAndRenderer("SDL3", 800, 450, SDL_WINDOW_RESIZABLE, &window, &renderer)) {
        SDL_Log("SDL can't start: %s", SDL_GetError());
        return 1;
    }
    SDL_SetRenderVSync(renderer, 1);
    SDL_SetRenderDrawBlendMode(renderer, SDL_BLENDMODE_BLEND);

    static Spark sparks[SPARKS];
    float x = 400, y = 200;
    bool open = true;
    Uint64 before = SDL_GetTicksNS();
    while (open) {
        for (SDL_Event event; SDL_PollEvent(&event);) {
            if (event.type == SDL_EVENT_QUIT) open = false;
            if (event.type == SDL_EVENT_MOUSE_MOTION) x = event.motion.x, y = event.motion.y;
        }
        Uint64 now = SDL_GetTicksNS();
        float time = (float)(now - before) / 1e9f;
        before = now;

        SDL_SetRenderDrawColor(renderer, 24, 28, 34, 255);
        SDL_RenderClear(renderer);
        for (int i = 0; i < SPARKS; i++) {
            Spark *spark = &sparks[i];
            if (spark->life <= 0) {
                *spark = (Spark){x, y, SDL_randf() * 160 - 80, -SDL_randf() * 200, SDL_randf() * 2};
            }
            spark->life -= time;
            spark->down += 260 * time;
            spark->x += spark->across * time;
            spark->y += spark->down * time;
            Uint8 strength = (Uint8)SDL_clamp(spark->life * 200, 0, 255);
            SDL_SetRenderDrawColor(renderer, 10, 226, 162, strength);
            SDL_RenderFillRect(renderer, &(SDL_FRect){spark->x, spark->y, 5, 5});
        }
        SDL_SetRenderDrawColor(renderer, 220, 224, 230, 255);
        SDL_RenderDebugText(renderer, 24, 24, "Move the mouse");
        SDL_RenderPresent(renderer);
    }
    SDL_Quit();
    return 0;
}
