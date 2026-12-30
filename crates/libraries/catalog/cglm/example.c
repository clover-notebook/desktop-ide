#include <cglm/cglm.h>
#include <stdio.h>

int main(void) {
    vec3 a = {1, 2, 3}, b = {4, 5, 6}, across;
    glm_vec3_cross(a, b, across);
    printf("Dot product: %.0f\n", glm_vec3_dot(a, b));
    printf("Cross product: %.0f, %.0f, %.0f\n", across[0], across[1], across[2]);

    // Move to the right, then turn by 90 degrees around the z axis.
    mat4 change = GLM_MAT4_IDENTITY_INIT;
    glm_rotate(change, glm_rad(90), (vec3){0, 0, 1});
    glm_translate(change, (vec3){2, 0, 0});
    vec3 corner = {1, 0, 0}, moved;
    glm_mat4_mulv3(change, corner, 1, moved);
    printf("The corner is %.1f above the middle now\n", moved[1]);

    mat4 camera;
    glm_lookat((vec3){0, 0, 5}, (vec3){0, 0, 0}, (vec3){0, 1, 0}, camera);
    glm_mat4_mulv3(camera, moved, 1, moved);
    printf("It is %.1f in front of the camera\n", -moved[2]);
    return 0;
}
