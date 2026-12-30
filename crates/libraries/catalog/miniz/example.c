#include <miniz.h>
#include <stdio.h>
#include <string.h>

int main(void) {
    // A ZIP file in memory with two texts.
    mz_zip_archive zip = {0};
    mz_zip_writer_init_heap(&zip, 0, 0);
    char song[2000] = "";
    for (int i = 0; i < 40; i++) strcat(song, "Row, row, row your boat. ");
    const char *note = "Bring the oars.";
    mz_zip_writer_add_mem(&zip, "song.txt", song, strlen(song), MZ_BEST_COMPRESSION);
    mz_zip_writer_add_mem(&zip, "notes/note.txt", note, strlen(note), MZ_BEST_COMPRESSION);
    void *bytes;
    size_t size;
    mz_zip_writer_finalize_heap_archive(&zip, &bytes, &size);
    mz_zip_writer_end(&zip);

    // Now look inside, as for any other ZIP file.
    memset(&zip, 0, sizeof zip);
    mz_zip_reader_init_mem(&zip, bytes, size, 0);
    for (mz_uint i = 0; i < mz_zip_reader_get_num_files(&zip); i++) {
        mz_zip_archive_file_stat file;
        mz_zip_reader_file_stat(&zip, i, &file);
        printf("%-15s %5llu bytes, packed %3llu\n", file.m_filename,
               (unsigned long long)file.m_uncomp_size, (unsigned long long)file.m_comp_size);
    }
    char *text = mz_zip_reader_extract_file_to_heap(&zip, "notes/note.txt", &size, 0);
    printf("The note says: %.*s\n", (int)size, text);
    mz_free(text);
    mz_zip_reader_end(&zip);
    mz_free(bytes);
    return 0;
}
