#include <stdio.h>
#include "miniaudio.h"

// Three waves make a chord. miniaudio asks for the next samples whenever it needs them.
static void play(ma_device *device, void *output, const void *input, ma_uint32 count) {
    ma_waveform *tones = device->pUserData;
    float *samples = output;
    (void)input;
    for (ma_uint32 i = 0; i < count; i++) {
        float sum = 0;
        for (int tone = 0; tone < 3; tone++) {
            float sample;
            ma_waveform_read_pcm_frames(&tones[tone], &sample, 1, NULL);
            sum += sample;
        }
        samples[i] = sum;
    }
}

int main(void) {
    const double notes[] = {261.63, 329.63, 392.00};
    ma_waveform tones[3];
    for (int i = 0; i < 3; i++) {
        ma_waveform_config tone = ma_waveform_config_init(ma_format_f32, 1, 48000, ma_waveform_type_sine, 0.1, notes[i]);
        ma_waveform_init(&tone, &tones[i]);
    }

    ma_device_config config = ma_device_config_init(ma_device_type_playback);
    config.playback.format = ma_format_f32;
    config.playback.channels = 1;
    config.sampleRate = 48000;
    config.dataCallback = play;
    config.pUserData = tones;
    ma_device device;
    if (ma_device_init(NULL, &config, &device) != MA_SUCCESS || ma_device_start(&device) != MA_SUCCESS) {
        puts("No speaker was found.");
        return 1;
    }
    printf("A chord on %s. Press Enter to stop.\n", device.playback.name);
    getchar();
    ma_device_uninit(&device);
    return 0;
}
