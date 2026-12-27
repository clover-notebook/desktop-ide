#include <Eigen/Dense>
#include <iostream>

int main() {
    // Three equations: 2x + y - z = 8, -3x - y + 2z = -11, -2x + y + 2z = -3
    Eigen::Matrix3d a;
    a << 2, 1, -1,
        -3, -1, 2,
        -2, 1, 2;
    Eigen::Vector3d b(8, -11, -3);
    Eigen::Vector3d x = a.colPivHouseholderQr().solve(b);
    std::cout << "x, y and z: " << x.transpose() << '\n';
    std::cout << "Determinant: " << a.determinant() << '\n';
    std::cout << "Inverse:\n" << a.inverse() << '\n';
}
