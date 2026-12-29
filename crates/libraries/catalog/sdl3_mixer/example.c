#include <SDL3/SDL.h>
#include <SDL3/SDL_main.h>
#include <SDL3_mixer/SDL_mixer.h>

int main(int count, char *arguments[]) {
    (void)count, (void)arguments;
    MIX_Mixer *mixer = NULL;
    if (SDL_Init(SDL_INIT_AUDIO) && MIX_Init()) {
        mixer = MIX_CreateMixerDevice(SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK, NULL);
    }
    if (!mixer) {
        SDL_Log("There is no sound: %s", SDL_GetError());
        return 1;
    }

    // MIX_LoadAudio(mixer, "music.ogg", false) reads a file. These are pure tones.
    const int melody[] = {523, 659, 784, 1047};
    for (int i = 0; i < 4; i++) {
        MIX_Audio *tone = MIX_CreateSineWaveAudio(mixer, melody[i], 0.2f, 1200 - i * 200);
        MIX_PlayAudio(mixer, tone);
        MIX_DestroyAudio(tone);
        SDL_Log("%d Hz", melody[i]);
        SDL_Delay(200);
    }
    SDL_Delay(600);

    MIX_DestroyMixer(mixer);
    MIX_Quit();
    SDL_Quit();
    return 0;
}
