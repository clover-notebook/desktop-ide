#include <cgltf.h>
#include <stdio.h>
#include <string.h>

// Usually this comes from a file, with cgltf_parse_file.
static const char model[] =
    "{\"asset\": {\"version\": \"2.0\"},"
    " \"scenes\": [{\"nodes\": [0]}],"
    " \"nodes\": [{\"name\": \"car\", \"children\": [1, 2]},"
    "             {\"name\": \"front wheels\", \"translation\": [0, 0.3, 1.2]},"
    "             {\"name\": \"back wheels\", \"translation\": [0, 0.3, -1.1]}],"
    " \"materials\": [{\"name\": \"red paint\"}, {\"name\": \"rubber\"}]}";

static void show(const cgltf_node *node, int depth) {
    printf("%*s%s at %.1f, %.1f, %.1f\n", depth * 2, "", node->name, node->translation[0], node->translation[1],
           node->translation[2]);
    for (cgltf_size i = 0; i < node->children_count; i++) show(node->children[i], depth + 1);
}

int main(void) {
    cgltf_options options = {0};
    cgltf_data *data = NULL;
    if (cgltf_parse(&options, model, strlen(model), &data) != cgltf_result_success) {
        printf("This isn't a model.\n");
        return 1;
    }
    for (cgltf_size i = 0; i < data->scenes[0].nodes_count; i++) show(data->scenes[0].nodes[i], 0);
    for (cgltf_size i = 0; i < data->materials_count; i++) printf("Material: %s\n", data->materials[i].name);
    cgltf_free(data);
    return 0;
}
