#include <sodium.h>
#include <stdio.h>
#include <string.h>

int main(void) {
    if (sodium_init() < 0) return 1;

    // Encrypts a message with a secret key.
    unsigned char key[crypto_secretbox_KEYBYTES];
    unsigned char once[crypto_secretbox_NONCEBYTES];
    crypto_secretbox_keygen(key);
    randombytes_buf(once, sizeof once);

    const char *message = "Meet me under the old oak.";
    unsigned char secret[crypto_secretbox_MACBYTES + 64];
    size_t length = strlen(message), size = crypto_secretbox_MACBYTES + length;
    crypto_secretbox_easy(secret, (const unsigned char *)message, length, once, key);
    printf("The message is now %zu bytes that nobody can read.\n", size);

    // Reads it again with the same key.
    unsigned char text[65] = {0};
    if (crypto_secretbox_open_easy(text, secret, size, once, key) == 0) printf("With the key: %s\n", text);

    // A single changed bit is noticed.
    secret[20] ^= 1;
    if (crypto_secretbox_open_easy(text, secret, size, once, key) != 0) puts("Someone changed it on the way!");

    // Keeps a password so that it can be checked, but not read.
    char kept[crypto_pwhash_STRBYTES];
    const char *password = "four leaves";
    if (crypto_pwhash_str(kept, password, strlen(password), crypto_pwhash_OPSLIMIT_INTERACTIVE,
                          crypto_pwhash_MEMLIMIT_INTERACTIVE) != 0) return 1;
    printf("\"four leaves\" is %s\n", crypto_pwhash_str_verify(kept, password, 11) == 0 ? "right" : "wrong");
    printf("\"five leaves\" is %s\n", crypto_pwhash_str_verify(kept, "five leaves", 11) == 0 ? "right" : "wrong");
    return 0;
}
