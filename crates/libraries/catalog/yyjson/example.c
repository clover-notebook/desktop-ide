#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <yyjson.h>

int main(void) {
    const char *text = "{\"city\": \"Lyon\", \"degrees\": [18.5, 21, 24.25], \"rain\": false}";
    yyjson_doc *doc = yyjson_read(text, strlen(text), 0);
    if (!doc) {
        printf("This isn't JSON.\n");
        return 1;
    }
    yyjson_val *root = yyjson_doc_get_root(doc);
    yyjson_val *degrees = yyjson_obj_get(root, "degrees");
    double sum = 0;
    size_t index, count;
    yyjson_val *value;
    yyjson_arr_foreach(degrees, index, count, value) sum += yyjson_get_num(value);
    printf("%s: %.2f degrees on average\n", yyjson_get_str(yyjson_obj_get(root, "city")), sum / (double)count);

    // A copy that can change.
    yyjson_mut_doc *changed = yyjson_doc_mut_copy(doc, NULL);
    yyjson_mut_obj_add_str(changed, yyjson_mut_doc_get_root(changed), "country", "France");
    char *written = yyjson_mut_write(changed, YYJSON_WRITE_PRETTY, NULL);
    if (written) printf("%s\n", written);
    free(written);
    yyjson_mut_doc_free(changed);
    yyjson_doc_free(doc);
    return 0;
}
