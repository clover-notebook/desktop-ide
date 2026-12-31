#include <stdio.h>
#include <string.h>
#include <ufbx.h>

// A small house in OBJ. ufbx_load_file reads a whole FBX or OBJ file the same way.
static const char house[] = "o walls\n"
                            "v 0 0 0\nv 4 0 0\nv 4 0 3\nv 0 0 3\nv 0 2 0\nv 4 2 0\nv 4 2 3\nv 0 2 3\n"
                            "f 1 2 6 5\nf 2 3 7 6\nf 3 4 8 7\nf 4 1 5 8\n"
                            "o roof\n"
                            "v 0 3.5 1.5\nv 4 3.5 1.5\n"
                            "f 5 6 10 9\nf 7 8 9 10\nf 6 7 10\nf 8 5 9\n";

int main(void) {
    ufbx_load_opts options = {.file_format = UFBX_FILE_FORMAT_OBJ};
    ufbx_error error;
    ufbx_scene *scene = ufbx_load_memory(house, strlen(house), &options, &error);
    if (!scene) {
        printf("It can't be read: %s\n", error.description.data);
        return 1;
    }

    for (size_t i = 0; i < scene->nodes.count; i++) {
        const ufbx_node *node = scene->nodes.data[i];
        if (!node->mesh) continue;
        double lowest = 1e9, highest = -1e9;
        for (size_t corner = 0; corner < node->mesh->num_indices; corner++) {
            double height = ufbx_get_vertex_vec3(&node->mesh->vertex_position, corner).y;
            if (height < lowest) lowest = height;
            if (height > highest) highest = height;
        }
        printf("%-5s  %zu faces, %zu triangles, from %.1f to %.1f high\n", node->name.data, node->mesh->num_faces,
               node->mesh->num_triangles, lowest, highest);
    }
    ufbx_free_scene(scene);
    return 0;
}
