#include <DetourCommon.h>
#include <DetourNavMesh.h>
#include <DetourNavMeshBuilder.h>
#include <DetourNavMeshQuery.h>
#include <Recast.h>
#include <iostream>
#include <string>
#include <vector>

// The level from above. Each letter is one meter wide.
const std::vector<std::string> level = {
    "A.........#.........",
    "..........#.........",
    "....#.....#.....#...",
    "....#...........#...",
    "....#...........#...",
    "....#######.....#...",
    "................#..B",
};

int main() {
    const int width = static_cast<int>(level[0].size()), depth = static_cast<int>(level.size());
    const float cell = 0.25f, low[] = {0, 0, 0}, high[] = {float(width), 2, float(depth)};
    const int nx = static_cast<int>(width / cell), nz = static_cast<int>(depth / cell);

    // Recast: the ground, without the walls and what is too close to them.
    rcContext context;
    rcHeightfield *ground = rcAllocHeightfield();
    rcCreateHeightfield(&context, *ground, nx, nz, low, high, cell, 0.2f);
    for (int z = 0; z < nz; z++)
        for (int x = 0; x < nx; x++)
            if (level[size_t(z * cell)][size_t(x * cell)] != '#')
                rcAddSpan(&context, *ground, x, z, 0, 1, RC_WALKABLE_AREA, 1);
    rcCompactHeightfield *open = rcAllocCompactHeightfield();
    rcBuildCompactHeightfield(&context, 5, 1, *ground, *open);
    rcErodeWalkableArea(&context, 1, *open);
    rcBuildDistanceField(&context, *open);
    rcBuildRegions(&context, *open, 0, 8, 20);
    rcContourSet *borders = rcAllocContourSet();
    rcBuildContours(&context, *open, 1.0f, 40, *borders);
    rcPolyMesh *mesh = rcAllocPolyMesh();
    if (!rcBuildPolyMesh(&context, *borders, 6, *mesh) || mesh->npolys == 0) return 1;
    for (int i = 0; i < mesh->npolys; i++) mesh->flags[i] = 1;

    dtNavMeshCreateParams made{};
    made.verts = mesh->verts;
    made.vertCount = mesh->nverts;
    made.polys = mesh->polys;
    made.polyAreas = mesh->areas;
    made.polyFlags = mesh->flags;
    made.polyCount = mesh->npolys;
    made.nvp = mesh->nvp;
    rcVcopy(made.bmin, mesh->bmin);
    rcVcopy(made.bmax, mesh->bmax);
    made.walkableHeight = 1;
    made.walkableRadius = 0.25f;
    made.walkableClimb = 0.2f;
    made.cs = mesh->cs;
    made.ch = mesh->ch;
    made.buildBvTree = true;
    unsigned char *data = nullptr;
    int size = 0;
    if (!dtCreateNavMeshData(&made, &data, &size)) return 1;

    // Detour: the way from A to B.
    dtNavMesh *map = dtAllocNavMesh();
    map->init(data, size, DT_TILE_FREE_DATA);
    dtNavMeshQuery *query = dtAllocNavMeshQuery();
    query->init(map, 512);
    const float from[] = {0.5f, 0, 0.5f}, to[] = {19.5f, 0, 6.5f}, around[] = {1, 2, 1};
    float start[3], end[3], corners[32 * 3];
    dtPolyRef first = 0, last = 0, parts[64];
    dtQueryFilter filter;
    query->findNearestPoly(from, around, &filter, &first, start);
    query->findNearestPoly(to, around, &filter, &last, end);
    int part_count = 0, count = 0;
    query->findPath(first, last, start, end, &filter, parts, &part_count, 64);
    query->findStraightPath(start, end, parts, part_count, corners, nullptr, nullptr, &count, 32);

    // Draws the way between the corners.
    auto drawn = level;
    for (int i = 0; i + 1 < count; i++)
        for (int step = 0; step <= 100; step++) {
            float point[3];
            dtVlerp(point, corners + i * 3, corners + i * 3 + 3, step / 100.0f);
            char &letter = drawn[size_t(point[2])][size_t(point[0])];
            if (letter == '.') letter = '*';
        }
    for (const auto &line : drawn) std::cout << line << '\n';
    std::cout << "Corners on the way: " << count - 2 << '\n';

    dtFreeNavMeshQuery(query);
    dtFreeNavMesh(map);
    rcFreePolyMesh(mesh);
    rcFreeContourSet(borders);
    rcFreeCompactHeightfield(open);
    rcFreeHeightField(ground);
}
