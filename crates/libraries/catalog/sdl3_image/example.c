#include <SDL3/SDL.h>
#include <SDL3/SDL_main.h>
#include <SDL3_image/SDL_image.h>

// IMG_LoadTexture(renderer, "clover.png") reads a file. This picture is in the program.
static const char *CLOVER =
    "<svg viewBox='-50 -50 100 100' xmlns='http://www.w3.org/2000/svg'>"
    "<path d='M0 0 Q14 26 8 46' stroke='#0a8f66' stroke-width='5' fill='none'/>"
    "<g fill='#0ae2a2'><circle cx='-17' cy='-17' r='16'/><circle cx='17' cy='-17' r='16'/>"
    "<circle cx='-17' cy='13' r='16'/><circle cx='17' cy='13' r='16'/></g></svg>";

int main(int count, char *arguments[]) {
    (void)count, (void)arguments;
    SDL_Window *window;
    SDL_Renderer *renderer;
    if (!SDL_Init(SDL_INIT_VIDEO) ||
        !SDL_CreateWindowAndRenderer("SDL3_image", 640, 480, 0, &window, &renderer)) {
        SDL_Log("SDL can't start: %s", SDL_GetError());
        return 1;
    }
    SDL_SetRenderVSync(renderer, 1);
    SDL_Surface *picture =
        IMG_LoadSizedSVG_IO(SDL_IOFromConstMem(CLOVER, SDL_strlen(CLOVER)), 320, 320);
    SDL_Texture *texture = SDL_CreateTextureFromSurface(renderer, picture);
    if (!texture) {
        SDL_Log("The picture can't be shown: %s", SDL_GetError());
        return 1;
    }
    SDL_DestroySurface(picture);

    for (bool open = true; open;) {
        for (SDL_Event event; SDL_PollEvent(&event);) {
            if (event.type == SDL_EVENT_QUIT) open = false;
        }
        double turned = SDL_sin((double)SDL_GetTicks() / 700) * 15;
        SDL_SetRenderDrawColor(renderer, 24, 28, 34, 255);
        SDL_RenderClear(renderer);
        SDL_RenderTextureRotated(renderer, texture, NULL, &(SDL_FRect){160, 80, 320, 320}, turned,
                                 NULL, SDL_FLIP_NONE);
        SDL_RenderPresent(renderer);
    }
    SDL_Quit();
    return 0;
}
