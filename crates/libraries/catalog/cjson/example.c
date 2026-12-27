#include <stdio.h>
#include "cJSON.h"

int main(void) {
    cJSON *player = cJSON_Parse("{\"name\": \"Ada\", \"scores\": [12, 9, 15]}");
    if (!player) return 1;
    printf("%s\n", cJSON_GetObjectItem(player, "name")->valuestring);

    double sum = 0;
    cJSON *score;
    cJSON_ArrayForEach(score, cJSON_GetObjectItem(player, "scores")) sum += score->valuedouble;
    cJSON_AddNumberToObject(player, "sum", sum);

    char *text = cJSON_Print(player);
    puts(text);
    cJSON_free(text);
    cJSON_Delete(player);
    return 0;
}
