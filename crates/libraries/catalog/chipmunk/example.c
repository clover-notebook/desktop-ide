#include <chipmunk/chipmunk.h>
#include <stdio.h>

int main(void) {
    cpSpace *space = cpSpaceNew();
    cpSpaceSetGravity(space, cpv(0, -100));

    // A slope that doesn't move.
    cpShape *ground = cpSegmentShapeNew(cpSpaceGetStaticBody(space), cpv(-20, 5), cpv(20, -5), 0);
    cpShapeSetFriction(ground, 1);
    cpSpaceAddShape(space, ground);

    cpFloat radius = 5, mass = 1;
    cpBody *ball = cpSpaceAddBody(space, cpBodyNew(mass, cpMomentForCircle(mass, 0, radius, cpvzero)));
    cpBodySetPosition(ball, cpv(0, 15));
    cpShape *shape = cpSpaceAddShape(space, cpCircleShapeNew(ball, radius, cpvzero));
    cpShapeSetFriction(shape, 0.7);

    // The ball falls onto the slope and rolls down.
    for (int step = 0; step <= 100; step++) {
        if (step % 20 == 0) {
            cpVect at = cpBodyGetPosition(ball);
            printf("%.1f s: x = %5.2f, y = %5.2f\n", step / 60.0, at.x, at.y);
        }
        cpSpaceStep(space, 1 / 60.0);
    }

    cpShapeFree(shape);
    cpBodyFree(ball);
    cpShapeFree(ground);
    cpSpaceFree(space);
    return 0;
}
