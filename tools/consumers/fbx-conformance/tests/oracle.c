#include <float.h>
#include <stdio.h>
#include <stdlib.h>
#include "ufbx.h"

int main(int argc, char **argv)
{
    if (argc != 2 && argc != 3) return 2;
    ufbx_load_opts load = { 0 };
    load.evaluate_skinning = true;
    ufbx_error error;
    ufbx_scene *authored = ufbx_load_file(argv[1], &load, &error);
    if (!authored) {
        char message[1024];
        ufbx_format_error(message, sizeof(message), &error);
        fputs(message, stderr);
        return 1;
    }
    ufbx_scene *scene = authored;
    if (argc == 3 && authored->anim_stacks.count > 0) {
        const ufbx_anim_stack *stack = authored->anim_stacks.data[0];
        const double fraction = strtod(argv[2], NULL);
        const double time = stack->time_begin + fraction * (stack->time_end - stack->time_begin);
        ufbx_evaluate_opts opts = { 0 };
        opts.evaluate_skinning = true;
        scene = ufbx_evaluate_scene(authored, stack->anim, time, &opts, &error);
        if (!scene) {
            ufbx_free_scene(authored);
            return 1;
        }
    }
    double minimum[3] = { DBL_MAX, DBL_MAX, DBL_MAX };
    double maximum[3] = { -DBL_MAX, -DBL_MAX, -DBL_MAX };
    size_t draws = 0;
    size_t faces = 0;
    for (size_t i = 0; i < scene->nodes.count; i++) {
        const ufbx_node *node = scene->nodes.data[i];
        const ufbx_mesh *mesh = node->mesh;
        if (!mesh) continue;
        draws++;
        faces += mesh->num_faces;
        for (size_t j = 0; j < mesh->num_indices; j++) {
            ufbx_vec3 position = ufbx_get_vertex_vec3(&mesh->skinned_position, j);
            if (mesh->skinned_is_local) {
                position = ufbx_transform_position(&node->geometry_to_world, position);
            }
            for (size_t axis = 0; axis < 3; axis++) {
                if (position.v[axis] < minimum[axis]) minimum[axis] = position.v[axis];
                if (position.v[axis] > maximum[axis]) maximum[axis] = position.v[axis];
            }
        }
    }
    printf("%zu %zu %.17g %.17g %.17g %.17g %.17g %.17g %.17g\n",
        draws, faces, scene->settings.unit_meters,
        minimum[0], minimum[1], minimum[2], maximum[0], maximum[1], maximum[2]);
    if (scene != authored) ufbx_free_scene(scene);
    ufbx_free_scene(authored);
    return 0;
}
