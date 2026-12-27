#define GLM_ENABLE_EXPERIMENTAL
#include <glm/glm.hpp>
#include <glm/gtc/matrix_transform.hpp>
#include <glm/gtx/string_cast.hpp>
#include <iostream>

int main() {
    glm::vec3 a(1, 2, 3), b(4, 5, 6);
    std::cout << "Dot product: " << glm::dot(a, b) << '\n';
    std::cout << "Cross product: " << glm::to_string(glm::cross(a, b)) << '\n';

    // Turns a point by 90 degrees around the z axis.
    glm::mat4 turn = glm::rotate(glm::mat4(1), glm::radians(90.0f), glm::vec3(0, 0, 1));
    std::cout << "Turned: " << glm::to_string(turn * glm::vec4(1, 0, 0, 1)) << '\n';
}
