#include <stdio.h>
#include <stdlib.h>
#include "mpack/mpack.h"

int main(void) {
    // Writing grows the memory as needed.
    char *data;
    size_t size;
    mpack_writer_t writer;
    mpack_writer_init_growable(&writer, &data, &size);
    mpack_build_map(&writer);
    mpack_write_cstr(&writer, "player");
    mpack_write_cstr(&writer, "Ada");
    mpack_write_cstr(&writer, "level");
    mpack_write_int(&writer, 7);
    mpack_write_cstr(&writer, "items");
    mpack_start_array(&writer, 2);
    mpack_write_cstr(&writer, "map");
    mpack_write_cstr(&writer, "lamp");
    mpack_finish_array(&writer);
    mpack_complete_map(&writer);
    if (mpack_writer_destroy(&writer) != mpack_ok) return 1;
    printf("Saved in %zu bytes:", size);
    for (size_t i = 0; i < size; i++) printf(" %02x", (unsigned char)data[i]);
    putchar('\n');

    // Reading is safe: a missing or wrong value is a mistake at the end, never a crash.
    mpack_tree_t tree;
    mpack_tree_init_data(&tree, data, size);
    mpack_tree_parse(&tree);
    mpack_node_t root = mpack_tree_root(&tree);
    char name[20] = "";
    mpack_node_copy_cstr(mpack_node_map_cstr(root, "player"), name, sizeof name);
    printf("%s is at level %d", name, mpack_node_int(mpack_node_map_cstr(root, "level")));
    printf(" and has %zu items\n", mpack_node_array_length(mpack_node_map_cstr(root, "items")));
    mpack_error_t problem = mpack_tree_destroy(&tree);
    free(data);
    return problem == mpack_ok ? 0 : 1;
}
