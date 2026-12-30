#include <monocypher.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

static void show(const char *title, const uint8_t *bytes, size_t size) {
    printf("%-10s", title);
    for (size_t i = 0; i < size; i++) printf("%02x", bytes[i]);
    printf("\n");
}

int main(void) {
    // In a real program, both come from the random numbers of the system,
    // and each message gets another nonce.
    uint8_t key[32] = {1, 2, 3}, nonce[24] = {42};
    const char *message = "Meet me at the old oak";
    size_t size = strlen(message);

    uint8_t secret[64], mac[16];
    crypto_aead_lock(secret, mac, key, nonce, NULL, 0, (const uint8_t *)message, size);
    show("Secret", secret, size);

    char text[64] = "";
    if (crypto_aead_unlock((uint8_t *)text, mac, key, nonce, NULL, 0, secret, size) == 0)
        printf("With key  %s\n", text);

    // One changed bit, and nobody is fooled.
    secret[3] ^= 1;
    if (crypto_aead_unlock((uint8_t *)text, mac, key, nonce, NULL, 0, secret, size) != 0)
        printf("Changed   refused\n");

    uint8_t hash[32];
    crypto_blake2b(hash, sizeof hash, (const uint8_t *)message, size);
    show("Hash", hash, sizeof hash);
    crypto_wipe(key, sizeof key);
    return 0;
}
