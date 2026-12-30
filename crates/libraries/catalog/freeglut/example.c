#include <GL/freeglut.h>

static float angle = 0;

static void draw(void) {
    glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
    glLoadIdentity();
    gluLookAt(0, 2.2, 5.5, 0, 0, 0, 0, 1, 0);
    glRotatef(angle, 0, 1, 0);
    glColor3f(0.04f, 0.89f, 0.64f);
    glutSolidTeapot(1.4);
    glutSwapBuffers();
}

static void turn(int unused) {
    (void)unused;
    angle += 1;
    glutPostRedisplay();
    glutTimerFunc(16, turn, 0);
}

static void resize(int width, int height) {
    glViewport(0, 0, width, height);
    glMatrixMode(GL_PROJECTION);
    glLoadIdentity();
    gluPerspective(45, (double)width / (height ? height : 1), 0.1, 100);
    glMatrixMode(GL_MODELVIEW);
}

static void press(unsigned char key, int x, int y) {
    (void)x, (void)y;
    if (key == 27) glutLeaveMainLoop(); /* Escape */
}

int main(int argc, char **argv) {
    glutInit(&argc, argv);
    glutInitDisplayMode(GLUT_DOUBLE | GLUT_RGB | GLUT_DEPTH | GLUT_MULTISAMPLE);
    glutInitWindowSize(960, 600);
    glutCreateWindow("The famous teapot");
    glClearColor(0.06f, 0.08f, 0.1f, 1);
    glEnable(GL_DEPTH_TEST);
    glEnable(GL_LIGHTING);
    glEnable(GL_LIGHT0);
    glEnable(GL_COLOR_MATERIAL);
    glEnable(GL_NORMALIZE);
    float light[] = {3, 5, 4, 0};
    glLightfv(GL_LIGHT0, GL_POSITION, light);
    glutDisplayFunc(draw);
    glutReshapeFunc(resize);
    glutKeyboardFunc(press);
    glutTimerFunc(16, turn, 0);
    glutMainLoop();
    return 0;
}
