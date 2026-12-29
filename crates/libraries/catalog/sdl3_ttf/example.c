#include <SDL3/SDL.h>
#include <SDL3/SDL_main.h>
#include <SDL3_ttf/SDL_ttf.h>

static const char *FONTS[] = {
    "C:/Windows/Fonts/arial.ttf",
    "/System/Library/Fonts/Supplemental/Arial.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    "/usr/share/fonts/TTF/DejaVuSans.ttf",
    "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
};

int main(int count, char *arguments[]) {
    (void)count, (void)arguments;
    SDL_Window *window;
    SDL_Renderer *renderer;
    if (!SDL_Init(SDL_INIT_VIDEO) || !TTF_Init() ||
        !SDL_CreateWindowAndRenderer("SDL3_ttf", 800, 450, SDL_WINDOW_RESIZABLE, &window, &renderer)) {
        SDL_Log("SDL can't start: %s", SDL_GetError());
        return 1;
    }
    SDL_SetRenderVSync(renderer, 1);
    TTF_Font *font = NULL;
    for (size_t i = 0; i < SDL_arraysize(FONTS) && !font; i++) font = TTF_OpenFont(FONTS[i], 36);
    if (!font) {
        SDL_Log("None of the fonts is on this computer. Write the place of one in FONTS.");
        return 1;
    }

    // Type something. Backspace removes the last letter.
    char words[200] = "Type here: ";
    TTF_TextEngine *engine = TTF_CreateRendererTextEngine(renderer);
    TTF_Text *text = TTF_CreateText(engine, font, words, 0);
    TTF_SetTextColor(text, 10, 226, 162, 255);
    SDL_StartTextInput(window);

    for (bool open = true; open;) {
        for (SDL_Event event; SDL_PollEvent(&event);) {
            if (event.type == SDL_EVENT_QUIT) open = false;
            if (event.type == SDL_EVENT_TEXT_INPUT) SDL_strlcat(words, event.text.text, sizeof words);
            if (event.type == SDL_EVENT_KEY_DOWN && event.key.key == SDLK_BACKSPACE && *words) {
                const char *end = words + SDL_strlen(words);
                SDL_StepBackUTF8(words, &end);
                words[end - words] = '\0';
            }
        }
        int width, height;
        SDL_GetRenderOutputSize(renderer, &width, &height);
        TTF_SetTextString(text, words, 0);
        TTF_SetTextWrapWidth(text, width - 80);
        SDL_SetRenderDrawColor(renderer, 24, 28, 34, 255);
        SDL_RenderClear(renderer);
        TTF_DrawRendererText(text, 40, 40);
        SDL_RenderPresent(renderer);
    }
    TTF_Quit();
    SDL_Quit();
    return 0;
}
