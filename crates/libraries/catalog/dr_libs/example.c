#include <dr_wav.h>
#include <math.h>
#include <stdio.h>

int main(void) {
    enum { RATE = 44100, LENGTH = RATE };
    static float sound[LENGTH];

    // One second with three notes that fade away.
    const float notes[] = {523.25f, 659.25f, 783.99f};
    for (int i = 0; i < LENGTH; i++) {
        int note = i * 3 / LENGTH;
        float time = (float)(i - note * LENGTH / 3) / RATE;
        sound[i] = 0.5f * sinf(6.2831853f * notes[note] * time) * expf(-6 * time);
    }

    drwav_data_format format = {drwav_container_riff, DR_WAVE_FORMAT_IEEE_FLOAT, 1, RATE, 32};
    void *file = NULL;
    size_t size = 0;
    drwav wav;
    if (!drwav_init_memory_write(&wav, &file, &size, &format, NULL)) return 1;
    drwav_write_pcm_frames(&wav, LENGTH, sound);
    drwav_uninit(&wav);
    printf("The WAV file has %zu bytes.\n", size);

    // Reads it again, as from a file of someone else.
    unsigned int channels, rate;
    drwav_uint64 count;
    float *samples = drwav_open_memory_and_read_pcm_frames_f32(file, size, &channels, &rate, &count, NULL);
    printf("%u channel, %u Hz, %.1f seconds\n\n", channels, rate, (double)count / rate);

    // How loud it is over time.
    for (int part = 0; part < 12; part++) {
        float loudest = 0;
        for (drwav_uint64 i = count * part / 12; i < count * (part + 1) / 12; i++)
            loudest = fmaxf(loudest, fabsf(samples[i]));
        for (int i = 0; i < loudest * 60; i++) putchar('=');
        putchar('\n');
    }
    drwav_free(samples, NULL);
    drwav_free(file, NULL);
    return 0;
}
